//! Estado de uma máquina: desligada, ligando, ligada ou "não ligou".
//!
//! É lógica pura: não faz rede nem lê relógio. Quem chama informa o instante
//! (`Instant`, relógio monotônico) e o resultado da sonda.

use std::time::{Duration, Instant};

use serde::Serialize;

/// Quanto esperar por resposta depois do pedido de ligar antes de "não ligou".
pub const WAKE_TIMEOUT: Duration = Duration::from_secs(180);

/// Situação da máquina, como a página mostra.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerState {
    /// Ainda não houve sonda.
    Unknown,
    /// A sonda não respondeu.
    Off,
    /// Pacote enviado, aguardando resposta.
    Waking,
    /// A sonda respondeu.
    On,
    /// O tempo de espera esgotou sem resposta ("não ligou").
    Failed,
}

/// Como terminou o último pedido de ligar.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WakeResult {
    /// Ainda aguardando resposta.
    Pending,
    /// A máquina respondeu depois de `after_secs` segundos.
    Answered { after_secs: u64 },
    /// O tempo de espera esgotou.
    Timeout,
}

/// Registro do último pedido de ligar.
#[derive(Clone, PartialEq, Debug, Serialize)]
pub struct LastWake {
    /// Hora do pedido, em segundos desde 1970 (só para mostrar na página).
    pub at_unix: u64,
    pub result: WakeResult,
}

/// Estado de uma máquina e o registro do último pedido de ligar.
#[derive(Clone, Debug)]
pub struct MachineState {
    power: PowerState,
    waking_since: Option<Instant>,
    last_wake: Option<LastWake>,
}

impl MachineState {
    /// Começa em `Unknown`, sem último pedido.
    pub fn new() -> Self {
        Self {
            power: PowerState::Unknown,
            waking_since: None,
            last_wake: None,
        }
    }

    pub fn power(&self) -> PowerState {
        self.power
    }

    pub fn last_wake(&self) -> Option<&LastWake> {
        self.last_wake.as_ref()
    }

    /// Registra um pedido de ligar. Devolve `true` quando o pacote deve ser
    /// enviado.
    ///
    /// - "Ligando": não reenvia nem reinicia a contagem.
    /// - "Ligada": envia (não faz mal), mas o estado e o registro do último
    ///   pedido não mudam.
    /// - Demais estados: envia, passa a "ligando" e registra o pedido.
    pub fn on_wake_requested(&mut self, now: Instant, now_unix: u64) -> bool {
        match self.power {
            PowerState::Waking => false,
            PowerState::On => true,
            PowerState::Unknown | PowerState::Off | PowerState::Failed => {
                self.power = PowerState::Waking;
                self.waking_since = Some(now);
                self.last_wake = Some(LastWake {
                    at_unix: now_unix,
                    result: WakeResult::Pending,
                });
                true
            }
        }
    }

    /// Registra o resultado de uma sonda feita no instante `now`.
    pub fn on_probe(&mut self, up: bool, now: Instant) {
        let waited = self.waking_elapsed(now);
        if up {
            // Respondeu: está ligada, mesmo que a resposta chegue depois do
            // limite. Só um pedido em andamento vira "respondeu em N s".
            if let Some(waited) = waited {
                self.finish_wake(WakeResult::Answered {
                    after_secs: waited.as_secs(),
                });
            }
            self.power = PowerState::On;
            return;
        }
        match (self.power, waited) {
            (PowerState::Waking, Some(waited)) => {
                if waited >= WAKE_TIMEOUT {
                    self.finish_wake(WakeResult::Timeout);
                    self.power = PowerState::Failed;
                }
            }
            // "Não ligou" só sai com resposta ou com novo pedido.
            (PowerState::Failed, _) => {}
            _ => self.power = PowerState::Off,
        }
    }

    /// Segundos desde o pedido de ligar, só enquanto a máquina está "ligando".
    pub fn waking_elapsed_secs(&self, now: Instant) -> Option<u64> {
        self.waking_elapsed(now).map(|d| d.as_secs())
    }

    /// Tempo desde o pedido, enquanto "ligando". Um `now` anterior ao pedido
    /// conta como zero, em vez de dar pânico.
    fn waking_elapsed(&self, now: Instant) -> Option<Duration> {
        self.waking_since
            .map(|since| now.saturating_duration_since(since))
    }

    /// Encerra a contagem e grava o resultado no registro do último pedido.
    fn finish_wake(&mut self, result: WakeResult) {
        self.waking_since = None;
        if let Some(last) = self.last_wake.as_mut() {
            last.result = result;
        }
    }
}

impl Default for MachineState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// Máquina em `Off`: uma sonda sem resposta.
    fn desligada(t0: Instant) -> MachineState {
        let mut m = MachineState::new();
        m.on_probe(false, t0);
        assert_eq!(m.power(), PowerState::Off);
        m
    }

    /// Máquina em `Failed`: pedido em `t0` (hora 1000) e 180 s sem resposta.
    fn falhou(t0: Instant) -> MachineState {
        let mut m = MachineState::new();
        m.on_wake_requested(t0, 1000);
        m.on_probe(false, t0 + secs(180));
        assert_eq!(m.power(), PowerState::Failed);
        m
    }

    // --- Unknown ---

    #[test]
    fn desconhecido_com_pedido_envia_e_fica_ligando() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        assert_eq!(m.power(), PowerState::Unknown);
        assert!(m.last_wake().is_none());
        assert!(m.on_wake_requested(t0, 1000));
        assert_eq!(m.power(), PowerState::Waking);
        assert_eq!(
            m.last_wake(),
            Some(&LastWake { at_unix: 1000, result: WakeResult::Pending })
        );
        assert_eq!(m.waking_elapsed_secs(t0 + secs(7)), Some(7));
    }

    #[test]
    fn desconhecido_que_responde_fica_ligado() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_probe(true, t0);
        assert_eq!(m.power(), PowerState::On);
        assert!(m.last_wake().is_none());
    }

    #[test]
    fn desconhecido_que_nao_responde_fica_desligado() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_probe(false, t0);
        assert_eq!(m.power(), PowerState::Off);
        assert!(m.last_wake().is_none());
        assert_eq!(m.waking_elapsed_secs(t0 + secs(5)), None);
    }

    // --- Off ---

    #[test]
    fn desligado_com_pedido_envia_e_fica_ligando() {
        let t0 = Instant::now();
        let mut m = desligada(t0);
        assert!(m.on_wake_requested(t0 + secs(10), 1010));
        assert_eq!(m.power(), PowerState::Waking);
        assert_eq!(
            m.last_wake(),
            Some(&LastWake { at_unix: 1010, result: WakeResult::Pending })
        );
        assert_eq!(m.waking_elapsed_secs(t0 + secs(25)), Some(15));
    }

    #[test]
    fn desligado_que_responde_fica_ligado() {
        let t0 = Instant::now();
        let mut m = desligada(t0);
        m.on_probe(true, t0 + secs(5));
        assert_eq!(m.power(), PowerState::On);
    }

    #[test]
    fn desligado_que_nao_responde_continua_desligado() {
        let t0 = Instant::now();
        let mut m = desligada(t0);
        // Mesmo muito tempo depois: sem pedido não existe "não ligou".
        m.on_probe(false, t0 + secs(600));
        assert_eq!(m.power(), PowerState::Off);
        assert!(m.last_wake().is_none());
    }

    // --- Waking ---

    #[test]
    fn segundo_pedido_durante_ligando_nao_reenvia_nem_reinicia() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        assert!(m.on_wake_requested(t0, 1000));
        assert!(!m.on_wake_requested(t0 + secs(30), 1030));
        assert_eq!(m.power(), PowerState::Waking);
        assert_eq!(m.waking_elapsed_secs(t0 + secs(40)), Some(40));
        assert_eq!(m.last_wake().unwrap().at_unix, 1000);
    }

    #[test]
    fn resposta_registra_o_tempo() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_wake_requested(t0, 1000);
        m.on_probe(true, t0 + secs(38));
        assert_eq!(m.power(), PowerState::On);
        assert_eq!(
            m.last_wake().unwrap().result,
            WakeResult::Answered { after_secs: 38 }
        );
        assert_eq!(m.waking_elapsed_secs(t0 + secs(50)), None);
    }

    #[test]
    fn ligando_sem_resposta_antes_do_limite_continua_ligando() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_wake_requested(t0, 1000);
        m.on_probe(false, t0 + secs(60));
        assert_eq!(m.power(), PowerState::Waking);
        assert_eq!(m.last_wake().unwrap().result, WakeResult::Pending);
        assert_eq!(m.waking_elapsed_secs(t0 + secs(61)), Some(61));
    }

    #[test]
    fn esgota_exatamente_aos_180s() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_wake_requested(t0, 1000);
        m.on_probe(false, t0 + secs(179));
        assert_eq!(m.power(), PowerState::Waking);
        m.on_probe(false, t0 + secs(180));
        assert_eq!(m.power(), PowerState::Failed);
        assert_eq!(m.last_wake().unwrap().result, WakeResult::Timeout);
        assert_eq!(m.last_wake().unwrap().at_unix, 1000);
        assert_eq!(m.waking_elapsed_secs(t0 + secs(181)), None);
    }

    #[test]
    fn resposta_que_chega_depois_do_limite_ainda_conta_como_ligado() {
        // A primeira sonda depois do pedido só veio aos 200 s e respondeu:
        // a máquina ligou, então não é "não ligou".
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_wake_requested(t0, 1000);
        m.on_probe(true, t0 + secs(200));
        assert_eq!(m.power(), PowerState::On);
        assert_eq!(
            m.last_wake().unwrap().result,
            WakeResult::Answered { after_secs: 200 }
        );
    }

    #[test]
    fn sonda_com_instante_anterior_ao_pedido_nao_quebra() {
        // No agente, a sonda pode ter lido o relógio um instante antes do
        // pedido. Isso não pode dar pânico nem esgotar o tempo.
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_wake_requested(t0 + secs(1), 1000);
        m.on_probe(false, t0);
        assert_eq!(m.power(), PowerState::Waking);
        assert_eq!(m.waking_elapsed_secs(t0), Some(0));
    }

    // --- On ---

    #[test]
    fn pedido_com_maquina_ligada_envia_mas_nao_muda_nada() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_probe(true, t0);
        assert!(m.on_wake_requested(t0, 1000));
        assert_eq!(m.power(), PowerState::On);
        assert!(m.last_wake().is_none());
        assert_eq!(m.waking_elapsed_secs(t0 + secs(1)), None);
    }

    #[test]
    fn pedido_com_maquina_ligada_preserva_o_ultimo_comando() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_wake_requested(t0, 1000);
        m.on_probe(true, t0 + secs(38));
        assert!(m.on_wake_requested(t0 + secs(100), 1100));
        assert_eq!(m.power(), PowerState::On);
        assert_eq!(
            m.last_wake(),
            Some(&LastWake {
                at_unix: 1000,
                result: WakeResult::Answered { after_secs: 38 }
            })
        );
        assert_eq!(m.waking_elapsed_secs(t0 + secs(101)), None);
    }

    #[test]
    fn ligado_que_responde_continua_ligado() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_probe(true, t0);
        m.on_probe(true, t0 + secs(5));
        assert_eq!(m.power(), PowerState::On);
    }

    #[test]
    fn ligado_que_para_de_responder_fica_desligado() {
        let t0 = Instant::now();
        let mut m = MachineState::new();
        m.on_wake_requested(t0, 1000);
        m.on_probe(true, t0 + secs(38));
        m.on_probe(false, t0 + secs(500));
        assert_eq!(m.power(), PowerState::Off);
        // O registro do último comando não é apagado por desligar depois.
        assert_eq!(
            m.last_wake().unwrap().result,
            WakeResult::Answered { after_secs: 38 }
        );
    }

    // --- Failed ---

    #[test]
    fn falhou_continua_falhou_ate_responder_ou_novo_pedido() {
        let t0 = Instant::now();

        // Failed + não respondeu = Failed.
        let mut m = falhou(t0);
        m.on_probe(false, t0 + secs(400));
        assert_eq!(m.power(), PowerState::Failed);
        assert_eq!(m.last_wake().unwrap().result, WakeResult::Timeout);
        assert_eq!(m.waking_elapsed_secs(t0 + secs(401)), None);

        // Failed + respondeu = On. O último comando continua registrado como
        // esgotado: a resposta veio depois do prazo daquele pedido.
        let mut m = falhou(t0);
        m.on_probe(true, t0 + secs(400));
        assert_eq!(m.power(), PowerState::On);
        assert_eq!(
            m.last_wake(),
            Some(&LastWake { at_unix: 1000, result: WakeResult::Timeout })
        );

        // Failed + pedido = Waking, com nova contagem e novo registro.
        let mut m = falhou(t0);
        assert!(m.on_wake_requested(t0 + secs(300), 1300));
        assert_eq!(m.power(), PowerState::Waking);
        assert_eq!(
            m.last_wake(),
            Some(&LastWake { at_unix: 1300, result: WakeResult::Pending })
        );
        assert_eq!(m.waking_elapsed_secs(t0 + secs(310)), Some(10));
        // A contagem nova vale a partir do novo pedido, não do antigo.
        m.on_probe(false, t0 + secs(479));
        assert_eq!(m.power(), PowerState::Waking);
        m.on_probe(false, t0 + secs(480));
        assert_eq!(m.power(), PowerState::Failed);
    }

    // --- Formato que a página recebe ---

    #[test]
    fn serializa_em_minusculas() {
        assert_eq!(serde_json::to_string(&PowerState::Waking).unwrap(), "\"waking\"");
        assert_eq!(serde_json::to_string(&PowerState::Unknown).unwrap(), "\"unknown\"");
        assert_eq!(serde_json::to_string(&PowerState::Failed).unwrap(), "\"failed\"");
    }

    #[test]
    fn ultimo_comando_serializa_com_o_tipo_do_resultado() {
        let respondeu = LastWake {
            at_unix: 1000,
            result: WakeResult::Answered { after_secs: 38 },
        };
        assert_eq!(
            serde_json::to_string(&respondeu).unwrap(),
            r#"{"at_unix":1000,"result":{"kind":"answered","after_secs":38}}"#
        );
        assert_eq!(
            serde_json::to_string(&WakeResult::Pending).unwrap(),
            r#"{"kind":"pending"}"#
        );
        assert_eq!(
            serde_json::to_string(&WakeResult::Timeout).unwrap(),
            r#"{"kind":"timeout"}"#
        );
    }
}
