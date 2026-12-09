//! Núcleo do agente RemDesk.
//!
//! Faz todo o trabalho de rede do agente que fica em casa: montar e enviar o
//! pacote mágico, sondar a máquina e servir a página de controle.

pub mod access;
pub mod agent;
pub mod config;
pub mod http;
pub mod mac;
pub mod machine;
pub mod probe;
pub mod wol;

pub use agent::{Agent, AgentError, AgentInfo, MachineStatus, StatusResponse, UdpWaker, Waker};
pub use config::{AgentConfig, ConfigError, MachineConfig, DEFAULT_PORT};
pub use mac::{MacAddr, MacParseError};
pub use machine::{LastWake, MachineState, PowerState, WakeResult, WAKE_TIMEOUT};
pub use probe::{ping_command, ping_succeeded, PingFlavor, PingProbe, Probe};
pub use wol::{magic_packet, send_magic_packet, send_rounds, wol_targets, WolRoute};
