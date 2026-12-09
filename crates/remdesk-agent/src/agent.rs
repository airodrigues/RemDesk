//! O agente: junta a configuração, o estado de cada máquina, a sonda e o
//! envio do pacote de ligar.

use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::config::{AgentConfig, MachineConfig};
use crate::mac::MacAddr;
use crate::machine::{LastWake, MachineState, PowerState};
use crate::probe::Probe;
use crate::wol::{send_magic_packet, WolRoute};

/// Intervalo entre sondas quando nenhuma máquina está "ligando".
pub const PROBE_INTERVAL_IDLE: Duration = Duration::from_secs(5);
/// Intervalo entre sondas enquanto alguma máquina está "ligando".
pub const PROBE_INTERVAL_WAKING: Duration = Duration::from_secs(2);
/// Quantas sondas seguidas sem resposta derrubam o estado "ligada". Uma só
/// não basta: um ping perdido é comum em Wi-Fi.
const MISSES_TO_DROP_ON: u32 = 2;

/// Forma de mandar uma máquina ligar.
///
/// É uma abstração para os testes contarem os envios sem tocar na rede.
#[async_trait::async_trait]
pub trait Waker: Send + Sync {
    async fn wake(&self, mac: MacAddr) -> io::Result<()>;
}

/// Envia o pacote mágico por UDP pela rota dada.
pub struct UdpWaker {
    pub route: WolRoute,
}

#[async_trait::async_trait]
impl Waker for UdpWaker {
    async fn wake(&self, mac: MacAddr) -> io::Result<()> {
        send_magic_packet(mac, &self.route).await
    }
}

/// Por que um pedido de ligar não foi atendido.
#[derive(Debug)]
pub enum AgentError {
    /// Não há máquina com esse identificador.
    UnknownMachine,
    /// O pacote não saiu; traz o motivo.
    SendFailed(String),
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownMachine => f.write_str("máquina não encontrada"),
            Self::SendFailed(motivo) => write!(f, "não foi possível enviar o pacote: {motivo}"),
        }
    }
}

impl std::error::Error for AgentError {}

/// Dados do próprio agente.
#[derive(Serialize, Clone, Debug)]
pub struct AgentInfo {
    pub version: String,
    /// Há quantos segundos o agente está no ar.
    pub uptime_secs: u64,
}

/// Situação de uma máquina, como a página recebe.
#[derive(Serialize, Clone, Debug)]
pub struct MachineStatus {
    pub id: String,
    pub name: String,
    pub ip: Ipv4Addr,
    pub state: PowerState,
    /// Segundos desde o pedido de ligar, só enquanto "ligando".
    pub waking_elapsed_secs: Option<u64>,
    pub last_wake: Option<LastWake>,
}

/// Resposta de `GET /api/status`.
#[derive(Serialize, Clone, Debug)]
pub struct StatusResponse {
    pub agent: AgentInfo,
    pub machines: Vec<MachineStatus>,
}

/// O agente. Clonar é barato: os clones compartilham o mesmo estado.
#[derive(Clone)]
pub struct Agent {
    inner: Arc<Inner>,
}

struct Inner {
    config: AgentConfig,
    probe: Arc<dyn Probe>,
    waker: Arc<dyn Waker>,
    started: Instant,
    /// Uma entrada por máquina, na mesma ordem de `config.machines`.
    slots: Vec<Slot>,
}

struct Slot {
    /// Põe em fila os pedidos de ligar da mesma máquina: quem chega durante
    /// um envio espera e encontra a máquina já "ligando".
    wake_gate: tokio::sync::Mutex<()>,
    /// Estado da máquina. Trava curta, nunca mantida durante uma espera.
    tracked: Mutex<Tracked>,
}

struct Tracked {
    machine: MachineState,
    /// Sondas seguidas sem resposta enquanto "ligada".
    misses: u32,
}

impl Slot {
    fn new() -> Self {
        Self {
            wake_gate: tokio::sync::Mutex::new(()),
            tracked: Mutex::new(Tracked {
                machine: MachineState::new(),
                misses: 0,
            }),
        }
    }

    /// Um pânico com a trava na mão não deixa o estado pela metade (as
    /// mudanças são de um passo só), então a trava "envenenada" é usada assim
    /// mesmo, em vez de derrubar o agente.
    fn tracked(&self) -> MutexGuard<'_, Tracked> {
        self.tracked.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Aplica o resultado de uma sonda feita no instante `now`.
    fn apply_probe(&self, up: bool, now: Instant) {
        let mut tracked = self.tracked();
        if up || tracked.machine.power() != PowerState::On {
            tracked.misses = 0;
            tracked.machine.on_probe(up, now);
            return;
        }
        tracked.misses += 1;
        if tracked.misses >= MISSES_TO_DROP_ON {
            tracked.misses = 0;
            tracked.machine.on_probe(false, now);
        }
    }

    fn status(&self, config: &MachineConfig, now: Instant) -> MachineStatus {
        let tracked = self.tracked();
        MachineStatus {
            id: config.id.clone(),
            name: config.name.clone(),
            ip: config.ip,
            state: tracked.machine.power(),
            waking_elapsed_secs: tracked.machine.waking_elapsed_secs(now),
            last_wake: tracked.machine.last_wake().cloned(),
        }
    }
}

/// Hora do sistema em segundos desde 1970. Só para mostrar na página; o
/// tempo decorrido é sempre medido com `Instant`.
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Agent {
    pub fn new(config: AgentConfig, probe: Arc<dyn Probe>, waker: Arc<dyn Waker>) -> Self {
        let slots = config.machines.iter().map(|_| Slot::new()).collect();
        Self {
            inner: Arc::new(Inner {
                config,
                probe,
                waker,
                started: Instant::now(),
                slots,
            }),
        }
    }

    pub fn config(&self) -> &AgentConfig {
        &self.inner.config
    }

    /// As máquinas da configuração, cada uma com o seu estado.
    fn machines(&self) -> impl Iterator<Item = (&MachineConfig, &Slot)> {
        self.inner.config.machines.iter().zip(&self.inner.slots)
    }

    /// Estado do agente e de todas as máquinas, neste instante.
    pub fn status(&self) -> StatusResponse {
        let now = Instant::now();
        StatusResponse {
            agent: AgentInfo {
                version: env!("CARGO_PKG_VERSION").to_string(),
                uptime_secs: now.saturating_duration_since(self.inner.started).as_secs(),
            },
            machines: self
                .machines()
                .map(|(config, slot)| slot.status(config, now))
                .collect(),
        }
    }

    /// Pede para ligar a máquina `id` e devolve a situação dela.
    ///
    /// Se ela já está "ligando", não reenvia nem reinicia a contagem. Se o
    /// envio falhar, o estado não muda.
    pub async fn wake(&self, id: &str) -> Result<MachineStatus, AgentError> {
        let (config, slot) = self
            .machines()
            .find(|(config, _)| config.id == id)
            .ok_or(AgentError::UnknownMachine)?;
        // Um pedido de cada vez por máquina: o segundo espera o envio do
        // primeiro e encontra a máquina já "ligando".
        let _gate = slot.wake_gate.lock().await;
        let now = Instant::now();
        let now_unix = unix_now();
        // Pergunta a uma cópia se é para enviar. O estado de verdade só muda
        // depois que o pacote saiu; assim um envio que falha não deixa a
        // máquina "ligando", nem por um instante.
        let should_send = {
            let mut trial = slot.tracked().machine.clone();
            trial.on_wake_requested(now, now_unix)
        };
        if should_send {
            self.inner
                .waker
                .wake(config.mac)
                .await
                .map_err(|e| AgentError::SendFailed(e.to_string()))?;
            // A contagem parte do instante do pedido, não do fim do envio.
            slot.tracked().machine.on_wake_requested(now, now_unix);
        }
        Ok(slot.status(config, Instant::now()))
    }

    /// Sonda todas as máquinas uma vez e atualiza o estado de cada uma.
    pub async fn probe_once(&self) {
        // Todas ao mesmo tempo: uma máquina desligada leva 1 s para "não
        // responder" e não deve atrasar as outras.
        let mut probes = tokio::task::JoinSet::new();
        for (index, config) in self.inner.config.machines.iter().enumerate() {
            let probe = self.inner.probe.clone();
            let ip = config.ip;
            probes.spawn(async move { (index, probe.is_up(ip).await) });
        }
        while let Some(result) = probes.join_next().await {
            // Uma sonda que deu pânico não diz nada sobre a máquina.
            if let Ok((index, up)) = result {
                self.inner.slots[index].apply_probe(up, Instant::now());
            }
        }
    }

    /// Quanto esperar até a próxima rodada de sondas.
    pub fn probe_interval(&self) -> Duration {
        let waking = self
            .inner
            .slots
            .iter()
            .any(|slot| slot.tracked().machine.power() == PowerState::Waking);
        if waking {
            PROBE_INTERVAL_WAKING
        } else {
            PROBE_INTERVAL_IDLE
        }
    }

    /// Inicia a sondagem periódica. Quem chama guarda o `JoinHandle` e o
    /// aborta para parar.
    pub fn spawn_probe_loop(&self) -> tokio::task::JoinHandle<()> {
        let agent = self.clone();
        tokio::spawn(async move {
            loop {
                agent.probe_once().await;
                tokio::time::sleep(agent.probe_interval()).await;
            }
        })
    }
}

/// Dublês usados pelos testes deste módulo e pelos de `http`.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// IP da máquina de teste.
    pub const PC_IP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);

    /// Sonda com resposta ajustável por IP. Sem ajuste, não responde.
    #[derive(Default)]
    pub struct FakeProbe {
        up: Mutex<HashMap<Ipv4Addr, bool>>,
    }

    impl FakeProbe {
        pub fn set(&self, ip: Ipv4Addr, up: bool) {
            self.up.lock().unwrap().insert(ip, up);
        }
    }

    #[async_trait::async_trait]
    impl Probe for FakeProbe {
        async fn is_up(&self, ip: Ipv4Addr) -> bool {
            self.up.lock().unwrap().get(&ip).copied().unwrap_or(false)
        }
    }

    /// Conta os pedidos de envio; pode ser mandado falhar.
    #[derive(Default)]
    pub struct CountingWaker {
        count: AtomicUsize,
        fail: AtomicBool,
    }

    impl CountingWaker {
        pub fn count(&self) -> usize {
            self.count.load(Ordering::SeqCst)
        }

        pub fn set_fail(&self, fail: bool) {
            self.fail.store(fail, Ordering::SeqCst);
        }
    }

    #[async_trait::async_trait]
    impl Waker for CountingWaker {
        async fn wake(&self, _mac: MacAddr) -> io::Result<()> {
            self.count.fetch_add(1, Ordering::SeqCst);
            // Um envio de verdade demora; a pausa dá chance a um pedido
            // simultâneo de entrar no meio.
            tokio::time::sleep(Duration::from_millis(20)).await;
            if self.fail.load(Ordering::SeqCst) {
                return Err(io::Error::other("rede fora do ar"));
            }
            Ok(())
        }
    }

    /// Configuração com uma máquina, de id `pc`.
    pub fn config_com_pc() -> AgentConfig {
        AgentConfig::from_json(
            r#"{"broadcast":"192.0.2.255","machines":[
                {"id":"pc","name":"Desktop","mac":"AA:BB:CC:DD:EE:FF","ip":"192.0.2.10"}]}"#,
        )
        .unwrap()
    }

    /// Agente com os dublês, mais os dublês para o teste ajustar e conferir.
    pub fn agente(config: AgentConfig) -> (Agent, Arc<FakeProbe>, Arc<CountingWaker>) {
        let probe = Arc::new(FakeProbe::default());
        let waker = Arc::new(CountingWaker::default());
        let agent = Agent::new(config, probe.clone(), waker.clone());
        (agent, probe, waker)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::machine::WakeResult;

    fn estado(agent: &Agent) -> PowerState {
        agent.status().machines[0].state
    }

    #[tokio::test]
    async fn pedir_duas_vezes_envia_uma() {
        let (agent, _probe, waker) = agente(config_com_pc());
        let primeiro = agent.wake("pc").await.unwrap();
        let segundo = agent.wake("pc").await.unwrap();
        assert_eq!(waker.count(), 1);
        assert_eq!(primeiro.state, PowerState::Waking);
        assert_eq!(segundo.state, PowerState::Waking);
        assert_eq!(estado(&agent), PowerState::Waking);
        // A contagem e o registro são os do primeiro pedido.
        assert_eq!(segundo.last_wake, primeiro.last_wake);
        assert_eq!(
            primeiro.last_wake.map(|l| l.result),
            Some(WakeResult::Pending)
        );
    }

    #[tokio::test]
    async fn dois_pedidos_simultaneos_enviam_uma() {
        let (agent, _probe, waker) = agente(config_com_pc());
        let (a, b) = tokio::join!(agent.wake("pc"), agent.wake("pc"));
        assert_eq!(waker.count(), 1);
        assert_eq!(a.unwrap().state, PowerState::Waking);
        assert_eq!(b.unwrap().state, PowerState::Waking);
    }

    #[tokio::test]
    async fn id_desconhecido() {
        let (agent, _probe, waker) = agente(config_com_pc());
        assert!(matches!(
            agent.wake("outro").await,
            Err(AgentError::UnknownMachine)
        ));
        assert_eq!(waker.count(), 0);
    }

    #[tokio::test]
    async fn falha_no_envio_nao_vira_ligando() {
        let (agent, _probe, waker) = agente(config_com_pc());
        waker.set_fail(true);
        let erro = agent.wake("pc").await.unwrap_err();
        assert!(matches!(erro, AgentError::SendFailed(_)), "{erro:?}");
        assert_eq!(
            erro.to_string(),
            "não foi possível enviar o pacote: rede fora do ar"
        );
        let maquina = &agent.status().machines[0];
        assert_eq!(maquina.state, PowerState::Unknown);
        assert_eq!(maquina.waking_elapsed_secs, None);
        assert!(maquina.last_wake.is_none());
    }

    #[tokio::test]
    async fn falha_no_envio_nao_impede_o_pedido_seguinte() {
        let (agent, _probe, waker) = agente(config_com_pc());
        waker.set_fail(true);
        agent.wake("pc").await.unwrap_err();
        waker.set_fail(false);
        assert_eq!(agent.wake("pc").await.unwrap().state, PowerState::Waking);
        assert_eq!(waker.count(), 2);
    }

    #[tokio::test]
    async fn pedir_com_a_maquina_ligada_envia_e_continua_ligada() {
        let (agent, probe, waker) = agente(config_com_pc());
        probe.set(PC_IP, true);
        agent.probe_once().await;
        let status = agent.wake("pc").await.unwrap();
        assert_eq!(waker.count(), 1);
        assert_eq!(status.state, PowerState::On);
        assert!(status.last_wake.is_none());
    }

    /// Review Focus 4: o IP do Wi-Fi sumiu (192.0.2.10 não é desta máquina).
    /// Envio de verdade, sem dublê: tem que dar erro, não "ligando".
    #[tokio::test]
    async fn envio_real_por_ip_local_que_nao_existe_falha() {
        let config = config_com_pc();
        let waker = UdpWaker {
            route: WolRoute {
                bind_ip: Some(PC_IP),
                broadcast: config.broadcast,
            },
        };
        let agent = Agent::new(config, Arc::new(FakeProbe::default()), Arc::new(waker));
        let erro = agent.wake("pc").await.unwrap_err();
        assert!(matches!(erro, AgentError::SendFailed(_)), "{erro:?}");
        assert_eq!(estado(&agent), PowerState::Unknown);
    }

    #[tokio::test]
    async fn sonda_atualiza_o_estado() {
        let (agent, probe, _waker) = agente(config_com_pc());
        assert_eq!(estado(&agent), PowerState::Unknown);
        probe.set(PC_IP, true);
        agent.probe_once().await;
        assert_eq!(estado(&agent), PowerState::On);

        let (agent, _probe, _waker) = agente(config_com_pc());
        agent.probe_once().await;
        assert_eq!(estado(&agent), PowerState::Off);
    }

    #[tokio::test]
    async fn ligando_que_responde_fica_ligado_com_registro() {
        let (agent, probe, _waker) = agente(config_com_pc());
        agent.wake("pc").await.unwrap();
        agent.probe_once().await;
        assert_eq!(estado(&agent), PowerState::Waking);
        probe.set(PC_IP, true);
        agent.probe_once().await;
        let maquina = &agent.status().machines[0];
        assert_eq!(maquina.state, PowerState::On);
        assert_eq!(maquina.waking_elapsed_secs, None);
        assert!(matches!(
            maquina.last_wake.as_ref().map(|l| &l.result),
            Some(WakeResult::Answered { .. })
        ));
    }

    #[tokio::test]
    async fn ligado_so_cai_apos_duas_sondas_perdidas() {
        let (agent, probe, _waker) = agente(config_com_pc());
        probe.set(PC_IP, true);
        agent.probe_once().await;
        assert_eq!(estado(&agent), PowerState::On);

        probe.set(PC_IP, false);
        agent.probe_once().await;
        assert_eq!(
            estado(&agent),
            PowerState::On,
            "uma sonda perdida não derruba"
        );
        agent.probe_once().await;
        assert_eq!(estado(&agent), PowerState::Off);
    }

    #[tokio::test]
    async fn a_contagem_de_sondas_perdidas_zera_ao_responder() {
        let (agent, probe, _waker) = agente(config_com_pc());
        probe.set(PC_IP, true);
        agent.probe_once().await;

        probe.set(PC_IP, false);
        agent.probe_once().await;
        probe.set(PC_IP, true);
        agent.probe_once().await;
        probe.set(PC_IP, false);
        agent.probe_once().await;
        assert_eq!(estado(&agent), PowerState::On);
    }

    #[tokio::test]
    async fn intervalo_muda_enquanto_liga() {
        let (agent, _probe, _waker) = agente(config_com_pc());
        assert_eq!(agent.probe_interval(), Duration::from_secs(5));
        agent.wake("pc").await.unwrap();
        assert_eq!(agent.probe_interval(), Duration::from_secs(2));
    }

    #[tokio::test]
    async fn lista_vazia_devolve_status_vazio() {
        let config = AgentConfig::from_json(r#"{"broadcast":"192.0.2.255"}"#).unwrap();
        let (agent, _probe, _waker) = agente(config);
        agent.probe_once().await;
        let status = agent.status();
        assert!(status.machines.is_empty());
        assert_eq!(status.agent.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(agent.probe_interval(), Duration::from_secs(5));
    }

    #[tokio::test]
    async fn status_traz_os_dados_da_configuracao() {
        let (agent, _probe, _waker) = agente(config_com_pc());
        let status = agent.status();
        let maquina = &status.machines[0];
        assert_eq!(
            (maquina.id.as_str(), maquina.name.as_str(), maquina.ip),
            ("pc", "Desktop", PC_IP)
        );
        assert_eq!(agent.config().machines.len(), 1);
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["machines"][0]["state"], "unknown");
        assert_eq!(json["machines"][0]["ip"], "192.0.2.10");
        // O MAC não sai na interface.
        assert!(!json.to_string().to_lowercase().contains("aa:bb"));
    }

    #[tokio::test]
    async fn a_sondagem_periodica_atualiza_sozinha() {
        let (agent, probe, _waker) = agente(config_com_pc());
        probe.set(PC_IP, true);
        let tarefa = agent.spawn_probe_loop();
        let espera = tokio::time::timeout(Duration::from_secs(5), async {
            while estado(&agent) != PowerState::On {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        espera.await.expect("a sondagem periódica não rodou");
        tarefa.abort();
    }
}
