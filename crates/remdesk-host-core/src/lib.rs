//! Lógica pura do programa do desktop (fase 2). Nada aqui fala com o Windows nem com a rede:
//! tudo compila e testa em qualquer sistema.

pub mod accesslog;
pub mod clip;
pub mod config;
pub mod files;
pub mod geometry;
pub mod identity;
pub mod ipc;
pub mod keys;
pub mod limiter;
pub mod listen;
pub mod origin;
pub mod pacing;
pub mod password;
pub mod pressed;
pub mod proto;
pub mod scale;
pub mod session;
pub mod stats;

/// Identificador estável de um aparelho no Tailscale (o `StableID` do whois).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct DeviceId(pub String);
