//! Configuração do agente: porta, rede e a lista de máquinas.
//!
//! Chega como JSON, escrito pelo app (ou por um arquivo, no programa de PC).

use std::collections::HashSet;
use std::fmt;
use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

use crate::mac::MacAddr;

/// Porta em que o agente atende quando a configuração não diz outra.
pub const DEFAULT_PORT: u16 = 8765;

fn default_port() -> u16 {
    DEFAULT_PORT
}

/// Uma máquina que o agente sabe ligar.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MachineConfig {
    /// Identificador usado nos endereços da interface: só `a-z`, `0-9` e `-`.
    pub id: String,
    /// Nome mostrado na página.
    pub name: String,
    pub mac: MacAddr,
    /// Endereço usado pela sonda para saber se a máquina está ligada.
    pub ip: Ipv4Addr,
}

/// Configuração completa do agente.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AgentConfig {
    #[serde(default = "default_port")]
    pub port: u16,
    /// IP do Wi-Fi do aparelho, por onde o pacote de ligar sai.
    #[serde(default)]
    pub bind_ip: Option<Ipv4Addr>,
    /// Endereço de difusão da rede de casa.
    pub broadcast: Ipv4Addr,
    /// Aceita conexões da própria máquina. Só para testes no PC.
    #[serde(default)]
    pub allow_loopback: bool,
    #[serde(default)]
    pub machines: Vec<MachineConfig>,
}

/// O que há de errado com uma configuração.
#[derive(Debug, PartialEq)]
pub enum ConfigError {
    /// O texto não é um JSON válido para a configuração; traz o detalhe.
    Json(String),
    /// Uma máquina está sem identificador.
    EmptyId,
    /// O identificador tem caracteres fora de `a-z`, `0-9` e `-`.
    BadId(String),
    /// Duas máquinas têm o mesmo identificador.
    DuplicateId(String),
    /// A máquina com este identificador está sem nome.
    EmptyName(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(detalhe) => write!(f, "Configuração inválida: {detalhe}"),
            Self::EmptyId => f.write_str("Há uma máquina sem identificador."),
            Self::BadId(id) => write!(
                f,
                "Identificador \"{id}\" inválido: use só letras minúsculas sem acento, números e hífen."
            ),
            Self::DuplicateId(id) => write!(
                f,
                "Identificador \"{id}\" repetido: cada máquina precisa de um identificador diferente."
            ),
            Self::EmptyName(id) => write!(f, "A máquina \"{id}\" está sem nome."),
        }
    }
}

impl std::error::Error for ConfigError {}

impl AgentConfig {
    /// Lê e valida a configuração.
    pub fn from_json(s: &str) -> Result<Self, ConfigError> {
        let config: Self =
            serde_json::from_str(s).map_err(|e| ConfigError::Json(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    /// Confere as regras que o formato JSON sozinho não garante.
    fn validate(&self) -> Result<(), ConfigError> {
        let mut seen = HashSet::new();
        for machine in &self.machines {
            let id = machine.id.as_str();
            if id.is_empty() {
                return Err(ConfigError::EmptyId);
            }
            let valid = id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !valid {
                return Err(ConfigError::BadId(id.to_string()));
            }
            if !seen.insert(id) {
                return Err(ConfigError::DuplicateId(id.to_string()));
            }
            if machine.name.trim().is_empty() {
                return Err(ConfigError::EmptyName(id.to_string()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maquina(id: &str, name: &str) -> String {
        format!(r#"{{"id":"{id}","name":"{name}","mac":"AA:BB:CC:DD:EE:FF","ip":"192.0.2.10"}}"#)
    }

    fn config(maquinas: &[String]) -> String {
        format!(
            r#"{{"broadcast":"192.0.2.255","machines":[{}]}}"#,
            maquinas.join(",")
        )
    }

    #[test]
    fn le_config_minima_com_padroes() {
        let c = AgentConfig::from_json(r#"{"broadcast":"192.0.2.255"}"#).unwrap();
        assert_eq!(
            (c.port, c.bind_ip, c.allow_loopback, c.machines.len()),
            (8765, None, false, 0)
        );
        assert_eq!(c.broadcast, Ipv4Addr::new(192, 0, 2, 255));
    }

    #[test]
    fn le_config_completa() {
        let c = AgentConfig::from_json(
            r#"{"port":9000,"bind_ip":"192.0.2.7","broadcast":"192.0.2.255","allow_loopback":true,
                "machines":[{"id":"pc-1","name":"Meu PC","mac":"aa-bb-cc-dd-ee-ff","ip":"192.0.2.10"}]}"#,
        )
        .unwrap();
        assert_eq!(c.port, 9000);
        assert_eq!(c.bind_ip, Some(Ipv4Addr::new(192, 0, 2, 7)));
        assert!(c.allow_loopback);
        assert_eq!(
            c.machines,
            vec![MachineConfig {
                id: "pc-1".into(),
                name: "Meu PC".into(),
                mac: MacAddr([0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]),
                ip: Ipv4Addr::new(192, 0, 2, 10),
            }]
        );
    }

    #[test]
    fn recusa_ids_repetidos_e_invalidos() {
        let m = |id: &str| maquina(id, "X");
        assert_eq!(
            AgentConfig::from_json(&config(&[m("pc"), m("pc")])),
            Err(ConfigError::DuplicateId("pc".into()))
        );
        assert_eq!(
            AgentConfig::from_json(&config(&[m("Meu PC")])),
            Err(ConfigError::BadId("Meu PC".into()))
        );
        assert_eq!(
            AgentConfig::from_json(&config(&[m("")])),
            Err(ConfigError::EmptyId)
        );
    }

    #[test]
    fn id_so_aceita_minusculas_digitos_e_hifen() {
        for id in ["pc", "pc-1", "2", "desktop-da-sala"] {
            let c = AgentConfig::from_json(&config(&[maquina(id, "X")]));
            assert_eq!(c.map(|c| c.machines[0].id.clone()), Ok(id.to_string()), "{id}");
        }
        for id in ["PC", "pc_1", "pc 1", "pç", "pc/1", " pc"] {
            assert_eq!(
                AgentConfig::from_json(&config(&[maquina(id, "X")])),
                Err(ConfigError::BadId(id.into())),
                "{id}"
            );
        }
    }

    #[test]
    fn nome_vazio_e_recusado() {
        assert_eq!(
            AgentConfig::from_json(&config(&[maquina("pc", "")])),
            Err(ConfigError::EmptyName("pc".into()))
        );
        assert_eq!(
            AgentConfig::from_json(&config(&[maquina("pc", "   ")])),
            Err(ConfigError::EmptyName("pc".into()))
        );
    }

    #[test]
    fn nomes_repetidos_sao_aceitos_se_os_ids_diferem() {
        let c = AgentConfig::from_json(&config(&[maquina("pc-1", "PC"), maquina("pc-2", "PC")]))
            .unwrap();
        assert_eq!(c.machines.len(), 2);
    }

    #[test]
    fn json_quebrado_vira_erro_legivel() {
        assert!(matches!(
            AgentConfig::from_json("{"),
            Err(ConfigError::Json(_))
        ));
    }

    #[test]
    fn campo_obrigatorio_ausente_ou_valor_errado_vira_erro_de_json() {
        // Falta o endereço de difusão.
        assert!(matches!(
            AgentConfig::from_json(r#"{"machines":[]}"#),
            Err(ConfigError::Json(_))
        ));
        // MAC com um par a menos: a mensagem do MAC chega até o erro.
        let ruim = r#"{"broadcast":"192.0.2.255","machines":[{"id":"pc","name":"X","mac":"AA:BB:CC:DD:EE","ip":"192.0.2.10"}]}"#;
        match AgentConfig::from_json(ruim) {
            Err(ConfigError::Json(detalhe)) => {
                assert!(detalhe.contains("MAC inválido"), "{detalhe}")
            }
            outro => panic!("esperava erro de JSON, veio {outro:?}"),
        }
    }

    #[test]
    fn serializa_e_le_de_volta() {
        let texto = config(&[maquina("pc", "Meu PC")]);
        let c = AgentConfig::from_json(&texto).unwrap();
        let de_volta = AgentConfig::from_json(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(c, de_volta);
    }

    #[test]
    fn mensagens_de_erro_em_portugues_citam_o_que_esta_errado() {
        let json = ConfigError::Json("fim inesperado".into()).to_string();
        assert!(json.contains("Configuração inválida"), "{json}");
        assert!(json.contains("fim inesperado"), "{json}");

        let vazio = ConfigError::EmptyId.to_string();
        assert!(vazio.contains("sem identificador"), "{vazio}");

        let ruim = ConfigError::BadId("Meu PC".into()).to_string();
        assert!(ruim.contains("\"Meu PC\""), "{ruim}");
        assert!(ruim.contains("minúsculas"), "{ruim}");

        let repetido = ConfigError::DuplicateId("pc".into()).to_string();
        assert!(repetido.contains("\"pc\""), "{repetido}");
        assert!(repetido.contains("repetido"), "{repetido}");

        let sem_nome = ConfigError::EmptyName("pc".into()).to_string();
        assert!(sem_nome.contains("\"pc\""), "{sem_nome}");
        assert!(sem_nome.contains("sem nome"), "{sem_nome}");
    }
}
