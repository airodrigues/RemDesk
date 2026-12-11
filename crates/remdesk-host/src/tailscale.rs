//! O Tailscale deste desktop, pelo programa de linha de comando dele.
//!
//! Chamado sempre pelo caminho completo, para outro programa com o mesmo nome no `PATH`
//! não se passar por ele.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use remdesk_host_core::identity::{parse_whois, WhoIs};

pub const TAILSCALE_EXE: &str = r"C:\Program Files\Tailscale\tailscale.exe";

#[async_trait]
pub trait Tailnet: Send + Sync {
    /// O endereço IPv4 deste desktop no Tailscale; `None` se o Tailscale não está conectado.
    async fn own_v4(&self) -> Option<Ipv4Addr>;
    /// Todos os endereços deste desktop no Tailscale.
    async fn own_addrs(&self) -> Vec<IpAddr>;
    /// Quem é o aparelho deste endereço (`tailscale whois --json`).
    async fn whois(&self, peer: SocketAddr) -> Option<WhoIs>;
    /// Pede (ou renova) o certificado HTTPS do nome da máquina.
    async fn fetch_cert(&self, name: &str, cert: &Path, key: &Path) -> Result<(), String>;
}

pub struct CliTailnet;

/// Sem janela de console piscando quando o programa roda escondido.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

async fn run(args: &[&str], limit: Duration) -> Result<String, String> {
    let mut cmd = tokio::process::Command::new(TAILSCALE_EXE);
    cmd.args(args)
        .kill_on_drop(true)
        .creation_flags(CREATE_NO_WINDOW);
    let out = tokio::time::timeout(limit, cmd.output())
        .await
        .map_err(|_| {
            format!(
                "tailscale {} não respondeu em {} s",
                args[0],
                limit.as_secs()
            )
        })?
        .map_err(|e| format!("não consegui rodar o tailscale: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "tailscale {} falhou: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn is_tailscale_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (o[1] & 0xC0) == 64
}

/// O IPv4 deste desktop no Tailscale, só com o Tailscale conectado. Desligado, o
/// `tailscale ip -4` ainda devolve o endereço antigo, que não está em placa nenhuma.
pub fn running_v4(status_json: &str) -> Option<Ipv4Addr> {
    let v: serde_json::Value = serde_json::from_str(status_json).ok()?;
    if v["BackendState"].as_str()? != "Running" {
        return None;
    }
    v["Self"]["TailscaleIPs"]
        .as_array()?
        .iter()
        .filter_map(|x| x.as_str()?.parse::<Ipv4Addr>().ok())
        .find(|ip| is_tailscale_v4(*ip))
}

#[async_trait]
impl Tailnet for CliTailnet {
    async fn own_v4(&self) -> Option<Ipv4Addr> {
        let out = run(&["status", "--json"], Duration::from_secs(10))
            .await
            .ok()?;
        running_v4(&out)
    }

    async fn own_addrs(&self) -> Vec<IpAddr> {
        match run(&["ip"], Duration::from_secs(10)).await {
            Ok(out) => out.lines().filter_map(|l| l.trim().parse().ok()).collect(),
            Err(_) => Vec::new(),
        }
    }

    async fn whois(&self, peer: SocketAddr) -> Option<WhoIs> {
        let ip = peer.ip().to_canonical().to_string();
        let out = run(&["whois", "--json", &ip], Duration::from_secs(10))
            .await
            .ok()?;
        parse_whois(&out)
    }

    async fn fetch_cert(&self, name: &str, cert: &Path, key: &Path) -> Result<(), String> {
        let (c, k) = (cert.to_string_lossy(), key.to_string_lossy());
        let args = [
            "cert",
            "--cert-file",
            c.as_ref(),
            "--key-file",
            k.as_ref(),
            name,
        ];
        run(&args, Duration::from_secs(120)).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_ha_endereco_com_o_tailscale_conectado() {
        let running = r#"{"BackendState":"Running","Self":{"TailscaleIPs":["fd7a:115c:a1e0::1","100.64.0.1"]}}"#;
        assert_eq!(running_v4(running), Some(Ipv4Addr::new(100, 64, 0, 1)));
        // desligado, o Tailscale ainda informa o endereço antigo: não vale
        let stopped = r#"{"BackendState":"Stopped","Self":{"TailscaleIPs":["100.64.0.1"]}}"#;
        assert_eq!(running_v4(stopped), None);
        assert_eq!(
            running_v4(r#"{"BackendState":"Running","Self":{"TailscaleIPs":["192.168.0.2"]}}"#),
            None
        );
        assert_eq!(running_v4("lixo"), None);
    }
}
