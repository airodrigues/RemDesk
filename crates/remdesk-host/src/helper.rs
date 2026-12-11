//! O ajudante: roda dentro da sessão que está na tela e faz o que precisa dela (captura,
//! compressor, mouse e teclado). Recebe os pedidos do serviço pelo canal e devolve os lotes.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use remdesk_host_core::ipc::{encode_view, FromHelper, ToHelper};
use remdesk_host_core::proto;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;

use crate::ipc::{decode_evs, read_frames, write_frames, Downs};
use crate::pipeline::{Batch, Ctl, Desk, Out, Stats, View};

/// Atende o serviço por `io` até o canal fechar; então solta o que apertou, para o vídeo,
/// devolve a tela acordada e termina.
pub async fn serve_helper<IO: AsyncRead + AsyncWrite + Send + 'static>(
    io: IO,
    desk: Arc<dyn Desk>,
    pid: u32,
) {
    let (r, w) = tokio::io::split(io);
    let (out, out_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let writer = tokio::spawn(write_frames(w, out_rx));
    let _ = out.send(FromHelper::Ready { pid }.encode());
    let mut inj = desk.injector();
    let mut downs = Downs::default();
    let mut awake: Option<Box<dyn Send>> = None;
    let mut ctl: Option<std::sync::mpsc::Sender<Ctl>> = None;
    read_frames(r, |k, p| {
        let Ok(m) = ToHelper::decode(k, &p) else {
            crate::log("ajudante: mensagem inválida do serviço");
            return false;
        };
        match m {
            ToHelper::Start { monitor, epoch } => {
                if let Some(c) = ctl.take() {
                    let _ = c.send(Ctl::Stop);
                }
                let s = desk.start();
                if monitor != 0 {
                    let _ = s.ctl.send(Ctl::Select(monitor));
                }
                ctl = Some(s.ctl.clone());
                tokio::spawn(forward(s.batches, s.stats, s.view, out.clone(), epoch));
            }
            ToHelper::Select(m) => send(&ctl, Ctl::Select(m)),
            ToHelper::Keyframe => send(&ctl, Ctl::Keyframe),
            ToHelper::Drained => send(&ctl, Ctl::Drained { at: Instant::now() }),
            ToHelper::Stop => {
                if let Some(c) = ctl.take() {
                    let _ = c.send(Ctl::Stop);
                }
            }
            ToHelper::Inject(b) => match decode_evs(&b) {
                Some(evs) => {
                    downs.note(&evs);
                    inj.send(&evs);
                }
                None => {
                    crate::log("ajudante: eventos inválidos");
                    return false;
                }
            },
            ToHelper::Lock => inj.lock(),
            ToHelper::Awake(on) => {
                awake = if on { desk.awake() } else { None };
            }
        }
        true
    })
    .await;
    let ups = downs.release();
    if !ups.is_empty() {
        inj.send(&ups);
    }
    if let Some(c) = ctl.take() {
        let _ = c.send(Ctl::Stop);
    }
    drop(awake);
    drop(out);
    let _ = writer.await;
}

fn send(ctl: &Option<std::sync::mpsc::Sender<Ctl>>, c: Ctl) {
    if let Some(s) = ctl {
        let _ = s.send(c);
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
) {
    let mut sent_view: Option<View> = None;
    while let Some(b) = batches.recv().await {
        let mut buf = Vec::new();
        let v = lock(&view).clone();
        if sent_view.as_ref() != Some(&v) {
            buf.extend(FromHelper::View(encode_view(&v.layout, v.monitor)).encode());
            sent_view = Some(v);
        }
        for item in b.items {
            let m = match item {
                Out::Text(t) => FromHelper::Text(t),
                Out::Binary(b) => FromHelper::Binary(b),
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
        if out.send(buf).is_err() {
            return;
        }
    }
}
