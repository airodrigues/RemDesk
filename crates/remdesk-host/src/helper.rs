//! O ajudante: roda dentro da sessão que está na tela e faz o que precisa dela (captura,
//! compressor, mouse e teclado). Recebe os pedidos do serviço pelo canal e devolve os lotes.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use remdesk_host_core::ipc::{encode_view, FrameReader, FromHelper, ToHelper};
use remdesk_host_core::proto;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

use crate::ipc::{decode_evs, write_frames, Downs};
use crate::pipeline::{Batch, Ctl, Desk, Out, Stats, View};

/// De quanto em quanto tempo o ajudante olha qual ambiente está na tela.
const DESKTOP_POLL: Duration = Duration::from_millis(250);

/// Quantos lotes um vídeo mandou ao serviço, e se ele ainda pode mandar.
struct Sent {
    alive: bool,
    batches: u32,
}

/// O vídeo que está rodando agora.
struct Running {
    ctl: std::sync::mpsc::Sender<Ctl>,
    view: Arc<Mutex<View>>,
    /// Desligado quando o vídeo é trocado: o envio pendente dele é jogado fora.
    sent: Arc<Mutex<Sent>>,
    /// Confirmações que já chegaram para este vídeo.
    acked: u32,
    epoch: u32,
    desktop: Option<String>,
}

impl Running {
    /// Para o vídeo; devolve quantos lotes dele ainda estão na página sem confirmação.
    fn stop(self) -> u32 {
        let owed = {
            let mut s = lock(&self.sent);
            s.alive = false;
            s.batches.saturating_sub(self.acked)
        };
        let _ = self.ctl.send(Ctl::Stop);
        owed
    }
}

fn start_video(
    desk: &Arc<dyn Desk>,
    monitor: u32,
    epoch: u32,
    out: &mpsc::UnboundedSender<Vec<u8>>,
) -> Running {
    let desktop = desk.input_desktop();
    let s = desk.start();
    if monitor != 0 {
        let _ = s.ctl.send(Ctl::Select(monitor));
    }
    let sent = Arc::new(Mutex::new(Sent {
        alive: true,
        batches: 0,
    }));
    tokio::spawn(forward(
        s.batches,
        s.stats,
        s.view.clone(),
        out.clone(),
        epoch,
        sent.clone(),
    ));
    Running {
        ctl: s.ctl,
        view: s.view,
        sent,
        acked: 0,
        epoch,
        desktop,
    }
}

/// O estado do ajudante enquanto atende o serviço.
struct Helper {
    desk: Arc<dyn Desk>,
    inj: Box<dyn crate::pipeline::Injector>,
    downs: Downs,
    awake: Option<Box<dyn Send>>,
    /// A captura do som, enquanto o serviço pedir.
    audio: Option<Box<dyn Send>>,
    video: Option<Running>,
    /// Confirmações que ainda vão chegar para lotes de um vídeo trocado pelo próprio ajudante
    /// (troca de ambiente): elas não valem para o vídeo novo.
    owed: u32,
    out: mpsc::UnboundedSender<Vec<u8>>,
}

impl Helper {
    /// Atende uma mensagem; `false` = mensagem inválida, o canal deve fechar.
    fn handle(&mut self, m: ToHelper) -> bool {
        match m {
            ToHelper::Start { monitor, epoch } => {
                // rodada nova do serviço: ele mesmo descarta as confirmações da anterior
                if let Some(v) = self.video.take() {
                    v.stop();
                }
                self.owed = 0;
                self.video = Some(start_video(&self.desk, monitor, epoch, &self.out));
            }
            ToHelper::Select(m) => send(&self.video, Ctl::Select(m)),
            ToHelper::Keyframe => send(&self.video, Ctl::Keyframe),
            // a thread de vídeo nova começa desligada; o serviço manda de novo depois do `Start`
            ToHelper::Stats(on) => send(&self.video, Ctl::Stats(on)),
            ToHelper::Drained => {
                if self.owed > 0 {
                    self.owed -= 1;
                } else if let Some(v) = &mut self.video {
                    v.acked += 1;
                    let _ = v.ctl.send(Ctl::Drained { at: Instant::now() });
                }
            }
            ToHelper::Stop => {
                if let Some(v) = self.video.take() {
                    v.stop();
                }
                self.owed = 0;
            }
            ToHelper::Inject(b) => match decode_evs(&b) {
                Some(evs) => {
                    self.downs.note(&evs);
                    self.inj.send(&evs);
                }
                None => {
                    crate::log("ajudante: eventos inválidos");
                    return false;
                }
            },
            ToHelper::Lock => self.inj.lock(),
            ToHelper::ClipFiles { paths: v, png } => {
                // nas telas de senha não há onde colar: descarta, como o texto
                if crate::desktop::is_secure(self.desk.input_desktop().as_deref()) {
                    crate::log(&format!(
                        "área de transferência: {} arquivo(s) descartados (tela segura)",
                        v.len()
                    ));
                } else {
                    // o ajudante (conta do sistema) nunca abre arquivo: a imagem já veio lida
                    self.inj.set_clipboard_files(
                        v.into_iter().map(std::path::PathBuf::from).collect(),
                        png,
                    );
                }
            }
            ToHelper::Awake(on) => {
                self.awake = if on { self.desk.awake() } else { None };
            }
            ToHelper::Audio(on) => {
                if !on {
                    self.audio = None;
                } else if self.audio.is_none() {
                    // o som vai fora dos lotes do vídeo: o serviço põe na fila da conexão
                    let out = self.out.clone();
                    self.audio = Some(crate::audio::spawn(Box::new(move |f| {
                        let _ = out.send(FromHelper::Audio(f).encode());
                    })));
                }
            }
            ToHelper::Clip(t) => {
                // nas telas de senha não há onde colar: descarta
                if crate::desktop::is_secure(self.desk.input_desktop().as_deref()) {
                    crate::log(&format!(
                        "área de transferência: texto de {} bytes descartado (tela segura)",
                        t.len()
                    ));
                } else {
                    self.inj.set_clipboard(t);
                }
            }
        }
        true
    }

    /// Se o ambiente à vista mudou, recomeça o vídeo nele, na mesma rodada.
    fn follow_desktop(&mut self) {
        let changed = self
            .video
            .as_ref()
            .is_some_and(|v| self.desk.input_desktop() != v.desktop);
        if !changed {
            return;
        }
        let v = self.video.take().expect("havia vídeo");
        let monitor = lock(&v.view).monitor;
        let epoch = v.epoch;
        self.owed += v.stop();
        let n = start_video(&self.desk, monitor, epoch, &self.out);
        crate::log(&format!(
            "ajudante: o ambiente à vista mudou para {}; vídeo recomeçado",
            n.desktop.as_deref().unwrap_or("?")
        ));
        self.video = Some(n);
    }

    /// O canal fechou: solta o que apertou, para o vídeo e devolve a tela acordada.
    fn finish(mut self) {
        let ups = self.downs.release();
        if !ups.is_empty() {
            self.inj.send(&ups);
        }
        if let Some(v) = self.video.take() {
            v.stop();
        }
        self.awake = None;
    }
}

/// Atende o serviço por `io` até o canal fechar; então solta o que apertou, para o vídeo,
/// devolve a tela acordada e termina. Quando o ambiente à vista muda (login, bloqueio, UAC),
/// o vídeo recomeça nele, na mesma rodada: a página recebe um `hello` novo.
pub async fn serve_helper<IO: AsyncRead + AsyncWrite + Send + 'static>(
    io: IO,
    desk: Arc<dyn Desk>,
    pid: u32,
) {
    use tokio::io::AsyncReadExt;
    let (mut r, w) = tokio::io::split(io);
    let (out, out_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let writer = tokio::spawn(write_frames(w, out_rx));
    let _ = out.send(FromHelper::Ready { pid }.encode());
    let mut h = Helper {
        inj: desk.injector(),
        desk,
        downs: Downs::default(),
        awake: None,
        audio: None,
        video: None,
        owed: 0,
        out: out.clone(),
    };
    drop(out);
    let mut frames = FrameReader::default();
    let mut buf = vec![0u8; 64 * 1024];
    let mut tick = tokio::time::interval(DESKTOP_POLL);
    'outer: loop {
        tokio::select! {
            n = r.read(&mut buf) => {
                let n = match n {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                frames.push(&buf[..n]);
                loop {
                    match frames.next() {
                        Ok(Some((k, p))) => {
                            let ok = match ToHelper::decode(k, &p) {
                                Ok(m) => h.handle(m),
                                Err(_) => {
                                    crate::log("ajudante: mensagem inválida do serviço");
                                    false
                                }
                            };
                            if !ok {
                                break 'outer;
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            crate::log(&format!("ajudante: quadro inválido ({e:?})"));
                            break 'outer;
                        }
                    }
                }
            }
            _ = tick.tick() => h.follow_desktop(),
        }
    }
    h.finish();
    let _ = writer.await;
}

fn send(video: &Option<Running>, c: Ctl) {
    if let Some(v) = video {
        let _ = v.ctl.send(c);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Leva os lotes da thread de vídeo ao serviço. A imagem exata vira PNG aqui, fora da thread
/// de vídeo, e é descartada se uma imagem nova chegou enquanto o PNG era feito. Cada lote sai
/// num pedaço só, marcado com a rodada (`epoch`): lotes de rodadas diferentes não se misturam.
async fn forward(
    mut batches: mpsc::Receiver<Batch>,
    stats: Arc<Stats>,
    view: Arc<Mutex<View>>,
    out: mpsc::UnboundedSender<Vec<u8>>,
    epoch: u32,
    sent: Arc<Mutex<Sent>>,
) {
    let mut sent_view: Option<View> = None;
    while let Some(b) = batches.recv().await {
        let mut buf = Vec::new();
        let v = lock(&view).clone();
        if sent_view.as_ref() != Some(&v) {
            buf.extend(FromHelper::View(encode_view(&v.layout, v.monitor, v.secure)).encode());
            sent_view = Some(v);
        }
        for item in b.items {
            let m = match item {
                Out::Text(t) => FromHelper::Text(t),
                Out::Binary(b) => FromHelper::Binary(b),
                Out::ClipProbe => FromHelper::ClipProbe,
                Out::Files(v) => {
                    FromHelper::Files(v.iter().map(|p| p.to_string_lossy().into_owned()).collect())
                }
                Out::Refine {
                    seq,
                    capture_us,
                    rgba,
                } => {
                    let png =
                        tokio::task::spawn_blocking(move || crate::refine::refine_png(&rgba)).await;
                    match png {
                        Ok(Ok(p)) if stats.seq.load(Ordering::Relaxed) == seq => {
                            FromHelper::Binary(proto::refine_frame(capture_us, &p))
                        }
                        _ => continue,
                    }
                }
            };
            buf.extend(m.encode());
        }
        buf.extend(FromHelper::BatchEnd { epoch }.encode());
        // conferir, mandar e contar num passo só: a troca de vídeo lê a conta certa
        let mut s = lock(&sent);
        if !s.alive || out.send(buf).is_err() {
            return;
        }
        s.batches += 1;
    }
}
