//! Configuração do programa do desktop.

use serde::Deserialize;

fn default_port() -> u16 {
    443
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct HostConfig {
    /// Nome da máquina no Tailscale (a página só é aceita por ele).
    pub name: String,
    /// Login do dono no Tailscale.
    pub owner_login: String,
    #[serde(default = "default_port")]
    pub port: u16,
    /// Modo de desenvolvimento: escuta em `127.0.0.1:8770` e aceita o loopback.
    #[serde(default)]
    pub dev_loopback: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RunMode {
    Program,
    Service,
}

#[derive(Debug, PartialEq)]
pub enum ConfigError {
    Json(String),
    EmptyName,
    EmptyOwner,
}

impl HostConfig {
    pub fn from_json(s: &str) -> Result<Self, ConfigError> {
        let c: HostConfig =
            serde_json::from_str(s).map_err(|e| ConfigError::Json(e.to_string()))?;
        if c.name.trim().is_empty() {
            return Err(ConfigError::EmptyName);
        }
        if c.owner_login.trim().is_empty() {
            return Err(ConfigError::EmptyOwner);
        }
        Ok(c)
    }

    /// O serviço nunca aceita o modo de desenvolvimento.
    pub fn dev_loopback_effective(&self, mode: RunMode) -> bool {
        self.dev_loopback && mode == RunMode::Program
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_config_com_padroes() {
        let c = HostConfig::from_json(
            r#"{"name":"pc.example.ts.net","owner_login":"dono@example.com"}"#,
        )
        .unwrap();
        assert_eq!((c.port, c.dev_loopback), (443, false));
    }

    #[test]
    fn recusa_config_sem_nome_ou_sem_dono() {
        assert_eq!(
            HostConfig::from_json(r#"{"name":"","owner_login":"dono@example.com"}"#),
            Err(ConfigError::EmptyName)
        );
        assert_eq!(
            HostConfig::from_json(r#"{"name":"pc.example.ts.net","owner_login":" "}"#),
            Err(ConfigError::EmptyOwner)
        );
        assert!(matches!(
            HostConfig::from_json("{"),
            Err(ConfigError::Json(_))
        ));
    }

    #[test]
    fn o_servico_ignora_o_modo_de_desenvolvimento() {
        let c = HostConfig::from_json(
            r#"{"name":"pc.example.ts.net","owner_login":"dono@example.com","dev_loopback":true}"#,
        )
        .unwrap();
        assert!(c.dev_loopback_effective(RunMode::Program));
        assert!(!c.dev_loopback_effective(RunMode::Service));
    }
}
