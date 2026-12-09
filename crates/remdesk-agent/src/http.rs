//! Interface HTTP do agente: rotas, filtro de acesso e servidor.

use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::access::{host_allowed, origin_allowed, source_allowed};
use crate::agent::{Agent, AgentError, StatusResponse};

/// Cabeçalho que a página manda nos pedidos que mudam estado. Um site
/// externo não consegue mandá-lo sem que o navegador peça licença antes.
pub const COMMAND_HEADER: &str = "x-remdesk";

/// A página de controle: um arquivo só, embutido no programa.
const PAGE: &str = include_str!("../assets/index.html");

/// As rotas do agente, já com o filtro de acesso.
///
/// Precisa ser servido com `ConnectInfo<SocketAddr>` (como [`serve`] faz):
/// sem saber de onde veio a conexão, todo pedido é recusado.
pub fn router(agent: Agent) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/api/status", get(status))
        .route("/api/machines/{id}/wake", post(wake))
        .fallback(not_found)
        // O filtro envolve tudo, inclusive caminhos sem rota.
        .layer(middleware::from_fn_with_state(agent.clone(), guard))
        .with_state(agent)
}

/// Resposta de erro no formato da interface: `{"error":"..."}`.
fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

/// Passa por todo pedido: barra quem não pode entrar e marca toda resposta
/// para o navegador não guardar cópia.
async fn guard(State(agent): State<Agent>, request: Request, next: Next) -> Response {
    let mut response = if request_allowed(&agent, &request) {
        next.run(request).await
    } else {
        error(StatusCode::FORBIDDEN, "acesso negado")
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// O texto de um cabeçalho. `Err` se ele veio com bytes que não são texto.
fn header_text(headers: &HeaderMap, name: HeaderName) -> Result<Option<&str>, ()> {
    match headers.get(name) {
        Some(value) => value.to_str().map(Some).map_err(|_| ()),
        None => Ok(None),
    }
}

/// Aplica as regras de acesso a um pedido: de onde veio a conexão, o
/// cabeçalho `Host` e, nos pedidos que mudam estado, o cabeçalho de comando
/// e o `Origin`.
fn request_allowed(agent: &Agent, request: &Request) -> bool {
    let allow_loopback = agent.config().allow_loopback;
    let Some(ConnectInfo(peer)) = request.extensions().get::<ConnectInfo<SocketAddr>>() else {
        return false;
    };
    if !source_allowed(peer.ip(), allow_loopback) {
        return false;
    }
    let headers = request.headers();
    let Ok(Some(host)) = header_text(headers, header::HOST) else {
        return false;
    };
    if !host_allowed(host, allow_loopback) {
        return false;
    }
    if matches!(*request.method(), Method::GET | Method::HEAD) {
        return true;
    }
    let command = header_text(headers, HeaderName::from_static(COMMAND_HEADER));
    let Ok(origin) = header_text(headers, header::ORIGIN) else {
        return false;
    };
    command == Ok(Some("1")) && origin_allowed(origin, host)
}

/// Devolve a página. Ela não pode ser posta dentro de uma moldura por
/// outro site, que assim induziria um toque em "Ligar".
async fn page() -> Response {
    (
        [
            (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        Html(PAGE),
    )
        .into_response()
}

async fn status(State(agent): State<Agent>) -> Json<StatusResponse> {
    Json(agent.status())
}

async fn wake(State(agent): State<Agent>, Path(id): Path<String>) -> Response {
    match agent.wake(&id).await {
        Ok(machine) => (StatusCode::ACCEPTED, Json(machine)).into_response(),
        Err(e) => {
            let status = match e {
                AgentError::UnknownMachine => StatusCode::NOT_FOUND,
                AgentError::SendFailed(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            error(status, &e.to_string())
        }
    }
}

async fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "não encontrado")
}

/// As portas já abertas, prontas para [`serve`].
pub struct Listeners {
    /// IPv4, obrigatório.
    v4: TcpListener,
    /// IPv6, quando o aparelho tem e a porta estava livre.
    v6: Option<TcpListener>,
}

impl Listeners {
    /// Endereço e porta em que o agente está escutando (o lado IPv4).
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.v4.local_addr()
    }

    /// O agente também atende por IPv6?
    pub fn serves_ipv6(&self) -> bool {
        self.v6.is_some()
    }
}

/// Abre as portas. Erro aqui significa que nada está escutando.
///
/// Abre `0.0.0.0:<porta>` (IPv4) e `[::]:<porta>` (só IPv6). Sem o IPv4 não
/// há agente: a falha é devolvida. O IPv6 é um extra: se não abrir, o agente
/// segue só com IPv4 e [`Listeners::serves_ipv6`] diz que ficou assim.
pub async fn bind(port: u16) -> io::Result<Listeners> {
    let v4 = listen((Ipv4Addr::UNSPECIFIED, port).into()).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("não foi possível abrir a porta {port}: {e}"),
        )
    })?;
    // Com a porta 0 o sistema escolhe; o IPv6 usa a mesma que saiu.
    let port = v4.local_addr()?.port();
    let v6 = listen((Ipv6Addr::UNSPECIFIED, port).into()).ok();
    Ok(Listeners { v4, v6 })
}

/// Abre um soquete de escuta em `addr`.
///
/// O soquete IPv6 é marcado "só IPv6" de propósito. O padrão muda de um
/// sistema para outro: no Android ele atenderia IPv4 também e tomaria a
/// porta do soquete IPv4; no Windows não. Fixando, os dois convivem em
/// qualquer sistema.
fn listen(addr: SocketAddr) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
    if addr.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    // Permite reabrir a porta logo depois de fechá-la. No Windows essa opção
    // tem outro sentido (deixaria dois programas na mesma porta) e não é
    // necessária.
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&addr.into())?;
    socket.listen(1024)?;
    TcpListener::from_std(socket.into())
}

/// Serve até `shutdown` completar. Só é chamada com as portas já abertas.
pub async fn serve(
    agent: Agent,
    listeners: Listeners,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    let app = router(agent);
    // Um aviso só de parada, ouvido pelas duas portas.
    let (stop_tx, stop_rx) = watch::channel(false);
    let v4 = serve_one(listeners.v4, app.clone(), stop_rx.clone());
    let v6 = async {
        match listeners.v6 {
            Some(listener) => serve_one(listener, app, stop_rx).await,
            None => Ok(()),
        }
    };
    let stop = async {
        shutdown.await;
        let _ = stop_tx.send(true);
    };
    let (v4, v6, ()) = tokio::join!(v4, v6, stop);
    v4.and(v6)
}

/// Serve em uma porta até o aviso de parada.
async fn serve_one(
    listener: TcpListener,
    app: Router,
    mut stop: watch::Receiver<bool>,
) -> io::Result<()> {
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        // Se quem avisaria sumiu, para também.
        let _ = stop.wait_for(|stopped| *stopped).await;
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::testing::*;
    use crate::config::AgentConfig;
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::{header, Method, Request, StatusCode};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tower::ServiceExt;

    const TAILSCALE: &str = "100.64.0.7";
    const WIFI_DE_CASA: &str = "192.168.31.5";
    const HOST: &str = "s22:8765";
    const WAKE: &str = "/api/machines/pc/wake";

    /// Pedido de teste: vem do Tailscale, com `Host` certo. `POST` já leva o
    /// cabeçalho de comando. Cada teste troca só o que quer examinar.
    struct Pedido {
        method: Method,
        path: &'static str,
        from: &'static str,
        host: Option<&'static str>,
        command: Option<&'static str>,
        origin: Option<&'static str>,
        connect_info: bool,
    }

    fn get(path: &'static str) -> Pedido {
        Pedido {
            method: Method::GET,
            path,
            from: TAILSCALE,
            host: Some(HOST),
            command: None,
            origin: None,
            connect_info: true,
        }
    }

    fn post(path: &'static str) -> Pedido {
        Pedido {
            method: Method::POST,
            command: Some("1"),
            ..get(path)
        }
    }

    /// O que os testes olham em uma resposta.
    struct Resposta {
        status: StatusCode,
        cache_control: Option<String>,
        headers: HeaderMap,
        /// O corpo como texto (a página) e como JSON (a interface).
        text: String,
        json: serde_json::Value,
    }

    impl Resposta {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers.get(name).map(|v| v.to_str().unwrap())
        }
    }

    async fn enviar(agent: &Agent, pedido: Pedido) -> Resposta {
        let mut builder = Request::builder().method(pedido.method).uri(pedido.path);
        if let Some(host) = pedido.host {
            builder = builder.header(header::HOST, host);
        }
        if let Some(command) = pedido.command {
            builder = builder.header(COMMAND_HEADER, command);
        }
        if let Some(origin) = pedido.origin {
            builder = builder.header(header::ORIGIN, origin);
        }
        let mut request = builder.body(Body::empty()).unwrap();
        if pedido.connect_info {
            let peer: SocketAddr = format!("{}:50000", pedido.from).parse().unwrap();
            request.extensions_mut().insert(ConnectInfo(peer));
        }
        let response = router(agent.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        let cache_control = response
            .headers()
            .get(header::CACHE_CONTROL)
            .map(|v| v.to_str().unwrap().to_string());
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        let text = String::from_utf8(bytes.to_vec()).expect("corpo que não é UTF-8");
        Resposta {
            status,
            cache_control,
            headers,
            text,
            json,
        }
    }

    fn negado(resposta: &Resposta) {
        assert_eq!(resposta.status, StatusCode::FORBIDDEN);
        assert_eq!(resposta.json["error"], "acesso negado");
        assert_eq!(resposta.cache_control.as_deref(), Some("no-store"));
    }

    #[tokio::test]
    async fn status_devolve_200_e_json() {
        let (agent, _probe, _waker) = agente(config_com_pc());
        let r = enviar(&agent, get("/api/status")).await;
        assert_eq!(r.status, StatusCode::OK);
        assert_eq!(r.cache_control.as_deref(), Some("no-store"));
        assert_eq!(r.json["agent"]["version"], env!("CARGO_PKG_VERSION"));
        assert!(r.json["agent"]["uptime_secs"].is_u64());
        assert_eq!(r.json["machines"][0]["id"], "pc");
        assert_eq!(r.json["machines"][0]["state"], "unknown");
    }

    #[tokio::test]
    async fn origem_fora_do_tailscale_e_403() {
        let (agent, _probe, waker) = agente(config_com_pc());
        for pedido in [get("/"), get("/api/status"), post(WAKE)] {
            let r = enviar(
                &agent,
                Pedido {
                    from: WIFI_DE_CASA,
                    ..pedido
                },
            )
            .await;
            negado(&r);
        }
        assert_eq!(waker.count(), 0);
    }

    #[tokio::test]
    async fn origem_ipv4_embutida_em_ipv6_vale_como_ipv4() {
        // É assim que uma conexão IPv4 chega a um soquete IPv6 que também
        // atende IPv4 (o padrão do Android).
        let (agent, _probe, _waker) = agente(config_com_pc());
        let dentro = Pedido {
            from: "[::ffff:100.64.0.7]",
            ..get("/api/status")
        };
        assert_eq!(enviar(&agent, dentro).await.status, StatusCode::OK);
        let fora = Pedido {
            from: "[::ffff:192.168.31.5]",
            ..get("/api/status")
        };
        negado(&enviar(&agent, fora).await);
    }

    #[tokio::test]
    async fn loopback_so_entra_com_a_chave_de_teste() {
        let de_casa = || Pedido {
            from: "127.0.0.1",
            host: Some("127.0.0.1:8765"),
            ..get("/api/status")
        };
        let (agent, _probe, _waker) = agente(config_com_pc());
        negado(&enviar(&agent, de_casa()).await);

        let mut config = config_com_pc();
        config.allow_loopback = true;
        let (agent, _probe, _waker) = agente(config);
        assert_eq!(enviar(&agent, de_casa()).await.status, StatusCode::OK);
    }

    #[tokio::test]
    async fn sem_dados_da_conexao_e_403() {
        let (agent, _probe, _waker) = agente(config_com_pc());
        let r = enviar(
            &agent,
            Pedido {
                connect_info: false,
                ..get("/api/status")
            },
        )
        .await;
        negado(&r);
    }

    #[tokio::test]
    async fn host_estranho_e_403() {
        let (agent, _probe, waker) = agente(config_com_pc());
        for host in [Some("evil.example.com"), None] {
            for pedido in [get("/api/status"), post(WAKE)] {
                negado(&enviar(&agent, Pedido { host, ..pedido }).await);
            }
        }
        assert_eq!(waker.count(), 0);
    }

    #[tokio::test]
    async fn post_sem_cabecalho_e_403() {
        let (agent, _probe, waker) = agente(config_com_pc());
        for command in [None, Some("0"), Some("")] {
            let r = enviar(
                &agent,
                Pedido {
                    command,
                    ..post(WAKE)
                },
            )
            .await;
            negado(&r);
        }
        assert_eq!(waker.count(), 0);
    }

    #[tokio::test]
    async fn post_sem_cabecalho_e_403_mesmo_com_id_desconhecido() {
        let (agent, _probe, _waker) = agente(config_com_pc());
        let r = enviar(
            &agent,
            Pedido {
                command: None,
                ..post("/api/machines/outro/wake")
            },
        )
        .await;
        negado(&r);
    }

    #[tokio::test]
    async fn post_com_origin_de_outro_site_e_403() {
        let (agent, _probe, waker) = agente(config_com_pc());
        for origin in ["http://evil.example.com", "null"] {
            let r = enviar(
                &agent,
                Pedido {
                    origin: Some(origin),
                    ..post(WAKE)
                },
            )
            .await;
            negado(&r);
        }
        assert_eq!(waker.count(), 0);
    }

    #[tokio::test]
    async fn post_com_origin_da_propria_pagina_e_aceito() {
        let (agent, _probe, waker) = agente(config_com_pc());
        let r = enviar(
            &agent,
            Pedido {
                origin: Some("http://s22:8765"),
                ..post(WAKE)
            },
        )
        .await;
        assert_eq!(r.status, StatusCode::ACCEPTED);
        assert_eq!(waker.count(), 1);
    }

    #[tokio::test]
    async fn post_certo_e_202_e_estado_waking() {
        let (agent, _probe, waker) = agente(config_com_pc());
        let r = enviar(&agent, post(WAKE)).await;
        assert_eq!(r.status, StatusCode::ACCEPTED);
        assert_eq!(r.cache_control.as_deref(), Some("no-store"));
        assert_eq!(r.json["id"], "pc");
        assert_eq!(r.json["state"], "waking");
        assert_eq!(r.json["last_wake"]["result"]["kind"], "pending");
        assert_eq!(waker.count(), 1);

        // Segundo toque: mesma resposta, sem novo envio.
        let r = enviar(&agent, post(WAKE)).await;
        assert_eq!(r.status, StatusCode::ACCEPTED);
        assert_eq!(r.json["state"], "waking");
        assert_eq!(waker.count(), 1);
    }

    #[tokio::test]
    async fn post_id_desconhecido_e_404() {
        let (agent, _probe, waker) = agente(config_com_pc());
        let r = enviar(&agent, post("/api/machines/outro/wake")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert_eq!(r.json["error"], "máquina não encontrada");
        assert_eq!(r.cache_control.as_deref(), Some("no-store"));
        assert_eq!(waker.count(), 0);
    }

    #[tokio::test]
    async fn post_com_envio_falhando_e_500() {
        let (agent, _probe, waker) = agente(config_com_pc());
        waker.set_fail(true);
        let r = enviar(&agent, post(WAKE)).await;
        assert_eq!(r.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(r.cache_control.as_deref(), Some("no-store"));
        let erro = r.json["error"].as_str().unwrap();
        assert!(
            erro.starts_with("não foi possível enviar o pacote: "),
            "{erro}"
        );
        let status = enviar(&agent, get("/api/status")).await;
        assert_eq!(status.json["machines"][0]["state"], "unknown");
        assert!(status.json["machines"][0]["last_wake"].is_null());
    }

    #[tokio::test]
    async fn caminho_ou_metodo_sem_rota_tem_resposta_propria() {
        let (agent, _probe, waker) = agente(config_com_pc());
        let r = enviar(&agent, get("/nao-existe")).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
        assert_eq!(r.cache_control.as_deref(), Some("no-store"));

        let r = enviar(&agent, get(WAKE)).await;
        assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(r.cache_control.as_deref(), Some("no-store"));
        assert_eq!(waker.count(), 0);
    }

    #[tokio::test]
    async fn raiz_devolve_a_pagina() {
        let (agent, _probe, _waker) = agente(config_com_pc());
        let r = enviar(&agent, get("/")).await;
        assert_eq!(r.status, StatusCode::OK);
        assert_eq!(r.header("content-type"), Some("text/html; charset=utf-8"));
        assert_eq!(r.cache_control.as_deref(), Some("no-store"));
        for trecho in [
            "<title>RemDesk</title>",
            "Nenhuma máquina configurada",
            "X-RemDesk",
        ] {
            assert!(r.text.contains(trecho), "a página não tem: {trecho}");
        }
    }

    /// Os textos exatos da tabela do plano. Pega também erro de codificação:
    /// as reticências e o travessão são caracteres próprios.
    #[tokio::test]
    async fn pagina_tem_os_textos_do_plano() {
        let (agent, _probe, _waker) = agente(config_com_pc());
        let r = enviar(&agent, get("/")).await;
        for trecho in [
            "verificando…",
            "desligado",
            "ligando… ",
            "ligado",
            "não ligou",
            ">Ligar<",
            "Confira o cabo de rede, a energia e a opção de ligar pela rede na BIOS.",
            "Último comando: ",
            " — o desktop respondeu em ",
            " — sem resposta em 3 minutos",
            "Nenhuma máquina configurada. Abra o app RemDesk no aparelho que fica em casa e adicione uma.",
            "Sem contato com o agente.",
            "Agente no ar há ",
            " · v",
        ] {
            assert!(r.text.contains(trecho), "a página não tem: {trecho}");
        }
    }

    /// Um site qualquer não pode pôr a página dentro de uma moldura e
    /// induzir um toque em "Ligar".
    #[tokio::test]
    async fn pagina_nao_pode_ser_emoldurada() {
        let (agent, _probe, _waker) = agente(config_com_pc());
        let r = enviar(&agent, get("/")).await;
        assert_eq!(
            r.header("content-security-policy"),
            Some("frame-ancestors 'none'")
        );
        assert_eq!(r.header("x-frame-options"), Some("DENY"));
    }

    #[tokio::test]
    async fn rota_inexistente_e_404() {
        let (agent, _probe, _waker) = agente(config_com_pc());
        for path in ["/qualquer", "/index.html"] {
            let r = enviar(&agent, get(path)).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
            assert_eq!(r.json["error"], "não encontrado", "{path}");
            assert!(!r.text.contains("<title>"), "{path} devolveu a página");
        }
    }

    #[tokio::test]
    async fn bind_em_porta_ocupada_devolve_erro() {
        let ocupante = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let porta = ocupante.local_addr().unwrap().port();
        let erro = match bind(porta).await {
            Ok(_) => panic!("abriu uma porta que já estava ocupada"),
            Err(e) => e,
        };
        assert!(erro.to_string().contains(&porta.to_string()), "{erro}");
    }

    /// Pedido HTTP feito à mão, por uma conexão de verdade. Devolve a
    /// resposta inteira (cabeçalhos e corpo).
    async fn pedir_de_verdade(addr: &str, host: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let pedido =
            format!("GET /api/status HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        stream.write_all(pedido.as_bytes()).await.unwrap();
        let mut resposta = String::new();
        stream.read_to_string(&mut resposta).await.unwrap();
        resposta
    }

    #[tokio::test]
    async fn bind_e_serve_atendem_de_verdade() {
        let mut config = AgentConfig::from_json(r#"{"broadcast":"192.0.2.255"}"#).unwrap();
        config.allow_loopback = true;
        let (agent, _probe, _waker) = agente(config);

        let listeners = bind(0).await.unwrap();
        let porta = listeners.local_addr().unwrap().port();
        let parar = Arc::new(tokio::sync::Notify::new());
        let sinal = parar.clone();
        let servidor = tokio::spawn(serve(
            agent,
            listeners,
            async move { sinal.notified().await },
        ));

        let resposta = tokio::time::timeout(
            Duration::from_secs(5),
            pedir_de_verdade(&format!("127.0.0.1:{porta}"), &format!("127.0.0.1:{porta}")),
        )
        .await
        .expect("o servidor não respondeu");
        assert!(resposta.starts_with("HTTP/1.1 200"), "{resposta}");
        assert!(resposta.contains("\"machines\":[]"), "{resposta}");

        parar.notify_one();
        tokio::time::timeout(Duration::from_secs(5), servidor)
            .await
            .expect("o servidor não parou")
            .unwrap()
            .unwrap();
        // A porta foi liberada: dá para abri-la de novo.
        bind(porta).await.expect("a porta continuou ocupada");
    }

    /// O navegador deixa a conexão aberta entre uma consulta e outra. Parar o
    /// agente não pode ficar esperando por ela.
    #[tokio::test]
    async fn serve_para_mesmo_com_conexao_ociosa_aberta() {
        let mut config = AgentConfig::from_json(r#"{"broadcast":"192.0.2.255"}"#).unwrap();
        config.allow_loopback = true;
        let (agent, _probe, _waker) = agente(config);
        let listeners = bind(0).await.unwrap();
        let porta = listeners.local_addr().unwrap().port();
        let parar = Arc::new(tokio::sync::Notify::new());
        let sinal = parar.clone();
        let servidor = tokio::spawn(serve(
            agent,
            listeners,
            async move { sinal.notified().await },
        ));

        // Um pedido sem "Connection: close": a conexão continua aberta.
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", porta))
            .await
            .unwrap();
        let pedido = format!("GET /api/status HTTP/1.1\r\nHost: 127.0.0.1:{porta}\r\n\r\n");
        stream.write_all(pedido.as_bytes()).await.unwrap();
        let mut inicio = [0u8; 12];
        tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut inicio))
            .await
            .expect("o servidor não respondeu")
            .unwrap();
        assert_eq!(&inicio, b"HTTP/1.1 200");

        parar.notify_one();
        tokio::time::timeout(Duration::from_secs(5), servidor)
            .await
            .expect("o servidor ficou esperando a conexão ociosa")
            .unwrap()
            .unwrap();
        drop(stream);
    }

    fn maquina_tem_ipv6() -> bool {
        std::net::TcpListener::bind("[::1]:0").is_ok()
    }

    #[tokio::test]
    async fn ipv6_ocupado_nao_impede_o_agente() {
        if !maquina_tem_ipv6() {
            return; // nada a conferir
        }
        // Ocupa só o lado IPv6 de uma porta.
        let ocupante = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP)).unwrap();
        ocupante.set_only_v6(true).unwrap();
        let qualquer: SocketAddr = (Ipv6Addr::UNSPECIFIED, 0).into();
        ocupante.bind(&qualquer.into()).unwrap();
        ocupante.listen(1).unwrap();
        let porta = ocupante.local_addr().unwrap().as_socket().unwrap().port();

        let listeners = bind(porta).await.expect("o IPv4 estava livre");
        assert!(!listeners.serves_ipv6());
        assert_eq!(listeners.local_addr().unwrap().port(), porta);
    }

    #[tokio::test]
    async fn serve_atende_ipv6_quando_a_maquina_tem() {
        if !maquina_tem_ipv6() {
            return; // nada a conferir
        }
        let mut config = AgentConfig::from_json(r#"{"broadcast":"192.0.2.255"}"#).unwrap();
        config.allow_loopback = true;
        let (agent, _probe, _waker) = agente(config);
        let listeners = bind(0).await.unwrap();
        assert!(listeners.serves_ipv6());
        let porta = listeners.local_addr().unwrap().port();
        let servidor = tokio::spawn(serve(agent, listeners, std::future::pending()));

        let resposta = tokio::time::timeout(
            Duration::from_secs(5),
            pedir_de_verdade(&format!("[::1]:{porta}"), &format!("[::1]:{porta}")),
        )
        .await
        .expect("o servidor não respondeu");
        assert!(resposta.starts_with("HTTP/1.1 200"), "{resposta}");
        servidor.abort();
    }
}
