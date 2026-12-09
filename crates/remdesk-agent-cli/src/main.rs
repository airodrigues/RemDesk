//! Programa de PC do agente RemDesk.
//!
//! Roda o mesmo núcleo do app Android a partir de um arquivo de
//! configuração: serve a página, sonda as máquinas e envia o pacote de
//! ligar. Serve para testar no PC e para quem quiser deixar o agente em
//! outro aparelho que fique sempre ligado.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use remdesk_agent::{http, Agent, AgentConfig, PingProbe, UdpWaker, WolRoute};

const USO: &str = "Uso: remdesk-agent --config <arquivo.json>";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(mensagem) => {
            eprintln!("{mensagem}");
            ExitCode::from(1)
        }
    }
}

/// Faz tudo. O erro já vem como a frase que o usuário lê.
fn run() -> Result<(), String> {
    let path = config_path(std::env::args_os().skip(1))?;
    let config = load_config(&path)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("O agente não iniciou: {e}"))?;
    runtime.block_on(serve_until_ctrl_c(config))
}

/// O caminho do arquivo de configuração, tirado dos argumentos.
fn config_path(mut args: impl Iterator<Item = OsString>) -> Result<PathBuf, String> {
    match (args.next(), args.next(), args.next()) {
        (Some(flag), Some(path), None) if flag == "--config" => Ok(PathBuf::from(path)),
        _ => Err(USO.to_string()),
    }
}

fn load_config(path: &Path) -> Result<AgentConfig, String> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        format!(
            "Não foi possível ler o arquivo de configuração {}: {e}",
            path.display()
        )
    })?;
    // O Bloco de Notas e o PowerShell põem uma marca invisível no começo de
    // arquivos UTF-8; o JSON não a aceita.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    AgentConfig::from_json(text).map_err(|e| format!("{}: {e}", path.display()))
}

async fn serve_until_ctrl_c(config: AgentConfig) -> Result<(), String> {
    let failed_to_start = |e: std::io::Error| format!("O agente não iniciou: {e}");
    let listeners = http::bind(config.port).await.map_err(failed_to_start)?;
    // Com a porta 0 na configuração, o sistema escolheu uma.
    let port = listeners.local_addr().map_err(failed_to_start)?.port();

    println!("Agente RemDesk no ar na porta {port}.");
    println!(
        "Para usar, abra http://<nome deste computador no Tailscale>:{port}/ \
         em um aparelho da sua rede do Tailscale."
    );
    if config.allow_loopback {
        println!("Modo de teste: neste computador, http://127.0.0.1:{port}/ também abre.");
    }
    if !listeners.serves_ipv6() {
        eprintln!("Aviso: a porta não abriu por IPv6; o agente atende só por IPv4.");
    }
    println!("Para encerrar, aperte Ctrl+C.");

    let route = WolRoute {
        bind_ip: config.bind_ip,
        broadcast: config.broadcast,
    };
    let agent = Agent::new(config, Arc::new(PingProbe), Arc::new(UdpWaker { route }));
    let probes = agent.spawn_probe_loop();
    let served = http::serve(agent, listeners, ctrl_c()).await;
    probes.abort();
    served.map_err(|e| format!("O agente parou com erro: {e}"))?;
    println!("Agente encerrado.");
    Ok(())
}

/// Completa quando o usuário aperta Ctrl+C.
async fn ctrl_c() {
    if tokio::signal::ctrl_c().await.is_err() {
        eprintln!("Aviso: o Ctrl+C não está disponível; para encerrar, feche o programa.");
        std::future::pending::<()>().await;
    }
}
