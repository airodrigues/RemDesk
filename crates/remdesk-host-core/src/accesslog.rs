//! Registro de acessos e o "último acesso" da tela de senha.
//!
//! Uma linha JSON por evento. `ts` é a hora do sistema em segundos desde 1970 (só para
//! registrar "quando"). A tela de senha mostra o último acesso e quantas senhas erradas
//! houve desde então.

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum AccessEvent {
    Connect {
        ts: u64,
        addr: String,
    },
    Disconnect {
        ts: u64,
        addr: String,
    },
    WrongPassword {
        ts: u64,
        addr: String,
    },
    Blocked {
        ts: u64,
        addr: String,
    },
    /// "Encerrar sessão" na página.
    Logout {
        ts: u64,
        addr: String,
    },
}

#[derive(Debug, PartialEq, Serialize)]
pub struct LoginScreenInfo {
    pub last_access: Option<u64>,
    pub failed_since: u32,
}

pub fn line(ev: &AccessEvent) -> String {
    serde_json::to_string(ev).unwrap_or_default()
}

/// Linha estragada é pulada. Sem nenhum acesso, conta todas as senhas erradas.
pub fn summarize(log: &str) -> LoginScreenInfo {
    let mut info = LoginScreenInfo {
        last_access: None,
        failed_since: 0,
    };
    for ev in log
        .lines()
        .filter_map(|l| serde_json::from_str::<AccessEvent>(l).ok())
    {
        match ev {
            AccessEvent::Connect { ts, .. } => {
                info.last_access = Some(ts);
                info.failed_since = 0;
            }
            AccessEvent::WrongPassword { .. } => info.failed_since += 1,
            AccessEvent::Disconnect { .. }
            | AccessEvent::Blocked { .. }
            | AccessEvent::Logout { .. } => {}
        }
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ultimo_acesso_e_erros_desde_entao() {
        let a = |ev| line(&ev) + "\n";
        let addr = || "100.64.0.7".to_string();
        let log = a(AccessEvent::WrongPassword {
            ts: 10,
            addr: addr(),
        }) + &a(AccessEvent::Connect {
            ts: 20,
            addr: addr(),
        }) + &a(AccessEvent::Disconnect {
            ts: 30,
            addr: addr(),
        }) + "linha estragada\n"
            + &a(AccessEvent::WrongPassword {
                ts: 40,
                addr: addr(),
            })
            + &a(AccessEvent::Blocked {
                ts: 41,
                addr: addr(),
            })
            + &a(AccessEvent::WrongPassword {
                ts: 42,
                addr: addr(),
            });
        assert_eq!(
            summarize(&log),
            LoginScreenInfo {
                last_access: Some(20),
                failed_since: 2
            }
        );
        assert_eq!(
            summarize(""),
            LoginScreenInfo {
                last_access: None,
                failed_since: 0
            }
        );
    }

    #[test]
    fn encerrar_sessao_e_registrado_e_nao_conta() {
        let ev = AccessEvent::Logout {
            ts: 30,
            addr: "100.64.0.7".into(),
        };
        let l = line(&ev);
        assert_eq!(serde_json::from_str::<AccessEvent>(&l).unwrap(), ev);
        let log = line(&AccessEvent::Connect {
            ts: 20,
            addr: "a".into(),
        }) + "\n"
            + &l
            + "\n";
        assert_eq!(
            summarize(&log),
            LoginScreenInfo {
                last_access: Some(20),
                failed_since: 0
            }
        );
    }
}
