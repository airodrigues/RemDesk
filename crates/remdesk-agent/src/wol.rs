//! Pacote mágico de Wake-on-LAN: montar e enviar.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use tokio::net::UdpSocket;

use crate::mac::MacAddr;

/// Porta UDP convencional do Wake-on-LAN.
pub const WOL_PORT: u16 = 9;
/// Quantas vezes o pacote é enviado a cada alvo.
pub const WOL_ROUNDS: u32 = 3;
/// Intervalo entre as rodadas de envio.
pub const WOL_GAP: Duration = Duration::from_millis(100);

/// Por onde o pacote sai e para onde vai.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WolRoute {
    /// Endereço local ao qual o soquete é ligado, para o pacote sair pela
    /// interface certa (o Wi-Fi) mesmo com uma VPN ativa. `None` deixa o
    /// sistema escolher.
    pub bind_ip: Option<Ipv4Addr>,
    /// Endereço de difusão da rede local.
    pub broadcast: Ipv4Addr,
}

/// Monta o pacote mágico: seis bytes `0xFF` seguidos do MAC repetido 16 vezes.
pub fn magic_packet(mac: MacAddr) -> [u8; 102] {
    let mut packet = [0xFFu8; 102];
    for chunk in packet[6..].chunks_exact_mut(6) {
        chunk.copy_from_slice(&mac.0);
    }
    packet
}

/// Alvos do envio: a difusão da rede e a difusão geral, sem repetir.
pub fn wol_targets(route: &WolRoute) -> Vec<SocketAddr> {
    let mut targets = vec![SocketAddr::V4(SocketAddrV4::new(route.broadcast, WOL_PORT))];
    if route.broadcast != Ipv4Addr::BROADCAST {
        targets.push(SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::BROADCAST,
            WOL_PORT,
        )));
    }
    targets
}

/// Envia `packet` a todos os `targets`, `rounds` vezes, com `gap` entre as rodadas.
pub async fn send_rounds(
    packet: &[u8],
    bind_ip: Option<Ipv4Addr>,
    targets: &[SocketAddr],
    rounds: u32,
    gap: Duration,
) -> io::Result<()> {
    let local = SocketAddrV4::new(bind_ip.unwrap_or(Ipv4Addr::UNSPECIFIED), 0);
    let socket = UdpSocket::bind(local).await?;
    socket.set_broadcast(true)?;
    for round in 0..rounds {
        if round > 0 {
            tokio::time::sleep(gap).await;
        }
        for target in targets {
            socket.send_to(packet, target).await?;
        }
    }
    Ok(())
}

/// Envia o pacote mágico de `mac` pela rota dada.
pub async fn send_magic_packet(mac: MacAddr, route: &WolRoute) -> io::Result<()> {
    send_rounds(
        &magic_packet(mac),
        route.bind_ip,
        &wol_targets(route),
        WOL_ROUNDS,
        WOL_GAP,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mac::MacAddr;
    use std::net::Ipv4Addr;
    use std::time::Duration;

    #[test]
    fn pacote_tem_102_bytes_no_formato_certo() {
        let p = magic_packet(MacAddr([1, 2, 3, 4, 5, 6]));
        assert_eq!(p.len(), 102);
        assert_eq!(&p[..6], &[0xFF; 6]);
        for i in 0..16 {
            assert_eq!(&p[6 + i * 6..12 + i * 6], &[1, 2, 3, 4, 5, 6]);
        }
    }

    #[test]
    fn alvos_sao_difusao_da_rede_e_geral_na_porta_9() {
        let r = WolRoute {
            bind_ip: None,
            broadcast: "192.0.2.255".parse().unwrap(),
        };
        assert_eq!(
            wol_targets(&r),
            vec![
                "192.0.2.255:9".parse().unwrap(),
                "255.255.255.255:9".parse().unwrap()
            ]
        );
    }

    #[test]
    fn alvos_nao_repetem_quando_difusao_ja_e_a_geral() {
        let r = WolRoute {
            bind_ip: None,
            broadcast: Ipv4Addr::BROADCAST,
        };
        assert_eq!(wol_targets(&r).len(), 1);
    }

    #[tokio::test]
    async fn envia_o_numero_de_rodadas_pedido() {
        let rx = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let alvo = rx.local_addr().unwrap();
        send_rounds(
            &[7u8; 102],
            Some(Ipv4Addr::LOCALHOST),
            &[alvo],
            3,
            Duration::from_millis(10),
        )
        .await
        .unwrap();
        let mut buf = [0u8; 200];
        for _ in 0..3 {
            let (n, _) = rx.recv_from(&mut buf).await.unwrap();
            assert_eq!(n, 102);
        }
    }
}
