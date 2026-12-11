//! Para o modo `--servir-tailscale` (item G5 do Portão 0): HTTPS com o certificado do
//! Tailscale, escuta só no endereço do Tailscale e recusa de quem não tem o login do dono.
//! Descartável; não é código de produto. Reaproveita o que o `proto-rede` (G3) provou.

use crate::Res;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;

pub const TAILSCALE: &str = r"C:\Program Files\Tailscale\tailscale.exe";

pub struct Preparo {
    pub ip: Ipv4Addr,
    pub nome: String,
    /// Login do dono deste desktop no Tailscale: só ele entra.
    pub dono: String,
    pub aceitador: TlsAcceptor,
}

fn rodar(args: &[&str]) -> Res<String> {
    let s = std::process::Command::new(TAILSCALE).args(args).output()?;
    if !s.status.success() {
        return Err(format!("tailscale {} falhou: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&s.stderr).trim()).into());
    }
    Ok(String::from_utf8_lossy(&s.stdout).into_owned())
}

/// Lê endereço, nome e dono; carrega o certificado (pede só se não existe).
pub fn preparar() -> Res<Preparo> {
    let ip: Ipv4Addr = rodar(&["ip", "-4"])?.lines().next().ok_or("tailscale ip -4 não devolveu nada")?.trim().parse()?;
    let o = ip.octets();
    if !(o[0] == 100 && (o[1] & 0xC0) == 64) {
        return Err(format!("o endereço {ip} não está na faixa do Tailscale").into());
    }
    let status: serde_json::Value = serde_json::from_str(&rodar(&["status", "--json"])?)?;
    let nome = status["Self"]["DNSName"].as_str().ok_or("status sem Self.DNSName")?.trim_end_matches('.').to_string();
    let uid = status["Self"]["UserID"].as_u64().ok_or("status sem Self.UserID")?;
    let dono = status["User"][uid.to_string()]["LoginName"].as_str().ok_or("status sem o login do dono")?.to_string();
    let pasta = PathBuf::from(std::env::var("LOCALAPPDATA")?).join("RemDeskProto");
    std::fs::create_dir_all(&pasta)?;
    let crt = pasta.join(format!("{nome}.crt"));
    let key = pasta.join(format!("{nome}.key"));
    if !(crt.exists() && key.exists()) {
        rodar(&["cert", "--cert-file", &crt.to_string_lossy(), "--key-file", &key.to_string_lossy(), &nome])?;
    }
    Ok(Preparo { ip, nome, dono, aceitador: aceitador(&crt, &key)? })
}

/// HTTPS com o certificado e a chave destes arquivos.
pub fn aceitador(crt: &Path, key: &Path) -> Res<TlsAcceptor> {
    let mut cadeia = Vec::new();
    for c in CertificateDer::pem_file_iter(crt).map_err(|e| format!("não consegui ler o certificado: {e}"))? {
        cadeia.push(c.map_err(|e| format!("certificado ilegível: {e}"))?);
    }
    let chave = PrivateKeyDer::from_pem_file(key).map_err(|e| format!("não consegui ler a chave: {e}"))?;
    #[allow(deprecated)] // o ring não tem troca de chaves pós-quântica; ver o registro do G3
    let provedor = Arc::new(rustls::crypto::ring::default_provider());
    let mut cfg = rustls::ServerConfig::builder_with_provider(provedor).with_safe_default_protocol_versions()?.with_no_client_auth().with_single_cert(cadeia, chave)?;
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(cfg)))
}

/// Login e nome do aparelho que chegou deste endereço, pelo Tailscale.
pub async fn quem_e(endereco: SocketAddr) -> Result<(String, String), String> {
    let s = tokio::process::Command::new(TAILSCALE).args(["whois", "--json", &endereco.to_string()]).output().await.map_err(|e| e.to_string())?;
    if !s.status.success() {
        return Err(String::from_utf8_lossy(&s.stderr).trim().to_string());
    }
    let w: serde_json::Value = serde_json::from_slice(&s.stdout).map_err(|e| e.to_string())?;
    let login = w["UserProfile"]["LoginName"].as_str().unwrap_or("").to_string();
    let aparelho = w["Node"]["Name"].as_str().unwrap_or("").trim_end_matches('.').to_string();
    Ok((login, aparelho))
}

/// Ouvinte para o `axum::serve`: aceita a conexão, pergunta ao Tailscale quem é, recusa
/// (fecha sem resposta) quem não tem o login do dono, e só então faz o HTTPS.
pub struct Ouvinte {
    pub tcp: TcpListener,
    pub aceitador: TlsAcceptor,
    pub dono: String,
    pub registrar: Arc<dyn Fn(&str) + Send + Sync>,
}

impl Ouvinte {
    pub async fn novo(p: &Preparo, registrar: Arc<dyn Fn(&str) + Send + Sync>) -> Res<Self> {
        let tcp = TcpListener::bind(SocketAddr::new(IpAddr::V4(p.ip), 443)).await.map_err(|e| format!("não consegui escutar em {}:443: {e}", p.ip))?;
        Ok(Ouvinte { tcp, aceitador: p.aceitador.clone(), dono: p.dono.clone(), registrar })
    }
}

impl axum::serve::Listener for Ouvinte {
    type Io = TlsStream<tokio::net::TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let (tcp, quem) = match self.tcp.accept().await {
                Ok(x) => x,
                Err(e) => {
                    (self.registrar)(&format!("erro ao aceitar: {e}"));
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            };
            (self.registrar)(&format!("conexão TCP de {quem}; perguntando ao Tailscale quem é"));
            match quem_e(quem).await {
                Ok((login, aparelho)) if login == self.dono => {
                    (self.registrar)(&format!("conexão de {quem}: {aparelho}, login do dono; aceita"));
                }
                Ok((login, aparelho)) => {
                    (self.registrar)(&format!("conexão de {quem}: {aparelho}, login {login:?}, que não é o do dono; RECUSADA"));
                    continue;
                }
                Err(e) => {
                    (self.registrar)(&format!("conexão de {quem}: o Tailscale não reconheceu ({e}); RECUSADA"));
                    continue;
                }
            }
            let _ = tcp.set_nodelay(true);
            match tokio::time::timeout(Duration::from_secs(10), self.aceitador.accept(tcp)).await {
                Ok(Ok(tls)) => return (tls, quem),
                Ok(Err(e)) => (self.registrar)(&format!("conexão de {quem}: HTTPS falhou: {e}")),
                Err(_) => (self.registrar)(&format!("conexão de {quem}: HTTPS não completou em 10 s")),
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.tcp.local_addr()
    }
}
