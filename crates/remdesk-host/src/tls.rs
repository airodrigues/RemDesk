//! HTTPS com o certificado do Tailscale.
//!
//! O ouvinte aceita o TCP, pergunta ao Tailscale quem é e só faz o HTTPS com quem for
//! admitido. Cada conexão é tratada à parte, para uma lenta não segurar as outras.

use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;

use crate::log;
use crate::server::AppState;

/// O `ring`, sem o provedor padrão (que pediria CMake e NASM). Ajuste 7 do G9.3.
#[allow(deprecated)] // o `ring` não tem troca de chaves pós-quântica
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

type Loaded = Option<(Vec<u8>, Arc<CertifiedKey>)>;

/// O certificado em uso; trocado sem parar o servidor quando o arquivo muda.
pub struct CertStore {
    pub crt: PathBuf,
    pub key: PathBuf,
    current: RwLock<Loaded>,
}

impl fmt::Debug for CertStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CertStore({})", self.crt.display())
    }
}

impl CertStore {
    pub fn new(dir: &Path, name: &str) -> CertStore {
        CertStore {
            crt: dir.join(format!("{name}.crt")),
            key: dir.join(format!("{name}.key")),
            current: RwLock::new(None),
        }
    }

    /// Lê os arquivos. Devolve `true` se o certificado mudou.
    pub fn load(&self) -> Result<bool, String> {
        let crt =
            std::fs::read(&self.crt).map_err(|e| format!("não consegui ler o certificado: {e}"))?;
        if let Ok(g) = self.current.read() {
            if g.as_ref().is_some_and(|(old, _)| *old == crt) {
                return Ok(false);
            }
        }
        let key = std::fs::read(&self.key).map_err(|e| format!("não consegui ler a chave: {e}"))?;
        let chain = CertificateDer::pem_slice_iter(&crt)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("certificado ilegível: {e}"))?;
        if chain.is_empty() {
            return Err("o arquivo do certificado está vazio".into());
        }
        let key =
            PrivateKeyDer::from_pem_slice(&key).map_err(|e| format!("chave ilegível: {e}"))?;
        let ck = CertifiedKey::from_der(chain, key, &provider())
            .map_err(|e| format!("o certificado e a chave não combinam: {e}"))?;
        let mut g = self
            .current
            .write()
            .map_err(|_| "trava do certificado estragada".to_string())?;
        *g = Some((crt, Arc::new(ck)));
        Ok(true)
    }

    pub fn ready(&self) -> bool {
        self.current.read().map(|g| g.is_some()).unwrap_or(false)
    }
}

impl ResolvesServerCert for CertStore {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.current.read().ok()?.as_ref().map(|(_, k)| k.clone())
    }
}

pub fn acceptor(store: Arc<CertStore>) -> Result<TlsAcceptor, String> {
    let mut cfg = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_cert_resolver(store);
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(cfg)))
}

/// O endereço do aparelho de uma conexão HTTPS, para o `ConnectInfo` do roteador.
#[derive(Clone, Copy, Debug)]
pub struct TlsPeer(pub SocketAddr);

impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, TlsListener>>
    for TlsPeer
{
    fn connect_info(stream: axum::serve::IncomingStream<'_, TlsListener>) -> Self {
        TlsPeer(*stream.remote_addr())
    }
}

pub struct TlsListener {
    rx: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
    local: SocketAddr,
}

impl TlsListener {
    pub fn start(
        tcp: TcpListener,
        acceptor: TlsAcceptor,
        state: AppState,
    ) -> std::io::Result<TlsListener> {
        let local = tcp.local_addr()?;
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(async move {
            loop {
                let (sock, peer) = match tcp.accept().await {
                    Ok(x) => x,
                    Err(e) => {
                        log(&format!("erro ao aceitar conexão: {e}"));
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                };
                let (tx, acceptor, state) = (tx.clone(), acceptor.clone(), state.clone());
                tokio::spawn(async move {
                    let _ = sock.set_nodelay(true);
                    if let Err(why) = state.admit(peer).await {
                        log(&format!(
                            "conexão de {peer} recusada antes do HTTPS ({why:?})"
                        ));
                        return;
                    }
                    match tokio::time::timeout(Duration::from_secs(10), acceptor.accept(sock)).await
                    {
                        Ok(Ok(tls)) => {
                            let _ = tx.send((tls, peer)).await;
                        }
                        Ok(Err(e)) => log(&format!("conexão de {peer}: o HTTPS falhou: {e}")),
                        Err(_) => log(&format!("conexão de {peer}: o HTTPS não completou em 10 s")),
                    }
                });
            }
        });
        Ok(TlsListener { rx, local })
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.rx.recv().await {
            Some(x) => x,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sem_arquivo_nao_ha_certificado() {
        let dir = std::env::temp_dir().join(format!("remdesk-tls-{}", std::process::id()));
        let store = CertStore::new(&dir, "pc.example.ts.net");
        assert!(store.load().is_err());
        assert!(!store.ready());
        assert!(acceptor(Arc::new(store)).is_ok());
    }
}
