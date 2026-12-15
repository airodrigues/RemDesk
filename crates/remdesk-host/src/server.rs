//! O servidor: identidade, endereço, login e a conexão de trabalho.
//!
//! Toda rota passa pela mesma porta de entrada ([`guard`]): quem o Tailscale diz que é o
//! aparelho, o cabeçalho `Host` e o `Origin`. Quem não passa recebe `403`, em qualquer caminho.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::rejection::JsonRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use remdesk_host_core::accesslog::{self, AccessEvent};
use remdesk_host_core::config::HostConfig;
use remdesk_host_core::identity::{IdentityPolicy, Refusal, WhoIs};
use remdesk_host_core::keys::{classify, KeyMode};
use remdesk_host_core::limiter::{Gate, LoginLimiter};
use remdesk_host_core::origin::{host_ok, origin_ok};
use remdesk_host_core::password::{verify_password, Verify};
use remdesk_host_core::pressed::{Inject, Pressed};
use remdesk_host_core::proto::{self, parse_client, ActionKind, ClientMsg, ProtoError, ServerMsg};
use remdesk_host_core::session::{Attach, ConnId, SessionManager};
use remdesk_host_core::DeviceId;
use serde::Deserialize;
use std::collections::HashMap;
use tokio::sync::{mpsc, watch};

use crate::inject::{events, mouse_to, wheel};
use crate::pipeline::{Batch, Ctl, Injector, Out, Stats, View};
use crate::refine::refine_png;
use crate::tailscale::Tailnet;

pub const PASSWORD_FILE: &str = "senha.txt";
pub const ACCESS_LOG: &str = "acessos.log";
/// O registro anterior, quando o atual passa de `ACCESS_LOG_MAX`.
const ACCESS_LOG_OLD: &str = "acessos.1.log";
const ACCESS_LOG_MAX: u64 = 1 << 20;
/// Do registro anterior, a tela de senha lê só o fim.
const ACCESS_LOG_OLD_TAIL: u64 = 256 << 10;
/// Subprotocolo que o servidor escolhe na abertura do WebSocket.
pub const WS_PROTOCOL: &str = "remdesk";
/// Prefixo do subprotocolo que leva o código da sessão.
const TOKEN_PREFIX: &str = "t.";

const PAGE: &str = include_str!("../assets/index.html");
const NOT_SET: &str = "A senha do RemDesk ainda não foi definida neste desktop.";
const CORRUPT: &str =
    "O arquivo da senha do RemDesk está ilegível. Defina a senha de novo neste desktop.";

/// O endereço pelo qual a página tem de ser aberta.
#[derive(Clone, Debug)]
pub struct Site {
    pub host: String,
    pub port: u16,
    pub origin: String,
}

impl Site {
    pub fn for_config(cfg: &HostConfig, dev: bool) -> Site {
        if dev {
            let port = remdesk_host_core::listen::DEV_PORT;
            return Site {
                host: "127.0.0.1".into(),
                port,
                origin: format!("http://127.0.0.1:{port}"),
            };
        }
        let origin = if cfg.port == 443 {
            format!("https://{}", cfg.name)
        } else {
            format!("https://{}:{}", cfg.name, cfg.port)
        };
        Site {
            host: cfg.name.clone(),
            port: cfg.port,
            origin,
        }
    }
}

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

struct Inner {
    config: HostConfig,
    tailnet: Arc<dyn Tailnet>,
    data_dir: PathBuf,
    policy: IdentityPolicy,
    site: Site,
    limiter: Mutex<LoginLimiter>,
    sessions: Mutex<SessionManager>,
    /// A conexão de trabalho que vale agora; as outras se fecham sozinhas.
    current: watch::Sender<Option<ConnId>>,
    desk: Arc<dyn crate::pipeline::Desk>,
    /// Milissegundos sem nada chegar da página até fechar (`QUIET`; os testes encurtam).
    quiet_ms: std::sync::atomic::AtomicU64,
    log_lock: Mutex<()>,
    /// Um login por vez: conferir o limite, a senha e anotar o erro é um passo só, senão
    /// tentativas simultâneas do mesmo aparelho passariam todas antes do primeiro erro contar.
    login_turn: tokio::sync::Mutex<()>,
    /// A resposta do Tailscale sobre cada endereço, guardada por `WHOIS_TTL`: um `tailscale.exe`
    /// por aparelho a cada poucos segundos, e não um por conexão e por pedido. O cadeado fica
    /// preso durante a pergunta: perguntas ao mesmo tempo esperam a primeira.
    whois_cache: tokio::sync::Mutex<HashMap<IpAddr, (Instant, Option<WhoIs>)>>,
    /// Ler e gravar arquivos com a conta do dono.
    files: Arc<dyn crate::userfiles::UserFiles>,
    /// Os arquivos que a sessão atual mandou (id → caminho); esvazia a cada login.
    uploads: Mutex<Uploads>,
    /// O maior arquivo aceito (`MAX_FILE`; os testes diminuem).
    max_file: std::sync::atomic::AtomicU64,
    /// Milissegundos sem chegar nada de um envio até cortá-lo (`UPLOAD_IDLE`; os testes encurtam).
    upload_idle_ms: std::sync::atomic::AtomicU64,
    /// O que a conexão de trabalho atual mostra (para saber se a tela de senha está à vista).
    view: Mutex<Option<Arc<Mutex<View>>>>,
    /// Os arquivos copiados no desktop que a página pode baixar; esvazia a cada login.
    offers: Mutex<remdesk_host_core::files::Offers>,
    /// Os arquivos que a página mandou por último: a lista que o leitor achar igual não volta
    /// (o ajudante, que não enxerga listas de arquivos, não pode fazer essa conta).
    clip_echo: Mutex<remdesk_host_core::clip::ClipMemory>,
    /// Um leitor por vez, na ordem das mudanças.
    probe_turn: tokio::sync::Mutex<()>,
    /// A escala do desktop ajustada à tela de quem controla.
    scale: Arc<crate::scalekeeper::ScaleKeeper>,
    /// Bytes de arquivo subindo e descendo (para a janela "Estatísticas").
    traffic: Arc<Traffic>,
}

/// Bytes de arquivo desde que o programa começou.
#[derive(Default)]
pub struct Traffic {
    pub up: std::sync::atomic::AtomicU64,
    pub down: std::sync::atomic::AtomicU64,
}

#[derive(Default)]
struct Uploads {
    next: u32,
    paths: HashMap<u32, PathBuf>,
}

const WHOIS_TTL: Duration = Duration::from_secs(5);

/// Sem chegar nada de um envio por este tempo (aparelho dormiu, Wi-Fi caiu), ele é cortado.
const UPLOAD_IDLE: Duration = Duration::from_secs(30);
/// De quanto em quanto tempo um envio confere a sessão e se ainda chega algo.
const UPLOAD_CHECK: Duration = Duration::from_millis(250);
/// A maior imagem PNG que também vai como imagem para a área de transferência.
const PNG_AS_IMAGE_MAX: u64 = 20 * 1024 * 1024;

const GONE: &str = "O arquivo não existe mais no desktop.";
const CHANGED: &str = "O arquivo mudou no desktop; copie de novo.";
const LOCKED: &str = "Desbloqueie o desktop para passar arquivos.";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: HostConfig,
        tailnet: Arc<dyn Tailnet>,
        data_dir: PathBuf,
        own_addrs: Vec<IpAddr>,
        dev: bool,
        site: Site,
        desk: Arc<dyn crate::pipeline::Desk>,
        files: Arc<dyn crate::userfiles::UserFiles>,
        scale: Arc<crate::scalekeeper::ScaleKeeper>,
    ) -> AppState {
        let policy = IdentityPolicy {
            owner_login: config.owner_login.clone(),
            own_addrs,
            dev_loopback: dev,
        };
        AppState(Arc::new(Inner {
            config,
            tailnet,
            data_dir,
            policy,
            site,
            limiter: Mutex::new(LoginLimiter::new()),
            sessions: Mutex::new(SessionManager::new()),
            current: watch::Sender::new(None),
            desk,
            quiet_ms: std::sync::atomic::AtomicU64::new(QUIET.as_millis() as u64),
            log_lock: Mutex::new(()),
            login_turn: tokio::sync::Mutex::new(()),
            whois_cache: tokio::sync::Mutex::new(HashMap::new()),
            files,
            uploads: Mutex::new(Uploads::default()),
            max_file: std::sync::atomic::AtomicU64::new(remdesk_host_core::files::MAX_FILE),
            upload_idle_ms: std::sync::atomic::AtomicU64::new(UPLOAD_IDLE.as_millis() as u64),
            view: Mutex::new(None),
            offers: Mutex::new(remdesk_host_core::files::Offers::new()),
            clip_echo: Mutex::new(remdesk_host_core::clip::ClipMemory::new()),
            probe_turn: tokio::sync::Mutex::new(()),
            traffic: Arc::new(Traffic::default()),
            scale,
        }))
    }

    #[cfg(test)]
    pub fn set_max_file(&self, n: u64) {
        self.0.max_file.store(n, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub fn set_upload_idle(&self, d: Duration) {
        self.0
            .upload_idle_ms
            .store(d.as_millis() as u64, Ordering::Relaxed);
    }

    fn session_ok(&self, token: &str, dev: &DeviceId) -> bool {
        lock(&self.0.sessions).accepts(token, dev, Instant::now())
    }

    /// A tela de senha está à vista na conexão atual.
    fn secure_now(&self) -> bool {
        lock(&self.0.view).as_ref().is_some_and(|v| lock(v).secure)
    }

    fn add_upload(&self, path: PathBuf) -> u32 {
        let mut u = lock(&self.0.uploads);
        u.next = u.next.wrapping_add(1);
        let id = u.next;
        u.paths.insert(id, path);
        id
    }

    fn upload_paths(&self, ids: &[u32]) -> Vec<PathBuf> {
        let u = lock(&self.0.uploads);
        ids.iter().filter_map(|i| u.paths.get(i).cloned()).collect()
    }

    #[cfg(test)]
    pub fn set_quiet(&self, d: Duration) {
        self.0
            .quiet_ms
            .store(d.as_millis() as u64, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub fn data_dir(&self) -> &Path {
        &self.0.data_dir
    }

    /// Quem é o aparelho deste endereço, pelas regras da Tarefa 2.
    pub async fn admit(&self, peer: SocketAddr) -> Result<DeviceId, Refusal> {
        let ip = peer.ip().to_canonical();
        let local = ip.is_loopback() || self.0.policy.own_addrs.contains(&ip);
        let whois = if local {
            None
        } else {
            self.whois(ip, peer).await
        };
        self.0.policy.admit(ip, whois.as_ref())
    }

    async fn whois(&self, ip: IpAddr, peer: SocketAddr) -> Option<WhoIs> {
        let mut cache = self.0.whois_cache.lock().await;
        let now = Instant::now();
        cache.retain(|_, (at, _)| now.duration_since(*at) < WHOIS_TTL);
        if let Some((_, w)) = cache.get(&ip) {
            return w.clone();
        }
        let w = self.0.tailnet.whois(peer).await;
        cache.insert(ip, (Instant::now(), w.clone()));
        w
    }

    fn log(&self, ev: AccessEvent) {
        use std::io::Write;
        let _g = lock(&self.0.log_lock);
        let path = self.0.data_dir.join(ACCESS_LOG);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > ACCESS_LOG_MAX) {
            // o registro não cresce sem limite: o atual vira o anterior (o mais antigo sai)
            let _ = std::fs::rename(&path, self.0.data_dir.join(ACCESS_LOG_OLD));
        }
        let line = accesslog::line(&ev) + "\n";
        let res = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(line.as_bytes()));
        if let Err(e) = res {
            eprintln!(
                "aviso: não consegui escrever no registro de acessos ({}): {e}",
                path.display()
            );
        }
    }
}

/// Os endereços do próprio desktop, sempre com o endereço onde o programa escuta: se o
/// Tailscale não informar a lista, o próprio desktop continua recusado.
pub fn own_with_bound(mut own: Vec<IpAddr>, bound: IpAddr) -> Vec<IpAddr> {
    if !own.contains(&bound) {
        own.push(bound);
    }
    own
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Relógio em microssegundos desde que o Windows ligou (o mesmo dos quadros de vídeo). É o
/// mesmo em todos os processos: o ajudante marca o quadro, o serviço responde ao ping da
/// página, e o atraso que a página calcula continua certo.
pub fn now_us() -> u64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    static FREQ: OnceLock<i64> = OnceLock::new();
    let f = *FREQ.get_or_init(|| {
        let mut f = 0i64;
        // SAFETY: só escreve no inteiro.
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    });
    let mut c = 0i64;
    // SAFETY: só escreve no inteiro.
    let _ = unsafe { QueryPerformanceCounter(&mut c) };
    (c as u128 * 1_000_000 / f as u128) as u64
}

fn error(status: StatusCode, msg: &str) -> Response {
    (status, Json(serde_json::json!({ "error": msg }))).into_response()
}

fn too_many(secs: u64) -> Response {
    let body = serde_json::json!({
        "error": format!("Muitas tentativas. Tente de novo em {secs} s."),
        "retry_after_secs": secs,
    });
    let mut r = (StatusCode::TOO_MANY_REQUESTS, Json(body)).into_response();
    r.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(secs));
    r
}

/// O endereço do aparelho, para os registros.
#[derive(Clone, Copy)]
struct Peer(SocketAddr);

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/api/hello", get(hello))
        .route("/api/login", post(login))
        .route("/api/session", get(session))
        .route("/api/session/check", post(session_check))
        .route("/api/session/end", post(session_end))
        .route(
            "/api/files",
            post(upload).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/api/files/{ticket}", get(download))
        .fallback(|| async { error(StatusCode::NOT_FOUND, "não encontrado") })
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

async fn guard(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let forbidden = || error(StatusCode::FORBIDDEN, "acesso negado");
    // pelo HTTPS o endereço vem como `TlsPeer`; no modo de desenvolvimento, como `SocketAddr`
    let ext = req.extensions();
    let peer = ext
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0)
        .or_else(|| {
            ext.get::<ConnectInfo<crate::tls::TlsPeer>>()
                .map(|c| c.0 .0)
        });
    let Some(peer) = peer else {
        return forbidden();
    };
    let Ok(dev) = st.admit(peer).await else {
        return forbidden();
    };
    // em um bloco: uma referência ao pedido não pode atravessar o `await` lá de baixo
    let allowed = {
        let text = |name: header::HeaderName| req.headers().get(name).and_then(|v| v.to_str().ok());
        let site = &st.0.site;
        let reads = matches!(*req.method(), Method::GET | Method::HEAD);
        let required = !reads || req.uri().path() == "/api/session";
        host_ok(text(header::HOST).unwrap_or(""), &site.host, site.port)
            && origin_ok(text(header::ORIGIN), &site.origin, required)
    };
    if !allowed {
        return forbidden();
    }
    req.extensions_mut().insert(dev);
    req.extensions_mut().insert(Peer(peer));
    let mut resp = next.run(req).await;
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

async fn page() -> Response {
    let mut r = Html(PAGE).into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'none'"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    r
}

/// O nome curto da máquina, como o dono o conhece (`DESKTOP-AIR`).
fn short_name(name: &str) -> String {
    name.split('.').next().unwrap_or(name).to_uppercase()
}

/// O fim de um arquivo (no máximo `max` bytes), como texto; a primeira linha pode vir cortada
/// e é pulada pelo resumo.
fn read_tail(path: &Path, max: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(max)));
    let mut buf = Vec::new();
    let _ = f.take(max).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

async fn hello(State(st): State<AppState>) -> Response {
    let dir = st.0.data_dir.clone();
    let log = tokio::task::spawn_blocking(move || {
        read_tail(&dir.join(ACCESS_LOG_OLD), ACCESS_LOG_OLD_TAIL)
            + "\n"
            + &read_tail(&dir.join(ACCESS_LOG), 2 * ACCESS_LOG_MAX)
    })
    .await
    .unwrap_or_default();
    let info = accesslog::summarize(&log);
    Json(serde_json::json!({
        "name": short_name(&st.0.config.name),
        "last_access": info.last_access,
        "failed_since": info.failed_since,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct LoginBody {
    password: String,
}

/// O resumo guardado: `None` se não existe; texto vazio (ilegível) se não deu para ler.
fn read_stored(dir: &Path) -> Option<String> {
    match std::fs::read_to_string(dir.join(PASSWORD_FILE)) {
        Ok(s) => Some(s.trim().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(String::new()),
    }
}

fn new_token() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("o Windows não entregou números aleatórios");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

async fn login(
    State(st): State<AppState>,
    Extension(dev): Extension<DeviceId>,
    Extension(Peer(peer)): Extension<Peer>,
    body: Result<Json<LoginBody>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = body else {
        return error(StatusCode::BAD_REQUEST, "Pedido inválido.");
    };
    let addr = peer.ip().to_canonical().to_string();
    let _turn = st.0.login_turn.lock().await;
    if let Gate::Blocked { retry_after_secs } = lock(&st.0.limiter).check(&dev, Instant::now()) {
        st.log(AccessEvent::Blocked {
            ts: unix_secs(),
            addr,
        });
        return too_many(retry_after_secs);
    }
    let stored = read_stored(&st.0.data_dir);
    let verdict =
        tokio::task::spawn_blocking(move || verify_password(stored.as_deref(), &body.password))
            .await
            .unwrap_or(Verify::Corrupt);
    match verdict {
        Verify::Ok => {
            lock(&st.0.limiter).on_success(&dev);
            let token = new_token();
            lock(&st.0.sessions).open(dev, token.clone(), Instant::now());
            st.0.scale.with_want(|w| w.login(Instant::now()));
            *lock(&st.0.uploads) = Uploads::default();
            lock(&st.0.offers).clear();
            // a sessão anterior cai de verdade: a conexão dela recebe `taken_over` e fecha
            st.0.current.send_replace(None);
            Json(serde_json::json!({ "token": token })).into_response()
        }
        Verify::Wrong => {
            let gate = lock(&st.0.limiter).on_failure(&dev, Instant::now());
            st.log(AccessEvent::WrongPassword {
                ts: unix_secs(),
                addr,
            });
            match gate {
                Gate::Blocked { retry_after_secs } => too_many(retry_after_secs),
                Gate::Allowed => error(StatusCode::UNAUTHORIZED, "Senha incorreta."),
            }
        }
        Verify::NotSet => error(StatusCode::SERVICE_UNAVAILABLE, NOT_SET),
        Verify::Corrupt => error(StatusCode::SERVICE_UNAVAILABLE, CORRUPT),
    }
}

#[derive(Deserialize)]
struct CheckBody {
    token: String,
}

/// A página pergunta, depois de uma conexão recusada, se o código ainda vale: só "não vale
/// mais" (401) a manda de volta para a senha; uma recusa passageira não.
async fn session_check(
    State(st): State<AppState>,
    Extension(dev): Extension<DeviceId>,
    body: Result<Json<CheckBody>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = body else {
        return error(StatusCode::BAD_REQUEST, "Pedido inválido.");
    };
    if lock(&st.0.sessions).accepts(&body.token, &dev, Instant::now()) {
        StatusCode::NO_CONTENT.into_response()
    } else {
        error(StatusCode::UNAUTHORIZED, "Sessão inválida.")
    }
}

/// "Encerrar sessão": o código deixa de valer, a conexão aberta cai e a escala volta.
async fn session_end(
    State(st): State<AppState>,
    Extension(dev): Extension<DeviceId>,
    Extension(Peer(peer)): Extension<Peer>,
    body: Result<Json<CheckBody>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = body else {
        return error(StatusCode::BAD_REQUEST, "Pedido inválido.");
    };
    if !lock(&st.0.sessions).end(&body.token, &dev) {
        return error(StatusCode::UNAUTHORIZED, "Sessão inválida.");
    }
    st.0.scale.with_want(|w| w.end());
    st.0.current.send_replace(None);
    st.log(AccessEvent::Logout {
        ts: unix_secs(),
        addr: peer.ip().to_canonical().to_string(),
    });
    StatusCode::NO_CONTENT.into_response()
}

/// `%XX` de volta a bytes (o nome do arquivo vem com `encodeURIComponent`).
fn pct_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn mb(n: u64) -> u64 {
    n.div_ceil(1024 * 1024)
}

fn file_error(e: &crate::userfiles::FileError) -> Response {
    use crate::userfiles::FileError;
    let status = match e {
        FileError::NoUser => StatusCode::CONFLICT,
        FileError::Gone => StatusCode::GONE,
        FileError::NotFolder | FileError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    if let FileError::Io(detail) = e {
        crate::log(&format!("arquivos: erro de disco: {detail}"));
    }
    error(status, e.message())
}

/// `POST /api/files`: um arquivo da página para `Downloads\RemDesk`, com a conta do dono. O
/// corpo é o arquivo puro; o código da sessão e o nome vão em cabeçalhos.
async fn upload(
    State(st): State<AppState>,
    Extension(dev): Extension<DeviceId>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let text = |n: &str| headers.get(n).and_then(|v| v.to_str().ok());
    let Some(token) = text("x-remdesk-token").map(str::to_string) else {
        return error(StatusCode::UNAUTHORIZED, "Sessão inválida.");
    };
    if !st.session_ok(&token, &dev) {
        return error(StatusCode::UNAUTHORIZED, "Sessão inválida.");
    }
    let Some(raw) = text("x-remdesk-name").and_then(pct_decode) else {
        return error(StatusCode::BAD_REQUEST, "Pedido inválido.");
    };
    let name = remdesk_host_core::files::sanitize_name(&raw);
    if st.secure_now() {
        return error(
            StatusCode::CONFLICT,
            "Desbloqueie o desktop para passar arquivos.",
        );
    }
    let max = st.0.max_file.load(Ordering::Relaxed);
    let too_big = |n: u64| {
        error(
            StatusCode::PAYLOAD_TOO_LARGE,
            &format!("{name} é grande demais para passar ({} MB).", mb(n)),
        )
    };
    if let Some(len) = text("content-length").and_then(|v| v.parse::<u64>().ok()) {
        if len > max {
            return too_big(len);
        }
    }
    let (files, n2) = (st.0.files.clone(), name.clone());
    let mut sink = match tokio::task::spawn_blocking(move || files.create_upload(&n2)).await {
        Ok(Ok(s)) => Some(s),
        Ok(Err(e)) => return file_error(&e),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "Erro interno."),
    };
    let mut total = 0u64;
    let mut stream = body.into_data_stream();
    let idle = Duration::from_millis(st.0.upload_idle_ms.load(Ordering::Relaxed));
    let mut check = tokio::time::interval(UPLOAD_CHECK);
    let mut last = Instant::now();
    loop {
        // a sessão e o tempo parado são conferidos mesmo sem chegar pedaço nenhum
        let chunk = tokio::select! {
            c = stream.next() => match c {
                Some(c) => c,
                None => break,
            },
            _ = check.tick() => {
                if !st.session_ok(&token, &dev) {
                    crate::log("arquivos: envio interrompido (a sessão mudou)");
                    return error(
                        StatusCode::CONFLICT,
                        "Outro aparelho assumiu a conexão; o envio parou.",
                    );
                }
                if last.elapsed() > idle {
                    crate::log(&format!("arquivos: envio parado depois de {total} bytes"));
                    return error(
                        StatusCode::REQUEST_TIMEOUT,
                        "O envio parou de chegar; mande de novo.",
                    );
                }
                continue;
            }
        };
        last = Instant::now();
        let Ok(chunk) = chunk else {
            crate::log(&format!(
                "arquivos: envio interrompido depois de {total} bytes"
            ));
            return error(StatusCode::BAD_REQUEST, "O envio foi interrompido.");
        };
        total += chunk.len() as u64;
        st.0.traffic.up.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        if total > max {
            return too_big(total);
        }
        if !st.session_ok(&token, &dev) {
            crate::log("arquivos: envio interrompido (a sessão mudou)");
            return error(
                StatusCode::CONFLICT,
                "Outro aparelho assumiu a conexão; o envio parou.",
            );
        }
        let s = sink.take().expect("o arquivo está aberto");
        match tokio::task::spawn_blocking(move || {
            let mut s = s;
            s.write(&chunk).map(|_| s)
        })
        .await
        {
            Ok(Ok(s)) => sink = Some(s),
            Ok(Err(e)) => return file_error(&e),
            Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "Erro interno."),
        }
    }
    let s = sink.take().expect("o arquivo está aberto");
    let path = match tokio::task::spawn_blocking(move || s.finish()).await {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return file_error(&e),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "Erro interno."),
    };
    let saved = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let id = st.add_upload(path);
    crate::log(&format!("arquivos: recebido da página, {total} bytes"));
    Json(serde_json::json!({ "id": id, "name": saved })).into_response()
}

/// Confere o arquivo da oferta com a conta do dono antes de autorizar o download.
async fn file_get(st: &AppState, id: u32, token: &str, secure: bool) -> ServerMsg {
    let gone = |r: &str| ServerMsg::FileGone {
        id,
        reason: r.to_string(),
    };
    if secure {
        return gone(LOCKED);
    }
    let Some((path, size)) = lock(&st.0.offers).item(id) else {
        return gone(GONE);
    };
    let files = st.0.files.clone();
    let now = tokio::task::spawn_blocking(move || files.stat(&[path]))
        .await
        .unwrap_or_default();
    match now.first() {
        None => return gone(GONE),
        Some(e) if e.is_dir => return gone(GONE),
        Some(e) if e.size != size => return gone(CHANGED),
        Some(_) => {}
    }
    match lock(&st.0.offers).ticket(id, token, Instant::now()) {
        Some(ticket) => ServerMsg::FileTicket { id, ticket },
        None => gone(GONE),
    }
}

/// Os bytes de uma imagem PNG sozinha, lidos com a conta do dono; `None` se não for o caso.
async fn png_of(st: &AppState, paths: &[PathBuf]) -> Option<Vec<u8>> {
    let [p] = paths else { return None };
    if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        return None;
    }
    let (files, p) = (st.0.files.clone(), p.clone());
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let (f, len) = files.open_read(&p).ok()?;
        if len > PNG_AS_IMAGE_MAX {
            return None;
        }
        let mut b = Vec::with_capacity(len as usize);
        f.take(len).read_to_end(&mut b).ok()?;
        b.starts_with(b"\x89PNG\r\n\x1a\n").then_some(b)
    })
    .await
    .ok()
    .flatten()
}

/// Do vídeo para a conexão: arquivos copiados já lidos, ou "olhe com a conta do dono".
enum FileEvent {
    Copied(Vec<PathBuf>),
    Probe,
}

/// O nome em `percent-encoding` para o `filename*` do `Content-Disposition`.
fn pct_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Quanto é lido do disco de cada vez no download.
const DOWNLOAD_CHUNK: usize = 256 * 1024;

/// `GET /api/files/{autorização}`: um arquivo copiado no desktop, lido com a conta do dono.
/// Para no meio se a sessão que pediu deixar de valer (outro aparelho assumiu).
async fn download(
    State(st): State<AppState>,
    Extension(dev): Extension<DeviceId>,
    axum::extract::Path(ticket): axum::extract::Path<String>,
) -> Response {
    let expired = || {
        error(
            StatusCode::NOT_FOUND,
            "Este download expirou; clique em Baixar de novo.",
        )
    };
    let Some((path, name, _, sess)) = lock(&st.0.offers).redeem(&ticket, Instant::now()) else {
        return expired();
    };
    if !st.session_ok(&sess, &dev) {
        return expired();
    }
    let files = st.0.files.clone();
    let (file, len) = match tokio::task::spawn_blocking(move || files.open_read(&path)).await {
        Ok(Ok(x)) => x,
        Ok(Err(e)) => return file_error(&e),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "Erro interno."),
    };
    crate::log(&format!("arquivos: download de {len} bytes começou"));
    // só o tamanho anunciado: um arquivo ainda crescendo não estraga o fim do download
    let file = std::io::Read::take(file, len);
    let stream = futures_util::stream::unfold(
        (Some(file), st, sess, dev),
        |(file, st, sess, dev)| async move {
            let mut f = file?;
            if !st.session_ok(&sess, &dev) {
                crate::log("arquivos: download interrompido (a sessão mudou)");
                let e = std::io::Error::other("a sessão mudou");
                return Some((Err(e), (None, st, sess, dev)));
            }
            let r = tokio::task::spawn_blocking(move || {
                use std::io::Read;
                let mut buf = vec![0u8; DOWNLOAD_CHUNK];
                let n = f.read(&mut buf)?;
                buf.truncate(n);
                Ok::<_, std::io::Error>((f, buf))
            })
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
            match r {
                Ok((_, buf)) if buf.is_empty() => None,
                Ok((f, buf)) => {
                    st.0.traffic.down.fetch_add(buf.len() as u64, Ordering::Relaxed);
                    Some((Ok(axum::body::Bytes::from(buf)), (Some(f), st, sess, dev)))
                }
                Err(e) => Some((Err(e), (None, st, sess, dev))),
            }
        },
    );
    let mut r = axum::body::Body::from_stream(stream).into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
        h.insert(header::CONTENT_LENGTH, v);
    }
    let cd = format!(
        "attachment; filename=\"download\"; filename*=UTF-8''{}",
        pct_encode(&name)
    );
    if let Ok(v) = HeaderValue::from_str(&cd) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    r
}

/// O código da sessão, que a página manda como subprotocolo `t.<código>`.
fn token_from(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .find_map(|p| p.trim().strip_prefix(TOKEN_PREFIX).map(String::from))
}

async fn session(
    State(st): State<AppState>,
    Extension(dev): Extension<DeviceId>,
    Extension(Peer(peer)): Extension<Peer>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let unauthorized = || {
        error(
            StatusCode::UNAUTHORIZED,
            "Sessão inválida. Digite a senha de novo.",
        )
    };
    // a recusa acontece antes de a conexão existir
    let Some(token) = token_from(&headers) else {
        return unauthorized();
    };
    if !lock(&st.0.sessions).accepts(&token, &dev, Instant::now()) {
        return unauthorized();
    }
    let ws = match ws {
        Ok(ws) => ws,
        Err(rejection) => return rejection.into_response(),
    };
    let conn = match lock(&st.0.sessions).attach(&token, &dev, Instant::now()) {
        Attach::Ok { conn, .. } => conn,
        Attach::Refused => return unauthorized(),
    };
    st.0.current.send_replace(Some(conn));
    st.0.scale.with_want(|w| w.attached());
    let st2 = st.clone();
    ws.protocols([WS_PROTOCOL])
        // se a abertura falhar, a sessão fica solta e volta a contar o prazo de 5 minutos
        .on_failed_upgrade(move |_| conn_gone(&st2, conn))
        .on_upgrade(move |socket| work(st, conn, socket, peer, token))
}

/// A conexão `conn` acabou: a sessão fica solta (volta a contar o prazo de 5 minutos) e, se
/// nenhuma outra conexão assumiu, a escala também passa a contar o prazo para voltar.
fn conn_gone(st: &AppState, conn: ConnId) {
    let alone = {
        let mut ss = lock(&st.0.sessions);
        ss.detach(conn, Instant::now());
        ss.current().is_none()
    };
    if alone {
        st.0.scale.with_want(|w| w.detached(Instant::now()));
    }
}

fn server_text(msg: &ServerMsg) -> Message {
    Message::text(serde_json::to_string(msg).unwrap_or_default())
}

/// A conexão de trabalho. Nesta etapa: ping e pong, e cair quando outra conexão assume.
/// Nada chegou da página nesse tempo (nem a resposta ao Ping): a conexão morreu calada.
const QUIET: Duration = Duration::from_secs(15);
/// O desktop manda um Ping do WebSocket nesse ritmo; o navegador responde sozinho.
const PING_EVERY: Duration = Duration::from_secs(5);
/// Um envio que não sai nesse tempo derruba a conexão.
const SEND_TIMEOUT: Duration = Duration::from_secs(20);

/// O que esta conexão segura. Ao sair por qualquer caminho (fim, queda, troca de aparelho,
/// pânico), solta o que apertou, para a thread de vídeo e devolve o pedido de tela acordada.
struct Conn {
    pressed: Pressed,
    inj: Box<dyn Injector>,
    ctl: std::sync::mpsc::Sender<Ctl>,
    _awake: Option<Box<dyn Send>>,
    /// A captura do som, enquanto a página quiser.
    audio: Option<Box<dyn Send>>,
    /// A janela "Estatísticas" da página está aberta (a escrita lê).
    stats_on: Arc<std::sync::atomic::AtomicBool>,
}

impl Conn {
    fn handle(&mut self, m: ClientMsg, view: &Mutex<View>, small: &mpsc::Sender<Message>) {
        match m {
            ClientMsg::Ping { t0 } => {
                let _ = small.try_send(server_text(&ServerMsg::Pong {
                    t0,
                    ts_us: now_us(),
                }));
            }
            ClientMsg::MouseMove { x, y, m } => {
                let ev = {
                    let v = lock(view);
                    if m.is_some_and(|m| m != v.monitor) {
                        return; // a página mira um monitor que não é o mostrado
                    }
                    mouse_to(&v.layout, v.monitor, x, y)
                };
                if let Some(ev) = ev {
                    self.inj.send(&[ev]);
                }
            }
            ClientMsg::MouseButton { b, down, m } => {
                // soltar vale sempre (nunca deixa botão preso); apertar só no monitor mostrado
                if down && m.is_some_and(|m| m != lock(view).monitor) {
                    return;
                }
                let e = events(&self.pressed.button(b, down));
                self.inj.send(&e);
            }
            ClientMsg::Wheel { dx, dy } => self.inj.send(&wheel(dx, dy)),
            ClientMsg::Key(ev) => {
                let mode = if lock(view).secure {
                    KeyMode::PositionOnly
                } else {
                    KeyMode::Mixed
                };
                let e = events(&self.pressed.key(classify(&ev, mode)));
                self.inj.send(&e);
            }
            ClientMsg::Text { s } => self.inj.send(&events(&[Inject::Text(s)])),
            ClientMsg::Blur => {
                let e = events(&self.pressed.release_all());
                self.inj.send(&e);
            }
            ClientMsg::Monitor { id } => {
                let _ = self.ctl.send(Ctl::Select(id));
            }
            // atendidos na conexão (precisam do estado)
            ClientMsg::FileGet { .. }
            | ClientMsg::FilesCopy { .. }
            | ClientMsg::Audio { .. }
            | ClientMsg::Scale { .. } => {}
            ClientMsg::Stats { on } => {
                self.stats_on.store(on, Ordering::Relaxed);
                let _ = self.ctl.send(Ctl::Stats(on));
            }
            ClientMsg::Keyframe => {
                let _ = self.ctl.send(Ctl::Keyframe);
            }
            ClientMsg::Action {
                a: ActionKind::Lock,
            } => {
                let e = events(&self.pressed.release_all());
                self.inj.send(&e);
                self.inj.lock();
            }
            // Ctrl+Alt+Del: Tarefa 16 (com o serviço)
            ClientMsg::Action {
                a: ActionKind::CtrlAltDel,
            } => {}
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        let e = events(&self.pressed.release_all());
        self.inj.send(&e);
        let _ = self.ctl.send(Ctl::Stop);
    }
}

async fn put(sink: &mut SplitSink<WebSocket, Message>, m: Message) -> bool {
    matches!(
        tokio::time::timeout(SEND_TIMEOUT, sink.send(m)).await,
        Ok(Ok(()))
    )
}

/// A escrita: os lotes da thread de vídeo (um por vez) e as respostas pequenas.
// cada argumento é um canal ou um contador partilhado com a conexão; juntar num tipo só
// esconderia de onde vem cada um
#[allow(clippy::too_many_arguments)]
async fn write_loop(
    mut sink: SplitSink<WebSocket, Message>,
    mut batches: mpsc::Receiver<Batch>,
    mut small: mpsc::Receiver<Message>,
    ctl: std::sync::mpsc::Sender<Ctl>,
    stats: Arc<Stats>,
    files: mpsc::Sender<FileEvent>,
    audio: Arc<crate::pipeline::AudioQueue>,
    stats_on: Arc<std::sync::atomic::AtomicBool>,
    traffic: Arc<Traffic>,
) {
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + PING_EVERY, PING_EVERY);
    // janela "Estatísticas": atraso no desktop (captura → escrito aqui) e arquivos, por segundo
    let second = Duration::from_secs(1);
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + second, second);
    let mut desk = remdesk_host_core::stats::Spread::default();
    let mut up0 = traffic.up.load(Ordering::Relaxed);
    let mut down0 = traffic.down.load(Ordering::Relaxed);
    let mut video_on = true;
    loop {
        tokio::select! {
            biased;
            m = small.recv() => {
                let Some(m) = m else { return };
                let close = matches!(m, Message::Close(_));
                if !put(&mut sink, m).await || close {
                    return;
                }
            }
            // o som vai antes do vídeo: um quadro grande não pode cortar o som
            _ = audio.wait() => {
                for f in audio.take() {
                    if !put(&mut sink, Message::Binary(f.into())).await {
                        return;
                    }
                }
            }
            b = batches.recv(), if video_on => match b {
                // a thread de vídeo não começou ou parou: segue só com o mouse e o teclado
                None => video_on = false,
                Some(b) => {
                    for item in b.items {
                        let video_capture = match &item {
                            Out::Binary(v) if v.len() >= 10 && v[0] == 1 => {
                                Some(u64::from_le_bytes(v[2..10].try_into().unwrap_or_default()))
                            }
                            _ => None,
                        };
                        let m = match item {
                            Out::Text(t) => Message::Text(t.into()),
                            Out::Binary(v) => Message::Binary(v.into()),
                            // a conexão confere os arquivos com a conta do dono e manda a oferta
                            Out::Files(p) => {
                                let _ = files.try_send(FileEvent::Copied(p));
                                continue;
                            }
                            Out::ClipProbe => {
                                let _ = files.try_send(FileEvent::Probe);
                                continue;
                            }
                            Out::Refine { seq, capture_us, rgba } => {
                                let png = tokio::task::spawn_blocking(move || refine_png(&rgba)).await;
                                match png {
                                    // uma imagem nova chegou enquanto o PNG era feito: não vale mais
                                    Ok(Ok(p)) if stats.seq.load(Ordering::Relaxed) == seq => {
                                        Message::Binary(proto::refine_frame(capture_us, &p).into())
                                    }
                                    _ => continue,
                                }
                            }
                        };
                        if !put(&mut sink, m).await {
                            return;
                        }
                        if let Some(c) = video_capture {
                            if stats_on.load(Ordering::Relaxed) {
                                desk.add(now_us().saturating_sub(c));
                            }
                        }
                    }
                    let _ = ctl.send(Ctl::Drained { at: Instant::now() });
                }
            },
            _ = ping.tick() => {
                if !put(&mut sink, Message::Ping(Default::default())).await {
                    return;
                }
            }
            _ = tick.tick() => {
                let (up, down) = (traffic.up.load(Ordering::Relaxed), traffic.down.load(Ordering::Relaxed));
                let d = desk.take();
                if stats_on.load(Ordering::Relaxed) {
                    let m = server_text(&ServerMsg::LinkStats {
                        desk_avg_ms: d.avg_ms(),
                        desk_max_ms: d.max_ms(),
                        up_bytes: up.saturating_sub(up0),
                        down_bytes: down.saturating_sub(down0),
                    });
                    if !put(&mut sink, m).await {
                        return;
                    }
                }
                (up0, down0) = (up, down);
            }
        }
    }
}

async fn work(st: AppState, conn: ConnId, socket: WebSocket, peer: SocketAddr, token: String) {
    let addr = peer.ip().to_canonical().to_string();
    st.log(AccessEvent::Connect {
        ts: unix_secs(),
        addr: addr.clone(),
    });
    let desk = st.0.desk.clone();
    let session = desk.start();
    let (small_tx, small_rx) = mpsc::channel::<Message>(8);
    let (files_tx, mut files_rx) = mpsc::channel::<FileEvent>(4);
    let audio_q = Arc::new(crate::pipeline::AudioQueue::default());
    let (sink, mut stream) = socket.split();
    let stats_on = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut writer = tokio::spawn(write_loop(
        sink,
        session.batches,
        small_rx,
        session.ctl.clone(),
        session.stats.clone(),
        files_tx,
        audio_q.clone(),
        stats_on.clone(),
        st.0.traffic.clone(),
    ));
    let mut c = Conn {
        pressed: Pressed::new(),
        inj: desk.injector(),
        ctl: session.ctl,
        _awake: desk.awake(),
        audio: None,
        stats_on,
    };
    let view = session.view;
    *lock(&st.0.view) = Some(view.clone());
    let quiet = Duration::from_millis(st.0.quiet_ms.load(Ordering::Relaxed));
    let mut current = st.0.current.subscribe();
    let mut scale = st.0.scale.status();
    scale.mark_changed(); // o estado de agora vai logo na abertura
    loop {
        if *current.borrow_and_update() != Some(conn) {
            // larga a captura já, para a conexão nova conseguir abrir a dela
            let _ = c.ctl.send(Ctl::Stop);
            let _ = small_tx.try_send(server_text(&ServerMsg::TakenOver));
            let _ = small_tx.try_send(Message::Close(None));
            let _ = tokio::time::timeout(Duration::from_secs(1), &mut writer).await;
            break;
        }
        tokio::select! {
            changed = current.changed() => {
                if changed.is_err() {
                    break;
                }
            }
            _ = &mut writer => break,
            Ok(()) = scale.changed() => {
                let s = *scale.borrow_and_update();
                let _ = small_tx.try_send(server_text(&ServerMsg::ScaleState {
                    pct: s.pct,
                    failed: s.failed,
                }));
            }
            Some(ev) = files_rx.recv() => {
                // fora do laço: um disco lento (pasta de rede) não trava o mouse e o teclado
                let (st2, small2, view2) = (st.clone(), small_tx.clone(), view.clone());
                tokio::spawn(async move {
                    let _turn = st2.0.probe_turn.lock().await;
                    let paths = match ev {
                        FileEvent::Copied(p) => p,
                        FileEvent::Probe => {
                            if lock(&view2).secure {
                                return;
                            }
                            let files = st2.0.files.clone();
                            let got = tokio::task::spawn_blocking(move || files.copied_files())
                                .await;
                            let p = match got {
                                Ok(Ok(Some(p))) => p,
                                Ok(Ok(None)) => return,
                                Ok(Err(e)) => {
                                    crate::log(&format!("arquivos: o leitor não leu: {e:?}"));
                                    return;
                                }
                                Err(_) => return,
                            };
                            let names: Vec<String> =
                                p.iter().map(|x| x.to_string_lossy().into_owned()).collect();
                            if !lock(&st2.0.clip_echo).desktop_files_changed(&names) {
                                return; // os que acabaram de vir da página
                            }
                            p
                        }
                    };
                    let files = st2.0.files.clone();
                    let entries = tokio::task::spawn_blocking(move || files.stat(&paths))
                        .await
                        .unwrap_or_default();
                    if entries.is_empty() {
                        return;
                    }
                    let o = lock(&st2.0.offers).offer(entries);
                    let _ = small2
                        .send(server_text(&ServerMsg::FileOffer {
                            files: o.files,
                            dirs: o.dirs,
                            too_big: o.too_big,
                        }))
                        .await;
                });
            }
            r = tokio::time::timeout(quiet, stream.next()) => match r {
                Err(_) => break,
                Ok(Some(Ok(Message::Text(t)))) => match parse_client(t.as_str()) {
                    Ok(ClientMsg::FileGet { id }) => {
                        let secure = lock(&view).secure;
                        let (st2, small2, token2) = (st.clone(), small_tx.clone(), token.clone());
                        tokio::spawn(async move {
                            let m = file_get(&st2, id, &token2, secure).await;
                            let _ = small2.send(server_text(&m)).await;
                        });
                    }
                    Ok(ClientMsg::FilesCopy { ids }) => {
                        let paths = st.upload_paths(&ids);
                        let copied = !paths.is_empty() && !lock(&view).secure;
                        if copied {
                            // a imagem é lida aqui, com a conta do dono: o ajudante (conta do
                            // sistema) nunca abre arquivo. É o arquivo local que acabou de chegar.
                            let png = png_of(&st, &paths).await;
                            let names: Vec<String> = paths
                                .iter()
                                .map(|x| x.to_string_lossy().into_owned())
                                .collect();
                            lock(&st.0.clip_echo).from_page_files(&names);
                            c.inj.set_clipboard_files(paths, png);
                        }
                        let _ = small_tx.try_send(server_text(&ServerMsg::FilesCopied { copied }));
                    }
                    Ok(ClientMsg::Scale { dpr, touch, on, w }) => {
                        let t = remdesk_host_core::scale::target_pct(dpr, touch, on)
                            .map(|pct| remdesk_host_core::scale::Ask { pct, min_w: w });
                        st.0.scale.with_want(|w| w.request(t, Instant::now()));
                    }
                    Ok(ClientMsg::Audio { on }) => {
                        if !on {
                            c.audio = None;
                        } else if c.audio.is_none() {
                            c.audio = desk.audio(audio_q.clone());
                        }
                    }
                    Ok(m) => c.handle(m, &view, &small_tx),
                    Err(ProtoError::Malformed) => {}
                    Err(ProtoError::TooBig) => break,
                },
                // a área de transferência do aparelho; grande demais ou fora do formato é
                // ignorado (o dono pode ter copiado algo enorme por engano)
                Ok(Some(Ok(Message::Binary(b)))) => {
                    if let Ok(proto::ClientBin::Clip(t)) = proto::parse_client_binary(&b) {
                        c.inj.set_clipboard(t);
                    }
                }
                Ok(Some(Ok(Message::Close(_)))) | Ok(Some(Err(_))) | Ok(None) => break,
                // a resposta ao Ping e outras: só contam como "a página está viva"
                Ok(Some(Ok(_))) => {}
            },
        }
    }
    writer.abort();
    {
        let mut v = lock(&st.0.view);
        if v.as_ref().is_some_and(|x| Arc::ptr_eq(x, &view)) {
            *v = None;
        }
    }
    drop(c);
    conn_gone(&st, conn);
    st.log(AccessEvent::Disconnect {
        ts: unix_secs(),
        addr,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inject::Ev;
    use crate::pipeline::fake::FakeDesk;
    use crate::scalekeeper::fake::FakeOps;
    use crate::scalekeeper::ScaleKeeper;
    use crate::tailscale::Tailnet;
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::{Request, StatusCode};
    use remdesk_host_core::config::HostConfig;
    use remdesk_host_core::identity::WhoIs;
    use std::collections::HashMap;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use tower::ServiceExt;

    const NAME: &str = "pc.example.ts.net";
    const ORIGIN: &str = "https://pc.example.ts.net";
    const OWNER: &str = "dono@example.com";
    const PW: &str = "senha-de-teste-123";

    struct FakeTailnet {
        peers: HashMap<IpAddr, WhoIs>,
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }

    #[async_trait::async_trait]
    impl Tailnet for FakeTailnet {
        async fn own_v4(&self) -> Option<Ipv4Addr> {
            Some(Ipv4Addr::new(100, 64, 0, 1))
        }
        async fn own_addrs(&self) -> Vec<IpAddr> {
            vec![ip(1)]
        }
        async fn whois(&self, peer: SocketAddr) -> Option<WhoIs> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            // como o tailscale.exe de verdade, a resposta demora um pouco
            tokio::time::sleep(Duration::from_millis(20)).await;
            self.peers.get(&peer.ip()).cloned()
        }
        async fn fetch_cert(&self, _: &str, _: &Path, _: &Path) -> Result<(), String> {
            Err("falso".into())
        }
    }

    fn ip(n: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, n))
    }

    fn loopback() -> IpAddr {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    }

    fn who(id: &str, login: &str, tagged: bool) -> WhoIs {
        WhoIs {
            stable_id: id.into(),
            node_name: format!("{id}.example.ts.net"),
            login: login.into(),
            tagged,
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("remdesk-host-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn setup_with(tag: &str, password: Option<&str>, dev: bool, site: Option<Site>) -> AppState {
        setup_desk(tag, password, dev, site, None)
    }

    fn setup_desk(
        tag: &str,
        password: Option<&str>,
        dev: bool,
        site: Option<Site>,
        desk: Option<Arc<FakeDesk>>,
    ) -> AppState {
        setup_files(tag, password, dev, site, desk, None)
    }

    fn setup_files(
        tag: &str,
        password: Option<&str>,
        dev: bool,
        site: Option<Site>,
        desk: Option<Arc<FakeDesk>>,
        files: Option<Arc<dyn crate::userfiles::UserFiles>>,
    ) -> AppState {
        setup_all(tag, password, dev, site, desk, files, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn setup_all(
        tag: &str,
        password: Option<&str>,
        dev: bool,
        site: Option<Site>,
        desk: Option<Arc<FakeDesk>>,
        files: Option<Arc<dyn crate::userfiles::UserFiles>>,
        scale: Option<Arc<FakeOps>>,
    ) -> AppState {
        let dir = temp_dir(tag);
        if let Some(p) = password {
            let hash = remdesk_host_core::password::hash_password(p).unwrap();
            std::fs::write(dir.join(PASSWORD_FILE), hash).unwrap();
        }
        let mut peers = HashMap::new();
        peers.insert(ip(7), who("n7", OWNER, false));
        peers.insert(ip(8), who("n8", "DONO@example.com", false));
        peers.insert(ip(9), who("n9", "outro@example.com", false));
        peers.insert(ip(10), who("n10", OWNER, true));
        // o próprio desktop: o whois dele responde, e mesmo assim tem de ser recusado
        peers.insert(ip(1), who("n1", OWNER, false));
        let cfg = HostConfig::from_json(&format!(
            r#"{{"name":"{NAME}","owner_login":"{OWNER}","dev_loopback":{dev}}}"#
        ))
        .unwrap();
        let site = site.unwrap_or_else(|| Site::for_config(&cfg, dev));
        let desk = desk.unwrap_or_else(|| Arc::new(FakeDesk::new(10)));
        let files = files
            .unwrap_or_else(|| Arc::new(crate::userfiles::DiskFiles::with_root(dir.join("dl"))));
        let ops = scale.unwrap_or_else(|| FakeOps::new(&dir));
        let keeper = ScaleKeeper::new(ops, &dir);
        keeper.spawn();
        AppState::new(
            cfg,
            Arc::new(FakeTailnet {
                peers,
                calls: Arc::default(),
            }),
            dir,
            vec![ip(1)],
            dev,
            site,
            desk,
            files,
            keeper,
        )
    }

    fn setup(tag: &str, password: Option<&str>) -> AppState {
        setup_with(tag, password, false, None)
    }

    fn req(
        method: &str,
        path: &str,
        peer: IpAddr,
        host: &str,
        origin: Option<&str>,
        body: Option<String>,
    ) -> Request<Body> {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host);
        if let Some(o) = origin {
            b = b.header("origin", o);
        }
        let mut r = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j)),
            None => b.body(Body::empty()),
        }
        .unwrap();
        r.extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(peer, 50000)));
        r
    }

    async fn send(st: &AppState, r: Request<Body>) -> (StatusCode, serde_json::Value) {
        let resp = router(st.clone()).oneshot(r).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    fn get(path: &str, peer: IpAddr) -> Request<Body> {
        req("GET", path, peer, NAME, None, None)
    }

    fn login_req(peer: IpAddr, pw: &str) -> Request<Body> {
        let body = serde_json::json!({ "password": pw }).to_string();
        req("POST", "/api/login", peer, NAME, Some(ORIGIN), Some(body))
    }

    fn session_req(peer: IpAddr, protocols: Option<&str>) -> Request<Body> {
        let mut r = req("GET", "/api/session", peer, NAME, Some(ORIGIN), None);
        if let Some(p) = protocols {
            r.headers_mut()
                .insert("sec-websocket-protocol", p.parse().unwrap());
        }
        r
    }

    fn access_log(st: &AppState) -> String {
        std::fs::read_to_string(st.data_dir().join(ACCESS_LOG)).unwrap_or_default()
    }

    #[tokio::test]
    async fn quem_nao_e_admitido_recebe_403_em_qualquer_caminho() {
        let st = setup("recusa", Some(PW));
        // sem whois, de outro login, com tag, o próprio desktop, o loopback fora do modo de desenvolvimento
        for peer in [ip(11), ip(9), ip(10), ip(1), loopback()] {
            for path in ["/", "/api/hello", "/api/session", "/nao-existe"] {
                assert_eq!(
                    send(&st, get(path, peer)).await.0,
                    StatusCode::FORBIDDEN,
                    "{peer} {path}"
                );
            }
            assert_eq!(
                send(&st, login_req(peer, PW)).await.0,
                StatusCode::FORBIDDEN,
                "{peer}"
            );
        }
        // o dono, de outro aparelho, entra (login comparado sem diferenciar maiúsculas)
        assert_eq!(send(&st, get("/", ip(7))).await.0, StatusCode::OK);
        assert_eq!(send(&st, get("/", ip(8))).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn host_errado_ou_pedido_sem_origin_igual_da_403() {
        let st = setup("host", Some(PW));
        for host in [
            "100.64.0.1",
            "outro.example.ts.net",
            "pc.example.ts.net:8443",
            "",
        ] {
            let r = req("GET", "/", ip(7), host, None, None);
            assert_eq!(send(&st, r).await.0, StatusCode::FORBIDDEN, "{host}");
        }
        let r = req("GET", "/", ip(7), "pc.example.ts.net:443", None, None);
        assert_eq!(send(&st, r).await.0, StatusCode::OK);
        let body = || Some(serde_json::json!({ "password": PW }).to_string());
        for origin in [
            None,
            Some("https://mal.example"),
            Some("null"),
            Some("https://pc.example.ts.net:8443"),
        ] {
            let r = req("POST", "/api/login", ip(7), NAME, origin, body());
            assert_eq!(send(&st, r).await.0, StatusCode::FORBIDDEN, "{origin:?}");
        }
        // a abertura do WebSocket também exige o Origin
        let r = req("GET", "/api/session", ip(7), NAME, None, None);
        assert_eq!(send(&st, r).await.0, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn senha_errada_da_401_e_fica_no_registro() {
        let st = setup("errada", Some(PW));
        let (status, body) = send(&st, login_req(ip(7), "nao-e-essa-senha")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "Senha incorreta.");
        assert!(access_log(&st).contains(r#""ev":"wrong_password""#));
        let (_, hello) = send(&st, get("/api/hello", ip(7))).await;
        assert_eq!(hello["failed_since"], 1);
    }

    #[tokio::test]
    async fn quinta_errada_bloqueia_e_a_senha_certa_nao_passa_no_bloqueio() {
        let st = setup("bloqueio", Some(PW));
        for _ in 0..4 {
            assert_eq!(
                send(&st, login_req(ip(7), "errada-errada")).await.0,
                StatusCode::UNAUTHORIZED
            );
        }
        let (status, body) = send(&st, login_req(ip(7), "errada-errada")).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(body["retry_after_secs"], 60);
        let (status, body) = send(&st, login_req(ip(7), PW)).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(body["error"]
            .as_str()
            .unwrap()
            .starts_with("Muitas tentativas."));
        assert!(access_log(&st).contains(r#""ev":"blocked""#));
        // outro aparelho do dono não fica preso
        assert_eq!(send(&st, login_req(ip(8), PW)).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn sem_senha_ou_arquivo_estragado_da_503_e_nunca_200() {
        let st = setup("semsenha", None);
        for _ in 0..6 {
            let (status, body) = send(&st, login_req(ip(7), PW)).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(
                body["error"],
                "A senha do RemDesk ainda não foi definida neste desktop."
            );
        }
        std::fs::write(st.data_dir().join(PASSWORD_FILE), "isto não é um resumo").unwrap();
        let (status, body) = send(&st, login_req(ip(7), PW)).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        let msg = body["error"].as_str().unwrap();
        assert!(
            !msg.is_empty() && msg != "A senha do RemDesk ainda não foi definida neste desktop."
        );
        assert!(!access_log(&st).contains("wrong_password"));
    }

    #[tokio::test]
    async fn varias_conexoes_do_mesmo_aparelho_perguntam_ao_tailscale_uma_vez() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut peers = HashMap::new();
        peers.insert(ip(7), who("n7", OWNER, false));
        let cfg = HostConfig::from_json(&format!(r#"{{"name":"{NAME}","owner_login":"{OWNER}"}}"#))
            .unwrap();
        let st = AppState::new(
            cfg.clone(),
            Arc::new(FakeTailnet {
                peers,
                calls: calls.clone(),
            }),
            temp_dir("whois-uma-vez"),
            vec![ip(1)],
            false,
            Site::for_config(&cfg, false),
            Arc::new(FakeDesk::new(10)),
            Arc::new(crate::userfiles::DiskFiles::with_root(temp_dir(
                "whois-uma-vez-dl",
            ))),
            ScaleKeeper::new(
                FakeOps::new(&temp_dir("whois-uma-vez-escala")),
                &temp_dir("whois-uma-vez-escala"),
            ),
        );
        let peer = SocketAddr::new(ip(7), 50000);
        let tries: Vec<_> = (0..10)
            .map(|_| {
                let st = st.clone();
                tokio::spawn(async move { st.admit(peer).await.is_ok() })
            })
            .collect();
        for t in tries {
            assert!(t.await.unwrap());
        }
        assert!(st.admit(peer).await.is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 1, "um tailscale.exe só");
    }

    #[tokio::test]
    async fn registro_de_acessos_nao_cresce_sem_limite_e_lembra_o_ultimo_acesso() {
        let st = setup("registro-grande", Some(PW));
        let log = st.data_dir().join(ACCESS_LOG);
        let connect = accesslog::line(&AccessEvent::Connect {
            ts: 1234,
            addr: "100.64.0.7".into(),
        }) + "\n";
        // um registro antigo de mais de 1 MB, com um acesso no fim
        let filler = "x".repeat(200) + "\n";
        std::fs::write(&log, filler.repeat(6000) + &connect).unwrap();
        // uma senha errada é anotada num registro novo, e o antigo vira acessos.1.log
        send(&st, login_req(ip(7), "errada-errada")).await;
        let size = std::fs::metadata(&log).unwrap().len();
        assert!(size < 10_000, "o registro tem {size} bytes");
        assert!(st.data_dir().join("acessos.1.log").exists());
        // a tela de senha continua sabendo do último acesso e do erro depois dele
        let (_, h) = send(&st, get("/api/hello", ip(7))).await;
        assert_eq!(h["last_access"], 1234);
        assert_eq!(h["failed_since"], 1);
    }

    fn check_req(peer: IpAddr, token: &str) -> Request<Body> {
        let body = serde_json::json!({ "token": token }).to_string();
        req(
            "POST",
            "/api/session/check",
            peer,
            NAME,
            Some(ORIGIN),
            Some(body),
        )
    }

    #[tokio::test]
    async fn pagina_pergunta_se_o_codigo_ainda_vale() {
        // só "não vale mais" manda a página de volta para a senha; uma recusa passageira não
        let st = setup("confere", Some(PW));
        let (_, body) = send(&st, login_req(ip(7), PW)).await;
        let token = body["token"].as_str().unwrap().to_string();
        assert_eq!(
            send(&st, check_req(ip(7), &token)).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            send(&st, check_req(ip(7), "00ff")).await.0,
            StatusCode::UNAUTHORIZED
        );
        // de outro aparelho, o código não vale
        assert_eq!(
            send(&st, check_req(ip(8), &token)).await.0,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn senha_certa_abre_a_sessao_e_o_codigo_vale_so_para_o_aparelho() {
        let st = setup("sessao", Some(PW));
        let (status, body) = send(&st, login_req(ip(7), PW)).await;
        assert_eq!(status, StatusCode::OK);
        let token = body["token"].as_str().unwrap().to_string();
        assert_eq!(token.len(), 64);
        assert!(token.chars().all(|c| c.is_ascii_hexdigit()));
        let with = |t: &str| format!("remdesk, t.{t}");
        assert_eq!(
            send(&st, session_req(ip(7), None)).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(&st, session_req(ip(7), Some("remdesk"))).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(&st, session_req(ip(7), Some(&with("00ff")))).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(&st, session_req(ip(8), Some(&with(&token)))).await.0,
            StatusCode::UNAUTHORIZED
        );
        // um segundo login derruba o primeiro: o código antigo deixa de valer
        let (_, body2) = send(&st, login_req(ip(7), PW)).await;
        let token2 = body2["token"].as_str().unwrap().to_string();
        assert_ne!(token, token2);
        assert_eq!(
            send(&st, session_req(ip(7), Some(&with(&token)))).await.0,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn pagina_sai_com_os_cabecalhos_de_protecao() {
        let st = setup("pagina", Some(PW));
        let resp = router(st.clone()).oneshot(get("/", ip(7))).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let h = resp.headers();
        assert_eq!(h["cache-control"], "no-store");
        assert_eq!(h["content-security-policy"], "frame-ancestors 'none'");
        assert_eq!(h["x-frame-options"], "DENY");
        assert!(h["content-type"].to_str().unwrap().starts_with("text/html"));
    }

    #[tokio::test]
    async fn pagina_tem_os_textos_da_secao_7() {
        let st = setup("textos", Some(PW));
        let resp = router(st.clone()).oneshot(get("/", ip(7))).await.unwrap();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22)
            .await
            .unwrap();
        let page = String::from_utf8(bytes.to_vec()).unwrap();
        for t in [
            "RemDesk · ",
            "Senha",
            "Conectar",
            "Último acesso: ",
            " tentativas erradas desde então.",
            "Senha incorreta.",
            "Muitas tentativas. Tente de novo em ",
            "Sem contato com o desktop.",
            "Tela de senha: o teclado é o do desktop.",
            "Print Screen no desktop",
            "Outro aparelho assumiu a conexão.",
            "Monitor ",
            "Ctrl+Alt+Del",
            "Bloquear",
            "Tela cheia",
            "⋯",
            "Tamanho real",
            "Ajustado à janela",
            "Escala do notebook: ligada (",
            "Escala do notebook: desligada",
            "Encerrar sessão",
            "Não foi possível ajustar a escala do desktop.",
            "Ampliar 125%",
            "Ampliar 150%",
            "Estatísticas",
            "Abrir o teclado",
            "Colar no desktop",
            "Copiar do desktop",
            "Mover janela para o outro monitor",
            "Enviar arquivo ao desktop",
            "Solte para enviar ao desktop",
            "Pastas não passam: compacte em .zip antes.",
            "Desbloqueie o desktop para passar arquivos.",
            "copiado no desktop",
            "Baixar",
            "o desktop está bloqueado: não ficou copiado",
            "Texto grande demais para passar: ",
            " (o limite é 1 MB).",
            "O navegador não deixou ler a área de transferência: libere em Permissões do site → Área de transferência.",
            "Nada copiado no desktop desde que a conexão abriu.",
            ">Som</button>",
            "Som: ",
            "O navegador não tocou o som:",
        ] {
            assert!(page.contains(t), "falta na página: {t}");
        }
        // sem nada baixado da internet
        assert!(
            !page.contains("http://") && !page.contains("https://"),
            "a página é toda local"
        );
    }

    #[tokio::test]
    async fn hello_mostra_o_nome_curto_e_o_ultimo_acesso() {
        let st = setup("hello", Some(PW));
        let (status, body) = send(&st, get("/api/hello", ip(7))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["name"], "PC");
        assert_eq!(body["last_access"], serde_json::Value::Null);
        assert_eq!(body["failed_since"], 0);
    }

    #[tokio::test]
    async fn modo_de_desenvolvimento_so_pelo_endereco_local() {
        let st = setup_with("dev", Some(PW), true, None);
        let body = || Some(serde_json::json!({ "password": PW }).to_string());
        let ok = req(
            "POST",
            "/api/login",
            loopback(),
            "127.0.0.1:8770",
            Some("http://127.0.0.1:8770"),
            body(),
        );
        assert_eq!(send(&st, ok).await.0, StatusCode::OK);
        // pelo nome da máquina, não: no modo de desenvolvimento a página é só a do endereço local
        let by_name = req("POST", "/api/login", loopback(), NAME, Some(ORIGIN), body());
        assert_eq!(send(&st, by_name).await.0, StatusCode::FORBIDDEN);
    }

    type Ws = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    /// Programa de verdade em `127.0.0.1`, com o desktop falso, e um login.
    async fn serve_dev(tag: &str, desk: Arc<FakeDesk>) -> (AppState, String, String) {
        serve_dev_files(tag, desk, None).await
    }

    async fn serve_dev_files(
        tag: &str,
        desk: Arc<FakeDesk>,
        files: Option<Arc<dyn crate::userfiles::UserFiles>>,
    ) -> (AppState, String, String) {
        serve_dev_all(tag, desk, files, None).await
    }

    async fn serve_dev_all(
        tag: &str,
        desk: Arc<FakeDesk>,
        files: Option<Arc<dyn crate::userfiles::UserFiles>>,
        scale: Option<Arc<FakeOps>>,
    ) -> (AppState, String, String) {
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = tcp.local_addr().unwrap().port();
        let origin = format!("http://127.0.0.1:{port}");
        let site = Site {
            host: "127.0.0.1".into(),
            port,
            origin: origin.clone(),
        };
        let st = setup_all(tag, Some(PW), true, Some(site), Some(desk), files, scale);
        let app = router(st.clone()).into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });
        (st, format!("127.0.0.1:{port}"), origin)
    }

    async fn login_dev(st: &AppState, host: &str, origin: &str) -> String {
        let body = Some(serde_json::json!({ "password": PW }).to_string());
        let r = req("POST", "/api/login", loopback(), host, Some(origin), body);
        send(st, r).await.1["token"].as_str().unwrap().to_string()
    }

    async fn open_ws(host: &str, origin: &str, token: &str) -> Ws {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut r = format!("ws://{host}/api/session")
            .into_client_request()
            .unwrap();
        r.headers_mut().insert("origin", origin.parse().unwrap());
        r.headers_mut().insert(
            "sec-websocket-protocol",
            format!("remdesk, t.{token}").parse().unwrap(),
        );
        let (ws, resp) = tokio_tungstenite::connect_async(r).await.unwrap();
        assert_eq!(resp.headers()["sec-websocket-protocol"], "remdesk");
        ws
    }

    /// Lê até achar uma mensagem de texto com este `t`.
    async fn wait_text(ws: &mut Ws, t: &str) -> serde_json::Value {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        loop {
            let m = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next())
                .await
                .expect("a tempo")
                .unwrap()
                .unwrap();
            if let Message::Text(s) = m {
                let v: serde_json::Value = serde_json::from_str(&s).unwrap();
                if v["t"] == t {
                    return v;
                }
            }
        }
    }

    #[tokio::test]
    async fn conexao_de_trabalho_abre_responde_e_cai_com_um_novo_login() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let (st, host, origin) = serve_dev("ws", Arc::new(FakeDesk::new(10))).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;

        let hello = wait_text(&mut ws, "hello").await;
        assert_eq!(hello["monitor"], 1);
        wait_text(&mut ws, "video_config").await;
        ws.send(Message::text(r#"{"t":"ping","t0":1.5}"#))
            .await
            .unwrap();
        let pong = wait_text(&mut ws, "pong").await;
        assert_eq!(pong["t0"], 1.5);

        let _ = login_dev(&st, &host, &origin).await;
        let mut taken_over = false;
        while let Some(Ok(m)) = ws.next().await {
            if let Message::Text(t) = m {
                taken_over |= t.as_str() == r#"{"t":"taken_over"}"#;
            }
        }
        assert!(taken_over);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let log = access_log(&st);
        assert!(
            log.contains(r#""ev":"connect""#) && log.contains(r#""ev":"disconnect""#),
            "{log}"
        );
    }

    #[tokio::test]
    async fn tecla_apertada_e_solta_quando_a_conexao_cai() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("solta", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let key = r#"{"t":"key","code":"ControlLeft","key":"Control","down":true,"ctrl":true,"alt":false,"meta":false,"altgr":false}"#;
        ws.send(Message::text(key)).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        drop(ws); // a conexão cai sem aviso
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let evs = desk.events.lock().unwrap().clone();
        let ctrl = |up| Ev::Key {
            code: 0x1D,
            extended: false,
            up,
        };
        assert_eq!(
            evs,
            vec![ctrl(false), ctrl(true)],
            "apertou e soltou o Ctrl"
        );
    }

    #[tokio::test]
    async fn na_tela_segura_a_letra_vai_pela_posicao() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        *desk.desktop.lock().unwrap() = Some("Winlogon".into());
        let (st, host, origin) = serve_dev("segura", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        let hello = wait_text(&mut ws, "hello").await;
        assert_eq!(hello["screen"], "secure");
        assert_eq!(hello["position_only"], true);
        let key = r#"{"t":"key","code":"KeyA","key":"a","down":true,"ctrl":false,"alt":false,"meta":false,"altgr":false}"#;
        ws.send(Message::text(key)).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let evs = desk.events.lock().unwrap().clone();
        assert_eq!(
            evs,
            vec![Ev::Key {
                code: 0x1E,
                extended: false,
                up: false
            }],
            "a letra foi como tecla (posição), não como texto"
        );
    }

    #[tokio::test]
    async fn abertura_que_falha_nao_deixa_a_sessao_presa() {
        use tokio::io::AsyncWriteExt;
        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("abertura-falha", desk).await;
        let token = login_dev(&st, &host, &origin).await;
        for _ in 0..5 {
            // a página manda o pedido de abertura e a conexão cai na hora
            let mut tcp = tokio::net::TcpStream::connect(&host).await.unwrap();
            let req = format!(
                "GET /api/session HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\n\
                 Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
                 Sec-WebSocket-Protocol: remdesk, t.{token}\r\n\r\n"
            );
            tcp.write_all(req.as_bytes()).await.unwrap();
            drop(tcp);
        }
        // sem conexão aberta, a sessão fica solta e volta a contar o prazo de 5 minutos
        let mut solta = false;
        for _ in 0..40 {
            if lock(&st.0.sessions).current().is_none() {
                solta = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(solta, "a sessão ficou presa a uma conexão que não existe");
    }

    #[tokio::test]
    async fn clique_para_outro_monitor_e_descartado() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("monitor-errado", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        // a página ainda mostra o monitor 7, que sumiu; o desktop já mostra o 1
        for m in [
            r#"{"t":"mouse_move","x":100,"y":100,"m":7}"#,
            r#"{"t":"mouse_button","b":"left","down":true,"m":7}"#,
            r#"{"t":"mouse_button","b":"left","down":false,"m":7}"#,
        ] {
            ws.send(Message::text(m)).await.unwrap();
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(
            desk.events.lock().unwrap().is_empty(),
            "nada pode chegar ao desktop"
        );
        // no monitor certo, chega
        ws.send(Message::text(r#"{"t":"mouse_move","x":100,"y":100,"m":1}"#))
            .await
            .unwrap();
        ws.send(Message::text(
            r#"{"t":"mouse_button","b":"left","down":true,"m":1}"#,
        ))
        .await
        .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(desk.events.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn texto_colado_chega_antes_do_ctrl_v() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("colar", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        ws.send(Message::Binary(proto::clip_frame("ação\nlinha 2").into()))
            .await
            .unwrap();
        for k in [
            r#"{"t":"key","code":"ControlLeft","key":"Control","down":true,"ctrl":true,"alt":false,"meta":false,"altgr":false}"#,
            r#"{"t":"key","code":"KeyV","key":"v","down":true,"ctrl":true,"alt":false,"meta":false,"altgr":false}"#,
        ] {
            ws.send(Message::text(k)).await.unwrap();
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let clips = desk.clips.lock().unwrap().clone();
        assert_eq!(clips, vec![(0, "ação\nlinha 2".to_string())]);
        assert_eq!(
            desk.events.lock().unwrap().len(),
            2,
            "Ctrl e V chegaram depois"
        );
    }

    fn files_root(st: &AppState) -> PathBuf {
        st.data_dir().join("dl").join(crate::userfiles::FOLDER)
    }

    fn upload_req(
        host: &str,
        origin: Option<&str>,
        peer: IpAddr,
        token: &str,
        name: &str,
        body: Body,
    ) -> Request<Body> {
        let mut r = req("POST", "/api/files", peer, host, origin, None);
        *r.body_mut() = body;
        let h = r.headers_mut();
        h.insert("x-remdesk-token", token.parse().unwrap());
        h.insert("x-remdesk-name", name.parse().unwrap());
        r
    }

    async fn login_owner(st: &AppState) -> String {
        send(st, login_req(ip(7), PW)).await.1["token"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// Um corpo que chega aos pedaços, mandados pelo teste.
    fn chunked() -> (
        tokio::sync::mpsc::Sender<Result<Vec<u8>, std::io::Error>>,
        Body,
    ) {
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<Vec<u8>, std::io::Error>>(4);
        let stream = futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        });
        (tx, Body::from_stream(stream))
    }

    fn parts_left(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .map(|d| {
                d.filter(|e| {
                    e.as_ref()
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .ends_with(crate::userfiles::PART)
                })
                .count()
            })
            .unwrap_or(0)
    }

    #[tokio::test]
    async fn envio_grava_em_remdesk_com_o_nome_limpo() {
        let st = setup("envio", Some(PW));
        let token = login_owner(&st).await;
        let r = upload_req(
            NAME,
            Some(ORIGIN),
            ip(7),
            &token,
            "a%3Ab.txt",
            Body::from("abc"),
        );
        let (status, v) = send(&st, r).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["name"], "a_b.txt");
        assert_eq!(
            std::fs::read(files_root(&st).join("a_b.txt")).unwrap(),
            b"abc"
        );
    }

    #[tokio::test]
    async fn envio_repetido_ganha_numero() {
        let st = setup("envio-rep", Some(PW));
        let token = login_owner(&st).await;
        for _ in 0..2 {
            let r = upload_req(NAME, Some(ORIGIN), ip(7), &token, "a.txt", Body::from("x"));
            assert_eq!(send(&st, r).await.0, StatusCode::OK);
        }
        assert!(files_root(&st).join("a.txt").exists());
        assert!(files_root(&st).join("a (2).txt").exists());
    }

    #[tokio::test]
    async fn envio_sem_sessao_valida_e_401() {
        let st = setup("envio-401", Some(PW));
        login_owner(&st).await;
        let r = upload_req(
            NAME,
            Some(ORIGIN),
            ip(7),
            "errado",
            "a.txt",
            Body::from("x"),
        );
        assert_eq!(send(&st, r).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(parts_left(&files_root(&st)), 0);
    }

    #[tokio::test]
    async fn envio_sem_origin_e_403() {
        let st = setup("envio-403", Some(PW));
        let token = login_owner(&st).await;
        let r = upload_req(NAME, None, ip(7), &token, "a.txt", Body::from("x"));
        assert_eq!(send(&st, r).await.0, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn envio_acima_do_limite_e_413_e_nao_sobra_parte() {
        let st = setup("envio-413", Some(PW));
        let token = login_owner(&st).await;
        // o produto não tem limite; o teste põe um pequeno para provar o corte
        st.set_max_file(5);
        // o tamanho declarado já passa: recusa sem ler
        let mut r = upload_req(NAME, Some(ORIGIN), ip(7), &token, "g.zip", Body::empty());
        r.headers_mut()
            .insert("content-length", "6".parse().unwrap());
        assert_eq!(send(&st, r).await.0, StatusCode::PAYLOAD_TOO_LARGE);
        // sem tamanho declarado, o corpo passa do limite no meio
        let (tx, body) = chunked();
        tx.send(Ok(b"1234".to_vec())).await.unwrap();
        tx.send(Ok(b"5678".to_vec())).await.unwrap();
        drop(tx);
        let r = upload_req(NAME, Some(ORIGIN), ip(7), &token, "g.zip", body);
        assert_eq!(send(&st, r).await.0, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(parts_left(&files_root(&st)), 0);
        assert!(!files_root(&st).join("g.zip").exists());
    }

    #[tokio::test]
    async fn envio_interrompido_nao_deixa_parte() {
        let st = setup("envio-cai", Some(PW));
        let token = login_owner(&st).await;
        let (tx, body) = chunked();
        tx.send(Ok(b"123".to_vec())).await.unwrap();
        tx.send(Err(std::io::Error::other("a aba fechou")))
            .await
            .unwrap();
        drop(tx);
        let r = upload_req(NAME, Some(ORIGIN), ip(7), &token, "c.txt", body);
        assert_ne!(send(&st, r).await.0, StatusCode::OK);
        assert_eq!(parts_left(&files_root(&st)), 0);
        assert!(!files_root(&st).join("c.txt").exists());
    }

    #[tokio::test]
    async fn outro_aparelho_assume_e_o_envio_para() {
        let st = setup("envio-assume", Some(PW));
        let token = login_owner(&st).await;
        let (tx, body) = chunked();
        let r = upload_req(NAME, Some(ORIGIN), ip(7), &token, "d.txt", body);
        let st2 = st.clone();
        let task = tokio::spawn(async move { send(&st2, r).await.0 });
        tx.send(Ok(b"123".to_vec())).await.unwrap();
        // espera o provisório existir
        for _ in 0..100 {
            if parts_left(&files_root(&st)) == 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(parts_left(&files_root(&st)), 1);
        // outro aparelho do dono entra
        assert_eq!(send(&st, login_req(ip(8), PW)).await.0, StatusCode::OK);
        tx.send(Ok(b"456".to_vec())).await.unwrap();
        drop(tx);
        assert_eq!(task.await.unwrap(), StatusCode::CONFLICT);
        assert_eq!(parts_left(&files_root(&st)), 0);
        assert!(!files_root(&st).join("d.txt").exists());
    }

    #[tokio::test]
    async fn files_copy_poe_na_area_de_transferencia() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("copia-arq", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let r = upload_req(
            &host,
            Some(&origin),
            loopback(),
            &token,
            "p.png",
            Body::from("png"),
        );
        let (status, v) = send(&st, r).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        let id = v["id"].as_u64().unwrap();
        ws.send(Message::text(format!(
            r#"{{"t":"files_copy","ids":[{id},999]}}"#
        )))
        .await
        .unwrap();
        let m = wait_text(&mut ws, "files_copied").await;
        assert_eq!(m["copied"], true);
        let got = desk.files.lock().unwrap().clone();
        // "png" não é uma imagem PNG de verdade: vai só como arquivo
        assert_eq!(got, vec![(vec![files_root(&st).join("p.png")], None)]);
    }

    const PNG_SIG: &[u8] = b"\x89PNG\r\n\x1a\nresto";

    #[tokio::test]
    async fn files_copy_de_png_leva_a_imagem_lida_pelo_servico() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("copia-png", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let r = upload_req(
            &host,
            Some(&origin),
            loopback(),
            &token,
            "tela.png",
            Body::from(PNG_SIG),
        );
        let id = send(&st, r).await.1["id"].as_u64().unwrap();
        ws.send(Message::text(format!(
            r#"{{"t":"files_copy","ids":[{id}]}}"#
        )))
        .await
        .unwrap();
        assert_eq!(wait_text(&mut ws, "files_copied").await["copied"], true);
        let got = desk.files.lock().unwrap().clone();
        assert_eq!(
            got,
            vec![(
                vec![files_root(&st).join("tela.png")],
                Some(PNG_SIG.to_vec())
            )]
        );
    }

    #[tokio::test]
    async fn envio_parado_e_cortado_quando_outro_aparelho_assume() {
        let st = setup("envio-parado-assume", Some(PW));
        let token = login_owner(&st).await;
        let (tx, body) = chunked();
        let r = upload_req(NAME, Some(ORIGIN), ip(7), &token, "e.txt", body);
        let st2 = st.clone();
        let task = tokio::spawn(async move { send(&st2, r).await.0 });
        tx.send(Ok(b"123".to_vec())).await.unwrap();
        for _ in 0..100 {
            if parts_left(&files_root(&st)) == 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(send(&st, login_req(ip(8), PW)).await.0, StatusCode::OK);
        // nenhum pedaço a mais chega: mesmo assim o envio para
        let status = tokio::time::timeout(std::time::Duration::from_secs(3), task)
            .await
            .expect("o envio devia parar sozinho")
            .unwrap();
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(parts_left(&files_root(&st)), 0);
        drop(tx);
    }

    #[tokio::test]
    async fn envio_parado_por_muito_tempo_e_cortado() {
        let st = setup("envio-parado", Some(PW));
        st.set_upload_idle(std::time::Duration::from_millis(300));
        let token = login_owner(&st).await;
        let (tx, body) = chunked();
        tx.send(Ok(b"123".to_vec())).await.unwrap();
        let r = upload_req(NAME, Some(ORIGIN), ip(7), &token, "f.txt", body);
        let status = tokio::time::timeout(std::time::Duration::from_secs(3), send(&st, r))
            .await
            .expect("o envio devia parar sozinho")
            .0;
        assert_eq!(status, StatusCode::REQUEST_TIMEOUT);
        assert_eq!(parts_left(&files_root(&st)), 0);
        drop(tx);
    }

    #[tokio::test]
    async fn file_get_confere_o_arquivo_antes_de_autorizar() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("baixa-confere", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let (a, b) = (st.data_dir().join("m.txt"), st.data_dir().join("n.txt"));
        std::fs::write(&a, b"123").unwrap();
        std::fs::write(&b, b"123").unwrap();
        let (ia, ib) = {
            let mut o = lock(&st.0.offers);
            let r = o.offer(vec![entry_of(&a), entry_of(&b)]);
            (r.files[0].id, r.files[1].id)
        };
        std::fs::write(&a, b"12345").unwrap(); // mudou de tamanho
        std::fs::remove_file(&b).unwrap(); // sumiu
        ws.send(Message::text(format!(r#"{{"t":"file_get","id":{ia}}}"#)))
            .await
            .unwrap();
        let g = wait_text(&mut ws, "file_gone").await;
        assert_eq!(g["id"], ia);
        assert!(g["reason"].as_str().unwrap().contains("mudou"), "{g}");
        ws.send(Message::text(format!(r#"{{"t":"file_get","id":{ib}}}"#)))
            .await
            .unwrap();
        let g = wait_text(&mut ws, "file_gone").await;
        assert!(
            g["reason"].as_str().unwrap().contains("não existe mais"),
            "{g}"
        );
    }

    /// Arquivos cujo `stat` demora (uma pasta de rede lenta).
    struct SlowFiles(crate::userfiles::DiskFiles);

    impl crate::userfiles::UserFiles for SlowFiles {
        fn create_upload(
            &self,
            name: &str,
        ) -> Result<Box<dyn crate::userfiles::UploadSink>, crate::userfiles::FileError> {
            self.0.create_upload(name)
        }
        fn stat(&self, paths: &[PathBuf]) -> Vec<remdesk_host_core::files::Entry> {
            std::thread::sleep(std::time::Duration::from_secs(2));
            self.0.stat(paths)
        }
        fn open_read(
            &self,
            path: &Path,
        ) -> Result<(std::fs::File, u64), crate::userfiles::FileError> {
            self.0.open_read(path)
        }
        fn copied_files(&self) -> Result<Option<Vec<PathBuf>>, crate::userfiles::FileError> {
            Ok(None)
        }
    }

    #[tokio::test]
    async fn oferta_lenta_nao_trava_o_mouse_e_o_teclado() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let clip = crate::pipeline::fake::FakeClip::new(5, None);
        *desk.clip.lock().unwrap() = Some(clip.clone());
        let root = temp_dir("oferta-lenta-dl");
        let slow = Arc::new(SlowFiles(crate::userfiles::DiskFiles::with_root(
            root.clone(),
        )));
        let (st, host, origin) = serve_dev_files("oferta-lenta", desk.clone(), Some(slow)).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let f = root.join("x.csv");
        std::fs::write(&f, b"1").unwrap();
        clip.set_files(6, &[f.to_str().unwrap()]);
        // espera o vídeo pegar a cópia e a conferência começar
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        let t0 = Instant::now();
        ws.send(Message::text(r#"{"t":"ping","t0":7}"#))
            .await
            .unwrap();
        wait_text(&mut ws, "pong").await;
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(1000),
            "o ping esperou a conferência dos arquivos ({:?})",
            t0.elapsed()
        );
        wait_text(&mut ws, "file_offer").await;
        let _ = &st;
    }

    /// Arquivos com uma "área de transferência do dono" falsa, para o leitor.
    struct CopiedFiles(crate::userfiles::DiskFiles, Mutex<Option<Vec<PathBuf>>>);

    impl crate::userfiles::UserFiles for CopiedFiles {
        fn create_upload(
            &self,
            name: &str,
        ) -> Result<Box<dyn crate::userfiles::UploadSink>, crate::userfiles::FileError> {
            self.0.create_upload(name)
        }
        fn stat(&self, paths: &[PathBuf]) -> Vec<remdesk_host_core::files::Entry> {
            self.0.stat(paths)
        }
        fn open_read(
            &self,
            path: &Path,
        ) -> Result<(std::fs::File, u64), crate::userfiles::FileError> {
            self.0.open_read(path)
        }
        fn copied_files(&self) -> Result<Option<Vec<PathBuf>>, crate::userfiles::FileError> {
            Ok(lock(&self.1).clone())
        }
    }

    /// Os `t` das mensagens de texto até chegar uma com este `t` (incluída).
    async fn texts_until(ws: &mut Ws, t: &str) -> Vec<String> {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        let mut seen = Vec::new();
        loop {
            let m = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next())
                .await
                .expect("a tempo")
                .unwrap()
                .unwrap();
            if let Message::Text(s) = m {
                let v: serde_json::Value = serde_json::from_str(&s).unwrap();
                let k = v["t"].as_str().unwrap_or("").to_string();
                seen.push(k.clone());
                if k == t {
                    return seen;
                }
            }
        }
    }

    #[tokio::test]
    async fn aviso_sem_leitura_usa_o_leitor_e_oferece() {
        let desk = Arc::new(FakeDesk::new(10));
        let clip = crate::pipeline::fake::FakeClip::new(5, None);
        *desk.clip.lock().unwrap() = Some(clip.clone());
        let root = temp_dir("leitor-dl");
        let f = root.join("do-explorer.csv");
        std::fs::write(&f, b"abc").unwrap();
        let files = Arc::new(CopiedFiles(
            crate::userfiles::DiskFiles::with_root(root.clone()),
            Mutex::new(Some(vec![f.clone()])),
        ));
        let (st, host, origin) = serve_dev_files("leitor", desk.clone(), Some(files)).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        // o ajudante vê a mudança e não lê nada: o serviço pergunta ao leitor
        clip.set(6, None);
        let offer = wait_text(&mut ws, "file_offer").await;
        assert_eq!(offer["files"][0]["name"], "do-explorer.csv");
        assert_eq!(offer["files"][0]["size"], 3);
    }

    #[tokio::test]
    async fn arquivos_que_vieram_da_pagina_nao_voltam_pelo_leitor() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let clip = crate::pipeline::fake::FakeClip::new(5, None);
        *desk.clip.lock().unwrap() = Some(clip.clone());
        let root = temp_dir("leitor-eco-dl");
        let files = Arc::new(CopiedFiles(
            crate::userfiles::DiskFiles::with_root(root.clone()),
            Mutex::new(None),
        ));
        let f2 = files.clone();
        let (st, host, origin) = serve_dev_files("leitor-eco", desk.clone(), Some(files)).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let r = upload_req(
            &host,
            Some(&origin),
            loopback(),
            &token,
            "e.txt",
            Body::from("e"),
        );
        let id = send(&st, r).await.1["id"].as_u64().unwrap();
        ws.send(Message::text(format!(
            r#"{{"t":"files_copy","ids":[{id}]}}"#
        )))
        .await
        .unwrap();
        wait_text(&mut ws, "files_copied").await;
        let up = root.join(crate::userfiles::FOLDER).join("e.txt");
        *lock(&f2.1) = Some(vec![up]);
        // o ajudante pôs os arquivos e não consegue ler: o leitor vê a mesma lista e não volta
        clip.set(6, None);
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        ws.send(Message::text(r#"{"t":"ping","t0":1}"#))
            .await
            .unwrap();
        let seen = texts_until(&mut ws, "pong").await;
        assert!(!seen.contains(&"file_offer".to_string()), "{seen:?}");
        // o dono copia os mesmos arquivos de novo: agora vale
        clip.set(7, None);
        wait_text(&mut ws, "file_offer").await;
    }

    #[tokio::test]
    async fn file_get_com_tela_de_senha_e_recusado() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        *desk.desktop.lock().unwrap() = Some("Winlogon".into());
        let (st, host, origin) = serve_dev("baixa-senha", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let a = st.data_dir().join("s.txt");
        std::fs::write(&a, b"1").unwrap();
        let id = lock(&st.0.offers).offer(vec![entry_of(&a)]).files[0].id;
        ws.send(Message::text(format!(r#"{{"t":"file_get","id":{id}}}"#)))
            .await
            .unwrap();
        let g = wait_text(&mut ws, "file_gone").await;
        assert!(g["reason"].as_str().unwrap().contains("Desbloqueie"), "{g}");
    }

    #[tokio::test]
    async fn files_copy_na_tela_de_senha_nao_copia() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("copia-senha", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let r = upload_req(
            &host,
            Some(&origin),
            loopback(),
            &token,
            "q.txt",
            Body::from("q"),
        );
        let id = send(&st, r).await.1["id"].as_u64().unwrap();
        ws.close(None).await.unwrap();
        drop(ws);
        // o desktop bloqueou; a página reconecta
        *desk.desktop.lock().unwrap() = Some("Winlogon".into());
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        // com a tela de senha à vista, enviar é recusado
        let r = upload_req(
            &host,
            Some(&origin),
            loopback(),
            &token,
            "r.txt",
            Body::from("r"),
        );
        assert_eq!(send(&st, r).await.0, StatusCode::CONFLICT);
        ws.send(Message::text(format!(
            r#"{{"t":"files_copy","ids":[{id}]}}"#
        )))
        .await
        .unwrap();
        let m = wait_text(&mut ws, "files_copied").await;
        assert_eq!(m["copied"], false);
        assert!(desk.files.lock().unwrap().is_empty());
    }

    fn entry_of(p: &Path) -> remdesk_host_core::files::Entry {
        let m = std::fs::metadata(p).unwrap();
        remdesk_host_core::files::Entry {
            path: p.to_path_buf(),
            name: p.file_name().unwrap().to_string_lossy().into_owned(),
            size: m.len(),
            is_dir: m.is_dir(),
        }
    }

    /// Oferece este arquivo e devolve uma autorização para a sessão `token`.
    fn ticket_for(st: &AppState, p: &Path, token: &str) -> String {
        let mut o = lock(&st.0.offers);
        let id = o.offer(vec![entry_of(p)]).files[0].id;
        o.ticket(id, token, Instant::now()).unwrap()
    }

    async fn get_bytes(st: &AppState, r: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
        let resp = router(st.clone()).oneshot(r).await.unwrap();
        let (status, headers) = (resp.status(), resp.headers().clone());
        let bytes = axum::body::to_bytes(resp.into_body(), 64 << 20)
            .await
            .unwrap_or_default();
        (status, headers, bytes.to_vec())
    }

    #[tokio::test]
    async fn download_com_autorizacao_entrega_o_arquivo_e_o_nome() {
        let st = setup("baixa", Some(PW));
        let token = login_owner(&st).await;
        let f = st.data_dir().join("ação.csv");
        std::fs::write(&f, b"1;2;3").unwrap();
        let t = ticket_for(&st, &f, &token);
        let (status, h, body) = get_bytes(&st, get(&format!("/api/files/{t}"), ip(7))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, b"1;2;3");
        let cd = h["content-disposition"].to_str().unwrap();
        assert!(cd.starts_with("attachment"), "{cd}");
        assert!(cd.contains("filename*=UTF-8''a%C3%A7%C3%A3o.csv"), "{cd}");
        assert_eq!(h["content-length"], "5");
    }

    #[tokio::test]
    async fn autorizacao_usada_e_404() {
        let st = setup("baixa-404", Some(PW));
        let token = login_owner(&st).await;
        let f = st.data_dir().join("a.txt");
        std::fs::write(&f, b"x").unwrap();
        let t = ticket_for(&st, &f, &token);
        assert_eq!(
            get_bytes(&st, get(&format!("/api/files/{t}"), ip(7)))
                .await
                .0,
            StatusCode::OK
        );
        let (status, _, body) = get_bytes(&st, get(&format!("/api/files/{t}"), ip(7))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(String::from_utf8_lossy(&body).contains("expirou"));
        assert_eq!(
            get_bytes(&st, get("/api/files/inventada", ip(7))).await.0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn arquivo_apagado_depois_da_oferta_e_410() {
        let st = setup("baixa-410", Some(PW));
        let token = login_owner(&st).await;
        let f = st.data_dir().join("b.txt");
        std::fs::write(&f, b"x").unwrap();
        let t = ticket_for(&st, &f, &token);
        std::fs::remove_file(&f).unwrap();
        let (status, _, body) = get_bytes(&st, get(&format!("/api/files/{t}"), ip(7))).await;
        assert_eq!(status, StatusCode::GONE);
        assert!(String::from_utf8_lossy(&body).contains("não existe mais"));
    }

    #[tokio::test]
    async fn download_de_outro_aparelho_ou_de_fora_e_recusado() {
        let st = setup("baixa-fora", Some(PW));
        let token = login_owner(&st).await;
        let f = st.data_dir().join("c.txt");
        std::fs::write(&f, b"x").unwrap();
        let t = ticket_for(&st, &f, &token);
        // outro login do Tailscale: barrado antes de tudo
        assert_eq!(
            get_bytes(&st, get(&format!("/api/files/{t}"), ip(9)))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        // outro aparelho do dono, sem a sessão: a autorização não vale para ele
        let t = ticket_for(&st, &f, &token);
        assert_eq!(
            get_bytes(&st, get(&format!("/api/files/{t}"), ip(8)))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn download_para_quando_outro_aparelho_assume() {
        let st = setup("baixa-assume", Some(PW));
        let token = login_owner(&st).await;
        let f = st.data_dir().join("grande.bin");
        std::fs::write(&f, vec![7u8; 4 << 20]).unwrap();
        let t = ticket_for(&st, &f, &token);
        let resp = router(st.clone())
            .oneshot(get(&format!("/api/files/{t}"), ip(7)))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let mut stream = resp.into_body().into_data_stream();
        let first = stream.next().await.unwrap().unwrap();
        let mut got = first.len();
        assert_eq!(send(&st, login_req(ip(8), PW)).await.0, StatusCode::OK);
        let mut broke = false;
        while let Some(c) = stream.next().await {
            match c {
                Ok(c) => got += c.len(),
                Err(_) => {
                    broke = true;
                    break;
                }
            }
        }
        assert!(
            broke && got < 4 << 20,
            "o download devia parar ({got} bytes)"
        );
    }

    #[tokio::test]
    async fn oferta_chega_e_file_get_da_autorizacao() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let clip = crate::pipeline::fake::FakeClip::new(5, None);
        *desk.clip.lock().unwrap() = Some(clip.clone());
        let (st, host, origin) = serve_dev("oferta", desk.clone()).await;
        let dir = st.data_dir().join("copiados");
        std::fs::create_dir_all(dir.join("pasta")).unwrap();
        std::fs::write(dir.join("a.csv"), b"12345").unwrap();
        std::fs::File::create(dir.join("g.zip"))
            .unwrap()
            .set_len(150 * 1024 * 1024)
            .unwrap();
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let paths: Vec<String> = ["a.csv", "pasta", "g.zip"]
            .iter()
            .map(|n| dir.join(n).to_string_lossy().into_owned())
            .collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        clip.set_files(6, &refs);
        let offer = wait_text(&mut ws, "file_offer").await;
        assert_eq!(offer["files"][0]["name"], "a.csv");
        assert_eq!(offer["files"][0]["size"], 5);
        assert_eq!(offer["dirs"], 1);
        // sem limite de tamanho: o de 150 MB também vai
        assert_eq!(offer["files"][1]["name"], "g.zip");
        assert_eq!(offer["too_big"].as_array().unwrap().len(), 0);
        let id = offer["files"][0]["id"].as_u64().unwrap();
        ws.send(Message::text(format!(r#"{{"t":"file_get","id":{id}}}"#)))
            .await
            .unwrap();
        let tk = wait_text(&mut ws, "file_ticket").await;
        assert_eq!(tk["id"], id);
        let t = tk["ticket"].as_str().unwrap();
        let r = req(
            "GET",
            &format!("/api/files/{t}"),
            loopback(),
            &host,
            None,
            None,
        );
        let (status, _, body) = get_bytes(&st, r).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, b"12345");
        ws.send(Message::text(r#"{"t":"file_get","id":999}"#))
            .await
            .unwrap();
        assert_eq!(wait_text(&mut ws, "file_gone").await["id"], 999);
    }

    #[tokio::test]
    async fn texto_grande_demais_da_pagina_e_ignorado() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("colar-grande", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        let big = "a".repeat(proto::MAX_CLIP + 1);
        ws.send(Message::Binary(proto::clip_frame(&big).into()))
            .await
            .unwrap();
        ws.send(Message::text(r#"{"t":"ping","t0":1}"#))
            .await
            .unwrap();
        wait_text(&mut ws, "pong").await;
        assert!(desk.clips.lock().unwrap().is_empty());
    }

    /// Espera o desktop falso estar (ou não) captando o som.
    async fn audio_ativo(desk: &FakeDesk, quer: u64) {
        for _ in 0..50 {
            if desk.audio_on.load(std::sync::atomic::Ordering::SeqCst) == quer {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!(
            "som ativo: {} (esperado {quer})",
            desk.audio_on.load(std::sync::atomic::Ordering::SeqCst)
        );
    }

    fn fila_de_som(desk: &FakeDesk) -> Arc<crate::pipeline::AudioQueue> {
        desk.audio.lock().unwrap().clone().expect("captura ligada")
    }

    #[tokio::test]
    async fn som_so_vai_depois_de_ligar() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("som-liga", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert_eq!(
            desk.audio_on.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "desligado ao conectar"
        );
        ws.send(Message::text(r#"{"t":"audio","on":true}"#))
            .await
            .unwrap();
        audio_ativo(&desk, 1).await;
        let q = fila_de_som(&desk);
        q.push(remdesk_host_core::proto::audio_frame(77, &[9u8; 1920]));
        loop {
            let m = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next())
                .await
                .expect("o som chegou a tempo")
                .unwrap()
                .unwrap();
            if let Message::Binary(b) = m {
                if b[0] == 5 {
                    assert_eq!(u64::from_le_bytes(b[2..10].try_into().unwrap()), 77);
                    assert_eq!(b.len(), 10 + 1920);
                    break;
                }
            }
        }
    }

    #[tokio::test]
    async fn som_para_ao_desligar_e_quando_a_conexao_cai() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("som-para", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        ws.send(Message::text(r#"{"t":"audio","on":true}"#))
            .await
            .unwrap();
        audio_ativo(&desk, 1).await;
        ws.send(Message::text(r#"{"t":"audio","on":false}"#))
            .await
            .unwrap();
        audio_ativo(&desk, 0).await;
        // ligar duas vezes não abre duas capturas
        ws.send(Message::text(r#"{"t":"audio","on":true}"#))
            .await
            .unwrap();
        ws.send(Message::text(r#"{"t":"audio","on":true}"#))
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        audio_ativo(&desk, 1).await;
        drop(ws);
        audio_ativo(&desk, 0).await;
    }

    #[tokio::test]
    async fn som_para_quando_outro_aparelho_assume() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("som-assume", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        ws.send(Message::text(r#"{"t":"audio","on":true}"#))
            .await
            .unwrap();
        audio_ativo(&desk, 1).await;
        let token2 = login_dev(&st, &host, &origin).await;
        let mut ws2 = open_ws(&host, &origin, &token2).await;
        wait_text(&mut ws2, "hello").await;
        audio_ativo(&desk, 0).await;
        drop(ws);
    }

    #[tokio::test]
    async fn som_nao_atrasa_teclas() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("som-teclas", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        ws.send(Message::text(r#"{"t":"audio","on":true}"#))
            .await
            .unwrap();
        audio_ativo(&desk, 1).await;
        let q = fila_de_som(&desk);
        // a página não lê: o som se acumularia na rede se não fosse descartado
        for i in 0..2000u64 {
            q.push(remdesk_host_core::proto::audio_frame(i, &[1u8; 1920]));
        }
        assert!(
            q.len() <= crate::pipeline::AudioQueue::MAX,
            "fila {}",
            q.len()
        );
        let key = r#"{"t":"key","code":"ControlLeft","key":"Control","down":true,"ctrl":true,"alt":false,"meta":false,"altgr":false}"#;
        let t = std::time::Instant::now();
        ws.send(Message::text(key)).await.unwrap();
        loop {
            if !desk.events.lock().unwrap().is_empty() {
                break;
            }
            assert!(
                t.elapsed() < std::time::Duration::from_millis(500),
                "a tecla atrasou"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn botao_bloquear_bloqueia() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("bloquear", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        ws.send(Message::text(r#"{"t":"action","a":"lock"}"#))
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(desk.locks.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn conexao_calada_e_fechada_e_solta_o_que_apertou() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("calada", desk.clone()).await;
        st.set_quiet(std::time::Duration::from_millis(800));
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        let key = r#"{"t":"key","code":"ControlLeft","key":"Control","down":true,"ctrl":true,"alt":false,"meta":false,"altgr":false}"#;
        ws.send(Message::text(key)).await.unwrap();
        // a página some sem fechar: não manda nada nem responde ao Ping (não lê)
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        assert!(
            access_log(&st).contains(r#""ev":"disconnect""#),
            "fechou a conexão calada"
        );
        let evs = desk.events.lock().unwrap().clone();
        assert_eq!(
            evs.last(),
            Some(&Ev::Key {
                code: 0x1D,
                extended: false,
                up: true
            })
        );
        drop(ws);
    }

    /// Lê a conexão por `ms` e diz se chegou alguma mensagem de texto do tipo `t`.
    async fn text_within(ws: &mut Ws, t: &str, ms: u64) -> bool {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        let end = tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
        while let Ok(Some(Ok(m))) = tokio::time::timeout_at(end, ws.next()).await {
            if let Message::Text(s) = m {
                let v: serde_json::Value = serde_json::from_str(&s).unwrap();
                if v["t"] == t {
                    return true;
                }
            }
        }
        false
    }

    #[tokio::test]
    async fn envio_e_download_contam_no_trafego() {
        let st = setup("trafego", Some(PW));
        let token = login_owner(&st).await;
        let r = upload_req(NAME, Some(ORIGIN), ip(7), &token, "a.txt", Body::from("abc"));
        assert_eq!(send(&st, r).await.0, StatusCode::OK);
        assert_eq!(st.0.traffic.up.load(Ordering::SeqCst), 3);
        let f = st.data_dir().join("b.csv");
        std::fs::write(&f, b"1;2;3").unwrap();
        let t = ticket_for(&st, &f, &token);
        let (status, _, body) = get_bytes(&st, get(&format!("/api/files/{t}"), ip(7))).await;
        assert_eq!((status, body.len()), (StatusCode::OK, 5));
        assert_eq!(st.0.traffic.down.load(Ordering::SeqCst), 5);
    }

    #[tokio::test]
    async fn estatisticas_so_com_a_janela_aberta() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("estat", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        assert!(!text_within(&mut ws, "link_stats", 2500).await, "fechada: nada");
        ws.send(Message::text(r#"{"t":"stats","on":true}"#)).await.unwrap();
        let v = wait_text(&mut ws, "link_stats").await;
        assert!(v["desk_avg_ms"].as_f64().unwrap() >= 0.0, "{v}");
        wait_text(&mut ws, "video_stats").await;
        ws.send(Message::text(r#"{"t":"stats","on":false}"#)).await.unwrap();
        // o que já estava no caminho pode chegar; depois, nada
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        assert!(!text_within(&mut ws, "link_stats", 2500).await, "fechou: para");
        assert!(!text_within(&mut ws, "video_stats", 100).await);
        drop(st);
    }

    #[tokio::test]
    async fn estatistica_da_conexao_conta_os_arquivos() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let desk = Arc::new(FakeDesk::new(10));
        let (st, host, origin) = serve_dev("estat-arq", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        wait_text(&mut ws, "hello").await;
        ws.send(Message::text(r#"{"t":"stats","on":true}"#)).await.unwrap();
        wait_text(&mut ws, "link_stats").await;
        st.0.traffic.up.fetch_add(5000, Ordering::SeqCst);
        st.0.traffic.down.fetch_add(7, Ordering::SeqCst);
        let (mut up, mut down) = (0, 0);
        while up < 5000 || down < 7 {
            let v = wait_text(&mut ws, "link_stats").await;
            up += v["up_bytes"].as_u64().unwrap();
            down += v["down_bytes"].as_u64().unwrap();
        }
        assert_eq!((up, down), (5000, 7));
    }

    #[tokio::test]
    async fn conexao_que_nao_le_nao_acumula_quadros() {
        let desk = Arc::new(FakeDesk::new(2 << 20));
        let (st, host, origin) = serve_dev("lenta", desk.clone()).await;
        let token = login_dev(&st, &host, &origin).await;
        let ws = open_ws(&host, &origin, &token).await;
        // a página não lê nada por 2 s
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let stats = desk.stats.lock().unwrap().clone().expect("vídeo começou");
        let encoded = stats.encoded.load(std::sync::atomic::Ordering::SeqCst);
        let skipped = stats.skipped.load(std::sync::atomic::Ordering::SeqCst);
        assert!(encoded >= 1, "comprimiu algo: {encoded}");
        assert!(encoded < 40, "parou de comprimir: {encoded}");
        assert!(skipped > 100, "descartou as velhas: {skipped}");
        drop(ws);
    }

    #[tokio::test]
    async fn logins_errados_ao_mesmo_tempo_nao_escapam_do_limite() {
        let st = setup("corrida", Some(PW));
        let mut tasks = Vec::new();
        for _ in 0..20 {
            let st = st.clone();
            tasks.push(tokio::spawn(async move {
                send(&st, login_req(ip(7), "errada-errada")).await.0
            }));
        }
        let mut wrong = 0;
        for t in tasks {
            let status = t.await.unwrap();
            assert!(status == StatusCode::UNAUTHORIZED || status == StatusCode::TOO_MANY_REQUESTS);
        }
        for l in access_log(&st).lines() {
            wrong += usize::from(l.contains("wrong_password"));
        }
        assert_eq!(
            wrong, 5,
            "só 5 senhas podem ser conferidas antes do bloqueio"
        );
    }

    #[tokio::test]
    async fn pelo_https_o_endereco_chega_como_tlspeer() {
        let st = setup("tlspeer", Some(PW));
        let mut r = Request::builder()
            .uri("/")
            .header("host", NAME)
            .body(Body::empty())
            .unwrap();
        r.extensions_mut()
            .insert(ConnectInfo(crate::tls::TlsPeer(SocketAddr::new(
                ip(7),
                50000,
            ))));
        assert_eq!(
            router(st.clone()).oneshot(r).await.unwrap().status(),
            StatusCode::OK
        );
        let mut r = Request::builder()
            .uri("/")
            .header("host", NAME)
            .body(Body::empty())
            .unwrap();
        r.extensions_mut()
            .insert(ConnectInfo(crate::tls::TlsPeer(SocketAddr::new(
                ip(9),
                50000,
            ))));
        assert_eq!(
            router(st).oneshot(r).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
    }

    #[test]
    fn o_endereco_de_escuta_sempre_conta_como_o_proprio_desktop() {
        assert_eq!(own_with_bound(vec![], ip(1)), vec![ip(1)]);
        assert_eq!(own_with_bound(vec![ip(1)], ip(1)), vec![ip(1)]);
        assert_eq!(own_with_bound(vec![ip(2)], ip(1)), vec![ip(2), ip(1)]);
    }

    /// Espera o desktop falso chegar a estes valores relativos.
    async fn espera_escala(ops: &FakeOps, quer: Vec<i32>) {
        for _ in 0..100 {
            if ops.rels() == quer {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("a escala ficou em {:?}, esperava {quer:?}", ops.rels());
    }

    fn check_req_dev(host: &str, origin: &str, token: &str) -> Request<Body> {
        let body = Some(serde_json::json!({ "token": token }).to_string());
        req(
            "POST",
            "/api/session/check",
            loopback(),
            host,
            Some(origin),
            body,
        )
    }

    fn end_req(host: &str, origin: &str, token: &str) -> Request<Body> {
        let body = Some(serde_json::json!({ "token": token }).to_string());
        req(
            "POST",
            "/api/session/end",
            loopback(),
            host,
            Some(origin),
            body,
        )
    }

    #[tokio::test]
    async fn escala_aplica_ao_pedir_e_volta_ao_encerrar() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let dir = temp_dir("escala-ops");
        let ops = FakeOps::new(&dir);
        let (st, host, origin) = serve_dev_all(
            "escala",
            Arc::new(FakeDesk::new(10)),
            None,
            Some(ops.clone()),
        )
        .await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        ws.send(Message::text(
            r#"{"t":"scale","dpr":1.5,"touch":false,"on":true}"#,
        ))
        .await
        .unwrap();
        espera_escala(&ops, vec![2, 0]).await;
        loop {
            let v = wait_text(&mut ws, "scale_state").await;
            if v["pct"] == 150 {
                assert_eq!(v["failed"], false);
                break;
            }
        }
        let (code, _) = send(&st, end_req(&host, &origin, &token)).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        wait_text(&mut ws, "taken_over").await;
        espera_escala(&ops, vec![0, -4]).await;
        let (code, _) = send(&st, check_req_dev(&host, &origin, &token)).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn celular_assumindo_volta_a_escala() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let dir = temp_dir("escala-cel-ops");
        let ops = FakeOps::new(&dir);
        let (st, host, origin) = serve_dev_all(
            "escala-cel",
            Arc::new(FakeDesk::new(10)),
            None,
            Some(ops.clone()),
        )
        .await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        ws.send(Message::text(
            r#"{"t":"scale","dpr":1.5,"touch":false,"on":true}"#,
        ))
        .await
        .unwrap();
        espera_escala(&ops, vec![2, 0]).await;
        let token2 = login_dev(&st, &host, &origin).await;
        let mut ws2 = open_ws(&host, &origin, &token2).await;
        ws2.send(Message::text(
            r#"{"t":"scale","dpr":3.0,"touch":true,"on":true}"#,
        ))
        .await
        .unwrap();
        espera_escala(&ops, vec![0, -4]).await;
    }

    #[tokio::test]
    async fn encerrar_sem_codigo_valido_e_401() {
        let (st, host, origin) = serve_dev("escala-401", Arc::new(FakeDesk::new(10))).await;
        let token = login_dev(&st, &host, &origin).await;
        let (code, _) = send(&st, end_req(&host, &origin, "errado")).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED);
        let (code, _) = send(&st, check_req_dev(&host, &origin, &token)).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn notebook_entrando_de_novo_nao_volta_nem_reaplica() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let dir = temp_dir("escala-relogin-ops");
        let ops = FakeOps::new(&dir);
        let (st, host, origin) = serve_dev_all(
            "escala-relogin",
            Arc::new(FakeDesk::new(10)),
            None,
            Some(ops.clone()),
        )
        .await;
        let pede = r#"{"t":"scale","dpr":1.5,"touch":false,"on":true}"#;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        ws.send(Message::text(pede)).await.unwrap();
        espera_escala(&ops, vec![2, 0]).await;
        assert_eq!(ops.sets(), 1);
        let token2 = login_dev(&st, &host, &origin).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut ws2 = open_ws(&host, &origin, &token2).await;
        ws2.send(Message::text(pede)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(ops.rels(), vec![2, 0]);
        assert_eq!(ops.sets(), 1);
    }

    #[tokio::test]
    async fn notebook_so_ajusta_o_monitor_tao_largo_quanto_a_tela_dele() {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;

        let dir = temp_dir("escala-largura-ops");
        let ops = FakeOps::new(&dir);
        let (st, host, origin) = serve_dev_all(
            "escala-largura",
            Arc::new(FakeDesk::new(10)),
            None,
            Some(ops.clone()),
        )
        .await;
        let token = login_dev(&st, &host, &origin).await;
        let mut ws = open_ws(&host, &origin, &token).await;
        ws.send(Message::text(
            r#"{"t":"scale","dpr":1.5,"touch":false,"on":true,"w":2561}"#,
        ))
        .await
        .unwrap();
        espera_escala(&ops, vec![2, -4]).await;
    }
}
