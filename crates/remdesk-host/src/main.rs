//! `remdesk`: o programa do RemDesk no desktop (etapa 1: programa comum).
//!
//! - `remdesk run --config <arquivo.json> [--data-dir <pasta>]`
//! - `remdesk set-password [--data-dir <pasta>]`

mod capture;
mod console;
mod diag;
mod encode;
mod h264;
mod inject;
mod pipeline;
mod pointer;
mod power;
mod refine;
mod server;
mod tailscale;
mod tls;
mod winnet;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use axum::serve::ListenerExt;
use remdesk_host_core::config::{HostConfig, RunMode};
use remdesk_host_core::listen::{next_step, ListenStep, CERT_RECHECK_EVERY, RETRY_EVERY};
use remdesk_host_core::password::{hash_password, PasswordError};
use tokio::net::TcpListener;

use server::{AppState, Site, PASSWORD_FILE};
use tailscale::{CliTailnet, Tailnet};

const USAGE: &str = "Uso:
  remdesk run --config <arquivo.json> [--data-dir <pasta>]
  remdesk set-password [--data-dir <pasta>]
  remdesk diag-video [--monitor <n>] [--seconds <s>]
  remdesk diag-input --cantos | --texto | --altgr | --soltar | --roda | --acordar";

/// Uma linha no registro do programa, com a hora local.
pub fn log(msg: &str) {
    // SAFETY: GetLocalTime só preenche e devolve uma estrutura.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    eprintln!("[{:02}:{:02}:{:02}] {msg}", t.wHour, t.wMinute, t.wSecond);
}

struct Args {
    cmd: String,
    config: Option<PathBuf>,
    data_dir: PathBuf,
    mode: Option<String>,
    monitor: Option<u32>,
    seconds: u64,
}

fn parse_args(v: &[String]) -> Result<Args, String> {
    let cmd = v.first().ok_or(USAGE)?.clone();
    let (mut config, mut data_dir, mut monitor, mut seconds) = (None, None, None, 20);
    let mut mode = None;
    let mut i = 1;
    while i < v.len() {
        if cmd == "diag-input" {
            let m = v[i]
                .strip_prefix("--")
                .ok_or_else(|| format!("opção desconhecida: {}\n{USAGE}", v[i]))?;
            mode = Some(m.to_string());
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
            other => return Err(format!("opção desconhecida: {other}\n{USAGE}")),
        }
        i += 2;
    }
    let data_dir = match data_dir {
        Some(d) => d,
        None => PathBuf::from(
            std::env::var("LOCALAPPDATA").map_err(|_| "a variável LOCALAPPDATA não existe")?,
        )
        .join("RemDesk"),
    };
    Ok(Args {
        cmd,
        config,
        data_dir,
        mode,
        monitor,
        seconds,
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
    let result = parse_args(&v).and_then(|a| match a.cmd.as_str() {
        "run" => run(a),
        "set-password" => set_password(&a.data_dir),
        "diag-video" => diag::run(a.monitor, a.seconds),
        "diag-input" => diag::input::run(a.mode.as_deref().unwrap_or("")),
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

fn set_password(dir: &Path) -> Result<(), String> {
    let plain = console::read_password_twice()?;
    let hash = hash_password(&plain).map_err(|e| match e {
        PasswordError::TooShort => "a senha precisa ter pelo menos 10 letras".to_string(),
        PasswordError::TooLong => "a senha é grande demais (no máximo 1024 bytes)".to_string(),
        PasswordError::HashFailed => "não consegui gerar o resumo da senha".to_string(),
    })?;
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("não consegui criar {}: {e}", dir.display()))?;
    let path = dir.join(PASSWORD_FILE);
    std::fs::write(&path, hash)
        .map_err(|e| format!("não consegui gravar {}: {e}", path.display()))?;
    eprintln!(
        "Senha do RemDesk definida (só o resumo fica em {}).",
        path.display()
    );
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
    match winnet::weak_host_interfaces() {
        Ok(v) if v.is_empty() => {}
        Ok(v) => log(&format!(
            "aviso: estas interfaces aceitam pacotes endereçados a outra placa (WeakHostReceive ligado): {}. \
             A rede de casa pode alcançar o RemDesk por elas.",
            v.join(", ")
        )),
        Err(e) => log(&format!("aviso: não consegui conferir o WeakHostReceive: {e}")),
    }
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("não consegui iniciar: {e}"))?;
    rt.block_on(serve(cfg, dev, a.data_dir))
}

async fn ctrl_c() {
    let _ = tokio::signal::ctrl_c().await;
    log("encerrando");
}

async fn serve(cfg: HostConfig, dev: bool, dir: PathBuf) -> Result<(), String> {
    let tailnet: Arc<dyn Tailnet> = Arc::new(CliTailnet);
    let site = Site::for_config(&cfg, dev);
    if dev {
        let ListenStep::Bind(addr) = next_step(None, false, cfg.port, true) else {
            return Err("modo de desenvolvimento sem endereço".into());
        };
        let own = tailnet.own_addrs().await;
        let state = AppState::new(
            cfg,
            tailnet,
            dir,
            own,
            true,
            site,
            Arc::new(pipeline::RealDesk),
        );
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
            .with_graceful_shutdown(ctrl_c())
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
        Arc::new(pipeline::RealDesk),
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
        .with_graceful_shutdown(ctrl_c())
        .await
        .map_err(|e| e.to_string())
}
