//! O servidor: identidade, endereço, login e a conexão de trabalho.
//!
//! Toda rota passa pela mesma porta de entrada ([`guard`]): quem o Tailscale diz que é o
//! aparelho, o cabeçalho `Host` e o `Origin`. Quem não passa recebe `403`, em qualquer caminho.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::extract::rejection::JsonRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use remdesk_host_core::accesslog::{self, AccessEvent};
use remdesk_host_core::config::HostConfig;
use remdesk_host_core::identity::{IdentityPolicy, Refusal};
use remdesk_host_core::limiter::{Gate, LoginLimiter};
use remdesk_host_core::origin::{host_ok, origin_ok};
use remdesk_host_core::password::{verify_password, Verify};
use remdesk_host_core::proto::{parse_client, ClientMsg, ProtoError, ServerMsg};
use remdesk_host_core::session::{Attach, ConnId, SessionManager};
use remdesk_host_core::DeviceId;
use serde::Deserialize;
use tokio::sync::watch;

use crate::tailscale::Tailnet;

pub const PASSWORD_FILE: &str = "senha.txt";
pub const ACCESS_LOG: &str = "acessos.log";
/// Subprotocolo que o servidor escolhe na abertura do WebSocket.
pub const WS_PROTOCOL: &str = "remdesk";
/// Prefixo do subprotocolo que leva o código da sessão.
const TOKEN_PREFIX: &str = "t.";

const PAGE: &str = include_str!("../assets/login.html");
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
    log_lock: Mutex<()>,
    /// Um login por vez: conferir o limite, a senha e anotar o erro é um passo só, senão
    /// tentativas simultâneas do mesmo aparelho passariam todas antes do primeiro erro contar.
    login_turn: tokio::sync::Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl AppState {
    pub fn new(
        config: HostConfig,
        tailnet: Arc<dyn Tailnet>,
        data_dir: PathBuf,
        own_addrs: Vec<IpAddr>,
        dev: bool,
        site: Site,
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
            log_lock: Mutex::new(()),
            login_turn: tokio::sync::Mutex::new(()),
        }))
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
            self.0.tailnet.whois(peer).await
        };
        self.0.policy.admit(ip, whois.as_ref())
    }

    fn log(&self, ev: AccessEvent) {
        use std::io::Write;
        let _g = lock(&self.0.log_lock);
        let path = self.0.data_dir.join(ACCESS_LOG);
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

/// Relógio do programa em microssegundos (o mesmo dos quadros de vídeo).
pub fn now_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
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

async fn hello(State(st): State<AppState>) -> Response {
    let log = std::fs::read_to_string(st.0.data_dir.join(ACCESS_LOG)).unwrap_or_default();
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
    ws.protocols([WS_PROTOCOL])
        .on_upgrade(move |socket| work(st, conn, socket, peer))
}

fn server_text(msg: &ServerMsg) -> Message {
    Message::text(serde_json::to_string(msg).unwrap_or_default())
}

/// A conexão de trabalho. Nesta etapa: ping e pong, e cair quando outra conexão assume.
async fn work(st: AppState, conn: ConnId, mut socket: WebSocket, peer: SocketAddr) {
    let addr = peer.ip().to_canonical().to_string();
    st.log(AccessEvent::Connect {
        ts: unix_secs(),
        addr: addr.clone(),
    });
    let mut current = st.0.current.subscribe();
    loop {
        if *current.borrow_and_update() != Some(conn) {
            let _ = socket.send(server_text(&ServerMsg::TakenOver)).await;
            let _ = socket.send(Message::Close(None)).await;
            break;
        }
        tokio::select! {
            changed = current.changed() => {
                if changed.is_err() {
                    break;
                }
            }
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(t))) => match parse_client(t.as_str()) {
                    Ok(ClientMsg::Ping { t0 }) => {
                        let pong = ServerMsg::Pong { t0, ts_us: now_us() };
                        if socket.send(server_text(&pong)).await.is_err() {
                            break;
                        }
                    }
                    Ok(_) | Err(ProtoError::Malformed) => {}
                    Err(ProtoError::TooBig) => break,
                },
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
        }
    }
    lock(&st.0.sessions).detach(conn, Instant::now());
    st.log(AccessEvent::Disconnect {
        ts: unix_secs(),
        addr,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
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
        AppState::new(
            cfg,
            Arc::new(FakeTailnet { peers }),
            dir,
            vec![ip(1)],
            dev,
            site,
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

    #[tokio::test]
    async fn conexao_de_trabalho_abre_responde_e_cai_com_um_novo_login() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        use tokio_tungstenite::tungstenite::Message;

        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = tcp.local_addr().unwrap().port();
        let origin = format!("http://127.0.0.1:{port}");
        let host = format!("127.0.0.1:{port}");
        let site = Site {
            host: "127.0.0.1".into(),
            port,
            origin: origin.clone(),
        };
        let st = setup_with("ws", Some(PW), true, Some(site));
        let app = router(st.clone()).into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });

        let login = |st: AppState| {
            let (h, o) = (host.clone(), origin.clone());
            async move {
                let body = Some(serde_json::json!({ "password": PW }).to_string());
                let r = req("POST", "/api/login", loopback(), &h, Some(&o), body);
                send(&st, r).await.1["token"].as_str().unwrap().to_string()
            }
        };
        let token = login(st.clone()).await;

        let mut r = format!("ws://127.0.0.1:{port}/api/session")
            .into_client_request()
            .unwrap();
        r.headers_mut().insert("origin", origin.parse().unwrap());
        r.headers_mut().insert(
            "sec-websocket-protocol",
            format!("remdesk, t.{token}").parse().unwrap(),
        );
        let (mut ws, resp) = tokio_tungstenite::connect_async(r).await.unwrap();
        assert_eq!(resp.headers()["sec-websocket-protocol"], "remdesk");

        ws.send(Message::text(r#"{"t":"ping","t0":1.5}"#))
            .await
            .unwrap();
        let pong: serde_json::Value = loop {
            match ws.next().await.unwrap().unwrap() {
                Message::Text(t) => break serde_json::from_str(&t).unwrap(),
                _ => continue,
            }
        };
        assert_eq!(pong["t"], "pong");
        assert_eq!(pong["t0"], 1.5);

        let _ = login(st.clone()).await;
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
}
