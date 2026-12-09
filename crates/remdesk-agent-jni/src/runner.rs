//! Liga e desliga o núcleo do agente dentro do app Android.
//!
//! Aqui não há nada de JNI: são funções comuns, testadas no PC. O estado é
//! global porque o app tem um núcleo só, e as funções nativas que o Kotlin
//! chama não carregam nenhum objeto de uma chamada para a outra.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use remdesk_agent::{http, Agent, AgentConfig, MacAddr, PingProbe, UdpWaker, Waker, WolRoute};
use tokio::runtime::Runtime;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Quanto `stop` espera o servidor terminar por bem antes de cortá-lo.
const STOP_WAIT: Duration = Duration::from_secs(5);

/// O núcleo em funcionamento.
struct Running {
    runtime: Runtime,
    agent: Agent,
    /// Avisa o servidor para parar.
    stop: oneshot::Sender<()>,
    served: JoinHandle<io::Result<()>>,
    probes: JoinHandle<()>,
}

static CORE: Mutex<Option<Running>> = Mutex::new(None);

/// Um pânico com a trava na mão não deixa o estado pela metade (ou há um
/// núcleo guardado, ou não há), então a trava "envenenada" é usada assim
/// mesmo.
fn core() -> MutexGuard<'static, Option<Running>> {
    CORE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Recusa todo pedido de ligar: o aparelho está sem Wi-Fi.
struct NoWifi;

#[async_trait::async_trait]
impl Waker for NoWifi {
    async fn wake(&self, _mac: MacAddr) -> io::Result<()> {
        Err(io::Error::other("o aparelho não está conectado ao Wi-Fi"))
    }
}

/// Quem envia o pacote de ligar, conforme a configuração.
///
/// No app, configuração sem `bind_ip` quer dizer aparelho sem Wi-Fi (é o
/// serviço Android que preenche esse campo com o IP do Wi-Fi). Enviar assim
/// mesmo deixaria o sistema escolher a saída: o pacote iria pelos dados
/// móveis ou pela VPN, não chegaria em casa, e a página mostraria "ligando"
/// à toa. Por isso o pedido é recusado com um erro que a página mostra.
fn waker_for(config: &AgentConfig) -> Arc<dyn Waker> {
    match config.bind_ip {
        Some(wifi_ip) => Arc::new(UdpWaker {
            route: WolRoute {
                bind_ip: Some(wifi_ip),
                broadcast: config.broadcast,
            },
        }),
        None => Arc::new(NoWifi),
    }
}

impl Running {
    fn start(config_json: &str) -> Result<Self, String> {
        let config = AgentConfig::from_json(config_json).map_err(|e| e.to_string())?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| format!("não foi possível iniciar o agente: {e}"))?;
        // Só segue com a porta aberta: daqui em diante não há mais o que
        // dar errado, e quem chamou pode confiar no `Ok`.
        let listeners = runtime
            .block_on(http::bind(config.port))
            .map_err(|e| e.to_string())?;
        let waker = waker_for(&config);
        let agent = Agent::new(config, Arc::new(PingProbe), waker);
        let (stop, stopped) = oneshot::channel::<()>();
        let (probes, served) = {
            let _inside = runtime.enter();
            let probes = agent.spawn_probe_loop();
            let served = tokio::spawn(http::serve(agent.clone(), listeners, async move {
                // Para também se quem avisaria sumiu.
                let _ = stopped.await;
            }));
            (probes, served)
        };
        Ok(Self {
            runtime,
            agent,
            stop,
            served,
            probes,
        })
    }

    /// Para tudo e só volta com a porta liberada.
    fn shut_down(self) {
        self.probes.abort();
        let _ = self.stop.send(());
        let mut served = self.served;
        self.runtime.block_on(async {
            if tokio::time::timeout(STOP_WAIT, &mut served).await.is_err() {
                // Não parou por bem: corta. A porta é liberada quando a
                // tarefa é desfeita.
                served.abort();
                let _ = served.await;
            }
        });
        self.runtime.shutdown_timeout(STOP_WAIT);
    }
}

/// Inicia o núcleo com a configuração dada (o JSON de `AgentConfig`).
///
/// Se já havia um núcleo rodando, ele é parado antes. Só devolve `Ok` com a
/// porta já aberta; no erro, nada fica rodando e a mensagem diz o motivo.
pub fn start(config_json: &str) -> Result<(), String> {
    let mut core = core();
    if let Some(previous) = core.take() {
        previous.shut_down();
    }
    *core = Some(Running::start(config_json)?);
    Ok(())
}

/// Para o núcleo e só volta com a porta liberada. Parado, não faz nada.
pub fn stop() {
    if let Some(running) = core().take() {
        running.shut_down();
    }
}

pub fn is_running() -> bool {
    core().is_some()
}

/// O mesmo JSON de `GET /api/status`, ou texto vazio com o núcleo parado.
pub fn status_json() -> String {
    core()
        .as_ref()
        .and_then(|running| serde_json::to_string(&running.agent.status()).ok())
        .unwrap_or_default()
}

/// Pede para ligar a máquina `id`, como o botão da página.
pub fn wake(id: &str) -> Result<(), String> {
    let core = core();
    let running = core.as_ref().ok_or("o agente está parado")?;
    running
        .runtime
        .block_on(running.agent.wake(id))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Mutex, MutexGuard};
    use std::time::Duration;

    /// O núcleo é um só para o processo inteiro: um teste de cada vez.
    static UM_DE_CADA_VEZ: Mutex<()> = Mutex::new(());

    /// Pega a vez e garante que o teste começa com o núcleo parado, mesmo
    /// que o teste anterior tenha falhado no meio.
    fn sozinho() -> MutexGuard<'static, ()> {
        let vez = UM_DE_CADA_VEZ.lock().unwrap_or_else(|e| e.into_inner());
        stop();
        vez
    }

    /// Uma porta que estava livre agora há pouco.
    fn porta_livre() -> u16 {
        TcpListener::bind("0.0.0.0:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    const MAQUINA: &str = r#"{"id":"pc","name":"PC","mac":"AA:BB:CC:DD:EE:FF","ip":"192.0.2.10"}"#;

    /// Configuração de teste: aceita pedidos desta máquina. `rede` são os
    /// campos de rede, já em JSON.
    fn config(porta: u16, rede: &str, maquinas: &str) -> String {
        format!(r#"{{"port":{porta},"allow_loopback":true,{rede},"machines":[{maquinas}]}}"#)
    }

    /// Como o serviço Android configura o núcleo quando há Wi-Fi.
    const COM_WIFI: &str = r#""bind_ip":"127.0.0.1","broadcast":"127.255.255.255""#;
    /// E quando não há.
    const SEM_WIFI: &str = r#""broadcast":"255.255.255.255""#;

    /// Como o estado "ligando" aparece no JSON de estado.
    const LIGANDO: &str = r#""state":"waking""#;

    fn config_simples(porta: u16) -> String {
        config(porta, COM_WIFI, "")
    }

    /// Pedido HTTP de verdade ao núcleo, por `127.0.0.1`. Devolve a resposta
    /// inteira, ou `None` se ninguém atende na porta.
    fn pedir(porta: u16, metodo: &str, caminho: &str) -> Option<String> {
        let mut stream = TcpStream::connect(("127.0.0.1", porta)).ok()?;
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let pedido = format!(
            "{metodo} {caminho} HTTP/1.1\r\nHost: 127.0.0.1:{porta}\r\nX-RemDesk: 1\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(pedido.as_bytes()).unwrap();
        let mut resposta = String::new();
        stream.read_to_string(&mut resposta).unwrap();
        Some(resposta)
    }

    fn responde(porta: u16) -> bool {
        pedir(porta, "GET", "/api/status").is_some_and(|r| r.starts_with("HTTP/1.1 200"))
    }

    #[test]
    fn inicia_responde_status_e_para() {
        let _vez = sozinho();
        let porta = porta_livre();
        assert_eq!(start(&config_simples(porta)), Ok(()));
        assert!(is_running());
        assert!(status_json().contains("\"machines\""), "{}", status_json());
        assert!(responde(porta));
        stop();
        assert!(!is_running());
        assert_eq!(status_json(), "");
        assert!(!responde(porta));
    }

    #[test]
    fn config_invalida_devolve_erro_legivel() {
        let _vez = sozinho();
        let erro = start("{").unwrap_err();
        assert!(erro.starts_with("Configuração inválida"), "{erro}");
        assert!(!is_running());
    }

    #[test]
    fn porta_ocupada_devolve_erro_legivel() {
        let _vez = sozinho();
        let ocupante = TcpListener::bind("0.0.0.0:0").unwrap();
        let porta = ocupante.local_addr().unwrap().port();
        let erro = start(&config_simples(porta)).unwrap_err();
        assert!(erro.contains(&porta.to_string()), "{erro}");
        assert!(erro.starts_with("não foi possível abrir a porta"), "{erro}");
        assert!(!is_running());
    }

    #[test]
    fn iniciar_de_novo_substitui_o_anterior() {
        let _vez = sozinho();
        let (a, b) = (porta_livre(), porta_livre());
        assert_eq!(start(&config_simples(a)), Ok(()));
        assert!(responde(a));
        assert_eq!(start(&config_simples(b)), Ok(()));
        assert!(responde(b));
        assert!(!responde(a), "o núcleo anterior continua atendendo");
        stop();
    }

    #[test]
    fn iniciar_com_erro_para_o_anterior() {
        let _vez = sozinho();
        let porta = porta_livre();
        assert_eq!(start(&config_simples(porta)), Ok(()));
        assert!(start("{").is_err());
        assert!(!is_running());
        assert!(!responde(porta));
    }

    #[test]
    fn reiniciar_na_mesma_porta_dez_vezes_nao_falha() {
        let _vez = sozinho();
        let porta = porta_livre();
        for volta in 0..10 {
            assert_eq!(start(&config_simples(porta)), Ok(()), "volta {volta}");
        }
        assert!(responde(porta));
        stop();
    }

    #[test]
    fn reiniciar_com_conexao_ociosa_aberta_nao_trava() {
        let _vez = sozinho();
        let porta = porta_livre();
        assert_eq!(start(&config_simples(porta)), Ok(()));
        // Um navegador que deixou a conexão aberta, sem pedir nada.
        let _ociosa = TcpStream::connect(("127.0.0.1", porta)).unwrap();
        assert_eq!(start(&config_simples(porta)), Ok(()));
        assert!(responde(porta));
        stop();
    }

    #[test]
    fn parar_parado_nao_faz_nada() {
        let _vez = sozinho();
        stop();
        stop();
        assert!(!is_running());
    }

    #[test]
    fn wake_parado_devolve_erro() {
        let _vez = sozinho();
        assert_eq!(wake("pc"), Err("o agente está parado".to_string()));
    }

    #[test]
    fn wake_de_maquina_desconhecida_devolve_erro() {
        let _vez = sozinho();
        assert_eq!(start(&config(porta_livre(), COM_WIFI, MAQUINA)), Ok(()));
        assert_eq!(wake("outra"), Err("máquina não encontrada".to_string()));
        stop();
    }

    #[test]
    fn wake_com_wifi_envia_e_fica_ligando() {
        let _vez = sozinho();
        assert_eq!(start(&config(porta_livre(), COM_WIFI, MAQUINA)), Ok(()));
        assert_eq!(wake("pc"), Ok(()));
        assert!(status_json().contains(LIGANDO), "{}", status_json());
        stop();
    }

    #[test]
    fn wake_sem_wifi_devolve_erro_e_nao_fica_ligando() {
        let _vez = sozinho();
        assert_eq!(start(&config(porta_livre(), SEM_WIFI, MAQUINA)), Ok(()));
        let erro = wake("pc").unwrap_err();
        assert_eq!(
            erro,
            "não foi possível enviar o pacote: o aparelho não está conectado ao Wi-Fi"
        );
        assert!(!status_json().contains(LIGANDO), "{}", status_json());
        stop();
    }

    /// O mesmo, pelo caminho que o botão da página usa.
    #[test]
    fn pagina_pede_para_ligar_sem_wifi_e_recebe_o_erro() {
        let _vez = sozinho();
        let porta = porta_livre();
        assert_eq!(start(&config(porta, SEM_WIFI, MAQUINA)), Ok(()));
        let resposta = pedir(porta, "POST", "/api/machines/pc/wake").unwrap();
        assert!(resposta.starts_with("HTTP/1.1 500"), "{resposta}");
        assert!(
            resposta.contains("o aparelho não está conectado ao Wi-Fi"),
            "{resposta}"
        );
        let estado = pedir(porta, "GET", "/api/status").unwrap();
        assert!(!estado.contains(LIGANDO), "{estado}");
        stop();
    }
}
