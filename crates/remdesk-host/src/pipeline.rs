//! A conexão de trabalho por dentro: a thread de vídeo (captura, compressor, imagem exata,
//! ponteiro) e o que ela entrega à escrita do WebSocket.
//!
//! Nada de fila: a captura guarda só a imagem mais nova, e nada novo é comprimido enquanto o
//! lote anterior não saiu pela rede (Tarefa 6). `Video::step` não sabe de thread nem de
//! relógio: recebe o instante de fora, e por isso tem teste.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use remdesk_host_core::geometry::Layout;
use remdesk_host_core::pacing::{IdleStep, IdleTracker, LatestSlot, RateController, SendGate};
use remdesk_host_core::proto::{self, ScreenKind, ServerMsg};
use remdesk_host_core::stats::{KeyReason, Spread};

use crate::capture::{Captured, Frame, PointerShape, PointerTip, PointerUpdate, ScreenSource};
use crate::encode::{EncodeError, VideoEncoder};
use crate::refine::Rgba;

pub const FPS: u32 = 60;
/// Intervalo mínimo entre dois quadros comprimidos (teto de 60 por segundo).
pub const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / FPS as u64);

/// Os monitores e o mostrado agora; a leitura usa para a posição do mouse.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct View {
    pub layout: Layout,
    pub monitor: u32,
    /// A tela à vista é segura (login, bloqueio, UAC): as teclas vão pela posição.
    pub secure: bool,
}

pub enum Ctl {
    Select(u32),
    Keyframe,
    /// Liga ou desliga o resumo por segundo da janela "Estatísticas".
    Stats(bool),
    /// A escrita terminou de mandar o lote anterior.
    Drained {
        at: Instant,
    },
    Stop,
}

pub enum Out {
    Text(String),
    Binary(Vec<u8>),
    /// Imagem exata ainda sem o PNG: a escrita faz o PNG fora desta thread e a descarta se
    /// uma imagem nova chegou antes (`Stats::seq` mudou).
    Refine {
        seq: u64,
        capture_us: u64,
        rgba: Rgba,
    },
    /// Arquivos que o dono copiou no desktop: não vão à página como estão; o servidor confere
    /// cada um com a conta do dono e manda a oferta.
    Files(Vec<std::path::PathBuf>),
    /// A área de transferência mudou e não deu para ler nada aqui: o servidor olha com a conta
    /// do dono.
    ClipProbe,
}

/// O que está na área de transferência do desktop.
pub enum ClipContent {
    Text(String),
    Files(Vec<std::path::PathBuf>),
}

/// Um lote segura o portão até a escrita confirmar que saiu; só o tempo de saída de lote
/// com quadro de vídeo conta para a taxa (a thread de vídeo guarda isso).
pub struct Batch {
    pub items: Vec<Out>,
}

/// O segundo corrente da janela "Estatísticas".
#[derive(Default)]
struct Second {
    captured: u32,
    encoded: u32,
    keys: u32,
    enc: Spread,
    /// `LatestSlot::skipped` no começo do segundo.
    skipped_base: u64,
}

/// Números que a conexão e os testes leem.
#[derive(Default)]
pub struct Stats {
    pub encoded: AtomicU64,
    pub skipped: AtomicU64,
    /// Número da imagem mais nova capturada.
    pub seq: AtomicU64,
}

pub type MakeEncoder<S, E> = Box<dyn FnMut(&mut S, u32) -> Result<E, String> + Send>;

pub struct Video<S: ScreenSource, E: VideoEncoder> {
    src: S,
    make: MakeEncoder<S, E>,
    enc: Option<E>,
    slot: LatestSlot<Frame>,
    gate: SendGate,
    in_flight_video: bool,
    rate: RateController,
    kbps_set: u32,
    idle: IdleTracker,
    last_encode: Option<Instant>,
    /// Pedido de quadro completo, com o motivo.
    want_key: Option<KeyReason>,
    /// O motivo que o próximo compressor novo leva.
    next_reason: KeyReason,
    /// O quadro completo foi forçado por este motivo e ainda não saiu.
    pending_key: Option<KeyReason>,
    last_key: Option<KeyReason>,
    stats_on: bool,
    last_stats: Option<Instant>,
    sec: Second,
    hello_sent: bool,
    config_sent: bool,
    monitors_changed: bool,
    tip: Option<PointerTip>,
    shape: Option<PointerShape>,
    view: Arc<Mutex<View>>,
    stats: Arc<Stats>,
    clip: Option<ClipWatch>,
}

/// A área de transferência do desktop, vista pela thread de vídeo.
pub trait ClipSource: Send {
    /// Muda a cada gravação na área de transferência.
    fn sequence(&mut self) -> u32;
    /// O que está lá (arquivos têm a frente); `Ok(None)` sem texto nem arquivos; `Err` se havia
    /// algo e não deu para ler (vale tentar de novo).
    fn read(&mut self) -> Result<Option<ClipContent>, String>;
    /// `true` se este texto deve ir à página (não é o último que passou).
    fn changed(&mut self, text: &str) -> bool;
    /// `true` se estes arquivos devem ir à página (não são os que acabaram de vir dela).
    fn files_changed(&mut self, paths: &[std::path::PathBuf]) -> bool;
    /// Para o registro, quando uma mudança não deu em nada: quais formatos há (sem conteúdo).
    fn describe(&mut self) -> String {
        String::new()
    }
}

/// De quanto em quanto tempo a área de transferência é olhada (o mesmo ritmo do ambiente à
/// vista).
const CLIP_POLL: Duration = Duration::from_millis(250);
/// Quantas vezes uma leitura que falhou é tentada de novo (2 s) antes de desistir da mudança.
const CLIP_RETRIES: u8 = 8;

struct ClipWatch {
    src: Box<dyn ClipSource>,
    seq: u32,
    next: Option<Instant>,
    /// Tentativas que faltam para a mudança atual, depois de uma leitura que falhou.
    retries: u8,
}

/// A área de transferência de verdade, com a memória do processo contra eco.
pub struct RealClip;

impl ClipSource for RealClip {
    fn sequence(&mut self) -> u32 {
        crate::clipboard::sequence()
    }
    fn read(&mut self) -> Result<Option<ClipContent>, String> {
        match crate::clipboard::read_files_checked() {
            Ok(Some(f)) => Ok(Some(ClipContent::Files(f))),
            Ok(None) => Ok(crate::clipboard::read_text().map(ClipContent::Text)),
            Err(e) => Err(format!("lista de arquivos: {e}")),
        }
    }
    fn describe(&mut self) -> String {
        crate::clipboard::formats_summary()
    }
    fn changed(&mut self, text: &str) -> bool {
        crate::clipboard::memory().desktop_changed(text)
    }
    fn files_changed(&mut self, paths: &[std::path::PathBuf]) -> bool {
        let v: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        crate::clipboard::memory().desktop_files_changed(&v)
    }
}

fn text(m: &ServerMsg) -> Out {
    Out::Text(serde_json::to_string(m).unwrap_or_default())
}

fn lock(v: &Mutex<View>) -> std::sync::MutexGuard<'_, View> {
    v.lock().unwrap_or_else(|e| e.into_inner())
}

impl<S: ScreenSource, E: VideoEncoder> Video<S, E> {
    pub fn new(
        mut src: S,
        make: MakeEncoder<S, E>,
        view: Arc<Mutex<View>>,
        stats: Arc<Stats>,
        now: Instant,
    ) -> Result<Self, String> {
        let layout = src.layout();
        let id = layout.pick(None).map(|m| m.id).ok_or("nenhum monitor")?;
        // se a captura não abrir agora (por exemplo, a conexão anterior ainda a segura),
        // ela tenta de novo sozinha a cada volta
        let _ = src.select(id);
        let secure = lock(&view).secure;
        *lock(&view) = View {
            layout,
            monitor: id,
            secure,
        };
        let rate = RateController::new();
        Ok(Video {
            src,
            make,
            enc: None,
            slot: LatestSlot::new(),
            gate: SendGate::new(),
            in_flight_video: false,
            kbps_set: rate.kbps(),
            rate,
            idle: IdleTracker::new(now),
            last_encode: None,
            want_key: None,
            next_reason: KeyReason::Conexao,
            pending_key: None,
            last_key: None,
            stats_on: false,
            last_stats: None,
            sec: Second::default(),
            hello_sent: false,
            config_sent: false,
            monitors_changed: false,
            tip: None,
            shape: None,
            view,
            stats,
            clip: None,
        })
    }

    /// Passa a vigiar a área de transferência. O que já está lá não vai: só as mudanças
    /// daqui em diante.
    pub fn with_clip(mut self, mut c: Box<dyn ClipSource>) -> Self {
        let seq = c.sequence();
        self.clip = Some(ClipWatch {
            src: c,
            seq,
            next: None,
            retries: CLIP_RETRIES,
        });
        self
    }

    /// O texto novo da área de transferência do desktop, se é hora de olhar e ele mudou.
    fn clip_item(&mut self, secure: bool, now: Instant) -> Option<Out> {
        let w = self.clip.as_mut()?;
        if w.next.is_some_and(|n| now < n) {
            return None;
        }
        w.next = Some(now + CLIP_POLL);
        if secure {
            return None;
        }
        let seq = w.src.sequence();
        if seq == w.seq {
            return None;
        }
        let content = match w.src.read() {
            Ok(Some(c)) => c,
            // nada legível aqui (lista de arquivos do Explorer, só imagem): o servidor olha com
            // a conta do dono, uma vez por mudança
            Ok(None) => {
                crate::log(&format!(
                    "área de transferência: mudou sem texto nem arquivos legíveis aqui ({}); o serviço olha",
                    w.src.describe()
                ));
                w.seq = seq;
                w.retries = CLIP_RETRIES;
                return Some(Out::ClipProbe);
            }
            Err(e) => {
                // a mudança não se perde: tenta de novo na próxima volta, por até 2 s
                if w.retries == 0 {
                    crate::log(&format!(
                        "área de transferência: desisti de ler a mudança: {e}"
                    ));
                    w.seq = seq;
                    w.retries = CLIP_RETRIES;
                } else {
                    if w.retries == CLIP_RETRIES {
                        crate::log(&format!(
                            "área de transferência: não consegui ler (vou tentar de novo): {e}"
                        ));
                    }
                    w.retries -= 1;
                }
                return None;
            }
        };
        w.seq = seq;
        w.retries = CLIP_RETRIES;
        let t = match content {
            ClipContent::Files(f) => {
                if !w.src.files_changed(&f) {
                    crate::log(&format!(
                        "área de transferência: {} arquivo(s) vindos da página, não voltam",
                        f.len()
                    ));
                    return None;
                }
                crate::log(&format!(
                    "área de transferência: {} arquivo(s) copiados no desktop",
                    f.len()
                ));
                return Some(Out::Files(f));
            }
            ClipContent::Text(t) => t,
        };
        if t.len() > proto::MAX_CLIP {
            crate::log(&format!(
                "área de transferência: texto de {} bytes, grande demais para ir à página",
                t.len()
            ));
            return Some(text(&ServerMsg::ClipTooBig {
                bytes: t.len() as u64,
            }));
        }
        if !w.src.changed(&t) {
            return None;
        }
        crate::log(&format!(
            "área de transferência: texto de {} bytes foi à página",
            t.len()
        ));
        Some(Out::Binary(proto::clip_frame(&t)))
    }

    pub fn control(&mut self, c: Ctl, _now: Instant) {
        match c {
            Ctl::Select(id) => {
                if self.src.select(id).is_ok() {
                    self.restart_encoder(KeyReason::Monitor);
                    lock(&self.view).monitor = id;
                    self.monitors_changed = true;
                }
            }
            Ctl::Keyframe => self.want_key = Some(KeyReason::Pagina),
            Ctl::Stats(on) => {
                self.stats_on = on;
                self.last_stats = None;
                self.sec = Second {
                    skipped_base: self.slot.skipped(),
                    ..Second::default()
                };
            }
            Ctl::Drained { at } => {
                let took = self.gate.on_drained(at);
                if std::mem::take(&mut self.in_flight_video) {
                    let kbps = self.rate.on_drained(took, FRAME_INTERVAL);
                    if kbps != self.kbps_set {
                        self.kbps_set = kbps;
                        if let Some(e) = &mut self.enc {
                            e.set_kbps(kbps);
                        }
                    }
                }
            }
            Ctl::Stop => {}
        }
    }

    fn restart_encoder(&mut self, why: KeyReason) {
        self.next_reason = why;
        self.enc = None;
        self.config_sent = false;
        let _ = self.slot.take();
    }

    fn pointer(&mut self, p: PointerUpdate) {
        if p.tip.is_some() {
            self.tip = p.tip;
        }
        if p.shape.is_some() {
            self.shape = p.shape;
        }
    }

    /// Espera até `wait` por uma imagem nova e guarda só a mais nova.
    pub fn poll(&mut self, wait: Duration, now: Instant) -> Result<(), String> {
        match self.src.next(wait).map_err(|e| e.to_string())? {
            Captured::Frame(f, p) => {
                self.sec.captured = self.sec.captured.saturating_add(1);
                self.slot.put(f);
                self.stats
                    .skipped
                    .store(self.slot.skipped(), Ordering::Relaxed);
                self.stats.seq.store(f.seq, Ordering::Relaxed);
                self.idle.on_frame(now);
                self.pointer(p);
            }
            Captured::PointerOnly(p) => self.pointer(p),
            Captured::Nothing => {}
            Captured::Lost => {
                // o compressor só volta quando a captura nova existir (no próximo quadro)
                self.restart_encoder(KeyReason::Captura);
                let layout = self.src.layout();
                let mut v = lock(&self.view);
                // a mesma regra da captura: o monitor que sumiu dá lugar ao principal
                let shown = layout
                    .pick(Some(v.monitor))
                    .map(|m| m.id)
                    .unwrap_or(v.monitor);
                if v.layout != layout || v.monitor != shown {
                    v.layout = layout;
                    v.monitor = shown;
                    self.monitors_changed = true;
                }
            }
        }
        Ok(())
    }

    /// Com o portão aberto, monta o próximo lote.
    pub fn ready(&mut self, now: Instant) -> Option<Batch> {
        if !self.gate.can_encode() {
            return None;
        }
        let mut items = Vec::new();
        let view = lock(&self.view).clone();
        if !self.hello_sent {
            self.hello_sent = true;
            self.monitors_changed = false;
            items.push(text(&ServerMsg::Hello {
                monitors: view.layout.monitors.clone(),
                monitor: view.monitor,
                screen: if view.secure {
                    ScreenKind::Secure
                } else {
                    ScreenKind::Desktop
                },
                ctrl_alt_del: false,
                position_only: view.secure,
            }));
        }
        if std::mem::take(&mut self.monitors_changed) {
            items.push(text(&ServerMsg::Monitors {
                monitors: view.layout.monitors.clone(),
                monitor: view.monitor,
            }));
        }
        if let Some(tip) = self.tip.take() {
            let (w, h) = view
                .layout
                .monitors
                .iter()
                .find(|m| m.id == view.monitor)
                .map(|m| (m.w.clamp(1, 65536) as i32, m.h.clamp(1, 65536) as i32))
                .unwrap_or((1, 1));
            items.push(text(&ServerMsg::Cursor {
                x: tip.x.clamp(0, w - 1) as u16,
                y: tip.y.clamp(0, h - 1) as u16,
                visible: tip.visible,
            }));
        }
        if let Some(c) = self.clip_item(view.secure, now) {
            items.push(c);
        }
        if let Some(s) = self.shape.take() {
            let small = |v: u32| v.min(u32::from(u16::MAX)) as u16;
            items.push(Out::Binary(proto::cursor_shape(
                small(s.hot_x),
                small(s.hot_y),
                small(s.image.w),
                small(s.image.h),
                &s.image.rgba,
            )));
        }
        let mut video = false;
        let due = self
            .last_encode
            .is_none_or(|t| now.saturating_duration_since(t) >= FRAME_INTERVAL);
        if due {
            let frame = match self.slot.take() {
                Some(f) => Some(f),
                None if self.want_key.is_some() => self.src.last(),
                None => None,
            };
            if let Some(f) = frame {
                if let Some(mut out) = self.encode(&f) {
                    items.append(&mut out);
                    video = true;
                    self.last_encode = Some(now);
                }
            }
        }
        if !video {
            match self.idle.tick(now) {
                IdleStep::SendRefine => {
                    if let (Some(f), Ok(rgba)) = (self.src.last(), self.src.read_rgba()) {
                        items.push(Out::Refine {
                            seq: f.seq,
                            capture_us: f.capture_us,
                            rgba,
                        });
                    }
                }
                IdleStep::Heartbeat => items.push(text(&ServerMsg::Alive {
                    ts_us: crate::server::now_us(),
                })),
                IdleStep::Nothing => {}
            }
        }
        if self.stats_on
            && self
                .last_stats
                .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(1))
        {
            self.last_stats = Some(now);
            items.push(self.stats_item());
        }
        if items.is_empty() {
            return None;
        }
        self.gate.on_handed(now);
        self.in_flight_video = video;
        Some(Batch { items })
    }

    /// O lote saiu da thread de vídeo agora, depois da compressão: só o tempo daqui em
    /// diante é da rede.
    pub fn mark_handed(&mut self, at: Instant) {
        if !self.gate.can_encode() {
            self.gate.on_handed(at);
        }
    }

    /// Comprime um quadro; o primeiro de cada compressor vai precedido de `VideoConfig`.
    fn encode(&mut self, f: &Frame) -> Option<Vec<Out>> {
        if self.enc.is_none() {
            // depois de uma queda da captura, o compressor só nasce quando ela existe de novo
            let e = (self.make)(&mut self.src, self.rate.kbps()).ok()?;
            self.enc = Some(e);
            self.kbps_set = self.rate.kbps();
            self.want_key = Some(self.next_reason);
        }
        let enc = self.enc.as_mut()?;
        if let Some(why) = self.want_key.take() {
            enc.force_keyframe();
            self.pending_key = Some(why);
        }
        let started = Instant::now();
        let result = enc.encode(f);
        self.sec.enc.add(started.elapsed().as_micros() as u64);
        match result {
            Ok(e) => {
                self.stats.encoded.fetch_add(1, Ordering::Relaxed);
                self.sec.encoded = self.sec.encoded.saturating_add(1);
                if e.key {
                    self.sec.keys = self.sec.keys.saturating_add(1);
                    self.last_key = Some(self.pending_key.take().unwrap_or(KeyReason::Intervalo));
                }
                let mut out = Vec::new();
                if !self.config_sent {
                    match enc.config() {
                        Some((codec, w, h)) if e.key => {
                            out.push(text(&ServerMsg::VideoConfig { codec, w, h }));
                            self.config_sent = true;
                        }
                        // sem o quadro completo a página não consegue começar: pede outro
                        _ => {
                            self.want_key = Some(KeyReason::Incompleto);
                            return None;
                        }
                    }
                }
                out.push(Out::Binary(proto::video_frame(
                    e.key,
                    e.capture_us,
                    &e.data,
                )));
                Some(out)
            }
            Err(EncodeError::Timeout) => None,
            Err(EncodeError::Windows(_)) => {
                self.next_reason = KeyReason::Compressor;
                self.enc = None;
                self.config_sent = false;
                None
            }
        }
    }

    /// O resumo do segundo que passou, e começa outro.
    fn stats_item(&mut self) -> Out {
        let skipped_now = self.slot.skipped();
        let sec = std::mem::replace(
            &mut self.sec,
            Second {
                skipped_base: skipped_now,
                ..Second::default()
            },
        );
        let (w, h) = self
            .enc
            .as_ref()
            .and_then(|e| e.config())
            .map(|(_, w, h)| (w, h))
            .unwrap_or((0, 0));
        let info = self.enc.as_ref().map(|e| e.info()).unwrap_or_default();
        text(&ServerMsg::VideoStats {
            captured: sec.captured,
            encoded: sec.encoded,
            skipped: skipped_now.saturating_sub(sec.skipped_base).min(u64::from(u32::MAX)) as u32,
            enc_avg_ms: sec.enc.avg_ms(),
            enc_max_ms: sec.enc.max_ms(),
            kbps: self.kbps_set,
            keys: sec.keys,
            last_key: self.last_key,
            gop: info.gop,
            encoder: info.name,
            w,
            h,
        })
    }
}

/// O corpo da thread de vídeo.
pub fn run<S: ScreenSource, E: VideoEncoder>(
    mut v: Video<S, E>,
    ctl: Receiver<Ctl>,
    out: tokio::sync::mpsc::Sender<Batch>,
) {
    loop {
        loop {
            match ctl.try_recv() {
                Ok(Ctl::Stop) | Err(TryRecvError::Disconnected) => return,
                Ok(c) => v.control(c, Instant::now()),
                Err(TryRecvError::Empty) => break,
            }
        }
        if v.poll(Duration::from_millis(8), Instant::now()).is_err() {
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Some(b) = v.ready(Instant::now()) {
            v.mark_handed(Instant::now());
            if out.blocking_send(b).is_err() {
                return;
            }
        }
    }
}

/// O que a conexão precisa do desktop. O programa usa o `RealDesk`; os testes, um falso.
pub trait Injector: Send {
    fn send(&mut self, evs: &[crate::inject::Ev]);
    /// Bloqueia a sessão do Windows (botão "Bloquear").
    fn lock(&mut self) {}
    /// Põe na área de transferência do desktop o texto que veio da página, na mesma fila das
    /// teclas (chega antes do Ctrl+V que vem depois).
    fn set_clipboard(&mut self, _text: String) {}
    /// Põe na área de transferência do desktop os arquivos que a página acabou de mandar.
    /// `png`: os bytes da imagem, já lidos pelo serviço com a conta do dono.
    fn set_clipboard_files(&mut self, _paths: Vec<std::path::PathBuf>, _png: Option<Vec<u8>>) {}
}

pub struct Session {
    pub ctl: std::sync::mpsc::Sender<Ctl>,
    pub batches: tokio::sync::mpsc::Receiver<Batch>,
    pub view: Arc<Mutex<View>>,
    pub stats: Arc<Stats>,
}

/// Fila de som de uma conexão: guarda só os mais novos, para o som nunca acumular atraso
/// quando a rede não dá conta.
#[derive(Default)]
pub struct AudioQueue {
    q: Mutex<std::collections::VecDeque<Vec<u8>>>,
    n: tokio::sync::Notify,
}

impl AudioQueue {
    /// No máximo ~100 ms de som esperando (blocos de 10 ms).
    pub const MAX: usize = 10;

    pub fn push(&self, f: Vec<u8>) {
        {
            let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
            q.push_back(f);
            while q.len() > Self::MAX {
                q.pop_front();
            }
        }
        self.n.notify_one();
    }

    pub fn take(&self) -> Vec<Vec<u8>> {
        self.q
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
            .collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.q.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.q.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    /// Espera um bloco novo (não perde aviso: o `Notify` guarda um).
    pub async fn wait(&self) {
        self.n.notified().await
    }
}

pub trait Desk: Send + Sync {
    /// Começa a thread de vídeo desta conexão.
    fn start(&self) -> Session;
    fn injector(&self) -> Box<dyn Injector>;
    /// Pede tela acordada e acorda os monitores; o pedido dura enquanto o valor existir.
    fn awake(&self) -> Option<Box<dyn Send>>;
    /// O nome do ambiente à vista (`Default`, `Winlogon`); `None` se não dá para saber.
    fn input_desktop(&self) -> Option<String> {
        None
    }
    /// Liga a captura do som para esta fila; para quando o valor é largado.
    fn audio(&self, q: Arc<AudioQueue>) -> Option<Box<dyn Send>> {
        let _ = q;
        None
    }
}

/// Cria a thread de vídeo. A captura e o compressor nascem dentro dela.
pub fn spawn<S, E, B>(build: B) -> Session
where
    S: ScreenSource + 'static,
    E: VideoEncoder + 'static,
    B: FnOnce(Arc<Mutex<View>>, Arc<Stats>) -> Result<Video<S, E>, String> + Send + 'static,
{
    let (ctl, ctl_rx) = std::sync::mpsc::channel();
    let (out, batches) = tokio::sync::mpsc::channel(1);
    let view = Arc::new(Mutex::new(View::default()));
    let stats = Arc::new(Stats::default());
    let (v2, s2) = (view.clone(), stats.clone());
    let _ = std::thread::Builder::new()
        .name("video".into())
        .spawn(move || match build(v2, s2) {
            Ok(v) => run(v, ctl_rx, out),
            Err(e) => crate::log(&format!("vídeo indisponível: {e}")),
        });
    Session {
        ctl,
        batches,
        view,
        stats,
    }
}

pub struct RealDesk;

/// Mouse e teclado saem de uma thread presa ao ambiente à vista: o Windows só aceita os
/// eventos de quem está no mesmo ambiente que a tela.
struct RealInjector(crate::desktop::DesktopThread);

impl Injector for RealInjector {
    fn send(&mut self, evs: &[crate::inject::Ev]) {
        let evs = evs.to_vec();
        self.0.run(move || {
            crate::inject::send(&evs);
        });
    }

    fn lock(&mut self) {
        // pela mesma fila: as teclas soltas logo antes saem primeiro
        self.0.run(|| {
            // SAFETY: sem argumentos; o Windows bloqueia a sessão.
            let _ = unsafe { windows::Win32::System::Shutdown::LockWorkStation() };
        });
    }

    fn set_clipboard_files(&mut self, paths: Vec<std::path::PathBuf>, png: Option<Vec<u8>>) {
        self.0
            .run(move || crate::clipboard::set_files_from_page(&paths, png.as_deref()));
    }

    fn set_clipboard(&mut self, text: String) {
        self.0.run(move || crate::clipboard::set_from_page(&text));
    }
}

impl Desk for RealDesk {
    fn start(&self) -> Session {
        use crate::capture::DxgiSource;
        use crate::encode::MfEncoder;
        spawn(|view, stats| {
            // a captura e o compressor nascem no ambiente que está à vista (tela de login,
            // bloqueio ou UAC, quando o ajudante roda com a conta do sistema)
            let name = crate::desktop::attach_to_input();
            lock(&view).secure = crate::desktop::is_secure(name.as_deref());
            if let Some(n) = &name {
                crate::log(&format!("captura no ambiente {n}"));
            }
            crate::encode::startup().map_err(|e| e.to_string())?;
            let src = DxgiSource::new().map_err(|e| e.to_string())?;
            for line in src.describe() {
                crate::log(&line);
            }
            let make: MakeEncoder<DxgiSource, MfEncoder> = Box::new(|s, kbps| {
                let gpu = s.gpu().ok_or("sem captura")?;
                MfEncoder::new(&gpu, FPS, kbps).map_err(|e| e.to_string())
            });
            Ok(Video::new(src, make, view, stats, Instant::now())?.with_clip(Box::new(RealClip)))
        })
    }

    fn injector(&self) -> Box<dyn Injector> {
        Box::new(RealInjector(crate::desktop::DesktopThread::new()))
    }

    fn input_desktop(&self) -> Option<String> {
        crate::desktop::input_desktop_name()
    }

    fn awake(&self) -> Option<Box<dyn Send>> {
        let a = crate::power::Awake::new().ok();
        crate::desktop::DesktopThread::new().run(|| {
            crate::power::wake_display();
        });
        a.map(|a| Box::new(a) as Box<dyn Send>)
    }

    fn audio(&self, q: Arc<AudioQueue>) -> Option<Box<dyn Send>> {
        Some(crate::audio::spawn(Box::new(move |f| q.push(f))))
    }
}

#[cfg(test)]
pub mod fake {
    //! Tela e compressor falsos: os testes nunca tocam no desktop.

    use super::*;

    /// Área de transferência falsa: o teste muda a sequência e o texto.
    #[derive(Clone)]
    pub struct FakeClip(Arc<Mutex<FakeClipState>>);

    pub struct FakeClipState {
        seq: u32,
        text: Option<String>,
        files: Option<Vec<std::path::PathBuf>>,
        fails: usize,
        reads: usize,
        memory: remdesk_host_core::clip::ClipMemory,
    }

    impl FakeClip {
        pub fn new(seq: u32, text: Option<&str>) -> FakeClip {
            FakeClip(Arc::new(Mutex::new(FakeClipState {
                seq,
                text: text.map(str::to_string),
                files: None,
                fails: 0,
                reads: 0,
                memory: remdesk_host_core::clip::ClipMemory::new(),
            })))
        }
        pub fn set(&self, seq: u32, text: Option<&str>) {
            let mut s = self.0.lock().unwrap();
            s.seq = seq;
            s.text = text.map(str::to_string);
            s.files = None;
        }
        pub fn reads(&self) -> usize {
            self.0.lock().unwrap().reads
        }
        /// As próximas `n` leituras falham (área de transferência ocupada, por exemplo).
        pub fn fail_next(&self, n: usize) {
            self.0.lock().unwrap().fails = n;
        }
        pub fn set_files(&self, seq: u32, paths: &[&str]) {
            let mut s = self.0.lock().unwrap();
            s.seq = seq;
            s.text = None;
            s.files = Some(paths.iter().map(|p| std::path::PathBuf::from(*p)).collect());
        }
        pub fn note_page_files(&self, paths: &[&str]) {
            let v: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
            self.0.lock().unwrap().memory.from_page_files(&v);
        }
    }

    impl ClipSource for FakeClip {
        fn sequence(&mut self) -> u32 {
            self.0.lock().unwrap().seq
        }
        fn read(&mut self) -> Result<Option<ClipContent>, String> {
            let mut s = self.0.lock().unwrap();
            s.reads += 1;
            if s.fails > 0 {
                s.fails -= 1;
                return Err("ocupada".into());
            }
            Ok(match &s.files {
                Some(f) => Some(ClipContent::Files(f.clone())),
                None => s.text.clone().map(ClipContent::Text),
            })
        }
        fn changed(&mut self, text: &str) -> bool {
            self.0.lock().unwrap().memory.desktop_changed(text)
        }
        fn files_changed(&mut self, paths: &[std::path::PathBuf]) -> bool {
            let v: Vec<String> = paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            self.0.lock().unwrap().memory.desktop_files_changed(&v)
        }
    }
    use crate::capture::CaptureError;
    use crate::encode::Encoded;
    use remdesk_host_core::geometry::Monitor;
    use std::collections::VecDeque;

    pub struct FakeSource {
        pub layout: Layout,
        pub script: VecDeque<Captured>,
        /// Sem roteiro: uma imagem nova a cada chamada (tela sempre mudando).
        pub endless: bool,
        pub seq: u64,
        pub last: Option<Frame>,
        pub selected: Option<u32>,
        pub fail_select: bool,
    }

    impl FakeSource {
        pub fn new(endless: bool) -> FakeSource {
            FakeSource {
                layout: Layout {
                    monitors: vec![Monitor {
                        id: 1,
                        x: 0,
                        y: 0,
                        w: 100,
                        h: 50,
                        primary: true,
                    }],
                },
                script: VecDeque::new(),
                endless,
                seq: 0,
                last: None,
                selected: None,
                fail_select: false,
            }
        }
        pub fn frame(&mut self, capture_us: u64) -> Captured {
            self.seq += 1;
            Captured::Frame(
                Frame {
                    capture_us,
                    w: 100,
                    h: 50,
                    seq: self.seq,
                },
                PointerUpdate::default(),
            )
        }
    }

    impl ScreenSource for FakeSource {
        fn layout(&self) -> Layout {
            self.layout.clone()
        }
        fn select(&mut self, monitor: u32) -> Result<(), CaptureError> {
            if self.fail_select {
                return Err(CaptureError::NoMonitor(monitor));
            }
            self.selected = Some(monitor);
            Ok(())
        }
        fn next(&mut self, wait: Duration) -> Result<Captured, CaptureError> {
            let c = match self.script.pop_front() {
                Some(c) => c,
                None if self.endless => {
                    std::thread::sleep(wait);
                    let us = self.seq;
                    self.frame(us)
                }
                None => Captured::Nothing,
            };
            if let Captured::Frame(f, _) = &c {
                self.last = Some(*f);
            }
            Ok(c)
        }
        fn last(&self) -> Option<Frame> {
            self.last
        }
        fn read_rgba(&mut self) -> Result<Rgba, CaptureError> {
            Ok(Rgba {
                w: 2,
                h: 1,
                data: vec![1, 2, 3, 255, 4, 5, 6, 255],
            })
        }
    }

    pub struct FakeEncoder {
        pub encoded: Arc<AtomicU64>,
        pub kbps: Arc<Mutex<Vec<u32>>>,
        pub bytes: usize,
        pub key_next: bool,
        pub configured: bool,
    }

    impl VideoEncoder for FakeEncoder {
        fn config(&self) -> Option<(String, u32, u32)> {
            self.configured
                .then(|| ("avc1.640033".to_string(), 100, 50))
        }
        fn set_kbps(&mut self, kbps: u32) {
            self.kbps.lock().unwrap().push(kbps);
        }
        fn force_keyframe(&mut self) {
            self.key_next = true;
        }
        fn encode(&mut self, frame: &Frame) -> Result<Encoded, EncodeError> {
            self.encoded.fetch_add(1, Ordering::SeqCst);
            let key = std::mem::take(&mut self.key_next);
            self.configured |= key;
            Ok(Encoded {
                key,
                capture_us: frame.capture_us,
                data: vec![7; self.bytes],
            })
        }
    }

    /// Desktop falso para os testes da conexão: tela sempre mudando, quadros de `bytes`.
    pub struct FakeDesk {
        pub bytes: usize,
        pub events: Arc<Mutex<Vec<crate::inject::Ev>>>,
        pub stats: Arc<Mutex<Option<Arc<Stats>>>>,
        pub locks: Arc<AtomicU64>,
        /// O ambiente "à vista" deste desktop falso.
        pub desktop: Arc<Mutex<Option<String>>>,
        /// Textos postos na área de transferência, com quantos eventos já tinham chegado.
        pub clips: Arc<Mutex<Vec<(usize, String)>>>,
        /// Listas de arquivos postas na área de transferência.
        pub files: Arc<Mutex<FilesSet>>,
        /// Uma área de transferência falsa para o vídeo vigiar (nenhuma por padrão).
        pub clip: Arc<Mutex<Option<FakeClip>>>,
        /// A fila de som da captura ligada agora, e quantas capturas estão ligadas.
        pub audio: Arc<Mutex<Option<Arc<AudioQueue>>>>,
        pub audio_on: Arc<AtomicU64>,
    }

    struct FakeAudio(Arc<Mutex<Option<Arc<AudioQueue>>>>, Arc<AtomicU64>);

    impl Drop for FakeAudio {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = None;
            self.1.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl FakeDesk {
        pub fn new(bytes: usize) -> FakeDesk {
            FakeDesk {
                bytes,
                events: Arc::default(),
                stats: Arc::default(),
                locks: Arc::default(),
                desktop: Arc::new(Mutex::new(Some("Default".into()))),
                clips: Arc::default(),
                files: Arc::default(),
                clip: Arc::default(),
                audio: Arc::default(),
                audio_on: Arc::default(),
            }
        }
    }

    struct FakeInjector(
        Arc<Mutex<Vec<crate::inject::Ev>>>,
        Arc<AtomicU64>,
        Arc<Mutex<Vec<(usize, String)>>>,
        Arc<Mutex<FilesSet>>,
    );

    /// As listas de arquivos (e a imagem) postas na área de transferência falsa.
    pub type FilesSet = Vec<(Vec<std::path::PathBuf>, Option<Vec<u8>>)>;

    impl Injector for FakeInjector {
        fn send(&mut self, evs: &[crate::inject::Ev]) {
            self.0.lock().unwrap().extend_from_slice(evs);
        }
        fn lock(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
        fn set_clipboard(&mut self, text: String) {
            let n = self.0.lock().unwrap().len();
            self.2.lock().unwrap().push((n, text));
        }
        fn set_clipboard_files(&mut self, paths: Vec<std::path::PathBuf>, png: Option<Vec<u8>>) {
            self.3.lock().unwrap().push((paths, png));
        }
    }

    impl Desk for FakeDesk {
        fn start(&self) -> Session {
            let (bytes, slot) = (self.bytes, self.stats.clone());
            let clip = self.clip.lock().unwrap().clone();
            let secure = crate::desktop::is_secure(self.desktop.lock().unwrap().as_deref());
            spawn(move |view, stats| {
                *slot.lock().unwrap() = Some(stats.clone());
                view.lock().unwrap().secure = secure;
                let n = || Arc::new(AtomicU64::new(0));
                let make = maker(bytes, n(), n(), Arc::default());
                Video::new(FakeSource::new(true), make, view, stats, Instant::now()).map(|v| {
                    match clip {
                        Some(c) => v.with_clip(Box::new(c)),
                        None => v,
                    }
                })
            })
        }
        fn injector(&self) -> Box<dyn Injector> {
            Box::new(FakeInjector(
                self.events.clone(),
                self.locks.clone(),
                self.clips.clone(),
                self.files.clone(),
            ))
        }
        fn input_desktop(&self) -> Option<String> {
            self.desktop.lock().unwrap().clone()
        }
        fn awake(&self) -> Option<Box<dyn Send>> {
            None
        }
        fn audio(&self, q: Arc<AudioQueue>) -> Option<Box<dyn Send>> {
            *self.audio.lock().unwrap() = Some(q);
            self.audio_on.fetch_add(1, Ordering::SeqCst);
            Some(Box::new(FakeAudio(
                self.audio.clone(),
                self.audio_on.clone(),
            )))
        }
    }

    pub fn maker(
        bytes: usize,
        made: Arc<AtomicU64>,
        encoded: Arc<AtomicU64>,
        kbps: Arc<Mutex<Vec<u32>>>,
    ) -> MakeEncoder<FakeSource, FakeEncoder> {
        Box::new(move |_src, _kbps| {
            made.fetch_add(1, Ordering::SeqCst);
            Ok(FakeEncoder {
                encoded: encoded.clone(),
                kbps: kbps.clone(),
                bytes,
                key_next: true,
                configured: false,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    #[test]
    fn fila_de_som_guarda_so_os_mais_novos() {
        let q = AudioQueue::default();
        for i in 0..50u8 {
            q.push(vec![i]);
        }
        let v = q.take();
        assert_eq!(v.len(), AudioQueue::MAX);
        assert_eq!(v.first(), Some(&vec![50 - AudioQueue::MAX as u8]));
        assert_eq!(v.last(), Some(&vec![49]));
        assert!(q.take().is_empty());
    }

    struct T {
        v: Video<FakeSource, FakeEncoder>,
        made: Arc<AtomicU64>,
        encoded: Arc<AtomicU64>,
        kbps: Arc<Mutex<Vec<u32>>>,
        stats: Arc<Stats>,
        t0: Instant,
    }

    fn setup() -> T {
        let (made, encoded) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let kbps = Arc::new(Mutex::new(Vec::new()));
        let stats = Arc::new(Stats::default());
        let t0 = Instant::now();
        let v = Video::new(
            FakeSource::new(false),
            maker(10, made.clone(), encoded.clone(), kbps.clone()),
            Arc::new(Mutex::new(View::default())),
            stats.clone(),
            t0,
        )
        .unwrap();
        T {
            v,
            made,
            encoded,
            kbps,
            stats,
            t0,
        }
    }

    fn ms(t: &T, n: u64) -> Instant {
        t.t0 + Duration::from_millis(n)
    }

    fn push_frame(t: &mut T, at: u64) {
        let us = at * 1000;
        let f = t.v.src.frame(us);
        t.v.src.script.push_back(f);
        let now = ms(t, at);
        t.v.poll(Duration::ZERO, now).unwrap();
    }

    fn kinds(b: &Batch) -> Vec<String> {
        b.items
            .iter()
            .map(|o| match o {
                Out::Text(s) => serde_json::from_str::<serde_json::Value>(s).unwrap()["t"]
                    .as_str()
                    .unwrap()
                    .to_string(),
                Out::Binary(v) => format!("bin{}", v[0]),
                Out::Refine { .. } => "refine".into(),
                Out::Files(_) => "files".into(),
                Out::ClipProbe => "probe".into(),
            })
            .collect()
    }

    /// O `video_stats` do lote, se houver.
    fn stats_of(b: &Batch) -> Option<serde_json::Value> {
        b.items.iter().find_map(|o| match o {
            Out::Text(s) => {
                let v: serde_json::Value = serde_json::from_str(s).unwrap();
                (v["t"] == "video_stats").then_some(v)
            }
            _ => None,
        })
    }

    /// Quadro novo e lote no instante `at`, com o resumo dele (se saiu).
    fn frame_and_stats(t: &mut T, at: u64) -> Option<serde_json::Value> {
        push_frame(t, at);
        batch_at(t, at).as_ref().and_then(stats_of)
    }

    #[test]
    fn estatistica_so_com_pedido() {
        let mut t = setup();
        let mut at = 0;
        for _ in 0..125 {
            assert!(frame_and_stats(&mut t, at).is_none(), "sem pedido, nada");
            at += 16;
        }
        t.v.control(Ctl::Stats(true), ms(&t, at));
        assert!(frame_and_stats(&mut t, at).is_some(), "ligou: o próximo lote traz");
        t.v.control(Ctl::Stats(false), ms(&t, at));
        for _ in 0..125 {
            at += 16;
            assert!(frame_and_stats(&mut t, at).is_none(), "desligou: para");
        }
    }

    #[test]
    fn estatistica_uma_vez_por_segundo() {
        let mut t = setup();
        t.v.control(Ctl::Stats(true), ms(&t, 0));
        let mut got = Vec::new();
        let mut at = 0;
        while at <= 2500 {
            got.extend(frame_and_stats(&mut t, at));
            at += 16;
        }
        assert!((2..=3).contains(&got.len()), "{}", got.len());
        assert!(got
            .iter()
            .any(|v| v["captured"].as_u64() > Some(0) && v["encoded"].as_u64() > Some(0)));
    }

    #[test]
    fn estatistica_com_tela_parada_zera() {
        let mut t = setup();
        t.v.control(Ctl::Stats(true), ms(&t, 0));
        let first = frame_and_stats(&mut t, 0).expect("primeiro resumo");
        assert_eq!(first["encoded"], 1);
        let second = batch_at(&mut t, 1000)
            .as_ref()
            .and_then(stats_of)
            .expect("segundo resumo sem quadro novo");
        assert_eq!((second["captured"].as_u64(), second["encoded"].as_u64()), (Some(0), Some(0)));
    }

    #[test]
    fn motivo_do_quadro_completo() {
        let mut t = setup();
        t.v.control(Ctl::Stats(true), ms(&t, 0));
        let why = |v: Option<serde_json::Value>| v.expect("resumo")["last_key"].clone();
        assert_eq!(why(frame_and_stats(&mut t, 0)), "conexao");
        t.v.control(Ctl::Keyframe, ms(&t, 1000));
        assert_eq!(why(frame_and_stats(&mut t, 1000)), "pagina");
        t.v.control(Ctl::Select(1), ms(&t, 2000));
        assert_eq!(why(frame_and_stats(&mut t, 2000)), "monitor");
        t.v.src.script.push_back(Captured::Lost);
        t.v.poll(Duration::ZERO, ms(&t, 3000)).unwrap();
        assert_eq!(why(frame_and_stats(&mut t, 3000)), "captura");
        // a placa manda um quadro completo sozinha (o intervalo dela)
        t.v.enc.as_mut().expect("compressor").key_next = true;
        let v = frame_and_stats(&mut t, 4000).expect("resumo");
        assert_eq!((v["last_key"].clone(), v["keys"].as_u64()), ("intervalo".into(), Some(1)));
    }

    /// Abre o portão (o lote anterior saiu) e pede um lote neste instante.
    fn batch_at(t: &mut T, at: u64) -> Option<Batch> {
        t.v.mark_handed(ms(t, at));
        t.v.control(Ctl::Drained { at: ms(t, at) }, ms(t, at));
        t.v.ready(ms(t, at))
    }

    /// Os textos de área de transferência que saíram em lotes de 0 a `until` ms (um a cada 50).
    fn clips_until(t: &mut T, until: u64) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut at = 0;
        while at <= until {
            if let Some(b) = batch_at(t, at) {
                for i in b.items {
                    match i {
                        Out::Binary(v) if v[0] == 4 => out.push(v),
                        Out::Text(s) if s.contains("clip_too_big") => out.push(s.into_bytes()),
                        _ => {}
                    }
                }
            }
            at += 50;
        }
        out
    }

    fn with_clip(seq: u32, text: Option<&str>) -> (T, FakeClip) {
        let t = setup();
        let c = FakeClip::new(seq, text);
        let v = t.v.with_clip(Box::new(c.clone()));
        (T { v, ..t }, c)
    }

    #[test]
    fn area_de_transferencia_nao_vai_ao_conectar() {
        let (mut t, _c) = with_clip(5, Some("já estava lá"));
        assert!(clips_until(&mut t, 2000).is_empty());
    }

    /// As listas de arquivos que saíram em lotes de 0 a `until` ms.
    fn files_until(t: &mut T, from: u64, until: u64) -> Vec<Vec<std::path::PathBuf>> {
        let mut out = Vec::new();
        let mut at = from;
        while at <= until {
            if let Some(b) = batch_at(t, at) {
                for i in b.items {
                    if let Out::Files(v) = i {
                        out.push(v);
                    }
                }
            }
            at += 50;
        }
        out
    }

    fn pb(s: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(s)
    }

    #[test]
    fn copia_de_arquivos_vira_out_files() {
        let (mut t, c) = with_clip(5, None);
        c.set_files(6, &["C:/a.csv", "C:/b"]);
        assert_eq!(
            files_until(&mut t, 0, 1000),
            vec![vec![pb("C:/a.csv"), pb("C:/b")]]
        );
        assert!(clips_until(&mut t, 1000).is_empty(), "nada de texto");
    }

    #[test]
    fn leitura_que_falha_uma_vez_e_repetida() {
        let (mut t, c) = with_clip(5, None);
        c.set_files(6, &["C:/a.csv"]);
        c.fail_next(1);
        assert_eq!(files_until(&mut t, 0, 1000), vec![vec![pb("C:/a.csv")]]);
    }

    #[test]
    fn mudanca_que_nao_le_nada_avisa_o_servico() {
        let (mut t, c) = with_clip(5, None);
        // o ajudante não enxerga (lista de arquivos do Explorer, só imagem): avisa uma vez
        c.set(6, None);
        let mut probes = 0;
        let mut at = 0;
        while at <= 2000 {
            if let Some(b) = batch_at(&mut t, at) {
                probes += b
                    .items
                    .iter()
                    .filter(|i| matches!(i, Out::ClipProbe))
                    .count();
            }
            at += 50;
        }
        assert_eq!(probes, 1);
    }

    #[test]
    fn tela_segura_nao_avisa() {
        let (mut t, c) = with_clip(5, None);
        lock(&t.v.view).secure = true;
        c.set(6, None);
        let mut at = 0;
        while at <= 1000 {
            if let Some(b) = batch_at(&mut t, at) {
                assert!(!b.items.iter().any(|i| matches!(i, Out::ClipProbe)));
            }
            at += 50;
        }
    }

    #[test]
    fn leitura_que_sempre_falha_desiste() {
        let (mut t, c) = with_clip(5, None);
        c.set_files(6, &["C:/a.csv"]);
        c.fail_next(1000);
        assert!(files_until(&mut t, 0, 5000).is_empty());
        let reads = c.reads();
        assert!(files_until(&mut t, 5050, 7000).is_empty());
        assert_eq!(c.reads(), reads, "desistiu: não fica lendo para sempre");
    }

    #[test]
    fn arquivos_que_vieram_da_pagina_nao_voltam() {
        let (mut t, c) = with_clip(5, None);
        c.note_page_files(&["C:/x.png"]);
        c.set_files(6, &["C:/x.png"]);
        assert!(files_until(&mut t, 0, 1000).is_empty());
    }

    #[test]
    fn mesma_copia_depois_de_fechar_volta() {
        let (mut t, c) = with_clip(5, None);
        c.set_files(6, &["C:/a.csv"]);
        let mut got = files_until(&mut t, 0, 500);
        // o dono fechou a faixa e copiou o mesmo arquivo de novo
        c.set_files(7, &["C:/a.csv"]);
        got.extend(files_until(&mut t, 600, 1500));
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn nada_de_arquivos_na_tela_de_senha() {
        let (mut t, c) = with_clip(5, None);
        lock(&t.v.view).secure = true;
        c.set_files(6, &["C:/a.csv"]);
        assert!(files_until(&mut t, 0, 1000).is_empty());
    }

    #[test]
    fn arquivos_ja_copiados_ao_conectar_nao_vao() {
        let c = FakeClip::new(5, None);
        c.set_files(5, &["C:/a.csv"]);
        let t = setup();
        let v = t.v.with_clip(Box::new(c.clone()));
        let mut t = T { v, ..t };
        assert!(files_until(&mut t, 0, 1000).is_empty());
    }

    #[test]
    fn texto_novo_do_desktop_vai_no_lote() {
        let (mut t, c) = with_clip(5, Some("antes"));
        c.set(6, Some("oi"));
        assert_eq!(clips_until(&mut t, 1000), vec![proto::clip_frame("oi")]);
    }

    #[test]
    fn mesmo_texto_regravado_vai_uma_vez() {
        let (mut t, c) = with_clip(5, None);
        c.set(6, Some("oi"));
        let mut got = clips_until(&mut t, 500);
        c.set(7, Some("oi"));
        got.extend(clips_until_from(&mut t, 600, 1500));
        assert_eq!(got, vec![proto::clip_frame("oi")]);
    }

    #[test]
    fn sem_texto_nao_manda_nada() {
        let (mut t, c) = with_clip(5, None);
        c.set(6, None);
        assert!(clips_until(&mut t, 1000).is_empty());
    }

    #[test]
    fn tela_segura_nao_le() {
        let (mut t, c) = with_clip(5, None);
        lock(&t.v.view).secure = true;
        c.set(6, Some("senha"));
        assert!(clips_until(&mut t, 1000).is_empty());
        assert_eq!(c.reads(), 0);
    }

    #[test]
    fn texto_grande_demais_vira_aviso() {
        let (mut t, c) = with_clip(5, None);
        c.set(6, Some(&"a".repeat(proto::MAX_CLIP + 1)));
        let got = clips_until(&mut t, 1000);
        assert_eq!(got.len(), 1);
        assert_eq!(
            String::from_utf8(got[0].clone()).unwrap(),
            r#"{"t":"clip_too_big","bytes":1048577}"#
        );
    }

    fn clips_until_from(t: &mut T, from: u64, until: u64) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut at = from;
        while at <= until {
            if let Some(b) = batch_at(t, at) {
                for i in b.items {
                    if let Out::Binary(v) = i {
                        if v[0] == 4 {
                            out.push(v);
                        }
                    }
                }
            }
            at += 50;
        }
        out
    }

    #[test]
    fn primeiro_lote_tem_hello_config_e_o_quadro() {
        let mut t = setup();
        push_frame(&mut t, 0);
        let b = t.v.ready(ms(&t, 0)).expect("lote");
        assert_eq!(kinds(&b), ["hello", "video_config", "bin1"]);
        // o quadro é completo
        let Out::Binary(v) = &b.items[2] else {
            panic!()
        };
        assert_eq!(v[1], 1);
    }

    #[test]
    fn com_o_portao_fechado_nao_comprime_e_guarda_so_a_mais_nova() {
        let mut t = setup();
        push_frame(&mut t, 0);
        assert!(t.v.ready(ms(&t, 0)).is_some());
        for i in 1..=10 {
            push_frame(&mut t, 20 * i);
            assert!(
                t.v.ready(ms(&t, 20 * i)).is_none(),
                "o lote anterior ainda não saiu"
            );
        }
        assert_eq!(t.encoded.load(Ordering::SeqCst), 1);
        assert_eq!(t.stats.skipped.load(Ordering::SeqCst), 9);
        t.v.control(Ctl::Drained { at: ms(&t, 205) }, ms(&t, 205));
        let b = t.v.ready(ms(&t, 210)).expect("lote");
        assert_eq!(t.encoded.load(Ordering::SeqCst), 2);
        let Some(Out::Binary(v)) = b.items.last() else {
            panic!()
        };
        // a mais nova (capturada aos 200 ms)
        assert_eq!(u64::from_le_bytes(v[2..10].try_into().unwrap()), 200_000);
    }

    #[test]
    fn no_maximo_60_quadros_por_segundo() {
        let mut t = setup();
        push_frame(&mut t, 0);
        assert!(t.v.ready(ms(&t, 0)).is_some());
        t.v.control(Ctl::Drained { at: ms(&t, 1) }, ms(&t, 1));
        push_frame(&mut t, 5);
        assert!(t.v.ready(ms(&t, 5)).is_none(), "cedo demais");
        assert!(t.v.ready(ms(&t, 17)).is_some());
        assert_eq!(t.encoded.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn queda_da_captura_recria_o_compressor_e_manda_config_de_novo() {
        let mut t = setup();
        push_frame(&mut t, 0);
        assert!(t.v.ready(ms(&t, 0)).is_some());
        t.v.control(Ctl::Drained { at: ms(&t, 1) }, ms(&t, 1));
        t.v.src.script.push_back(Captured::Lost);
        t.v.poll(Duration::ZERO, ms(&t, 10)).unwrap();
        push_frame(&mut t, 30);
        let b = t.v.ready(ms(&t, 30)).expect("lote");
        assert_eq!(t.made.load(Ordering::SeqCst), 2);
        assert_eq!(kinds(&b), ["video_config", "bin1"]);
    }

    #[test]
    fn tela_parada_manda_a_imagem_exata_sem_mexer_na_taxa() {
        let mut t = setup();
        push_frame(&mut t, 0);
        assert!(t.v.ready(ms(&t, 0)).is_some());
        t.v.control(Ctl::Drained { at: ms(&t, 2) }, ms(&t, 2));
        assert!(t.v.ready(ms(&t, 100)).is_none(), "ainda não parou 300 ms");
        let b = t.v.ready(ms(&t, 310)).expect("lote");
        assert_eq!(kinds(&b), ["refine"]);
        // a imagem exata demorou a sair: não conta como rede lenta
        t.v.control(Ctl::Drained { at: ms(&t, 900) }, ms(&t, 900));
        assert!(t.kbps.lock().unwrap().is_empty());
        // depois, só o sinal de vida
        let b = t.v.ready(ms(&t, 1910)).expect("lote");
        assert_eq!(kinds(&b), ["alive"]);
    }

    #[test]
    fn rede_lenta_baixa_a_taxa() {
        let mut t = setup();
        push_frame(&mut t, 0);
        assert!(t.v.ready(ms(&t, 0)).is_some());
        t.v.control(Ctl::Drained { at: ms(&t, 50) }, ms(&t, 50));
        assert_eq!(*t.kbps.lock().unwrap(), [5_600]);
    }

    #[test]
    fn o_tempo_de_compressao_nao_conta_como_rede_lenta() {
        let mut t = setup();
        push_frame(&mut t, 0);
        assert!(t.v.ready(ms(&t, 0)).is_some());
        // a compressão levou 30 ms; a rede, 1 ms
        t.v.mark_handed(ms(&t, 30));
        t.v.control(Ctl::Drained { at: ms(&t, 31) }, ms(&t, 31));
        assert!(t.kbps.lock().unwrap().is_empty(), "a taxa não pode cair");
    }

    #[test]
    fn monitor_que_some_passa_para_o_principal() {
        let mut t = setup();
        t.v.src
            .layout
            .monitors
            .push(remdesk_host_core::geometry::Monitor {
                id: 2,
                x: -100,
                y: 0,
                w: 100,
                h: 50,
                primary: false,
            });
        t.v.src.script.push_back(Captured::Lost);
        t.v.poll(Duration::ZERO, ms(&t, 0)).unwrap();
        t.v.control(Ctl::Select(2), ms(&t, 1));
        assert!(t.v.ready(ms(&t, 2)).is_some());
        t.v.control(Ctl::Drained { at: ms(&t, 3) }, ms(&t, 3));
        assert_eq!(lock(&t.v.view).monitor, 2);
        // o monitor 2 some
        t.v.src.layout.monitors.pop();
        t.v.src.script.push_back(Captured::Lost);
        t.v.poll(Duration::ZERO, ms(&t, 10)).unwrap();
        assert_eq!(
            lock(&t.v.view).monitor,
            1,
            "a posição do mouse segue o monitor mostrado"
        );
        let b = t.v.ready(ms(&t, 11)).expect("lote");
        let Out::Text(m) = &b.items[0] else { panic!() };
        assert!(
            m.contains(r#""t":"monitors""#) && m.contains(r#""monitor":1"#),
            "{m}"
        );
    }

    #[test]
    fn captura_que_ainda_nao_abriu_nao_impede_a_conexao() {
        let mut src = FakeSource::new(false);
        src.fail_select = true;
        let n = || Arc::new(AtomicU64::new(0));
        let v = Video::new(
            src,
            maker(10, n(), n(), Arc::default()),
            Arc::new(Mutex::new(View::default())),
            Arc::new(Stats::default()),
            Instant::now(),
        );
        assert!(v.is_ok(), "a captura tenta de novo sozinha");
    }

    #[test]
    fn pedido_de_quadro_completo_com_a_tela_parada() {
        let mut t = setup();
        push_frame(&mut t, 0);
        assert!(t.v.ready(ms(&t, 0)).is_some());
        t.v.control(Ctl::Drained { at: ms(&t, 1) }, ms(&t, 1));
        t.v.control(Ctl::Keyframe, ms(&t, 50));
        let b = t.v.ready(ms(&t, 50)).expect("lote");
        let Some(Out::Binary(v)) = b.items.last() else {
            panic!()
        };
        assert_eq!((v[0], v[1]), (1, 1), "quadro completo da última imagem");
    }

    #[test]
    fn ponteiro_vai_com_a_ponta_dentro_do_monitor() {
        let mut t = setup();
        let up = PointerUpdate {
            tip: Some(PointerTip {
                x: -5,
                y: 500,
                visible: true,
            }),
            shape: None,
        };
        t.v.src.script.push_back(Captured::PointerOnly(up));
        t.v.poll(Duration::ZERO, ms(&t, 0)).unwrap();
        let b = t.v.ready(ms(&t, 1)).expect("lote");
        let Out::Text(s) = &b.items[1] else { panic!() };
        assert_eq!(s, r#"{"t":"cursor","x":0,"y":49,"visible":true}"#);
    }

    #[test]
    fn troca_de_monitor_avisa_e_recomeca_o_compressor() {
        let mut t = setup();
        push_frame(&mut t, 0);
        assert!(t.v.ready(ms(&t, 0)).is_some());
        t.v.control(Ctl::Drained { at: ms(&t, 1) }, ms(&t, 1));
        t.v.control(Ctl::Select(1), ms(&t, 20));
        push_frame(&mut t, 30);
        let b = t.v.ready(ms(&t, 30)).expect("lote");
        assert_eq!(kinds(&b), ["monitors", "video_config", "bin1"]);
        assert_eq!(t.made.load(Ordering::SeqCst), 2);
    }
}
