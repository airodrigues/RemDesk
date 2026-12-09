//! Quem pode falar com o agente: origem da conexão e cabeçalhos `Host` e
//! `Origin`.
//!
//! São funções puras; o servidor HTTP as aplica a cada pedido.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// O endereço pertence à rede do Tailscale?
///
/// IPv4 em `100.64.0.0/10` ou IPv6 em `fd7a:115c:a1e0::/48`. Um IPv6 que
/// embute um IPv4 (`::ffff:a.b.c.d`, como as conexões IPv4 chegam no Android)
/// é avaliado pelo IPv4.
pub fn is_tailscale(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 100 && o[1] & 0b1100_0000 == 64
        }
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// A conexão pode ser atendida? Só vinda do Tailscale; a própria máquina
/// (loopback) só com `allow_loopback`, que existe para os testes no PC.
pub fn source_allowed(ip: IpAddr, allow_loopback: bool) -> bool {
    is_tailscale(ip) || (allow_loopback && ip.to_canonical().is_loopback())
}

/// O cabeçalho `Host` é um dos nomes pelos quais o agente é alcançado?
///
/// Protege contra um site externo que aponte o próprio nome para o endereço
/// do agente. Aceita: IP literal que passa em [`source_allowed`], nome sem
/// ponto (nome curto do Tailscale) e nome terminado em `.ts.net`.
pub fn host_allowed(host_header: &str, allow_loopback: bool) -> bool {
    match parse_host(host_header) {
        Some(Host::Ip(ip)) => source_allowed(ip, allow_loopback),
        Some(Host::Name(name)) => {
            is_hostname(name)
                && (!name.contains('.') || name.to_ascii_lowercase().ends_with(".ts.net"))
        }
        None => false,
    }
}

/// O valor de um cabeçalho `Host`, já sem a porta.
enum Host<'a> {
    Ip(IpAddr),
    Name(&'a str),
}

/// Separa a porta e reconhece IP literal (`a.b.c.d` ou `[ipv6]`). Devolve
/// `None` se o cabeçalho for malformado.
fn parse_host(header: &str) -> Option<Host<'_>> {
    if let Some(rest) = header.strip_prefix('[') {
        let (addr, after) = rest.split_once(']')?;
        let port_ok = after.is_empty() || after.strip_prefix(':').is_some_and(is_port);
        if !port_ok {
            return None;
        }
        return addr.parse::<Ipv6Addr>().ok().map(|ip| Host::Ip(ip.into()));
    }
    let name = match header.rsplit_once(':') {
        Some((name, port)) if is_port(port) => name,
        Some(_) => return None,
        None => header,
    };
    Some(match name.parse::<Ipv4Addr>() {
        Ok(ip) => Host::Ip(ip.into()),
        Err(_) => Host::Name(name),
    })
}

fn is_port(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Nome de máquina bem formado: partes não vazias separadas por ponto, só
/// com letras, dígitos, `-` e `_`.
fn is_hostname(name: &str) -> bool {
    name.split('.').all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// O cabeçalho `Origin` combina com o `Host` do pedido?
///
/// Sem `Origin` (navegação direta) aceita. Com `Origin`, o host e a porta
/// dele precisam ser iguais ao `Host`; `"null"` é recusado.
pub fn origin_allowed(origin: Option<&str>, host_header: &str) -> bool {
    let Some(origin) = origin else {
        return true;
    };
    // Um `Origin` válido é `esquema://host[:porta]`, sem caminho.
    match origin.split_once("://") {
        Some((_scheme, authority)) => {
            !authority.is_empty() && authority.eq_ignore_ascii_case(host_header)
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn faixa_ipv4_do_tailscale() {
        for (addr, ok) in [
            ("100.64.0.1", true),
            ("100.127.255.254", true),
            ("100.63.255.255", false),
            ("100.128.0.1", false),
            ("192.168.31.5", false),
            ("127.0.0.1", false),
        ] {
            assert_eq!(is_tailscale(ip(addr)), ok, "{addr}");
        }
    }

    #[test]
    fn faixa_ipv6_do_tailscale() {
        for (addr, ok) in [
            ("fd7a:115c:a1e0::1", true),
            ("fd7a:115c:a1e0:ab12::7", true),
            ("fd7a:115c:a1e1::1", false),
            ("::ffff:100.64.0.1", true),
            ("::ffff:192.168.31.5", false),
            ("::1", false),
        ] {
            assert_eq!(is_tailscale(ip(addr)), ok, "{addr}");
        }
    }

    #[test]
    fn origem_do_tailscale_passa_e_a_rede_de_casa_nao() {
        assert!(source_allowed(ip("100.64.0.1"), false));
        assert!(source_allowed(ip("fd7a:115c:a1e0::1"), false));
        // No Android as conexões IPv4 chegam embutidas em IPv6.
        assert!(source_allowed(ip("::ffff:100.64.0.1"), false));
        assert!(!source_allowed(ip("::ffff:192.168.31.5"), false));
        assert!(!source_allowed(ip("192.168.31.5"), false));
        assert!(!source_allowed(ip("203.0.113.7"), false));
    }

    #[test]
    fn loopback_so_com_a_chave_de_teste() {
        assert!(!source_allowed(ip("127.0.0.1"), false));
        assert!(!source_allowed(ip("::1"), false));
        assert!(!source_allowed(ip("::ffff:127.0.0.1"), false));
        assert!(source_allowed(ip("127.0.0.1"), true));
        assert!(source_allowed(ip("::1"), true));
        assert!(source_allowed(ip("::ffff:127.0.0.1"), true));
        assert!(!source_allowed(ip("192.168.31.5"), true));
    }

    #[test]
    fn cabecalho_host() {
        for (h, ok) in [
            ("100.101.102.103:8765", true),
            ("s22:8765", true),
            ("s22", true),
            ("s22.tail1234.ts.net:8765", true),
            ("[fd7a:115c:a1e0::1]:8765", true),
            ("evil.example.com", false),
            ("192.168.31.50:8765", false),
            ("ts.net.evil.com:8765", false),
            ("", false),
        ] {
            assert_eq!(host_allowed(h, false), ok, "{h}");
        }
        assert!(host_allowed("127.0.0.1:8765", true));
        assert!(host_allowed("localhost:8765", true));
    }

    #[test]
    fn cabecalho_host_ignora_maiusculas() {
        assert!(host_allowed("Galaxy-S22:8765", false));
        assert!(host_allowed("Galaxy-S22.Tail1234.TS.NET:8765", false));
    }

    #[test]
    fn cabecalho_host_com_ip_literal_segue_a_regra_de_origem() {
        assert!(host_allowed("[fd7a:115c:a1e0::1]", false));
        assert!(!host_allowed("127.0.0.1:8765", false));
        assert!(!host_allowed("[::1]:8765", false));
        assert!(host_allowed("[::1]:8765", true));
        assert!(!host_allowed("[2001:db8::1]:8765", false));
    }

    #[test]
    fn cabecalho_host_malformado_e_recusado() {
        // Controle: o nome bem formado passa.
        assert!(host_allowed("s22:8765", false));
        for h in [
            ".ts.net",
            "ts.net",
            "s22..ts.net",
            "evil.com/.ts.net",
            "s22/x",
            "s 22",
            "s22:porta",
            ":8765",
            "[fd7a:115c:a1e0::1",
            "[fd7a:115c:a1e0::1]x",
            "[s22]:8765",
            "s22@evil.example.com",
        ] {
            assert!(!host_allowed(h, false), "{h}");
        }
    }

    #[test]
    fn cabecalho_origin() {
        assert!(origin_allowed(None, "s22:8765"));
        assert!(origin_allowed(Some("http://s22:8765"), "s22:8765"));
        assert!(!origin_allowed(Some("http://evil.example.com"), "s22:8765"));
        assert!(!origin_allowed(Some("http://s22:9999"), "s22:8765"));
        assert!(!origin_allowed(Some("null"), "s22:8765"));
    }

    #[test]
    fn cabecalho_origin_precisa_ser_um_endereco_completo() {
        // Controle: o endereço completo e igual ao Host passa.
        assert!(origin_allowed(Some("http://S22:8765"), "s22:8765"));
        assert!(!origin_allowed(Some(""), "s22:8765"));
        assert!(!origin_allowed(Some("s22:8765"), "s22:8765"));
        assert!(!origin_allowed(Some("http://s22:8765/caminho"), "s22:8765"));
        assert!(!origin_allowed(Some("http://"), ""));
    }
}
