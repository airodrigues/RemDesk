//! Quando e onde escutar.
//!
//! O programa só escuta no endereço do Tailscale (ou, no modo de desenvolvimento, em
//! `127.0.0.1:8770`). Sem endereço do Tailscale, espera e tenta de novo para sempre; nunca
//! escuta em outro endereço.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

#[derive(Debug, PartialEq)]
pub enum ListenStep {
    WaitTailscale,
    FetchCert,
    Bind(SocketAddr),
}

pub const RETRY_EVERY: Duration = Duration::from_secs(2);
/// A cada tanto, quem chama roda `tailscale cert` de novo e recarrega o certificado se mudou.
pub const CERT_RECHECK_EVERY: Duration = Duration::from_secs(12 * 3600);
pub const DEV_PORT: u16 = 8770;

pub fn next_step(
    tailscale_v4: Option<Ipv4Addr>,
    cert_ready: bool,
    port: u16,
    dev_loopback: bool,
) -> ListenStep {
    if dev_loopback {
        return ListenStep::Bind(SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::LOCALHOST,
            DEV_PORT,
        )));
    }
    match (tailscale_v4, cert_ready) {
        (None, _) => ListenStep::WaitTailscale,
        (Some(_), false) => ListenStep::FetchCert,
        (Some(ip), true) => ListenStep::Bind(SocketAddr::V4(SocketAddrV4::new(ip, port))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn espera_o_tailscale_e_o_certificado_e_so_escuta_no_endereco_dele() {
        let ts: Ipv4Addr = "100.64.0.1".parse().unwrap();
        assert_eq!(
            next_step(None, false, 443, false),
            ListenStep::WaitTailscale
        );
        // sem endereço, nem com certificado
        assert_eq!(next_step(None, true, 443, false), ListenStep::WaitTailscale);
        assert_eq!(
            next_step(Some(ts), false, 443, false),
            ListenStep::FetchCert
        );
        assert_eq!(
            next_step(Some(ts), true, 443, false),
            ListenStep::Bind("100.64.0.1:443".parse().unwrap())
        );
    }

    #[test]
    fn modo_de_desenvolvimento_so_escuta_no_loopback() {
        assert_eq!(
            next_step(Some("100.64.0.1".parse().unwrap()), true, 443, true),
            ListenStep::Bind("127.0.0.1:8770".parse().unwrap())
        );
        assert_eq!(
            next_step(None, false, 443, true),
            ListenStep::Bind("127.0.0.1:8770".parse().unwrap())
        );
    }
}
