//! Limite de tentativas de senha, por aparelho.
//!
//! Erros 1 a 4 não bloqueiam; o 5º bloqueia por 60 s; cada erro seguinte dobra o bloqueio,
//! até 900 s. Quem chama consulta [`LoginLimiter::check`] **antes** de conferir a senha:
//! durante o bloqueio, nem a senha certa é conferida. O contador fica só na memória.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::DeviceId;

/// Erros seguidos que não bloqueiam; o seguinte bloqueia.
pub const FREE_FAILURES: u32 = 4;
pub const FIRST_BLOCK: Duration = Duration::from_secs(60);
pub const MAX_BLOCK: Duration = Duration::from_secs(900);

#[derive(Debug, PartialEq)]
pub enum Gate {
    Allowed,
    Blocked { retry_after_secs: u64 },
}

#[derive(Default)]
struct Record {
    failures: u32,
    blocked_until: Option<Instant>,
}

#[derive(Default)]
pub struct LoginLimiter {
    by_device: HashMap<DeviceId, Record>,
}

impl LoginLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pode tentar agora?
    pub fn check(&self, dev: &DeviceId, now: Instant) -> Gate {
        match self.by_device.get(dev).and_then(|r| r.blocked_until) {
            Some(until) if until > now => Gate::Blocked {
                retry_after_secs: ceil_secs(until - now),
            },
            _ => Gate::Allowed,
        }
    }

    /// Conta um erro e devolve o que passa a valer depois dele.
    pub fn on_failure(&mut self, dev: &DeviceId, now: Instant) -> Gate {
        let r = self.by_device.entry(dev.clone()).or_default();
        r.failures = r.failures.saturating_add(1);
        if r.failures <= FREE_FAILURES {
            return Gate::Allowed;
        }
        let block = block_for(r.failures - FREE_FAILURES);
        r.blocked_until = Some(now + block);
        Gate::Blocked {
            retry_after_secs: ceil_secs(block),
        }
    }

    /// A senha certa entrou por este aparelho: o contador dele volta a zero.
    pub fn on_success(&mut self, dev: &DeviceId) {
        self.by_device.remove(dev);
    }
}

/// Duração do n-ésimo bloqueio seguido (1 = o primeiro).
fn block_for(nth: u32) -> Duration {
    let doublings = nth.saturating_sub(1).min(16);
    FIRST_BLOCK.saturating_mul(1 << doublings).min(MAX_BLOCK)
}

fn ceil_secs(d: Duration) -> u64 {
    d.as_secs() + u64::from(d.subsec_nanos() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DeviceId;
    use std::time::{Duration, Instant};

    fn dev(s: &str) -> DeviceId {
        DeviceId(s.into())
    }
    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn quatro_erros_passam_o_quinto_bloqueia_60s() {
        let t = Instant::now();
        let mut l = LoginLimiter::new();
        let a = dev("a");
        for _ in 0..4 {
            assert_eq!(l.on_failure(&a, t), Gate::Allowed);
        }
        assert_eq!(
            l.on_failure(&a, t),
            Gate::Blocked {
                retry_after_secs: 60
            }
        );
        assert_eq!(
            l.check(&a, t + S(59)),
            Gate::Blocked {
                retry_after_secs: 1
            }
        );
        assert_eq!(l.check(&a, t + S(60)), Gate::Allowed);
    }

    #[test]
    fn cada_novo_erro_dobra_ate_15_minutos() {
        let mut t = Instant::now();
        let mut l = LoginLimiter::new();
        let a = dev("a");
        for _ in 0..4 {
            l.on_failure(&a, t);
        }
        for esperado in [60, 120, 240, 480, 900, 900] {
            assert_eq!(
                l.on_failure(&a, t),
                Gate::Blocked {
                    retry_after_secs: esperado
                }
            );
            t += S(esperado);
        }
    }

    #[test]
    fn o_bloqueio_e_por_aparelho() {
        let t = Instant::now();
        let mut l = LoginLimiter::new();
        for _ in 0..5 {
            l.on_failure(&dev("a"), t);
        }
        assert_eq!(l.check(&dev("b"), t), Gate::Allowed);
    }

    #[test]
    fn acerto_zera_so_aquele_aparelho() {
        let t = Instant::now();
        let mut l = LoginLimiter::new();
        for _ in 0..4 {
            l.on_failure(&dev("a"), t);
            l.on_failure(&dev("b"), t);
        }
        l.on_success(&dev("a"));
        assert_eq!(l.on_failure(&dev("a"), t), Gate::Allowed);
        assert_eq!(
            l.on_failure(&dev("b"), t),
            Gate::Blocked {
                retry_after_secs: 60
            }
        );
    }
}
