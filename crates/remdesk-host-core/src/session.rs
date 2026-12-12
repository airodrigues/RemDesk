//! Sessão, reconexão sem senha e uma conexão por vez.
//!
//! Existe no máximo uma sessão. Ela nasce com a senha certa ([`SessionManager::open`]) e
//! recebe a conexão da página ([`SessionManager::attach`]). Sem conexão, o código da sessão
//! vale por até 300 s (contados da abertura ou da última queda); com conexão, não vence.
//! Uma sessão nova derruba a anterior, e a anterior não volta sozinha.

use std::time::{Duration, Instant};

use subtle::ConstantTimeEq;

use crate::DeviceId;

pub const RECONNECT_GRACE: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ConnId(pub u64);

#[derive(Debug, PartialEq)]
pub enum Attach {
    Ok {
        conn: ConnId,
        /// A conexão anterior da mesma sessão, que deve ser fechada.
        replaced: Option<ConnId>,
    },
    Refused,
}

struct Session {
    dev: DeviceId,
    token: String,
    conn: Option<ConnId>,
    /// Desde quando a sessão está sem conexão.
    idle_since: Instant,
}

pub struct SessionManager {
    session: Option<Session>,
    next_conn: u64,
}

impl Default for SessionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionManager {
    pub fn new() -> Self {
        Self {
            session: None,
            next_conn: 1,
        }
    }

    /// Depois da senha certa. Encerra a sessão anterior; devolve a conexão que deve receber
    /// "outro aparelho assumiu".
    pub fn open(&mut self, dev: DeviceId, token: String, now: Instant) -> Option<ConnId> {
        let old = self.session.take().and_then(|s| s.conn);
        self.session = Some(Session {
            dev,
            token,
            conn: None,
            idle_since: now,
        });
        old
    }

    /// Confere o código e o aparelho sem mudar nada (para recusar antes de abrir a conexão).
    pub fn accepts(&self, token: &str, dev: &DeviceId, now: Instant) -> bool {
        let Some(s) = self.session.as_ref() else {
            return false;
        };
        let token_ok: bool = token.as_bytes().ct_eq(s.token.as_bytes()).into();
        token_ok
            && s.dev == *dev
            && (s.conn.is_some() || now.saturating_duration_since(s.idle_since) < RECONNECT_GRACE)
    }

    /// Na abertura do WebSocket.
    pub fn attach(&mut self, token: &str, dev: &DeviceId, now: Instant) -> Attach {
        let Some(s) = self.session.as_mut() else {
            return Attach::Refused;
        };
        let token_ok: bool = token.as_bytes().ct_eq(s.token.as_bytes()).into();
        if !token_ok || s.dev != *dev {
            return Attach::Refused;
        }
        if s.conn.is_none() && now.saturating_duration_since(s.idle_since) >= RECONNECT_GRACE {
            self.session = None;
            return Attach::Refused;
        }
        let conn = ConnId(self.next_conn);
        self.next_conn += 1;
        let replaced = s.conn.replace(conn);
        Attach::Ok { conn, replaced }
    }

    /// O WebSocket fechou: começa a contagem dos 300 s, se `conn` ainda era a conexão atual.
    pub fn detach(&mut self, conn: ConnId, now: Instant) {
        if let Some(s) = self.session.as_mut() {
            if s.conn == Some(conn) {
                s.conn = None;
                s.idle_since = now;
            }
        }
    }

    /// "Encerrar sessão": apaga a sessão se o código e o aparelho batem. A conexão que
    /// estiver aberta não volta (o código deixou de valer).
    pub fn end(&mut self, token: &str, dev: &DeviceId) -> bool {
        let ok = self.session.as_ref().is_some_and(|s| {
            &s.dev == dev && bool::from(s.token.as_bytes().ct_eq(token.as_bytes()))
        });
        if ok {
            self.session = None;
        }
        ok
    }

    pub fn current(&self) -> Option<ConnId> {
        self.session.as_ref().and_then(|s| s.conn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(s: &str) -> DeviceId {
        DeviceId(s.into())
    }
    const S: fn(u64) -> Duration = Duration::from_secs;
    fn ok(a: Attach) -> ConnId {
        match a {
            Attach::Ok { conn, .. } => conn,
            _ => panic!("recusado"),
        }
    }

    #[test]
    fn sessao_nova_derruba_a_anterior_e_ela_nao_volta_sozinha() {
        let t = Instant::now();
        let mut m = SessionManager::new();
        assert_eq!(m.open(dev("a"), "tok-a".into(), t), None);
        let c1 = ok(m.attach("tok-a", &dev("a"), t));
        assert_eq!(m.open(dev("b"), "tok-b".into(), t), Some(c1));
        assert_eq!(m.attach("tok-a", &dev("a"), t), Attach::Refused);
        assert_eq!(m.current(), None);
        let c2 = ok(m.attach("tok-b", &dev("b"), t));
        m.detach(c1, t); // o fechamento atrasado da conexão antiga não afeta a nova
        assert_eq!(m.current(), Some(c2));
    }

    #[test]
    fn reconecta_sem_senha_por_ate_300_s() {
        let t = Instant::now();
        let mut m = SessionManager::new();
        m.open(dev("a"), "tok".into(), t);
        let c = ok(m.attach("tok", &dev("a"), t));
        m.detach(c, t + S(10));
        let c = ok(m.attach("tok", &dev("a"), t + S(309)));
        m.detach(c, t + S(400));
        assert_eq!(m.attach("tok", &dev("a"), t + S(700)), Attach::Refused);
    }

    #[test]
    fn sessao_aberta_e_nunca_usada_vence_em_300_s() {
        let t = Instant::now();
        let mut m = SessionManager::new();
        m.open(dev("a"), "tok".into(), t);
        assert_eq!(m.attach("tok", &dev("a"), t + S(300)), Attach::Refused);
    }

    #[test]
    fn codigo_de_outro_aparelho_ou_errado_e_recusado() {
        let t = Instant::now();
        let mut m = SessionManager::new();
        m.open(dev("a"), "tok".into(), t);
        assert_eq!(m.attach("tok", &dev("b"), t), Attach::Refused);
        for errado in ["", "to", "tok2", "TOK"] {
            assert_eq!(m.attach(errado, &dev("a"), t), Attach::Refused, "{errado}");
        }
        assert!(matches!(m.attach("tok", &dev("a"), t), Attach::Ok { .. }));
    }

    #[test]
    fn segunda_conexao_com_o_mesmo_codigo_substitui_a_primeira() {
        let t = Instant::now();
        let mut m = SessionManager::new();
        m.open(dev("a"), "tok".into(), t);
        let c1 = ok(m.attach("tok", &dev("a"), t));
        assert_eq!(
            m.attach("tok", &dev("a"), t),
            Attach::Ok {
                conn: ConnId(c1.0 + 1),
                replaced: Some(c1)
            }
        );
    }

    #[test]
    fn conferir_o_codigo_nao_mexe_na_sessao() {
        let t0 = Instant::now();
        let mut m = SessionManager::new();
        m.open(dev("a"), "tok".into(), t0);
        assert!(m.accepts("tok", &dev("a"), t0));
        assert!(!m.accepts("errado", &dev("a"), t0));
        assert!(!m.accepts("tok", &dev("b"), t0));
        assert!(!m.accepts("tok", &dev("a"), t0 + RECONNECT_GRACE));
        assert_eq!(m.current(), None);
        assert!(matches!(m.attach("tok", &dev("a"), t0), Attach::Ok { .. }));
        // com a conexão aberta, o código não vence
        assert!(m.accepts("tok", &dev("a"), t0 + RECONNECT_GRACE * 2));
    }

    #[test]
    fn encerrar_apaga_so_com_codigo_e_aparelho_certos() {
        let t = Instant::now();
        let mut m = SessionManager::new();
        m.open(dev("a"), "tok-a".into(), t);
        assert!(!m.end("tok-x", &dev("a")));
        assert!(!m.end("tok-a", &dev("b")));
        assert!(m.accepts("tok-a", &dev("a"), t));
        assert!(m.end("tok-a", &dev("a")));
        assert!(!m.accepts("tok-a", &dev("a"), t));
        assert!(!m.end("tok-a", &dev("a")));
    }
}
