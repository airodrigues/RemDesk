//! Núcleo do agente RemDesk.
//!
//! Faz todo o trabalho de rede do agente que fica em casa: montar e enviar o
//! pacote mágico, sondar a máquina e servir a página de controle.

pub mod mac;
pub mod probe;
pub mod wol;

pub use mac::{MacAddr, MacParseError};
pub use probe::{ping_command, ping_succeeded, PingFlavor, PingProbe, Probe};
pub use wol::{magic_packet, send_magic_packet, send_rounds, wol_targets, WolRoute};
