//! Quem pode entrar: a resposta do `tailscale whois` e a regra de admissão.
//!
//! Só entra um aparelho do Tailscale que pertence ao login do dono e não tem tag.
//! O próprio desktop é recusado pelo endereço, antes de olhar o whois, porque o whois
//! dele responde normalmente (lido em 2026-12-10, `tailscale` 1.106.4).

use std::net::IpAddr;

use serde_json::Value;

use crate::DeviceId;

/// O que o Tailscale diz de um aparelho.
#[derive(Clone, Debug, PartialEq)]
pub struct WhoIs {
    pub stable_id: String,
    /// Nome do aparelho, sem o ponto final que o Tailscale põe.
    pub node_name: String,
    pub login: String,
    /// Aparelho com tag não pertence a uma pessoa.
    pub tagged: bool,
}

/// Lê a saída de `tailscale whois --json`. Qualquer coisa fora do formato esperado é `None`.
fn text(x: Option<&Value>) -> Option<&str> {
    x.and_then(Value::as_str).filter(|s| !s.is_empty())
}

pub fn parse_whois(json: &str) -> Option<WhoIs> {
    let v: Value = serde_json::from_str(json).ok()?;
    let node = v.get("Node")?;
    let stable_id = text(node.get("StableID"))?.to_string();
    let node_name = text(node.get("Name"))?.trim_end_matches('.').to_string();
    let login = text(v.get("UserProfile").and_then(|u| u.get("LoginName")))?.to_string();
    let tagged = match node.get("Tags") {
        None | Some(Value::Null) => false,
        Some(Value::Array(a)) => !a.is_empty(),
        Some(_) => true,
    };
    Some(WhoIs {
        stable_id,
        node_name,
        login,
        tagged,
    })
}

#[derive(Debug, PartialEq)]
pub enum Refusal {
    Loopback,
    OwnMachine,
    UnknownDevice,
    Tagged,
    OtherLogin,
}

pub struct IdentityPolicy {
    pub owner_login: String,
    /// Endereços do próprio desktop no Tailscale.
    pub own_addrs: Vec<IpAddr>,
    /// Modo de desenvolvimento: aceita conexões de `127.0.0.1` e `::1`.
    pub dev_loopback: bool,
}

impl IdentityPolicy {
    pub fn admit(&self, peer: IpAddr, whois: Option<&WhoIs>) -> Result<DeviceId, Refusal> {
        let peer = peer.to_canonical();
        if peer.is_loopback() {
            return if self.dev_loopback {
                Ok(DeviceId("dev-loopback".into()))
            } else {
                Err(Refusal::Loopback)
            };
        }
        if self.own_addrs.iter().any(|a| a.to_canonical() == peer) {
            return Err(Refusal::OwnMachine);
        }
        let w = whois.ok_or(Refusal::UnknownDevice)?;
        if w.tagged {
            return Err(Refusal::Tagged);
        }
        if !w.login.eq_ignore_ascii_case(&self.owner_login) {
            return Err(Refusal::OtherLogin);
        }
        Ok(DeviceId(w.stable_id.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CEL: &str = r#"{"Node":{"StableID":"nABC","Name":"celular.example.ts.net.","Addresses":["100.64.0.7/32"]},"UserProfile":{"LoginName":"dono@example.com"},"CapMap":null}"#;
    fn pol(dev_loopback: bool) -> IdentityPolicy {
        IdentityPolicy {
            owner_login: "dono@example.com".into(),
            own_addrs: vec![
                "100.64.0.1".parse().unwrap(),
                "fd7a:115c:a1e0::1".parse().unwrap(),
            ],
            dev_loopback,
        }
    }
    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn le_a_resposta_do_whois() {
        assert_eq!(
            parse_whois(CEL),
            Some(WhoIs {
                stable_id: "nABC".into(),
                node_name: "celular.example.ts.net".into(),
                login: "dono@example.com".into(),
                tagged: false
            })
        );
    }

    #[test]
    fn tags_marcam_aparelho_sem_dono() {
        let j = CEL.replace(r#""StableID""#, r#""Tags":["tag:servidor"],"StableID""#);
        assert!(parse_whois(&j).unwrap().tagged);
    }

    #[test]
    fn resposta_ruim_e_none() {
        for s in ["", "{", "{}", r#"{"Node":{}}"#, "peer not found"] {
            assert_eq!(parse_whois(s), None, "{s}");
        }
    }

    #[test]
    fn admite_o_aparelho_do_dono() {
        assert_eq!(
            pol(false).admit(ip("100.64.0.7"), parse_whois(CEL).as_ref()),
            Ok(DeviceId("nABC".into()))
        );
        let maiusc = WhoIs {
            login: "Dono@Example.com".into(),
            ..parse_whois(CEL).unwrap()
        };
        assert!(pol(false).admit(ip("100.64.0.7"), Some(&maiusc)).is_ok());
    }

    #[test]
    fn recusas() {
        let w = parse_whois(CEL).unwrap();
        let p = pol(false);
        assert_eq!(p.admit(ip("100.64.0.9"), None), Err(Refusal::UnknownDevice));
        assert_eq!(
            p.admit(
                ip("100.64.0.7"),
                Some(&WhoIs {
                    login: "outra@example.com".into(),
                    ..w.clone()
                })
            ),
            Err(Refusal::OtherLogin)
        );
        assert_eq!(
            p.admit(
                ip("100.64.0.7"),
                Some(&WhoIs {
                    tagged: true,
                    ..w.clone()
                })
            ),
            Err(Refusal::Tagged)
        );
        // o próprio desktop: recusado mesmo com um whois que diz que é do dono
        assert_eq!(
            p.admit(ip("100.64.0.1"), Some(&w)),
            Err(Refusal::OwnMachine)
        );
        assert_eq!(
            p.admit(ip("::ffff:100.64.0.1"), Some(&w)),
            Err(Refusal::OwnMachine)
        );
        assert_eq!(
            p.admit(ip("fd7a:115c:a1e0::1"), Some(&w)),
            Err(Refusal::OwnMachine)
        );
        assert_eq!(p.admit(ip("127.0.0.1"), Some(&w)), Err(Refusal::Loopback));
        assert_eq!(p.admit(ip("::1"), None), Err(Refusal::Loopback));
    }

    #[test]
    fn modo_de_desenvolvimento_so_abre_o_loopback() {
        assert_eq!(
            pol(true).admit(ip("127.0.0.1"), None),
            Ok(DeviceId("dev-loopback".into()))
        );
        assert_eq!(
            pol(true).admit(ip("100.64.0.9"), None),
            Err(Refusal::UnknownDevice)
        );
        assert_eq!(
            pol(true).admit(ip("100.64.0.1"), None),
            Err(Refusal::OwnMachine)
        );
    }
}
