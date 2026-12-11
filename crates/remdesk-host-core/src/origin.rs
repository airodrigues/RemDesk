//! Conferência dos cabeçalhos `Host` e `Origin` de cada pedido.
//!
//! A página só é aceita pelo nome exato da máquina (nunca pelo IP), e um pedido que muda
//! alguma coisa só vale vindo da própria página.

/// `Host` é o nome esperado, com ou sem a porta certa, sem diferenciar maiúsculas.
pub fn host_ok(host_header: &str, expected_host: &str, port: u16) -> bool {
    let name = match host_header.rsplit_once(':') {
        Some((name, p)) if p == port.to_string() => name,
        Some(_) => return false,
        None => host_header,
    };
    !name.is_empty() && name.eq_ignore_ascii_case(expected_host)
}

/// `Origin` ausente só vale se não for obrigatório; presente, tem de ser igual ao esperado.
/// O valor `"null"` (página aberta de arquivo ou de moldura isolada) é sempre recusado.
pub fn origin_ok(origin: Option<&str>, expected_origin: &str, required: bool) -> bool {
    match origin {
        None => !required,
        Some(o) => o != "null" && o.eq_ignore_ascii_case(expected_origin),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_so_pelo_nome_exato() {
        for (h, ok) in [
            ("pc.example.ts.net", true),
            ("pc.example.ts.net:443", true),
            ("PC.Example.TS.net", true),
            ("pc.example.ts.net:8443", false),
            ("pc", false),
            ("100.64.0.1", false),
            ("100.64.0.1:443", false),
            ("outro.example.ts.net", false),
            ("pc.example.ts.net.evil.com", false),
            ("", false),
        ] {
            assert_eq!(host_ok(h, "pc.example.ts.net", 443), ok, "{h}");
        }
    }

    #[test]
    fn origin_igual_ou_ausente() {
        let e = "https://pc.example.ts.net";
        assert!(origin_ok(None, e, false));
        assert!(!origin_ok(None, e, true));
        assert!(origin_ok(Some("https://pc.example.ts.net"), e, true));
        for o in [
            "http://pc.example.ts.net",
            "https://pc.example.ts.net:8443",
            "https://evil.example.com",
            "null",
            "",
        ] {
            assert!(!origin_ok(Some(o), e, false), "{o}");
        }
    }
}
