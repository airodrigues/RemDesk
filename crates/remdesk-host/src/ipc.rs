//! O lado do serviço no canal com o ajudante: um `Desk` que repassa tudo ao ajudante.
//!
//! A conexão com a página (servidor) continua igual: ela fala com um `Desk`. Este `Desk` manda
//! os pedidos ao ajudante que estiver ligado e devolve os lotes que ele manda. Se o ajudante
//! morre ou a sessão do Windows muda, o serviço liga outro e o canal novo entra no lugar do
//! antigo, sem fechar a conexão com a página.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use remdesk_host_core::ipc::{decode_view, FrameReader, FromHelper, ToHelper};
use remdesk_host_core::pressed::Button;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, watch};

use crate::inject::Ev;
use crate::pipeline::{Batch, Ctl, Desk, Injector, Out, Session, Stats, View};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- eventos no canal ----------

fn button_byte(b: Button) -> u8 {
    match b {
        Button::Left => 0,
        Button::Right => 1,
        Button::Middle => 2,
    }
}

/// Os eventos de mouse e teclado em bytes, para `ToHelper::Inject`.
pub fn encode_evs(evs: &[Ev]) -> Vec<u8> {
    let mut v = Vec::with_capacity(evs.len() * 9);
    for e in evs {
        match *e {
            Ev::Key { code, extended, up } => {
                v.push(1);
                v.extend(code.to_le_bytes());
                v.extend([extended as u8, up as u8]);
            }
            Ev::Unit { u, up } => {
                v.push(2);
                v.extend(u.to_le_bytes());
                v.push(up as u8);
            }
            Ev::MouseAbs { x, y } => {
                v.push(3);
                v.extend(x.to_le_bytes());
                v.extend(y.to_le_bytes());
            }
            Ev::MouseRel { dx, dy } => {
                v.push(4);
                v.extend(dx.to_le_bytes());
                v.extend(dy.to_le_bytes());
            }
            Ev::Button { b, up } => v.extend([5, button_byte(b), up as u8]),
            Ev::Wheel { delta } => {
                v.push(6);
                v.extend(delta.to_le_bytes());
            }
            Ev::HWheel { delta } => {
                v.push(7);
                v.extend(delta.to_le_bytes());
            }
        }
    }
    v
}

pub fn decode_evs(mut p: &[u8]) -> Option<Vec<Ev>> {
    fn take<'a>(p: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        if p.len() < n {
            return None;
        }
        let (a, b) = p.split_at(n);
        *p = b;
        Some(a)
    }
    fn flag(b: u8) -> Option<bool> {
        match b {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    let i32_of = |b: &[u8]| i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let mut out = Vec::new();
    while let Some(&tag) = p.first() {
        p = &p[1..];
        out.push(match tag {
            1 => {
                let b = take(&mut p, 4)?;
                Ev::Key {
                    code: u16::from_le_bytes([b[0], b[1]]),
                    extended: flag(b[2])?,
                    up: flag(b[3])?,
                }
            }
            2 => {
                let b = take(&mut p, 3)?;
                Ev::Unit {
                    u: u16::from_le_bytes([b[0], b[1]]),
                    up: flag(b[2])?,
                }
            }
            3 | 4 => {
                let b = take(&mut p, 8)?;
                let (x, y) = (i32_of(&b[0..4]), i32_of(&b[4..8]));
                if tag == 3 {
                    Ev::MouseAbs { x, y }
                } else {
                    Ev::MouseRel { dx: x, dy: y }
                }
            }
            5 => {
                let b = take(&mut p, 2)?;
                let button = match b[0] {
                    0 => Button::Left,
                    1 => Button::Right,
                    2 => Button::Middle,
                    _ => return None,
                };
                Ev::Button {
                    b: button,
                    up: flag(b[1])?,
                }
            }
            6 => Ev::Wheel {
                delta: i32_of(take(&mut p, 4)?),
            },
            7 => Ev::HWheel {
                delta: i32_of(take(&mut p, 4)?),
            },
            _ => return None,
        });
    }
    Some(out)
}

/// O que um lado do canal deixou apertado no Windows, para soltar se o outro lado sumir.
#[derive(Default)]
pub struct Downs {
    keys: HashSet<(u16, bool)>,
    units: HashSet<u16>,
    buttons: HashSet<u8>,
}

impl Downs {
    pub fn note(&mut self, evs: &[Ev]) {
        for e in evs {
            match *e {
                Ev::Key { code, extended, up } => {
                    if up {
                        self.keys.remove(&(code, extended));
                    } else {
                        self.keys.insert((code, extended));
                    }
                }
                Ev::Unit { u, up } => {
                    if up {
                        self.units.remove(&u);
                    } else {
                        self.units.insert(u);
                    }
                }
                Ev::Button { b, up } => {
                    if up {
                        self.buttons.remove(&button_byte(b));
                    } else {
                        self.buttons.insert(button_byte(b));
                    }
                }
                _ => {}
            }
        }
    }

    /// Os eventos que soltam tudo; depois disso nada fica anotado.
    pub fn release(&mut self) -> Vec<Ev> {
        let mut out: Vec<Ev> = self
            .keys
            .drain()
            .map(|(code, extended)| Ev::Key {
                code,
                extended,
                up: true,
            })
            .collect();
        out.extend(self.units.drain().map(|u| Ev::Unit { u, up: true }));
        out.extend(self.buttons.drain().map(|b| Ev::Button {
            b: match b {
                0 => Button::Left,
                1 => Button::Right,
                _ => Button::Middle,
            },
            up: true,
        }));
        out
    }
}

// ---------- o lado do serviço ----------

/// Escreve os quadros no canal até ele fechar.
pub async fn write_frames<W: AsyncWrite + Unpin>(
    mut w: W,
    mut rx: mpsc::UnboundedReceiver<Vec<u8>>,
) {
    while let Some(f) = rx.recv().await {
        if w.write_all(&f).await.is_err() {
            return;
        }
    }
}

/// Lê quadros do canal e entrega cada um a `each`; termina no fim do canal ou num quadro errado.
pub async fn read_frames<R: AsyncRead + Unpin>(
    mut r: R,
    mut each: impl FnMut(u8, Vec<u8>) -> bool,
) {
    let mut fr = FrameReader::default();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match r.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        fr.push(&buf[..n]);
        loop {
            match fr.next() {
                Ok(Some((k, p))) => {
                    if !each(k, p) {
                        return;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    crate::log(&format!("canal com o ajudante: quadro inválido ({e:?})"));
                    return;
                }
            }
        }
    }
}

struct HubState {
    /// Número do canal ligado agora (0 = nenhum).
    link: u64,
    /// Só cresce: um ajudante novo nunca tem o número de um anterior.
    links_made: u64,
    to_helper: Option<mpsc::UnboundedSender<Vec<u8>>>,
    /// A conexão com a página que manda no ajudante agora, e para onde vão os lotes dele.
    session: Option<(u64, mpsc::UnboundedSender<(u64, FromHelper)>)>,
    next_session: u64,
    downs: Downs,
    awake: u32,
    epochs: u32,
    /// A fila de som da conexão que pediu o som (e um número para o pedido).
    audio: Option<(u64, Arc<crate::pipeline::AudioQueue>)>,
    audio_ids: u64,
}

/// O ajudante ligado agora, visto pelo serviço.
pub struct Hub {
    state: Mutex<HubState>,
    links: watch::Sender<u64>,
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub {
            state: Mutex::new(HubState {
                link: 0,
                links_made: 0,
                to_helper: None,
                session: None,
                next_session: 0,
                downs: Downs::default(),
                awake: 0,
                epochs: 0,
                audio: None,
                audio_ids: 0,
            }),
            links: watch::channel(0).0,
        })
    }

    #[cfg(test)]
    pub fn connected(&self) -> bool {
        lock(&self.state).link != 0
    }

    /// Um ajudante novo se ligou por `io`: ele passa a ser o ajudante, no lugar do anterior.
    pub fn attach<IO: AsyncRead + AsyncWrite + Send + 'static>(self: &Arc<Self>, io: IO) -> u64 {
        let (r, w) = tokio::io::split(io);
        let (tx, rx) = mpsc::unbounded_channel::<Vec<u8>>();
        tokio::spawn(write_frames(w, rx));
        let gen = {
            let mut st = lock(&self.state);
            st.links_made += 1;
            let gen = st.links_made;
            // o ajudante anterior pode ter morrido com teclas apertadas: o novo solta
            let ups = st.downs.release();
            if !ups.is_empty() {
                let _ = tx.send(ToHelper::Inject(encode_evs(&ups)).encode());
            }
            if st.awake > 0 {
                let _ = tx.send(ToHelper::Awake(true).encode());
            }
            // um ajudante novo (troca de sessão, ou o anterior morreu) volta a captar o som
            if st.audio.is_some() {
                let _ = tx.send(ToHelper::Audio(true).encode());
            }
            st.link = gen;
            st.to_helper = Some(tx);
            gen
        };
        self.links.send_replace(gen);
        let hub = self.clone();
        tokio::spawn(async move {
            read_frames(r, |k, p| match FromHelper::decode(k, &p) {
                Ok(m) => {
                    let st = lock(&hub.state);
                    if st.link != gen {
                        return false;
                    }
                    // o som vai direto para a fila da conexão, fora dos lotes do vídeo
                    if let FromHelper::Audio(f) = m {
                        if let Some((_, q)) = &st.audio {
                            q.push(f);
                        }
                        return true;
                    }
                    if let Some((_, s)) = &st.session {
                        let _ = s.send((gen, m));
                    }
                    true
                }
                Err(e) => {
                    crate::log(&format!("canal com o ajudante: mensagem inválida ({e:?})"));
                    false
                }
            })
            .await;
            hub.detach(gen);
        });
        gen
    }

    fn detach(&self, gen: u64) {
        let mut st = lock(&self.state);
        if st.link == gen {
            st.link = 0;
            st.to_helper = None;
            drop(st);
            self.links.send_replace(0);
            crate::log("o ajudante se desligou");
        }
    }

    fn send(&self, m: &ToHelper) {
        if let Some(tx) = &lock(&self.state).to_helper {
            let _ = tx.send(m.encode());
        }
    }

    /// Manda só se `session` ainda for a conexão que manda no ajudante.
    fn send_for(&self, session: u64, m: &ToHelper) -> bool {
        let st = lock(&self.state);
        if st.session.as_ref().map(|s| s.0) != Some(session) {
            return false;
        }
        if let Some(tx) = &st.to_helper {
            let _ = tx.send(m.encode());
        }
        true
    }

    /// Uma rodada nova de vídeo: número que nunca se repete.
    fn next_epoch(&self) -> u32 {
        let mut st = lock(&self.state);
        st.epochs = st.epochs.wrapping_add(1).max(1);
        st.epochs
    }

    fn inject(&self, evs: &[Ev]) {
        let mut st = lock(&self.state);
        st.downs.note(evs);
        if let Some(tx) = &st.to_helper {
            let _ = tx.send(ToHelper::Inject(encode_evs(evs)).encode());
        }
    }

    fn audio_on(&self, q: Arc<crate::pipeline::AudioQueue>) -> u64 {
        let mut st = lock(&self.state);
        st.audio_ids += 1;
        let id = st.audio_ids;
        st.audio = Some((id, q));
        if let Some(tx) = &st.to_helper {
            let _ = tx.send(ToHelper::Audio(true).encode());
        }
        id
    }

    fn audio_off(&self, id: u64) {
        let mut st = lock(&self.state);
        if st.audio.as_ref().map(|a| a.0) != Some(id) {
            return; // já é o pedido de outra conexão
        }
        st.audio = None;
        if let Some(tx) = &st.to_helper {
            let _ = tx.send(ToHelper::Audio(false).encode());
        }
    }

    fn set_awake(&self, on: bool) {
        let mut st = lock(&self.state);
        if on {
            st.awake += 1;
        } else {
            st.awake = st.awake.saturating_sub(1);
        }
        let want = st.awake > 0;
        if on == want {
            if let Some(tx) = &st.to_helper {
                let _ = tx.send(ToHelper::Awake(on).encode());
            }
        }
    }
}

/// O `Desk` do serviço: tudo vai para o ajudante.
pub struct RemoteDesk {
    hub: Arc<Hub>,
}

impl RemoteDesk {
    pub fn new(hub: Arc<Hub>) -> RemoteDesk {
        RemoteDesk { hub }
    }
}

struct RemoteInjector(Arc<Hub>);

impl Injector for RemoteInjector {
    fn send(&mut self, evs: &[Ev]) {
        self.0.inject(evs);
    }
    fn lock(&mut self) {
        self.0.send(&ToHelper::Lock);
    }
    fn set_clipboard(&mut self, text: String) {
        self.0.send(&ToHelper::Clip(text));
    }
    fn set_clipboard_files(&mut self, paths: Vec<std::path::PathBuf>, png: Option<Vec<u8>>) {
        let paths = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        self.0.send(&ToHelper::ClipFiles { paths, png });
    }
}

struct AudioGuard(Arc<Hub>, u64);

impl Drop for AudioGuard {
    fn drop(&mut self) {
        self.0.audio_off(self.1);
    }
}

struct AwakeGuard(Arc<Hub>);

impl Drop for AwakeGuard {
    fn drop(&mut self) {
        self.0.set_awake(false);
    }
}

impl Desk for RemoteDesk {
    fn audio(&self, q: Arc<crate::pipeline::AudioQueue>) -> Option<Box<dyn Send>> {
        let id = self.hub.audio_on(q);
        Some(Box::new(AudioGuard(self.hub.clone(), id)))
    }

    fn start(&self) -> Session {
        let (ctl, ctl_rx) = std::sync::mpsc::channel::<Ctl>();
        let (batches_tx, batches) = mpsc::channel(1);
        let view = Arc::new(Mutex::new(View::default()));
        let stats = Arc::new(Stats::default());
        let (from_tx, from_rx) = mpsc::unbounded_channel();
        let id = {
            let mut st = lock(&self.hub.state);
            st.next_session += 1;
            let id = st.next_session;
            // a conexão nova passa a mandar no ajudante; a antiga deixa de receber lotes
            st.session = Some((id, from_tx));
            id
        };
        // os pedidos da conexão chegam por um canal comum (síncrono): uma thread repassa
        let (ctl_async, ctl_async_rx) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            while let Ok(c) = ctl_rx.recv() {
                let stop = matches!(c, Ctl::Stop);
                if ctl_async.send(c).is_err() || stop {
                    return;
                }
            }
        });
        tokio::spawn(pump(
            self.hub.clone(),
            id,
            ctl_async_rx,
            from_rx,
            batches_tx,
            view.clone(),
        ));
        Session {
            ctl,
            batches,
            view,
            stats,
        }
    }

    fn injector(&self) -> Box<dyn Injector> {
        Box::new(RemoteInjector(self.hub.clone()))
    }

    fn awake(&self) -> Option<Box<dyn Send>> {
        self.hub.set_awake(true);
        Some(Box::new(AwakeGuard(self.hub.clone())))
    }
}

/// Liga uma conexão com a página ao ajudante ligado agora (e aos que vierem depois).
async fn pump(
    hub: Arc<Hub>,
    id: u64,
    mut ctl: mpsc::UnboundedReceiver<Ctl>,
    mut from: mpsc::UnboundedReceiver<(u64, FromHelper)>,
    batches: mpsc::Sender<Batch>,
    view: Arc<Mutex<View>>,
) {
    let mut links = hub.links.subscribe();
    let mut link = 0u64;
    let mut monitor = 0u32;
    let mut epoch = 0u32;
    let mut items: Vec<Out> = Vec::new();
    let mut pending_view: Option<View> = None;
    // a janela "Estatísticas" da página: vale também para o ajudante que entrar depois
    let mut stats_on = false;
    // de qual ajudante é cada lote que foi para a página e ainda não foi confirmado
    let mut in_page: VecDeque<u64> = VecDeque::new();
    loop {
        let now = *links.borrow_and_update();
        if now != link {
            link = now;
            items.clear();
            pending_view = None;
            if link != 0 {
                epoch = hub.next_epoch();
                if !hub.send_for(id, &ToHelper::Start { monitor, epoch }) {
                    return;
                }
                if stats_on {
                    hub.send_for(id, &ToHelper::Stats(true));
                }
            }
        }
        tokio::select! {
            c = ctl.recv() => match c {
                None | Some(Ctl::Stop) => {
                    hub.send_for(id, &ToHelper::Stop);
                    return;
                }
                Some(Ctl::Select(m)) => {
                    monitor = m;
                    hub.send_for(id, &ToHelper::Select(m));
                }
                Some(Ctl::Keyframe) => {
                    hub.send_for(id, &ToHelper::Keyframe);
                }
                Some(Ctl::Stats(on)) => {
                    stats_on = on;
                    hub.send_for(id, &ToHelper::Stats(on));
                }
                Some(Ctl::Drained { .. }) => {
                    // a confirmação de um lote do ajudante anterior não abre o portão do novo
                    if in_page.pop_front() == Some(link) && link != 0 {
                        hub.send_for(id, &ToHelper::Drained);
                    }
                }
            },
            r = links.changed() => {
                if r.is_err() {
                    return;
                }
            }
            m = from.recv() => {
                let Some((gen, m)) = m else { return };
                if gen != link {
                    continue;
                }
                match m {
                    FromHelper::Ready { .. } => {}
                    FromHelper::Text(t) => items.push(Out::Text(t)),
                    FromHelper::Binary(b) => items.push(Out::Binary(b)),
                    FromHelper::ClipProbe => items.push(Out::ClipProbe),
                    FromHelper::Audio(_) => {} // vai direto para a fila de som
                    FromHelper::Files(v) => {
                        items.push(Out::Files(v.into_iter().map(std::path::PathBuf::from).collect()))
                    }
                    FromHelper::View(p) => {
                        if let Ok((layout, m, secure)) = decode_view(&p) {
                            pending_view = Some(View {
                                layout,
                                monitor: m,
                                secure,
                            });
                        }
                    }
                    FromHelper::BatchEnd { epoch: e } => {
                        if e != epoch {
                            // lote de uma rodada anterior (outra conexão): não vale mais
                            items.clear();
                            pending_view = None;
                            continue;
                        }
                        if let Some(v) = pending_view.take() {
                            monitor = v.monitor;
                            *lock(&view) = v;
                        }
                        let b = Batch { items: std::mem::take(&mut items) };
                        in_page.push_back(gen);
                        if batches.send(b).await.is_err() {
                            hub.send_for(id, &ToHelper::Stop);
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper::serve_helper;
    use crate::inject::Ev;
    use crate::pipeline::fake::FakeDesk;
    use crate::pipeline::{Batch, Ctl, Desk, Out};
    use remdesk_host_core::pressed::Button;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use tokio::task::JoinHandle;

    fn kinds(b: &Batch) -> Vec<String> {
        b.items
            .iter()
            .map(|i| match i {
                Out::Text(t) => serde_json::from_str::<serde_json::Value>(t).unwrap()["t"]
                    .as_str()
                    .unwrap()
                    .to_string(),
                Out::Binary(_) => "bin".into(),
                Out::Refine { .. } => "refine".into(),
                Out::Files(_) => "files".into(),
                Out::ClipProbe => "probe".into(),
            })
            .collect()
    }

    fn helper(hub: &Arc<Hub>, fake: Arc<FakeDesk>) -> JoinHandle<()> {
        let (a, b) = tokio::io::duplex(1 << 20);
        hub.attach(a);
        tokio::spawn(async move {
            serve_helper(b, fake, 7).await;
        })
    }

    async fn next_batch(s: &mut crate::pipeline::Session) -> Batch {
        tokio::time::timeout(Duration::from_secs(3), s.batches.recv())
            .await
            .expect("um lote chegou")
            .expect("o canal de lotes continua aberto")
    }

    async fn until<F: Fn() -> bool>(f: F) {
        for _ in 0..300 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("não aconteceu em 3 s");
    }

    const CTRL: Ev = Ev::Key {
        code: 0x1d,
        extended: false,
        up: false,
    };

    #[test]
    fn eventos_vao_e_voltam() {
        let evs = vec![
            CTRL,
            Ev::Key {
                code: 0x4b,
                extended: true,
                up: true,
            },
            Ev::Unit { u: 0xe7, up: false },
            Ev::MouseAbs { x: 0, y: 65535 },
            Ev::MouseRel { dx: -1, dy: 1 },
            Ev::Button {
                b: Button::Right,
                up: false,
            },
            Ev::Wheel { delta: -120 },
            Ev::HWheel { delta: 240 },
        ];
        assert_eq!(decode_evs(&encode_evs(&evs)), Some(evs));
        assert_eq!(decode_evs(&[9]), None);
        assert_eq!(decode_evs(&[1, 0x1d]), None);
    }

    #[test]
    fn o_que_ficou_apertado_e_solto_uma_vez() {
        let mut d = Downs::default();
        d.note(&[
            CTRL,
            Ev::Button {
                b: Button::Left,
                up: false,
            },
        ]);
        d.note(&[
            Ev::Unit { u: 0x61, up: false },
            Ev::Unit { u: 0x61, up: true },
        ]);
        let ups = d.release();
        assert!(ups.contains(&Ev::Key {
            code: 0x1d,
            extended: false,
            up: true
        }));
        assert!(ups.contains(&Ev::Button {
            b: Button::Left,
            up: true
        }));
        assert_eq!(ups.len(), 2);
        assert!(d.release().is_empty());
    }

    #[tokio::test]
    async fn files_no_lote_passa_pelo_canal() {
        let hub = Hub::new();
        let fake = Arc::new(FakeDesk::new(50));
        let clip = crate::pipeline::fake::FakeClip::new(5, None);
        *fake.clip.lock().unwrap() = Some(clip.clone());
        let _h = helper(&hub, fake.clone());
        let desk = RemoteDesk::new(hub.clone());
        let mut s = desk.start();
        next_batch(&mut s).await;
        clip.set_files(6, &["C:/a ção.csv"]);
        for _ in 0..40 {
            s.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
            let b = next_batch(&mut s).await;
            if let Some(v) = b.items.iter().find_map(|i| match i {
                Out::Files(v) => Some(v.clone()),
                _ => None,
            }) {
                assert_eq!(v, vec![std::path::PathBuf::from("C:/a ção.csv")]);
                return;
            }
        }
        panic!("a lista de arquivos não chegou");
    }

    #[tokio::test]
    async fn arquivos_da_pagina_chegam_ao_ajudante() {
        let hub = Hub::new();
        let fake = Arc::new(FakeDesk::new(50));
        let _h = helper(&hub, fake.clone());
        let desk = RemoteDesk::new(hub.clone());
        let _s = desk.start();
        let mut inj = desk.injector();
        inj.set_clipboard_files(vec![std::path::PathBuf::from("C:/x.png")], Some(vec![1, 2]));
        until(|| !fake.files.lock().unwrap().is_empty()).await;
        assert_eq!(
            fake.files.lock().unwrap()[0],
            (vec![std::path::PathBuf::from("C:/x.png")], Some(vec![1, 2]))
        );
    }

    #[tokio::test]
    async fn servico_e_ajudante_levam_video_monitores_e_teclas() {
        let hub = Hub::new();
        let fake = Arc::new(FakeDesk::new(50));
        let _h = helper(&hub, fake.clone());
        let desk = RemoteDesk::new(hub.clone());
        let mut s = desk.start();
        let b = next_batch(&mut s).await;
        assert_eq!(kinds(&b)[0], "hello");
        assert!(kinds(&b).contains(&"bin".to_string()));
        // os monitores chegam antes do primeiro lote: o mouse já tem para onde ir
        assert!(!s.view.lock().unwrap().layout.monitors.is_empty());
        s.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
        next_batch(&mut s).await;
        let mut inj = desk.injector();
        inj.send(&[CTRL]);
        inj.lock();
        until(|| fake.events.lock().unwrap().contains(&CTRL)).await;
        until(|| fake.locks.load(std::sync::atomic::Ordering::SeqCst) == 1).await;
    }

    #[tokio::test]
    async fn texto_da_pagina_chega_ao_ajudante_antes_das_teclas_e_nao_nas_telas_seguras() {
        let hub = Hub::new();
        let fake = Arc::new(FakeDesk::new(50));
        let _h = helper(&hub, fake.clone());
        let desk = RemoteDesk::new(hub.clone());
        let mut s = desk.start();
        next_batch(&mut s).await;
        let mut inj = desk.injector();
        inj.set_clipboard("oi".into());
        inj.send(&[CTRL]);
        until(|| fake.events.lock().unwrap().contains(&CTRL)).await;
        assert_eq!(
            fake.clips.lock().unwrap().clone(),
            vec![(0, "oi".to_string())]
        );
        // na tela de senha o texto é descartado
        *fake.desktop.lock().unwrap() = Some("Winlogon".into());
        inj.set_clipboard("senha".into());
        inj.send(&[CTRL]);
        until(|| fake.events.lock().unwrap().len() == 2).await;
        assert_eq!(fake.clips.lock().unwrap().len(), 1);
    }

    /// Confirma lotes por até `secs` segundos e diz se algum trouxe `video_stats`.
    async fn stats_within(s: &mut crate::pipeline::Session, secs: u64) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            let b = next_batch(s).await;
            let found = kinds(&b).iter().any(|k| k == "video_stats");
            s.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
            if found {
                return true;
            }
        }
        false
    }

    #[tokio::test]
    async fn estatistica_vai_ao_ajudante_e_volta_no_lote() {
        let hub = Hub::new();
        let fake = Arc::new(FakeDesk::new(50));
        let _h = helper(&hub, fake.clone());
        let desk = RemoteDesk::new(hub.clone());
        let mut s = desk.start();
        assert!(!stats_within(&mut s, 2).await, "sem pedido, nada");
        s.ctl.send(Ctl::Stats(true)).unwrap();
        assert!(stats_within(&mut s, 2).await, "com pedido, o resumo vem nos lotes");
    }

    #[tokio::test]
    async fn estatistica_continua_com_ajudante_novo() {
        let hub = Hub::new();
        let h1 = helper(&hub, Arc::new(FakeDesk::new(50)));
        let desk = RemoteDesk::new(hub.clone());
        let mut s = desk.start();
        next_batch(&mut s).await;
        s.ctl.send(Ctl::Stats(true)).unwrap();
        h1.abort();
        let _ = h1.await;
        until(|| !hub.connected()).await;
        let _h2 = helper(&hub, Arc::new(FakeDesk::new(50)));
        s.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
        assert!(stats_within(&mut s, 3).await, "o ajudante novo também manda");
    }

    #[tokio::test]
    async fn ajudante_novo_entra_sem_derrubar_a_conexao_e_solta_as_teclas() {
        let hub = Hub::new();
        let first = Arc::new(FakeDesk::new(50));
        let h1 = helper(&hub, first.clone());
        let desk = RemoteDesk::new(hub.clone());
        let mut s = desk.start();
        next_batch(&mut s).await;
        let mut inj = desk.injector();
        inj.send(&[CTRL]);
        until(|| first.events.lock().unwrap().contains(&CTRL)).await;

        // o ajudante morre (o processo caiu) e o serviço liga outro
        h1.abort();
        let _ = h1.await;
        until(|| !hub.connected()).await;
        let second = Arc::new(FakeDesk::new(50));
        let _h2 = helper(&hub, second.clone());

        // o lote que estava na página é confirmado; o ajudante novo manda o hello de novo
        s.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
        let b = next_batch(&mut s).await;
        assert_eq!(kinds(&b)[0], "hello");
        // a tecla que o antigo deixou apertada é solta pelo novo
        let up = Ev::Key {
            code: 0x1d,
            extended: false,
            up: true,
        };
        until(|| second.events.lock().unwrap().first() == Some(&up)).await;
    }

    #[tokio::test]
    async fn confirmacao_do_lote_antigo_nao_abre_o_portao_do_ajudante_novo() {
        let hub = Hub::new();
        let h1 = helper(&hub, Arc::new(FakeDesk::new(50)));
        let desk = RemoteDesk::new(hub.clone());
        let mut s = desk.start();
        next_batch(&mut s).await; // está "na página", sem confirmação ainda
        h1.abort();
        let _ = h1.await;
        until(|| !hub.connected()).await;
        let _h2 = helper(&hub, Arc::new(FakeDesk::new(50)));
        // o primeiro lote do ajudante novo entra na fila (o portão dele começa aberto)
        tokio::time::sleep(Duration::from_millis(300)).await;
        // a página confirma o lote ANTIGO: isso não pode liberar o segundo lote do novo
        s.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
        let b = next_batch(&mut s).await;
        assert_eq!(kinds(&b)[0], "hello");
        let none = tokio::time::timeout(Duration::from_millis(400), s.batches.recv()).await;
        assert!(none.is_err(), "dois lotes do ajudante novo sem confirmação");
        // confirmado o primeiro lote do novo, o próximo vem
        s.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
        next_batch(&mut s).await;
    }

    #[tokio::test]
    async fn sem_ajudante_a_conexao_comeca_e_espera() {
        let hub = Hub::new();
        let desk = RemoteDesk::new(hub.clone());
        let mut s = desk.start();
        let none = tokio::time::timeout(Duration::from_millis(200), s.batches.recv()).await;
        assert!(
            none.is_err(),
            "sem ajudante não há lote, mas o canal fica aberto"
        );
        let _h = helper(&hub, Arc::new(FakeDesk::new(50)));
        assert_eq!(kinds(&next_batch(&mut s).await)[0], "hello");
    }

    #[tokio::test]
    async fn conexao_antiga_que_para_nao_para_a_nova() {
        let hub = Hub::new();
        let _h = helper(&hub, Arc::new(FakeDesk::new(50)));
        let desk = RemoteDesk::new(hub.clone());
        let old = desk.start();
        let mut new = desk.start();
        // o Stop atrasado da conexão antiga chega depois de a nova começar
        old.ctl.send(Ctl::Stop).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let b = next_batch(&mut new).await;
        new.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
        assert_eq!(kinds(&b)[0], "hello");
        next_batch(&mut new).await;
    }

    /// Ajudante de mentira que segue um roteiro: a cada "começar", manda primeiro um lote
    /// atrasado da rodada anterior e depois o hello da rodada nova.
    fn scripted_helper(hub: &Arc<Hub>) {
        use remdesk_host_core::ipc::{FrameReader, FromHelper, ToHelper};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (a, mut b) = tokio::io::duplex(1 << 20);
        hub.attach(a);
        tokio::spawn(async move {
            let mut fr = FrameReader::default();
            let mut buf = vec![0u8; 4096];
            let mut prev: Option<u32> = None;
            loop {
                let n = match b.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => n,
                };
                fr.push(&buf[..n]);
                while let Ok(Some((k, p))) = fr.next() {
                    if let Ok(ToHelper::Start { epoch, .. }) = ToHelper::decode(k, &p) {
                        let mut out = Vec::new();
                        if let Some(old) = prev {
                            out.extend(FromHelper::Binary(vec![0xAA]).encode());
                            out.extend(FromHelper::BatchEnd { epoch: old }.encode());
                        }
                        out.extend(FromHelper::Text("{\"t\":\"hello\"}".into()).encode());
                        out.extend(FromHelper::BatchEnd { epoch }.encode());
                        prev = Some(epoch);
                        if b.write_all(&out).await.is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }

    #[tokio::test]
    async fn troca_de_aparelho_nao_mistura_o_video_da_conexao_antiga() {
        let hub = Hub::new();
        scripted_helper(&hub);
        let desk = RemoteDesk::new(hub.clone());
        let mut a = desk.start();
        assert_eq!(kinds(&next_batch(&mut a).await), ["hello"]);
        // outro aparelho entra; o ajudante ainda manda um lote da conexão antiga
        let mut b = desk.start();
        a.ctl.send(Ctl::Stop).unwrap();
        assert_eq!(
            kinds(&next_batch(&mut b).await),
            ["hello"],
            "lote da conexão antiga na nova"
        );
        let extra = tokio::time::timeout(Duration::from_millis(200), b.batches.recv()).await;
        assert!(extra.is_err());
    }

    #[tokio::test]
    async fn troca_de_ambiente_recomeca_o_video_e_avisa_a_pagina() {
        let hub = Hub::new();
        let fake = Arc::new(FakeDesk::new(50));
        let _h = helper(&hub, fake.clone());
        let desk = RemoteDesk::new(hub.clone());
        let mut s = desk.start();
        let first = next_batch(&mut s).await;
        assert!(first
            .items
            .iter()
            .any(|i| matches!(i, Out::Text(t) if t.contains("\"position_only\":false"))));
        assert!(!s.view.lock().unwrap().secure);
        // a tela de bloqueio (ou a UAC) aparece
        *fake.desktop.lock().unwrap() = Some("Winlogon".into());
        let t0 = Instant::now();
        loop {
            s.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
            let b = next_batch(&mut s).await;
            let hello = b.items.iter().find_map(|i| match i {
                Out::Text(t) if t.contains("\"t\":\"hello\"") => Some(t.clone()),
                _ => None,
            });
            if let Some(h) = hello {
                assert!(h.contains("\"screen\":\"secure\""), "{h}");
                assert!(h.contains("\"position_only\":true"), "{h}");
                break;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(3),
                "sem imagem do ambiente novo em 3 s"
            );
        }
        assert!(s.view.lock().unwrap().secure);
        assert!(t0.elapsed() < Duration::from_secs(3));
        // o vídeo novo continua com um lote por confirmação, nem mais um
        for _ in 0..3 {
            let extra = tokio::time::timeout(Duration::from_millis(300), s.batches.recv()).await;
            assert!(
                extra.is_err(),
                "lote sem confirmação depois da troca de ambiente"
            );
            s.ctl.send(Ctl::Drained { at: Instant::now() }).unwrap();
            next_batch(&mut s).await;
        }
    }

    /// Lê do ajudante até um `BatchEnd`; devolve os tipos de texto do lote.
    async fn raw_batch<R: tokio::io::AsyncRead + Unpin>(
        r: &mut R,
        fr: &mut remdesk_host_core::ipc::FrameReader,
        wait: Duration,
    ) -> Option<Vec<String>> {
        use remdesk_host_core::ipc::FromHelper;
        use tokio::io::AsyncReadExt;
        let mut kinds = Vec::new();
        let mut buf = vec![0u8; 1 << 16];
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            while let Ok(Some((k, p))) = fr.next() {
                match FromHelper::decode(k, &p).unwrap() {
                    FromHelper::Text(t) => kinds.push(
                        serde_json::from_str::<serde_json::Value>(&t).unwrap()["t"]
                            .as_str()
                            .unwrap()
                            .to_string(),
                    ),
                    FromHelper::Binary(_) => kinds.push("bin".into()),
                    FromHelper::BatchEnd { .. } => return Some(kinds),
                    _ => {}
                }
            }
            let n = tokio::time::timeout_at(deadline, r.read(&mut buf))
                .await
                .ok()?
                .ok()?;
            if n == 0 {
                return None;
            }
            fr.push(&buf[..n]);
        }
    }

    /// Lê do lado do ajudante até achar um `ToHelper::Audio`.
    async fn raw_audio<R: tokio::io::AsyncRead + Unpin>(
        r: &mut R,
        fr: &mut remdesk_host_core::ipc::FrameReader,
    ) -> bool {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 1 << 16];
        loop {
            while let Ok(Some((k, p))) = fr.next() {
                if let Ok(ToHelper::Audio(on)) = ToHelper::decode(k, &p) {
                    return on;
                }
            }
            let n = tokio::time::timeout(Duration::from_secs(3), r.read(&mut buf))
                .await
                .expect("o pedido de som chegou")
                .unwrap();
            assert!(n > 0, "o canal fechou");
            fr.push(&buf[..n]);
        }
    }

    #[tokio::test]
    async fn som_do_ajudante_vai_para_a_fila_da_conexao() {
        use tokio::io::AsyncWriteExt;
        let hub = Hub::new();
        let (a, mut b) = tokio::io::duplex(1 << 20);
        hub.attach(a);
        let desk = RemoteDesk::new(hub.clone());
        let q = Arc::new(crate::pipeline::AudioQueue::default());
        let guard = desk.audio(q.clone()).expect("o serviço liga o som");
        let mut fr = remdesk_host_core::ipc::FrameReader::default();
        assert!(
            raw_audio(&mut b, &mut fr).await,
            "pediu ao ajudante para ligar"
        );
        let quadro = remdesk_host_core::proto::audio_frame(5, &[3u8; 1920]);
        b.write_all(&FromHelper::Audio(quadro.clone()).encode())
            .await
            .unwrap();
        until(|| !q.is_empty()).await;
        assert_eq!(q.take(), vec![quadro]);
        // um ajudante novo, com o som ligado, volta a captar
        let (a2, mut b2) = tokio::io::duplex(1 << 20);
        hub.attach(a2);
        let mut fr2 = remdesk_host_core::ipc::FrameReader::default();
        assert!(
            raw_audio(&mut b2, &mut fr2).await,
            "o ajudante novo liga o som"
        );
        drop(guard);
        assert!(
            !raw_audio(&mut b2, &mut fr2).await,
            "desligar chega ao ajudante"
        );
    }

    #[tokio::test]
    async fn confirmacao_do_video_antigo_nao_vale_para_o_video_novo_do_ambiente() {
        use tokio::io::AsyncWriteExt;
        let fake = Arc::new(FakeDesk::new(50));
        let (a, b) = tokio::io::duplex(1 << 20);
        let f2 = fake.clone();
        tokio::spawn(async move { serve_helper(b, f2, 7).await });
        let (mut r, mut w) = tokio::io::split(a);
        let mut fr = remdesk_host_core::ipc::FrameReader::default();
        w.write_all(
            &ToHelper::Start {
                monitor: 0,
                epoch: 1,
            }
            .encode(),
        )
        .await
        .unwrap();
        // primeiro lote do vídeo antigo: fica "na página", sem confirmação
        let first = raw_batch(&mut r, &mut fr, Duration::from_secs(3))
            .await
            .unwrap();
        assert_eq!(first[0], "hello");
        // o ambiente muda; o vídeo novo manda o hello dele
        *fake.desktop.lock().unwrap() = Some("Winlogon".into());
        let hello = raw_batch(&mut r, &mut fr, Duration::from_secs(3))
            .await
            .unwrap();
        assert_eq!(hello[0], "hello");
        // agora chega a confirmação do lote ANTIGO: não pode liberar o segundo lote do novo
        w.write_all(&ToHelper::Drained.encode()).await.unwrap();
        let extra = raw_batch(&mut r, &mut fr, Duration::from_millis(400)).await;
        assert!(
            extra.is_none(),
            "o vídeo novo mandou um lote sem confirmação"
        );
        // a confirmação do hello do vídeo novo libera o próximo
        w.write_all(&ToHelper::Drained.encode()).await.unwrap();
        assert!(raw_batch(&mut r, &mut fr, Duration::from_secs(3))
            .await
            .is_some());
    }

    #[tokio::test]
    async fn ajudante_solta_tudo_quando_o_canal_fecha() {
        let fake = Arc::new(FakeDesk::new(50));
        let (mut a, b) = tokio::io::duplex(1 << 20);
        let f2 = fake.clone();
        let h = tokio::spawn(async move { serve_helper(b, f2, 7).await });
        use tokio::io::AsyncWriteExt;
        a.write_all(&ToHelper::Inject(encode_evs(&[CTRL])).encode())
            .await
            .unwrap();
        until(|| fake.events.lock().unwrap().contains(&CTRL)).await;
        drop(a);
        tokio::time::timeout(Duration::from_secs(3), h)
            .await
            .expect("o ajudante termina quando o canal fecha")
            .unwrap();
        let up = Ev::Key {
            code: 0x1d,
            extended: false,
            up: true,
        };
        assert_eq!(fake.events.lock().unwrap().last(), Some(&up));
    }
}
