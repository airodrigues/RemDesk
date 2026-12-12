//! `remdesk`: o programa do RemDesk no desktop (etapa 1: programa comum).
//!
//! - `remdesk run --config <arquivo.json> [--data-dir <pasta>]`
//! - `remdesk set-password [--data-dir <pasta>]`

mod audio;
mod capture;
mod clipboard;
mod clipreader;
mod console;
mod desktop;
mod diag;
mod displayscale;
mod encode;
mod h264;
mod helper;
mod inject;
mod install;
mod ipc;
mod pipeline;
mod pointer;
mod power;
mod refine;
mod scalekeeper;
mod server;
mod service;
mod tailscale;
mod tls;
mod userfiles;
mod winnet;

use std::future::Future;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, OnceLock};

use axum::serve::ListenerExt;
use remdesk_host_core::config::{HostConfig, RunMode};
use remdesk_host_core::listen::{next_step, ListenStep, CERT_RECHECK_EVERY, RETRY_EVERY};
use remdesk_host_core::password::{hash_password, PasswordError};
use tokio::net::TcpListener;

use server::{AppState, Site, PASSWORD_FILE};
use tailscale::{CliTailnet, Tailnet};

const USAGE: &str = "Uso:
  remdesk run --config <arquivo.json> [--data-dir <pasta>] [--split]
  remdesk set-password [--data-dir <pasta>]
  remdesk install          (como administrador: instala e inicia o serviço)
  remdesk uninstall        (como administrador: apaga o serviço e as pastas dele)
  remdesk service          (só o Windows chama: o serviço instalado)
  remdesk helper --pipe <nome> --server-pid <n> [--log <arquivo>]   (só o serviço chama)
  remdesk diag-video [--monitor <n>] [--seconds <s>]
  remdesk diag-audio [--seconds <s>]
  remdesk diag-scale [--seconds <s>]   (põe os monitores em 150% e volta)
  remdesk diag-input --cantos | --texto | --altgr | --soltar | --roda | --acordar";

static LOG_FILE: OnceLock<Mutex<std::fs::File>> = OnceLock::new();

/// A partir daqui, o registro vai também para `path` (o serviço não tem console).
pub fn set_log_file(path: &Path) -> Result<(), String> {
    let f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("não consegui abrir {}: {e}", path.display()))?;
    let _ = LOG_FILE.set(Mutex::new(f));
    Ok(())
}

/// Uma linha no registro do programa, com a hora local.
pub fn log(msg: &str) {
    // SAFETY: GetLocalTime só preenche e devolve uma estrutura.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let line = format!(
        "[{:04}-{:02}-{:02} {:02}:{:02}:{:02}] {msg}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    );
    eprintln!("[{}", &line[12..]);
    if let Some(f) = LOG_FILE.get() {
        let mut f = f.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(f, "{line}");
    }
}

struct Args {
    cmd: String,
    config: Option<PathBuf>,
    data_dir: PathBuf,
    /// `--data-dir` veio na linha de comando.
    data_dir_given: bool,
    mode: Option<String>,
    monitor: Option<u32>,
    seconds: u64,
    split: bool,
    pipe: Option<String>,
    server_pid: Option<u32>,
    log: Option<PathBuf>,
}

fn parse_args(v: &[String]) -> Result<Args, String> {
    let cmd = v.first().ok_or(USAGE)?.clone();
    let (mut config, mut data_dir, mut monitor, mut seconds) = (None, None, None, 20);
    let mut mode = None;
    let (mut split, mut pipe, mut server_pid, mut log_file) = (false, None, None, None);
    let mut i = 1;
    while i < v.len() {
        if v[i] == "--split" {
            split = true;
            i += 1;
            continue;
        }
        if cmd == "diag-input" || cmd == "diag-clip" {
            let m = v[i]
                .strip_prefix("--")
                .ok_or_else(|| format!("opção desconhecida: {}\n{USAGE}", v[i]))?;
            // o diag-clip aceita mais de uma (`--arquivos --deixar`)
            mode = Some(match mode {
                Some(old) => format!("{old},{m}"),
                None => m.to_string(),
            });
            i += 1;
            continue;
        }
        let value = v
            .get(i + 1)
            .ok_or_else(|| format!("{} pede um valor\n{USAGE}", v[i]))?;
        match v[i].as_str() {
            "--config" => config = Some(PathBuf::from(value)),
            "--data-dir" => data_dir = Some(PathBuf::from(value)),
            "--monitor" => {
                monitor = Some(
                    value
                        .parse()
                        .map_err(|_| format!("monitor inválido: {value}"))?,
                )
            }
            "--seconds" => {
                seconds = value
                    .parse()
                    .map_err(|_| format!("tempo inválido: {value}"))?
            }
            "--pipe" => pipe = Some(value.clone()),
            "--server-pid" => {
                server_pid = Some(
                    value
                        .parse()
                        .map_err(|_| format!("processo inválido: {value}"))?,
                )
            }
            "--log" => log_file = Some(PathBuf::from(value)),
            other => return Err(format!("opção desconhecida: {other}\n{USAGE}")),
        }
        i += 2;
    }
    let data_dir_given = data_dir.is_some();
    let data_dir = match data_dir {
        Some(d) => d,
        None if cmd == "run" || cmd == "set-password" => PathBuf::from(
            std::env::var("LOCALAPPDATA").map_err(|_| "a variável LOCALAPPDATA não existe")?,
        )
        .join("RemDesk"),
        None => PathBuf::new(),
    };
    Ok(Args {
        cmd,
        config,
        data_dir,
        data_dir_given,
        mode,
        monitor,
        seconds,
        split,
        pipe,
        server_pid,
        log: log_file,
    })
}

/// As medidas da tela em pixels físicos, em cada monitor (Per-Monitor v2).
fn dpi_aware() {
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    // SAFETY: só muda uma configuração do próprio processo, antes de qualquer janela.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

fn main() -> ExitCode {
    dpi_aware();
    let v: Vec<String> = std::env::args().skip(1).collect();
    // o processo curto da escala (aberto pelo serviço com a conta do dono): argumentos próprios
    if v.first().map(String::as_str) == Some("display-scale") {
        return match displayscale::command_main(&v[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    let result = parse_args(&v).and_then(|a| match a.cmd.as_str() {
        "run" => run(a),
        "service" => service::run_dispatcher(),
        "helper" => helper(a),
        "set-password" => {
            let local = a.data_dir.clone();
            password_targets(
                a.data_dir_given.then_some(a.data_dir),
                install::service_installed(),
                install::is_admin(),
                local,
                install::program_data(),
            )
            .and_then(|dirs| set_password(&dirs))
        }
        "install" => install::install(),
        "uninstall" => install::uninstall(),
        "diag-video" => diag::run(a.monitor, a.seconds),
        "diag-input" => diag::input::run(a.mode.as_deref().unwrap_or("")),
        "diag-clip" => diag::clip(a.mode.as_deref().unwrap_or("")),
        "diag-audio" => diag::audio(a.seconds),
        "diag-scale" => displayscale::diag(a.seconds),
        "clip-reader" => clipreader::reader_main(),
        _ => Err(USAGE.to_string()),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("erro: {e}");
            ExitCode::from(1)
        }
    }
}

/// Onde gravar a senha. Com `--data-dir`, só lá. Com o serviço instalado, na pasta dele (é a
/// senha que vale) e na do programa comum, e isso pede administrador. Senão, na do programa
/// comum.
fn password_targets(
    given: Option<PathBuf>,
    service_installed: bool,
    admin: bool,
    local: PathBuf,
    service_dir: PathBuf,
) -> Result<Vec<PathBuf>, String> {
    if let Some(d) = given {
        return Ok(vec![d]);
    }
    if !service_installed {
        return Ok(vec![local]);
    }
    if !admin {
        return Err(
            "o serviço RemDesk está instalado e a senha que vale é a dele: abra o \
                    PowerShell como administrador e rode o comando de novo"
                .into(),
        );
    }
    Ok(vec![service_dir, local])
}

fn set_password(dirs: &[PathBuf]) -> Result<(), String> {
    let plain = console::read_password_twice()?;
    let hash = hash_password(&plain).map_err(|e| match e {
        PasswordError::TooShort => "a senha precisa ter pelo menos 10 letras".to_string(),
        PasswordError::TooLong => "a senha é grande demais (no máximo 1024 bytes)".to_string(),
        PasswordError::HashFailed => "não consegui gerar o resumo da senha".to_string(),
    })?;
    for dir in dirs {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("não consegui criar {}: {e}", dir.display()))?;
        let path = dir.join(PASSWORD_FILE);
        std::fs::write(&path, &hash)
            .map_err(|e| format!("não consegui gravar {}: {e}", path.display()))?;
        eprintln!(
            "Senha do RemDesk definida (só o resumo fica em {}).",
            path.display()
        );
    }
    Ok(())
}

fn read_config(path: &Path) -> Result<HostConfig, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("não consegui ler {}: {e}", path.display()))?;
    HostConfig::from_json(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("configuração inválida: {e:?}"))
}

fn run(a: Args) -> Result<(), String> {
    let config_path = a
        .config
        .as_deref()
        .ok_or_else(|| format!("falta --config\n{USAGE}"))?;
    let cfg = read_config(config_path)?;
    let dev = cfg.dev_loopback_effective(RunMode::Program);
    std::fs::create_dir_all(&a.data_dir)
        .map_err(|e| format!("não consegui criar {}: {e}", a.data_dir.display()))?;
    if !a.data_dir.join(PASSWORD_FILE).exists() {
        log("aviso: a senha do RemDesk ainda não foi definida; rode `remdesk set-password`");
    }
    check_weak_host();
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("não consegui iniciar: {e}"))?;
    let kind = if a.split {
        DeskKind::Split
    } else {
        DeskKind::Local
    };
    rt.block_on(serve(cfg, dev, a.data_dir, kind, Box::pin(ctrl_c())))
}

/// A barreira 1 (seção 6.5) depende de nenhuma placa aceitar pacotes endereçados a outra.
fn check_weak_host() {
    match winnet::weak_host_interfaces() {
        Ok(v) if v.is_empty() => {}
        Ok(v) => log(&format!(
            "aviso: estas interfaces aceitam pacotes endereçados a outra placa (WeakHostReceive ligado): {}. \
             A rede de casa pode alcançar o RemDesk por elas.",
            v.join(", ")
        )),
        Err(e) => log(&format!("aviso: não consegui conferir o WeakHostReceive: {e}")),
    }
}

/// O serviço instalado: configuração e dados em `dir` (`C:\ProgramData\RemDesk`), nunca o
/// modo de desenvolvimento, e o ajudante na sessão da tela.
pub fn run_as_service(dir: PathBuf, shutdown: Shutdown) -> Result<(), String> {
    let cfg = read_config(&dir.join("config.json"))?;
    let dev = cfg.dev_loopback_effective(RunMode::Service);
    if !dir.join(PASSWORD_FILE).exists() {
        log("aviso: a senha do RemDesk ainda não foi definida");
    }
    check_weak_host();
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("não consegui iniciar: {e}"))?;
    rt.block_on(serve(cfg, dev, dir, DeskKind::Service, shutdown))
}

fn helper(a: Args) -> Result<(), String> {
    if let Some(f) = &a.log {
        set_log_file(f)?;
    }
    let pipe = a.pipe.ok_or_else(|| format!("falta --pipe\n{USAGE}"))?;
    let server_pid = a
        .server_pid
        .ok_or_else(|| format!("falta --server-pid\n{USAGE}"))?;
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("não consegui iniciar: {e}"))?;
    rt.block_on(async {
        let c = service::connect_to_service(&pipe, server_pid).await?;
        log(&format!(
            "ajudante ligado ao serviço (processo {}; poderes especiais: {})",
            std::process::id(),
            service::own_privileges()
        ));
        helper::serve_helper(c, Arc::new(pipeline::RealDesk), std::process::id()).await;
        log("canal com o serviço fechado; ajudante encerrando");
        Ok(())
    })
}

pub type Shutdown = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Quem faz a captura, o vídeo e o mouse.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DeskKind {
    /// Este mesmo processo (programa comum).
    Local,
    /// Um ajudante desta conta, por um canal (`run --split`, para testar sem serviço).
    Split,
    /// Um ajudante na sessão da tela, ligado pelo serviço.
    Service,
}

async fn ctrl_c() {
    let _ = tokio::signal::ctrl_c().await;
    log("encerrando");
}

async fn serve(
    cfg: HostConfig,
    dev: bool,
    dir: PathBuf,
    kind: DeskKind,
    shutdown: Shutdown,
) -> Result<(), String> {
    // os arquivos: o programa comum e o modo dividido já são o dono; o serviço se passa por ele
    let files: Arc<dyn userfiles::UserFiles> = match kind {
        DeskKind::Service => Arc::new(userfiles::DiskFiles::session_user()),
        DeskKind::Local | DeskKind::Split => Arc::new(userfiles::DiskFiles::plain()),
    };
    let (desk, stop): (Arc<dyn pipeline::Desk>, _) = match kind {
        DeskKind::Local => (Arc::new(pipeline::RealDesk), None),
        DeskKind::Split => {
            let (hub, stop) = service::start_helpers(service::Mode::Split, None);
            (Arc::new(ipc::RemoteDesk::new(hub)), Some(stop))
        }
        DeskKind::Service => {
            let (hub, stop) =
                service::start_helpers(service::Mode::Service, Some(&dir.join("ajudante.log")));
            (Arc::new(ipc::RemoteDesk::new(hub)), Some(stop))
        }
    };
    // a escala: nasce antes de esperar o Tailscale, para devolver a de antes mesmo sem rede
    let ops: Arc<dyn scalekeeper::ScaleOps> = match kind {
        DeskKind::Service => Arc::new(scalekeeper::OwnerOps),
        DeskKind::Local | DeskKind::Split => Arc::new(scalekeeper::DirectOps),
    };
    let scale = scalekeeper::ScaleKeeper::new(ops, &dir);
    scale.spawn();
    let scale2 = scale.clone();
    let r = until_stopped(
        |graceful| serve_with(cfg, dev, dir, desk, files, scale2, graceful),
        shutdown,
        STOP_GRACE,
    )
    .await;
    // parando: a escala volta antes de o ajudante sair
    let _ = tokio::task::spawn_blocking(move || scale.release()).await;
    if let Some(h) = stop {
        // espera o ajudante sair antes de dizer que parou
        let _ = tokio::task::spawn_blocking(move || h.shutdown()).await;
    }
    r
}

/// Depois do pedido de parar, quanto tempo as conexões abertas têm para fechar.
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Roda `work` até ele acabar ou até `shutdown`. O pedido de parar vale em qualquer ponto
/// (inclusive enquanto o programa espera o Tailscale ou o certificado): `work` recebe um aviso
/// para fechar com calma e, se não fechar em `grace`, é abandonado.
async fn until_stopped<F, W>(
    work: W,
    shutdown: Shutdown,
    grace: std::time::Duration,
) -> Result<(), String>
where
    W: FnOnce(Shutdown) -> F,
    F: Future<Output = Result<(), String>>,
{
    let (tx, rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        shutdown.await;
        let _ = tx.send(true);
    });
    let mut graceful_rx = rx.clone();
    let graceful: Shutdown = Box::pin(async move {
        let _ = graceful_rx.wait_for(|v| *v).await;
    });
    let mut fut = std::pin::pin!(work(graceful));
    let mut stop_rx = rx;
    tokio::select! {
        r = &mut fut => r,
        s = stop_rx.wait_for(|v| *v) => {
            if s.is_err() {
                // ninguém vai pedir para parar: segue até o trabalho acabar
                return fut.await;
            }
            match tokio::time::timeout(grace, &mut fut).await {
                Ok(r) => r,
                Err(_) => {
                    log("encerrando sem esperar as conexões abertas");
                    Ok(())
                }
            }
        }
    }
}

async fn serve_with(
    cfg: HostConfig,
    dev: bool,
    dir: PathBuf,
    desk: Arc<dyn pipeline::Desk>,
    files: Arc<dyn userfiles::UserFiles>,
    scale: Arc<scalekeeper::ScaleKeeper>,
    shutdown: Shutdown,
) -> Result<(), String> {
    let tailnet: Arc<dyn Tailnet> = Arc::new(CliTailnet);
    let site = Site::for_config(&cfg, dev);
    if dev {
        let ListenStep::Bind(addr) = next_step(None, false, cfg.port, true) else {
            return Err("modo de desenvolvimento sem endereço".into());
        };
        let own = tailnet.own_addrs().await;
        let state = AppState::new(cfg, tailnet, dir, own, true, site, desk, files, scale);
        let tcp = TcpListener::bind(addr)
            .await
            .map_err(|e| format!("não consegui escutar em {addr}: {e}"))?;
        log(&format!(
            "RemDesk no ar, modo de desenvolvimento: http://{addr}/"
        ));
        let tcp = tcp.tap_io(|s| {
            let _ = s.set_nodelay(true);
        });
        let app = server::router(state).into_make_service_with_connect_info::<SocketAddr>();
        return axum::serve(tcp, app)
            .with_graceful_shutdown(shutdown)
            .await
            .map_err(|e| e.to_string());
    }

    let cert_dir = dir.join("cert");
    std::fs::create_dir_all(&cert_dir)
        .map_err(|e| format!("não consegui criar {}: {e}", cert_dir.display()))?;
    let store = Arc::new(tls::CertStore::new(&cert_dir, &cfg.name));
    let _ = store.load();
    let mut last = String::new();
    let mut say = |msg: String| {
        if msg != last {
            log(&msg);
            last = msg;
        }
    };
    // espera o Tailscale e o certificado, e só então escuta; um erro ao escutar (o Tailscale
    // caiu entre uma coisa e outra) também é esperado, nunca o fim do programa
    let (addr, tcp) = loop {
        match next_step(tailnet.own_v4().await, store.ready(), cfg.port, false) {
            ListenStep::WaitTailscale => {
                say("esperando o Tailscale conectar…".into());
                tokio::time::sleep(RETRY_EVERY).await;
            }
            ListenStep::FetchCert => {
                say("pedindo o certificado ao Tailscale…".into());
                let got = tailnet
                    .fetch_cert(&cfg.name, &store.crt, &store.key)
                    .await
                    .and_then(|_| store.load());
                match got {
                    Ok(_) => say("certificado pronto".into()),
                    Err(e) => {
                        say(format!("certificado: {e}"));
                        tokio::time::sleep(RETRY_EVERY).await;
                    }
                }
            }
            ListenStep::Bind(addr) => match TcpListener::bind(addr).await {
                Ok(tcp) => break (addr, tcp),
                Err(e) => {
                    say(format!(
                        "não consegui escutar em {addr}: {e}; tentando de novo"
                    ));
                    tokio::time::sleep(RETRY_EVERY).await;
                }
            },
        }
    };

    let own = server::own_with_bound(tailnet.own_addrs().await, addr.ip());
    let state = AppState::new(
        cfg.clone(),
        tailnet.clone(),
        dir,
        own,
        false,
        site,
        desk,
        files,
        scale,
    );
    let listener = tls::TlsListener::start(tcp, tls::acceptor(store.clone())?, state.clone())
        .map_err(|e| format!("não consegui escutar em {addr}: {e}"))?;
    {
        let (t, s, name) = (tailnet.clone(), store.clone(), cfg.name.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(CERT_RECHECK_EVERY).await;
                match t
                    .fetch_cert(&name, &s.crt, &s.key)
                    .await
                    .and_then(|_| s.load())
                {
                    Ok(true) => log("certificado renovado"),
                    Ok(false) => {}
                    Err(e) => log(&format!("renovação do certificado: {e}")),
                }
            }
        });
    }
    log(&format!(
        "RemDesk no ar: https://{}/ (escutando só em {addr})",
        cfg.name
    ));
    let app = server::router(state).into_make_service_with_connect_info::<tls::TlsPeer>();
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod password_target_tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn sem_servico_a_senha_vai_para_o_programa_comum() {
        assert_eq!(
            password_targets(None, false, false, p("local"), p("servico")).unwrap(),
            vec![p("local")]
        );
    }

    #[test]
    fn com_o_servico_a_senha_vai_para_o_servico_e_para_o_programa_comum() {
        assert_eq!(
            password_targets(None, true, true, p("local"), p("servico")).unwrap(),
            vec![p("servico"), p("local")]
        );
    }

    #[test]
    fn com_o_servico_e_sem_administrador_avisa_em_vez_de_mudar_a_senha_errada() {
        let e = password_targets(None, true, false, p("local"), p("servico")).unwrap_err();
        assert!(e.contains("administrador"), "{e}");
    }

    #[test]
    fn pasta_dada_vale_sozinha() {
        assert_eq!(
            password_targets(Some(p("outra")), true, false, p("local"), p("servico")).unwrap(),
            vec![p("outra")]
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn stop_after(ms: u64) -> Shutdown {
        Box::pin(async move { tokio::time::sleep(Duration::from_millis(ms)).await })
    }

    #[tokio::test]
    async fn parar_vale_mesmo_esperando_o_tailscale() {
        // um trabalho que nunca termina e ignora o aviso (como a espera pelo Tailscale)
        let t = Instant::now();
        let r = until_stopped(
            |_graceful| async { std::future::pending::<Result<(), String>>().await },
            stop_after(50),
            Duration::from_millis(200),
        )
        .await;
        assert!(r.is_ok());
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn parar_deixa_fechar_com_calma() {
        let t = Instant::now();
        let r = until_stopped(
            |graceful| async move {
                graceful.await;
                Err::<(), String>("fechou".into())
            },
            stop_after(50),
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(r, Err("fechou".into()));
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}
