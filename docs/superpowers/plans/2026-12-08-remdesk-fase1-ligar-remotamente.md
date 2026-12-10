# RemDesk Fase 1 — Ligar o desktop remotamente: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task (o dono exige execução nativa: o próprio agente implementa, sem subagentes por tarefa). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Um app no Galaxy S22 que, acionado por uma página aberta pelo Tailscale, envia o pacote mágico ao desktop e informa se ele ligou.

**Architecture:** Um núcleo em Rust (`remdesk-agent`) faz toda a rede: pacote mágico, servidor HTTP com a página embutida, sonda por ping e estado das máquinas. Esse núcleo é usado por um programa de linha de comando no PC (testes) e por uma biblioteca JNI carregada por uma casca mínima em Kotlin no Android, que só cuida de manter o serviço vivo e da tela de configuração.

**Tech Stack:** Rust estável (tokio, axum, serde, async-trait, jni), `cargo-ndk`, Android (Kotlin, Views XML sem Compose, minSdk 29, compileSdk/targetSdk 36, só `arm64-v8a`), Gradle 8.14.3.

**Spec:** `docs/superpowers/specs/2026-12-08-remdesk-fase1-ligar-remotamente-design.md` — ler antes de começar. Ler também o `AGENTS.md` da raiz.

## Global Constraints

- Falar com o dono em português. Todo texto visível na página e no app é em português.
- Nenhum código do RustDesk é copiado (AGPL-3.0).
- Trabalhar no ramo `fase1-ligar`, criado a partir de `main`.
- Dependências Rust: adicionar com `cargo add`, na versão estável atual; não fixar versão de memória.
- **Pedir autorização do dono antes de instalar qualquer coisa** (NDK, alvo Rust, `cargo-ndk`) e antes de mudar configuração do sistema.
- Porta do agente: `8765`.
- Tempo de espera por resposta antes de "não ligou": `180` segundos.
- Intervalo da sonda: `5` s em repouso, `2` s enquanto alguma máquina está "ligando". Ping com espera de `1` s.
- Pacote mágico: 102 bytes (6 × `0xFF` + 16 × MAC), porta UDP `9`, enviado em `3` rodadas com `100` ms entre elas, para o endereço de difusão da rede e para `255.255.255.255`.
- Origem aceita: só Tailscale, IPv4 `100.64.0.0/10` e IPv6 `fd7a:115c:a1e0::/48`. A rede Wi-Fi de casa é recusada.
- Sem login próprio e sem HTTPS nesta fase.
- A configuração de máquinas é editada só na tela do app, nunca pela página.
- O MAC e o IP do desktop do dono não entram no código-fonte nem nos testes; nos testes usar `AA:BB:CC:DD:EE:FF` e `192.0.2.10`.
- Tempo decorrido sempre com relógio monotônico (`Instant`), nunca com a hora do sistema.
- O desktop a ser ligado é a máquina de desenvolvimento. O agente de IA **não** executa nenhum passo que a desligue ou suspenda; esses passos são do dono.
- Ao fim de cada tarefa, atualizar "Estado atual" e "Próximos passos" do `AGENTS.md` no mesmo commit.
- Mensagens de commit em português, terminando com a linha de coautoria do agente.

## Review Focus

Entradas e falhas que o design implica mas não detalha, da mais provável para a menos. Cada uma tem um teste na tarefa dona do código.

1. **MAC digitado de formas diferentes ou errado** (`58-11-…`, `58:11:…`, sem separador, minúsculas, faltando um par): aceitar as três formas, recusar o resto com mensagem clara. → Tarefa 1 e Tarefa 9.
2. **Dois toques seguidos em "Ligar", ou dois aparelhos ao mesmo tempo:** uma única sequência de envio e uma única contagem. → Tarefa 4 e Tarefa 6.
3. **O núcleo não consegue iniciar** (porta ocupada, configuração inválida): o app mostra o erro na notificação e na tela, em vez de parecer ativo sem servir nada. → Tarefa 8.
4. **Wi-Fi do S22 cai, volta ou muda de IP:** o agente recalcula por onde o pacote sai e continua servindo; pedir para ligar sem Wi-Fi devolve erro legível, não "ligando". → Tarefa 6 e Tarefa 8.
5. **Lista de máquinas vazia ou com nomes repetidos:** a página mostra um estado vazio com instrução; identificadores nunca se repetem. → Tarefa 5, Tarefa 7 e Tarefa 9.

---

## Estrutura de arquivos

```
Cargo.toml                         espaço de trabalho
.gitignore
crates/remdesk-agent/              núcleo (biblioteca)
  src/lib.rs                       reexporta os módulos
  src/mac.rs                       MacAddr: leitura e escrita
  src/wol.rs                       pacote mágico: montar e enviar
  src/probe.rs                     Probe (abstração) e PingProbe
  src/machine.rs                   estado de uma máquina (puro, sem rede)
  src/config.rs                    AgentConfig e validação
  src/access.rs                    quem pode entrar (origem, Host, Origin)
  src/agent.rs                     Agent: junta estado, sonda e envio
  src/http.rs                      rotas e servidor
  assets/index.html                a página
crates/remdesk-agent-cli/          programa de PC
  src/main.rs
crates/remdesk-agent-jni/          ponte para o Android (cdylib)
  src/lib.rs                       funções JNI
  src/runner.rs                    iniciar/parar o núcleo (testável no PC)
android/                           projeto Gradle
  app/src/main/AndroidManifest.xml
  app/src/main/java/com/remdesk/agent/
    NativeAgent.kt                 declarações das funções nativas
    AgentService.kt                serviço em primeiro plano
    BootReceiver.kt                início automático
    WifiNet.kt                     IP e difusão do Wi-Fi
    TailscaleAddr.kt               acha o endereço Tailscale do aparelho
    ConfigStore.kt                 lista de máquinas em arquivo
    MachineForm.kt                 validação de nome, MAC e IP
    MainActivity.kt                a tela única
  app/src/test/java/com/remdesk/agent/   testes JVM
```

---

## Portão A — testes do dono, antes da Tarefa 3

Não há código aqui. As Tarefas 1 e 2 podem ser feitas antes; **a Tarefa 3 em diante só começa com este portão respondido**, porque se R1 ou R2 falharem o projeto para (design, seção 11).

- [x] **A1 (R1, R2, R4):** com a opção da BIOS ativada, o S22 no Wi-Fi de casa e **com o Tailscale conectado**, usar um app pronto de Wake-on-LAN (por exemplo, um app de ferramentas de rede) para ligar o desktop a partir de suspenso e depois a partir de desligado.
- [x] **A2 (R7):** no mesmo app ou em outro, fazer ping do S22 para o IP do desktop com ele ligado. **Feito em 2026-12-09 pelo agente, pelo shell de depuração: 3 de 3 respostas.**
- [x] **A3:** registrar os resultados no `AGENTS.md`. Se A1 falhar: parar e tratar BIOS, cabo ou roteador com o dono. Se A2 falhar: a Tarefa 2 troca o ping por tentativa de conexão TCP (ver nota na Tarefa 2).

---

### Task 1: Espaço de trabalho, MacAddr e pacote mágico

**Files:**
- Create: `Cargo.toml`, `.gitignore`, `crates/remdesk-agent/Cargo.toml`, `crates/remdesk-agent/src/lib.rs`, `crates/remdesk-agent/src/mac.rs`, `crates/remdesk-agent/src/wol.rs`

**Interfaces:**
- Produces:
  ```rust
  // mac.rs
  #[derive(Clone, Copy, PartialEq, Eq, Debug)]
  pub struct MacAddr(pub [u8; 6]);
  impl std::str::FromStr for MacAddr { type Err = MacParseError; }
  impl std::fmt::Display for MacAddr {}   // "AA:BB:CC:DD:EE:FF"
  // serde: lê e escreve como texto, usando FromStr e Display
  #[derive(Debug, PartialEq)] pub struct MacParseError;

  // wol.rs
  pub struct WolRoute { pub bind_ip: Option<Ipv4Addr>, pub broadcast: Ipv4Addr }
  pub fn magic_packet(mac: MacAddr) -> [u8; 102];
  pub fn wol_targets(route: &WolRoute) -> Vec<SocketAddr>;
  pub async fn send_rounds(packet: &[u8], bind_ip: Option<Ipv4Addr>,
                           targets: &[SocketAddr], rounds: u32, gap: Duration) -> io::Result<()>;
  pub async fn send_magic_packet(mac: MacAddr, route: &WolRoute) -> io::Result<()>;
  ```

- [x] **Step 1: Criar o ramo e o esqueleto.** `git switch -c fase1-ligar`. Espaço de trabalho com `members = ["crates/*"]`, `resolver = "2"`. `.gitignore` com `target/`, `android/.gradle/`, `android/build/`, `android/app/build/`, `android/local.properties`, `android/app/src/main/jniLibs/`.

- [x] **Step 2: Escrever os testes que falham** em `mac.rs` e `wol.rs`:

  ```rust
  // mac.rs
  #[test] fn le_tres_formatos() {
      let m = MacAddr([0xAA,0xBB,0xCC,0xDD,0xEE,0xFF]);
      assert_eq!("AA:BB:CC:DD:EE:FF".parse(), Ok(m));
      assert_eq!("aa-bb-cc-dd-ee-ff".parse(), Ok(m));
      assert_eq!("AABBCCDDEEFF".parse(), Ok(m));
      assert_eq!("  aa:bb:cc:dd:ee:ff ".parse(), Ok(m));
  }
  #[test] fn recusa_invalidos() {
      for s in ["", "AA:BB:CC:DD:EE", "AA:BB:CC:DD:EE:FF:00", "GG:BB:CC:DD:EE:FF",
                "AA:BB-CC:DD:EE:FF", "AABBCCDDEEF"] {
          assert_eq!(s.parse::<MacAddr>(), Err(MacParseError), "{s}");
      }
  }
  #[test] fn escreve_maiusculo_com_dois_pontos() {
      assert_eq!(MacAddr([0xaa,0xbb,0xcc,0xdd,0xee,0x0f]).to_string(), "AA:BB:CC:DD:EE:0F");
  }
  #[test] fn serde_ida_e_volta() {
      let m: MacAddr = serde_json::from_str("\"aa-bb-cc-dd-ee-ff\"").unwrap();
      assert_eq!(serde_json::to_string(&m).unwrap(), "\"AA:BB:CC:DD:EE:FF\"");
  }

  // wol.rs
  #[test] fn pacote_tem_102_bytes_no_formato_certo() {
      let p = magic_packet(MacAddr([1,2,3,4,5,6]));
      assert_eq!(p.len(), 102);
      assert_eq!(&p[..6], &[0xFF; 6]);
      for i in 0..16 { assert_eq!(&p[6 + i*6 .. 12 + i*6], &[1,2,3,4,5,6]); }
  }
  #[test] fn alvos_sao_difusao_da_rede_e_geral_na_porta_9() {
      let r = WolRoute { bind_ip: None, broadcast: "192.0.2.255".parse().unwrap() };
      assert_eq!(wol_targets(&r), vec!["192.0.2.255:9".parse().unwrap(),
                                       "255.255.255.255:9".parse().unwrap()]);
  }
  #[test] fn alvos_nao_repetem_quando_difusao_ja_e_a_geral() {
      let r = WolRoute { bind_ip: None, broadcast: Ipv4Addr::BROADCAST };
      assert_eq!(wol_targets(&r).len(), 1);
  }
  #[tokio::test] async fn envia_o_numero_de_rodadas_pedido() {
      let rx = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
      let alvo = rx.local_addr().unwrap();
      send_rounds(&[7u8; 102], Some(Ipv4Addr::LOCALHOST), &[alvo], 3, Duration::from_millis(10)).await.unwrap();
      let mut buf = [0u8; 200];
      for _ in 0..3 { let (n, _) = rx.recv_from(&mut buf).await.unwrap(); assert_eq!(n, 102); }
  }
  ```

- [x] **Step 3: Rodar e ver falhar.** `cargo test -p remdesk-agent` → falha de compilação por símbolos ausentes.

- [x] **Step 4: Implementar** `mac.rs` e `wol.rs`. `send_rounds` cria um soquete UDP ligado a `bind_ip:0` (ou `0.0.0.0:0`), ativa `SO_BROADCAST` e envia cada rodada a todos os alvos. `send_magic_packet` chama `send_rounds` com `3` rodadas e `100` ms.

- [x] **Step 5: Rodar e ver passar.** `cargo test -p remdesk-agent` → 8 testes passam.

- [x] **Step 6: Commit.** `git add -A && git commit -m "feat: MacAddr e pacote magico"`

---

### Task 2: Sonda por ping

**Files:**
- Create: `crates/remdesk-agent/src/probe.rs`
- Modify: `crates/remdesk-agent/src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  #[async_trait::async_trait]
  pub trait Probe: Send + Sync { async fn is_up(&self, ip: Ipv4Addr) -> bool; }
  pub struct PingProbe;
  pub enum PingFlavor { Windows, Android, Unix }
  pub fn ping_command(flavor: PingFlavor, ip: Ipv4Addr) -> (&'static str, Vec<String>);
  pub fn ping_succeeded(flavor: PingFlavor, exit_ok: bool, stdout: &str) -> bool;
  ```

- [x] **Step 1: Escrever os testes que falham:**

  ```rust
  #[test] fn comando_por_sistema() {
      let ip: Ipv4Addr = "192.0.2.10".parse().unwrap();
      assert_eq!(ping_command(PingFlavor::Windows, ip), ("ping", vec!["-n","1","-w","1000","192.0.2.10"].into_iter().map(String::from).collect()));
      assert_eq!(ping_command(PingFlavor::Android, ip).0, "/system/bin/ping");
      assert_eq!(ping_command(PingFlavor::Unix, ip), ("ping", vec!["-c","1","-W","1","192.0.2.10"].into_iter().map(String::from).collect()));
  }
  #[test] fn windows_exige_ttl_na_saida() {
      // No Windows, "host de destino inacessível" sai com código 0.
      assert!(!ping_succeeded(PingFlavor::Windows, true, "Resposta de 192.0.2.1: Host de destino inacessivel."));
      assert!(ping_succeeded(PingFlavor::Windows, true, "Resposta de 192.0.2.10: bytes=32 tempo<1ms TTL=128"));
      assert!(!ping_succeeded(PingFlavor::Windows, false, "TTL=128"));
  }
  #[test] fn unix_e_android_confiam_no_codigo_de_saida() {
      assert!(ping_succeeded(PingFlavor::Unix, true, ""));
      assert!(!ping_succeeded(PingFlavor::Android, false, ""));
  }
  #[tokio::test] async fn loopback_responde() { assert!(PingProbe.is_up(Ipv4Addr::LOCALHOST).await); }
  #[tokio::test] async fn endereco_de_documentacao_nao_responde() {
      let t = std::time::Instant::now();
      assert!(!PingProbe.is_up("192.0.2.1".parse().unwrap()).await);
      assert!(t.elapsed() < Duration::from_secs(4));
  }
  ```

- [x] **Step 2: Rodar e ver falhar.** `cargo test -p remdesk-agent probe`

- [x] **Step 3: Implementar.** `PingProbe::is_up` executa o comando com `tokio::process::Command`, sem janela, com limite total de 3 s (`tokio::time::timeout`); qualquer erro ao executar conta como "não respondeu". O sabor é escolhido por `cfg!(target_os = ...)`. Argumentos do Android: `-c 1 -W 1 <ip>`.

- [x] **Step 4: Rodar e ver passar.** `cargo test -p remdesk-agent` → tudo verde.

- [x] **Step 5: Commit.** `git commit -am "feat: sonda por ping"`

**Nota (se A2 ou R8 falharem):** acrescentar `pub struct TcpProbe { pub port: u16 }`, que considera "respondeu" tanto conexão aceita quanto recusada dentro de 1 s, e usá-la no lugar de `PingProbe`. Avisar o dono antes, porque isso depende de o firewall do Windows não descartar a tentativa em silêncio.

---

### Task 3: Esqueleto no Android (tira os riscos R3, R4 e R8)

Código provisório, marcado como tal, substituído nas Tarefas 8 e 9. O objetivo é provar no aparelho real, cedo, as três coisas que podem derrubar o desenho.

**Files:**
- Create: `crates/remdesk-agent-jni/Cargo.toml`, `crates/remdesk-agent-jni/src/lib.rs`
- Create: `android/` (projeto Gradle), `android/app/build.gradle.kts`, `android/app/src/main/AndroidManifest.xml`, `android/app/src/main/java/com/remdesk/agent/NativeAgent.kt`, `android/app/src/main/java/com/remdesk/agent/MainActivity.kt`

**Interfaces:**
- Consumes: `send_magic_packet`, `WolRoute`, `MacAddr`, `PingProbe` (Tarefas 1 e 2).
- Produces (provisório): em `com.remdesk.agent.NativeAgent`, `spikeServe(port: Int): String`, `spikeWake(mac: String, bindIp: String, broadcast: String): String`, `spikePing(ip: String): Boolean`. Texto vazio significa sucesso; senão é a mensagem de erro.

- [x] **Step 1: Pedir autorização ao dono e instalar as ferramentas.** Depois do sim:
  ```powershell
  rustup target add aarch64-linux-android
  ```
  ```powershell
  cargo install cargo-ndk
  ```
  ```powershell
  & "$env:LOCALAPPDATA\Android\Sdk\cmdline-tools\latest\bin\sdkmanager.bat" --list | Select-String "ndk;"
  ```
  Instalar o NDK estável mais recente da lista com `sdkmanager "ndk;<versão>"` e definir `ANDROID_NDK_HOME` só para a sessão. Verificação: `cargo ndk --version` responde.

- [x] **Step 2: Criar o projeto Gradle.** Não há Gradle no PATH nem Android Studio. Gerar o wrapper com a distribuição já em cache: executar `gradle.bat wrapper --gradle-version 8.14.3` a partir de `%USERPROFILE%\.gradle\wrapper\dists\gradle-8.14.3-all\<hash>\gradle-8.14.3\bin\`, dentro de `android/`. Usar o Android Gradle Plugin 8.x mais novo compatível com Gradle 8.14.3 (conferir a tabela de compatibilidade na documentação do Android) e o Kotlin estável atual. `namespace` e `applicationId`: `com.remdesk.agent`. `minSdk 29`, `compileSdk 36`, `targetSdk 36`, `abiFilters += "arm64-v8a"`. Escrever `android/local.properties` com `sdk.dir`.

- [x] **Step 3: Ligar o Cargo ao Gradle.** Em `app/build.gradle.kts`, uma tarefa `cargoNdk` do tipo `Exec`, da qual `preBuild` depende, que roda na raiz do repositório:
  `cargo ndk -t arm64-v8a -o android/app/src/main/jniLibs build --release -p remdesk-agent-jni`

- [x] **Step 4: Escrever a ponte provisória** em `remdesk-agent-jni` (`crate-type = ["cdylib", "rlib"]`, nome da biblioteca `remdesk_agent_jni`). `spikeServe` sobe um runtime tokio em uma thread e um servidor axum em `0.0.0.0:<port>` e `[::]:<port>` cuja rota `/` responde `RemDesk (teste). Você chegou de <endereço de origem>`. `spikeWake` e `spikePing` chamam o núcleo.

- [x] **Step 5: Escrever a tela provisória.** `MainActivity` com três botões e uma área de texto: "Servir na 8765", "Ping" (campo de IP) e "Enviar pacote" (campos de MAC; o IP e a difusão do Wi-Fi vêm de `ConnectivityManager`/`LinkProperties`). Permissões no manifesto: `INTERNET`, `ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE`.

- [x] **Step 6: Compilar e instalar.** Com o S22 no cabo: `android\gradlew.bat -p android installDebug`. Esperado: `BUILD SUCCESSFUL` e o app aparece no S22. Se `adb devices` não listar o aparelho, pedir ao dono para conectar e autorizar a depuração.

- [x] **Step 7: Validar R3.** No S22, tocar "Servir na 8765". No S25 Ultra em 4G/5G (Wi-Fi desligado), abrir `http://<IP Tailscale do S22>:8765/`. Passa se a página abre e mostra um endereço de origem que começa com `100.` ou `fd7a:`. Anotar qual apareceu. **Feito em 2026-12-09 a partir do desktop, pelo Tailscale (origem `100.111.150.85` e, por IPv6, `fd7a:115c:a1e0::...`); falta repetir do S25 em 4G/5G por garantia.** **Se não abrir: parar.** É o caso previsto na seção 11 do design; reabrir a escolha de conexão com o dono.

- [x] **Step 8: Validar R8.** Tocar "Ping" com o IP do desktop (ligado): deve dizer que respondeu. Com `192.0.2.1`: deve dizer que não respondeu.

- [x] **Step 9: Validar R4 (com o dono).** Com o Tailscale conectado no S22, o dono suspende o desktop e toca "Enviar pacote". Passa se o desktop acorda. **Passou em 2026-12-09 (teste do dono, suspenso e desligado); o `android_setsocknetwork` não foi necessário.** **Se não acordar** e o app pronto do Portão A acordava: o pacote está saindo pela VPN. Trocar a forma de amarrar o soquete: em vez de ligá-lo ao IP do Wi-Fi, a casca Kotlin passa o identificador da rede Wi-Fi (`Network.getNetworkHandle()`) e o núcleo amarra o soquete a essa rede com `android_setsocknetwork` do NDK. Repetir o teste. Se mudar, ajustar `WolRoute` e as Tarefas 6 e 8 para carregar esse identificador.

- [x] **Step 10: Registrar e commitar.** Anotar os três resultados na tabela de riscos do `AGENTS.md`. `git add -A && git commit -m "spike: esqueleto Android valida R3, R4 e R8"`

---

### Task 4: Estado de uma máquina (puro)

**Files:**
- Create: `crates/remdesk-agent/src/machine.rs`
- Modify: `crates/remdesk-agent/src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  pub const WAKE_TIMEOUT: Duration = Duration::from_secs(180);
  #[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
  #[serde(rename_all = "snake_case")]
  pub enum PowerState { Unknown, Off, Waking, On, Failed }
  #[derive(Clone, PartialEq, Debug, Serialize)]
  #[serde(tag = "kind", rename_all = "snake_case")]
  pub enum WakeResult { Pending, Answered { after_secs: u64 }, Timeout }
  #[derive(Clone, PartialEq, Debug, Serialize)]
  pub struct LastWake { pub at_unix: u64, pub result: WakeResult }
  pub struct MachineState { /* power, waking_since: Option<Instant>, last_wake */ }
  impl MachineState {
      pub fn new() -> Self;                                   // Unknown, sem último comando
      pub fn power(&self) -> PowerState;
      pub fn last_wake(&self) -> Option<&LastWake>;
      /// Devolve true quando o pacote deve ser enviado.
      pub fn on_wake_requested(&mut self, now: Instant, now_unix: u64) -> bool;
      pub fn on_probe(&mut self, up: bool, now: Instant);
      pub fn waking_elapsed_secs(&self, now: Instant) -> Option<u64>;
  }
  ```

Tabela de transições (é a regra; os testes a fixam):

| Estado | Pedido de ligar | Sonda: respondeu | Sonda: não respondeu |
|---|---|---|---|
| Unknown | envia → Waking | On | Off |
| Off | envia → Waking | On | Off |
| Waking | **não envia**, fica Waking | On, resultado `Answered` | antes de 180 s: Waking; a partir de 180 s: Failed, resultado `Timeout` |
| On | envia, fica On, **não** registra novo último comando | On | Off |
| Failed | envia → Waking | On | Failed |

- [x] **Step 1: Escrever os testes que falham.** Um teste por célula da tabela, com `Instant` injetado. Os que fixam valores:

  ```rust
  #[test] fn segundo_pedido_durante_ligando_nao_reenvia_nem_reinicia() {
      let t0 = Instant::now(); let mut m = MachineState::new();
      assert!(m.on_wake_requested(t0, 1000));
      assert!(!m.on_wake_requested(t0 + Duration::from_secs(30), 1030));
      assert_eq!(m.waking_elapsed_secs(t0 + Duration::from_secs(40)), Some(40));
      assert_eq!(m.last_wake().unwrap().at_unix, 1000);
  }
  #[test] fn resposta_registra_o_tempo() {
      let t0 = Instant::now(); let mut m = MachineState::new();
      m.on_wake_requested(t0, 1000);
      m.on_probe(true, t0 + Duration::from_secs(38));
      assert_eq!(m.power(), PowerState::On);
      assert_eq!(m.last_wake().unwrap().result, WakeResult::Answered { after_secs: 38 });
      assert_eq!(m.waking_elapsed_secs(t0 + Duration::from_secs(50)), None);
  }
  #[test] fn esgota_exatamente_aos_180s() {
      let t0 = Instant::now(); let mut m = MachineState::new();
      m.on_wake_requested(t0, 1000);
      m.on_probe(false, t0 + Duration::from_secs(179));
      assert_eq!(m.power(), PowerState::Waking);
      m.on_probe(false, t0 + Duration::from_secs(180));
      assert_eq!(m.power(), PowerState::Failed);
      assert_eq!(m.last_wake().unwrap().result, WakeResult::Timeout);
  }
  #[test] fn falhou_continua_falhou_ate_responder_ou_novo_pedido() { /* Failed + não respondeu = Failed; Failed + respondeu = On; Failed + pedido = Waking */ }
  #[test] fn pedido_com_maquina_ligada_envia_mas_nao_muda_nada() {
      let t0 = Instant::now(); let mut m = MachineState::new();
      m.on_probe(true, t0);
      assert!(m.on_wake_requested(t0, 1000));
      assert_eq!(m.power(), PowerState::On);
      assert!(m.last_wake().is_none());
  }
  #[test] fn serializa_em_minusculas() {
      assert_eq!(serde_json::to_string(&PowerState::Waking).unwrap(), "\"waking\"");
  }
  ```

- [x] **Step 2: Rodar e ver falhar.** `cargo test -p remdesk-agent machine`
- [x] **Step 3: Implementar** `machine.rs` seguindo a tabela.
- [x] **Step 4: Rodar e ver passar.** `cargo test -p remdesk-agent`
- [x] **Step 5: Commit.** `git commit -am "feat: estado da maquina"`

---

### Task 5: Configuração e regras de acesso

**Files:**
- Create: `crates/remdesk-agent/src/config.rs`, `crates/remdesk-agent/src/access.rs`
- Modify: `crates/remdesk-agent/src/lib.rs`

**Interfaces:**
- Produces:
  ```rust
  // config.rs
  #[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
  pub struct MachineConfig { pub id: String, pub name: String, pub mac: MacAddr, pub ip: Ipv4Addr }
  #[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
  pub struct AgentConfig {
      #[serde(default = "default_port")] pub port: u16,        // 8765
      #[serde(default)] pub bind_ip: Option<Ipv4Addr>,
      pub broadcast: Ipv4Addr,
      #[serde(default)] pub allow_loopback: bool,               // só para testes no PC
      #[serde(default)] pub machines: Vec<MachineConfig>,
  }
  #[derive(Debug, PartialEq)]
  pub enum ConfigError { Json(String), EmptyId, BadId(String), DuplicateId(String), EmptyName(String) }
  impl std::fmt::Display for ConfigError {}                     // mensagens em português
  impl AgentConfig { pub fn from_json(s: &str) -> Result<Self, ConfigError>; }

  // access.rs
  pub fn is_tailscale(ip: IpAddr) -> bool;
  pub fn source_allowed(ip: IpAddr, allow_loopback: bool) -> bool;
  pub fn host_allowed(host_header: &str, allow_loopback: bool) -> bool;
  pub fn origin_allowed(origin: Option<&str>, host_header: &str) -> bool;
  ```

Regras:
- `id`: só `a-z`, `0-9` e `-`, não vazio, único na lista. `name` não vazio. Lista vazia é válida.
- `is_tailscale`: IPv4 em `100.64.0.0/10`; IPv6 em `fd7a:115c:a1e0::/48`; IPv6 que embute IPv4 (`::ffff:a.b.c.d`) é avaliado pelo IPv4.
- `host_allowed` (protege contra um site externo que aponte seu nome para o endereço do agente): tirar a porta; aceitar se for IP literal que passa em `source_allowed`, nome sem ponto (nome curto do Tailscale), ou nome terminado em `.ts.net`. Recusar o resto.
- `origin_allowed`: sem `Origin` → aceita. Com `Origin` → aceita só se o host e a porta dele forem iguais ao `Host` do pedido. `"null"` → recusa.

- [x] **Step 1: Escrever os testes que falham:**

  ```rust
  // access.rs
  #[test] fn faixa_ipv4_do_tailscale() {
      for (ip, ok) in [("100.64.0.1", true), ("100.127.255.254", true), ("100.63.255.255", false),
                       ("100.128.0.1", false), ("192.168.31.5", false), ("127.0.0.1", false)] {
          assert_eq!(is_tailscale(ip.parse().unwrap()), ok, "{ip}");
      }
  }
  #[test] fn faixa_ipv6_do_tailscale() {
      for (ip, ok) in [("fd7a:115c:a1e0::1", true), ("fd7a:115c:a1e0:ab12::7", true),
                       ("fd7a:115c:a1e1::1", false), ("::ffff:100.64.0.1", true),
                       ("::ffff:192.168.31.5", false), ("::1", false)] {
          assert_eq!(is_tailscale(ip.parse().unwrap()), ok, "{ip}");
      }
  }
  #[test] fn loopback_so_com_a_chave_de_teste() {
      assert!(!source_allowed("127.0.0.1".parse().unwrap(), false));
      assert!(source_allowed("127.0.0.1".parse().unwrap(), true));
      assert!(source_allowed("::1".parse().unwrap(), true));
      assert!(!source_allowed("192.168.31.5".parse().unwrap(), true));
  }
  #[test] fn cabecalho_host() {
      for (h, ok) in [("100.101.102.103:8765", true), ("s22:8765", true), ("s22", true),
                      ("s22.tail1234.ts.net:8765", true), ("[fd7a:115c:a1e0::1]:8765", true),
                      ("evil.example.com", false), ("192.168.31.50:8765", false),
                      ("ts.net.evil.com:8765", false), ("", false)] {
          assert_eq!(host_allowed(h, false), ok, "{h}");
      }
      assert!(host_allowed("127.0.0.1:8765", true));
      assert!(host_allowed("localhost:8765", true));
  }
  #[test] fn cabecalho_origin() {
      assert!(origin_allowed(None, "s22:8765"));
      assert!(origin_allowed(Some("http://s22:8765"), "s22:8765"));
      assert!(!origin_allowed(Some("http://evil.example.com"), "s22:8765"));
      assert!(!origin_allowed(Some("http://s22:9999"), "s22:8765"));
      assert!(!origin_allowed(Some("null"), "s22:8765"));
  }

  // config.rs
  #[test] fn le_config_minima_com_padroes() {
      let c = AgentConfig::from_json(r#"{"broadcast":"192.0.2.255"}"#).unwrap();
      assert_eq!((c.port, c.bind_ip, c.allow_loopback, c.machines.len()), (8765, None, false, 0));
  }
  #[test] fn recusa_ids_repetidos_e_invalidos() {
      let m = |id: &str| format!(r#"{{"id":"{id}","name":"X","mac":"AA:BB:CC:DD:EE:FF","ip":"192.0.2.10"}}"#);
      let cfg = |ms: &[String]| format!(r#"{{"broadcast":"192.0.2.255","machines":[{}]}}"#, ms.join(","));
      assert_eq!(AgentConfig::from_json(&cfg(&[m("pc"), m("pc")])), Err(ConfigError::DuplicateId("pc".into())));
      assert_eq!(AgentConfig::from_json(&cfg(&[m("Meu PC")])), Err(ConfigError::BadId("Meu PC".into())));
      assert_eq!(AgentConfig::from_json(&cfg(&[m("")])), Err(ConfigError::EmptyId));
  }
  #[test] fn json_quebrado_vira_erro_legivel() {
      assert!(matches!(AgentConfig::from_json("{"), Err(ConfigError::Json(_))));
  }
  ```

- [x] **Step 2: Rodar e ver falhar.** `cargo test -p remdesk-agent`
- [x] **Step 3: Implementar** `config.rs` e `access.rs`.
- [x] **Step 4: Rodar e ver passar.**
- [x] **Step 5: Commit.** `git commit -am "feat: configuracao e regras de acesso"`

---

### Task 6: Agent e interface HTTP

**Files:**
- Create: `crates/remdesk-agent/src/agent.rs`, `crates/remdesk-agent/src/http.rs`
- Modify: `crates/remdesk-agent/src/lib.rs`

**Interfaces:**
- Consumes: tudo das Tarefas 1, 2, 4 e 5.
- Produces:
  ```rust
  // agent.rs
  #[async_trait::async_trait]
  pub trait Waker: Send + Sync { async fn wake(&self, mac: MacAddr) -> io::Result<()>; }
  pub struct UdpWaker { pub route: WolRoute }                  // usa send_magic_packet
  #[derive(Clone)] pub struct Agent { /* Arc interno */ }
  #[derive(Debug)] pub enum AgentError { UnknownMachine, SendFailed(String) }
  #[derive(Serialize)] pub struct AgentInfo { pub version: String, pub uptime_secs: u64 }
  #[derive(Serialize)] pub struct MachineStatus {
      pub id: String, pub name: String, pub ip: Ipv4Addr, pub state: PowerState,
      pub waking_elapsed_secs: Option<u64>, pub last_wake: Option<LastWake>,
  }
  #[derive(Serialize)] pub struct StatusResponse { pub agent: AgentInfo, pub machines: Vec<MachineStatus> }
  impl Agent {
      pub fn new(config: AgentConfig, probe: Arc<dyn Probe>, waker: Arc<dyn Waker>) -> Self;
      pub fn config(&self) -> &AgentConfig;
      pub fn status(&self) -> StatusResponse;
      pub async fn wake(&self, id: &str) -> Result<MachineStatus, AgentError>;
      pub async fn probe_once(&self);                           // sonda todas e aplica on_probe
      pub fn probe_interval(&self) -> Duration;                 // 2 s se alguma Waking, senão 5 s
      pub fn spawn_probe_loop(&self) -> tokio::task::JoinHandle<()>;
  }
  // http.rs
  pub fn router(agent: Agent) -> axum::Router;                  // exige ConnectInfo<SocketAddr>
  pub struct Listeners { /* IPv4 obrigatório, IPv6 opcional */ }
  /// Abre as portas. Erro aqui significa que nada está escutando.
  pub async fn bind(port: u16) -> io::Result<Listeners>;
  /// Serve até `shutdown` completar. Só é chamada com as portas já abertas.
  pub async fn serve(agent: Agent, listeners: Listeners,
                     shutdown: impl Future<Output = ()> + Send + 'static) -> io::Result<()>;
  ```

`bind` e `serve` são separadas de propósito: quem inicia o núcleo (Tarefas 7 e 8) precisa saber que a porta abriu, ou receber o erro, antes de considerar o agente no ar.

Regras HTTP:

| Pedido | Resposta |
|---|---|
| Origem recusada por `source_allowed`, ou `Host` recusado por `host_allowed` | `403`, corpo `{"error":"acesso negado"}` |
| `GET /api/status` | `200`, `StatusResponse` |
| `POST /api/machines/{id}/wake` sem o cabeçalho `X-RemDesk: 1`, ou com `Origin` recusado | `403` |
| `POST /api/machines/{id}/wake` com id desconhecido | `404`, `{"error":"máquina não encontrada"}` |
| `POST …/wake`, envio falhou | `500`, `{"error":"não foi possível enviar o pacote: <motivo>"}`; o estado **não** vira "ligando" |
| `POST …/wake`, tudo certo | `202`, `MachineStatus` atualizado |
| Qualquer resposta | cabeçalho `Cache-Control: no-store` |

`Agent::wake` consulta `on_wake_requested` e a chamada ao `Waker` sob a mesma trava por máquina, para que dois pedidos simultâneos resultem em um envio só. Se o envio falhar, o estado anterior é restaurado. `bind` abre `0.0.0.0:<porta>` e `[::]:<porta>` (só IPv6); falha ao abrir o IPv6 é registrada e ignorada, falha no IPv4 é devolvida como erro.

**Uma sonda perdida não derruba o estado "ligado".** Um único ping sem resposta é comum em Wi-Fi. O `Agent` só repassa "não respondeu" ao `MachineState` de uma máquina `On` depois de `2` sondas seguidas sem resposta. Para os outros estados, cada sonda vale.

- [x] **Step 1: Escrever os testes que falham.** Dublês: `FakeProbe` (resposta ajustável por IP) e `CountingWaker` (conta chamadas; pode ser mandado falhar). Os pedidos HTTP usam `tower::ServiceExt::oneshot` com a extensão `ConnectInfo` preenchida à mão.

  ```rust
  // agent.rs
  #[tokio::test] async fn pedir_duas_vezes_envia_uma() { /* wake, wake → waker.count()==1, estado Waking */ }
  #[tokio::test] async fn dois_pedidos_simultaneos_enviam_uma() {
      /* tokio::join!(agent.wake("pc"), agent.wake("pc")) → waker.count()==1 */
  }
  #[tokio::test] async fn id_desconhecido() { /* Err(AgentError::UnknownMachine), waker.count()==0 */ }
  #[tokio::test] async fn falha_no_envio_nao_vira_ligando() {
      /* waker falha → Err(SendFailed(_)), status().machines[0].state != Waking, last_wake None */
  }
  #[tokio::test] async fn sonda_atualiza_o_estado() { /* Unknown: probe up → probe_once → On; Unknown: probe down → probe_once → Off */ }
  #[tokio::test] async fn ligado_so_cai_apos_duas_sondas_perdidas() {
      /* On; probe down; probe_once → ainda On; probe_once → Off.
         On; down, probe_once; up, probe_once; down, probe_once → ainda On (a contagem zera ao responder) */
  }
  #[tokio::test] async fn intervalo_muda_enquanto_liga() {
      /* probe_interval()==5 s; após wake ==2 s */
  }
  #[tokio::test] async fn lista_vazia_devolve_status_vazio() { /* machines == [] e agent.version == CARGO_PKG_VERSION */ }

  // http.rs — origem padrão dos pedidos de teste: 100.64.0.7, Host "s22:8765"
  #[tokio::test] async fn status_devolve_200_e_json() { /* corpo tem "machines" e "agent"; Cache-Control: no-store */ }
  #[tokio::test] async fn origem_fora_do_tailscale_e_403() { /* ConnectInfo 192.168.31.5 → 403 em GET / , GET /api/status e POST wake */ }
  #[tokio::test] async fn host_estranho_e_403() { /* Host "evil.example.com" → 403 */ }
  #[tokio::test] async fn post_sem_cabecalho_e_403() { /* sem X-RemDesk → 403 e waker.count()==0 */ }
  #[tokio::test] async fn post_com_origin_de_outro_site_e_403() { /* Origin http://evil.example.com → 403, count 0 */ }
  #[tokio::test] async fn post_certo_e_202_e_estado_waking() { /* corpo.state == "waking", count 1 */ }
  #[tokio::test] async fn post_id_desconhecido_e_404() {}
  #[tokio::test] async fn post_com_envio_falhando_e_500() { /* corpo.error começa com "não foi possível enviar o pacote" */ }
  #[tokio::test] async fn bind_em_porta_ocupada_devolve_erro() {
      /* ocupar uma porta em 0.0.0.0 com TcpListener; bind(porta) → Err */
  }
  #[tokio::test] async fn bind_e_serve_atendem_de_verdade() {
      /* bind(porta livre); serve em uma tarefa com allow_loopback; GET http://127.0.0.1:porta/api/status → 200;
         disparar o shutdown; a tarefa termina */
  }
  ```

- [x] **Step 2: Rodar e ver falhar.** `cargo test -p remdesk-agent`
- [x] **Step 3: Implementar** `agent.rs` e `http.rs`.
- [x] **Step 4: Rodar e ver passar.**
- [x] **Step 5: Commit.** `git commit -am "feat: Agent e interface HTTP"`

---

### Task 7: A página e o programa de PC

**Files:**
- Create: `crates/remdesk-agent/assets/index.html`, `crates/remdesk-agent-cli/Cargo.toml`, `crates/remdesk-agent-cli/src/main.rs`
- Modify: `crates/remdesk-agent/src/http.rs` (rota `GET /`)

**Interfaces:**
- Consumes: `router`, `serve`, `Agent`, `AgentConfig`, `PingProbe`, `UdpWaker`.
- Produces: `GET /` devolve a página; binário `remdesk-agent --config <arquivo.json>`.

A página é um arquivo só (HTML, CSS e JavaScript juntos, sem bibliotecas), embutido com `include_str!`. Consulta `/api/status` a cada `2` s. Layout conforme o esboço da seção 7 do design: um cartão por máquina, botão grande, confortável com uma mão no celular. Textos exatos:

| Situação | Texto |
|---|---|
| Título | `RemDesk` |
| Estado `unknown` | `verificando…` |
| Estado `off` | `desligado` |
| Estado `waking` | `ligando… {n} s` |
| Estado `on` | `ligado` |
| Estado `failed` | `não ligou` |
| Botão | `Ligar` (desativado durante `waking`) |
| Dica em `failed` | `Confira o cabo de rede, a energia e a opção de ligar pela rede na BIOS.` |
| Último comando respondido | `Último comando: {data e hora local} — o desktop respondeu em {n} s` |
| Último comando esgotado | `Último comando: {data e hora local} — sem resposta em 3 minutos` |
| Lista vazia | `Nenhuma máquina configurada. Abra o app RemDesk no aparelho que fica em casa e adicione uma.` |
| Erro devolvido pelo agente | o texto do campo `error` |
| Sem resposta do agente | `Sem contato com o agente.` |
| Rodapé | `Agente no ar há {tempo} · v{versão}` |

O `POST` leva o cabeçalho `X-RemDesk: 1`.

- [x] **Step 1: Escrever os testes que falham** em `http.rs`:

  ```rust
  #[tokio::test] async fn raiz_devolve_a_pagina() {
      /* GET / de 100.64.0.7 → 200, Content-Type começa com "text/html", corpo contém
         "<title>RemDesk</title>", "Nenhuma máquina configurada" e "X-RemDesk" */
  }
  #[tokio::test] async fn rota_inexistente_e_404() { /* GET /qualquer → 404 */ }
  ```

- [x] **Step 2: Rodar e ver falhar.**
- [x] **Step 3: Escrever `index.html` e a rota.**
- [x] **Step 4: Escrever o programa de PC.** Lê o arquivo de configuração, monta `Agent` com `PingProbe` e `UdpWaker`, chama `bind`, `spawn_probe_loop` e `serve`, e encerra com Ctrl+C. Erros de configuração saem em português e com código de saída 1.
- [x] **Step 5: Rodar os testes.** `cargo test --workspace` → tudo verde.
- [x] **Step 6: Conferir à mão no PC.** Criar no diretório temporário da sessão um `teste.json` com `"allow_loopback": true`, `"broadcast": "127.255.255.255"` e uma máquina de IP `127.0.0.1`. Rodar `cargo run -p remdesk-agent-cli -- --config <caminho>` e abrir `http://127.0.0.1:8765/` no navegador: o cartão deve passar de "verificando…" para "ligado". Trocar o IP para `192.0.2.1`, reiniciar, tocar "Ligar": deve mostrar "ligando… n s" contando. Conferir também com a janela estreita (largura de celular).
- [x] **Step 7: Commit.** `git add -A && git commit -m "feat: pagina de controle e programa de PC"`

---

### Task 8: Ponte JNI definitiva e serviço Android

**Files:**
- Create: `crates/remdesk-agent-jni/src/runner.rs`, `android/app/src/main/java/com/remdesk/agent/AgentService.kt`, `BootReceiver.kt`, `WifiNet.kt`, `android/app/src/test/java/com/remdesk/agent/WifiNetTest.kt`
- Modify: `crates/remdesk-agent-jni/src/lib.rs` (remove as funções `spike*`), `NativeAgent.kt`, `AndroidManifest.xml`

**Interfaces:**
- Produces:
  ```rust
  // runner.rs — sem nada de JNI, testável no PC
  pub fn start(config_json: &str) -> Result<(), String>;   // se já estiver rodando, para e inicia de novo
  pub fn stop();
  pub fn is_running() -> bool;
  pub fn status_json() -> String;                           // "" quando parado
  pub fn wake(id: &str) -> Result<(), String>;
  ```
  ```kotlin
  object NativeAgent {                    // carrega "remdesk_agent_jni"
      external fun start(configJson: String): String   // "" = ok; senão, mensagem de erro
      external fun stop()
      external fun statusJson(): String
      external fun wake(id: String): String
  }
  data class WifiNet(val ip: String, val broadcast: String)
  fun broadcastOf(ipv4: ByteArray, prefixLength: Int): ByteArray
  ```

Comportamento do `AgentService`:
- Serviço em primeiro plano do tipo `specialUse`. Antes de escrever o manifesto, **conferir na documentação atual do Android** as regras desse tipo para a versão que o S22 estiver rodando, inclusive se pode ser iniciado a partir de `BOOT_COMPLETED`; ajustar o tipo se a documentação mandar.
- Notificação permanente. Texto quando ativo: `RemDesk ativo na porta 8765`. Quando o núcleo falha ao iniciar: `RemDesk parado: <erro>`.
- Mantém o Wi-Fi acordado com `WifiManager.WifiLock` (escolher o modo pela documentação atual).
- Registra um `NetworkCallback` para Wi-Fi. A cada aviso, monta o JSON com `bind_ip` e `broadcast` do Wi-Fi atual mais as máquinas do `ConfigStore`. Sem Wi-Fi: `bind_ip` ausente e `broadcast` `255.255.255.255`.
- **Só reinicia o núcleo quando o JSON mudou de fato.** O Android dispara esses avisos várias vezes ao conectar e em mudanças irrelevantes do enlace; cada reinício derrubaria um "ligando" em curso e zeraria o tempo no ar. O serviço guarda o último JSON aplicado e ignora avisos que produzem o mesmo texto.
- **Reinícios são feitos um de cada vez,** em uma única thread de trabalho, nunca na thread principal. Assim um parar/iniciar rápido não encontra a própria porta ainda ocupada.
- Guarda o último erro de `start` em um lugar que a tela consiga ler.
- `BootReceiver` inicia o serviço em `BOOT_COMPLETED`.
- Permissões a acrescentar: `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_SPECIAL_USE`, `RECEIVE_BOOT_COMPLETED`, `POST_NOTIFICATIONS`, `WAKE_LOCK`, `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`.

Nesta tarefa o `ConfigStore` ainda não existe: o serviço usa uma lista vazia. A Tarefa 9 liga os dois.

- [x] **Step 1: Escrever os testes que falham.**

  ```rust
  // runner.rs — os testes compartilham estado global: serializar com um Mutex de teste. Portas livres obtidas ligando em :0.
  #[test] fn inicia_responde_status_e_para() {
      /* start(cfg com allow_loopback e porta livre) == Ok; is_running(); status_json() contém "\"machines\"";
         stop(); !is_running(); status_json() == "" */
  }
  #[test] fn config_invalida_devolve_erro_legivel() { /* start("{") == Err(msg), msg não vazia, !is_running() */ }
  #[test] fn porta_ocupada_devolve_erro_legivel() {
      /* ocupar uma porta com TcpListener; start nessa porta → Err(msg) contendo o número da porta; !is_running() */
  }
  #[test] fn iniciar_de_novo_substitui_o_anterior() { /* start(A); start(B em outra porta) == Ok; só B responde */ }
  #[test] fn reiniciar_na_mesma_porta_dez_vezes_nao_falha() { /* for 0..10 { start(cfg mesma porta) == Ok } */ }
  #[test] fn wake_parado_devolve_erro() { /* wake("pc") == Err(_) quando parado */ }
  ```
  ```kotlin
  // WifiNetTest.kt
  @Test fun difusao_de_24() = assertArrayEquals(byteArrayOf(192.toByte(), 168.toByte(), 31, 255.toByte()),
      broadcastOf(byteArrayOf(192.toByte(), 168.toByte(), 31, 50), 24))
  @Test fun difusao_de_20() = assertArrayEquals(byteArrayOf(10, 0, 15, 255.toByte()),
      broadcastOf(byteArrayOf(10, 0, 5, 7), 20))
  @Test fun difusao_de_32_e_o_proprio_endereco() = assertArrayEquals(byteArrayOf(10, 0, 5, 7),
      broadcastOf(byteArrayOf(10, 0, 5, 7), 32))
  ```

- [x] **Step 2: Rodar e ver falhar.** `cargo test -p remdesk-agent-jni` e `android\gradlew.bat -p android testDebugUnitTest`.
- [x] **Step 3: Implementar `runner.rs`.** Guarda em um `Mutex<Option<…>>` global o runtime tokio, o `Agent` e o canal de encerramento. `start` chama `http::bind` e só devolve `Ok` depois de ela ter sucesso; só então dispara `serve`. `stop` espera `serve` terminar e as portas serem liberadas antes de voltar.
- [x] **Step 4: Trocar as funções JNI provisórias pelas definitivas** e apagar todo o código `spike*`.
- [x] **Step 5: Implementar `WifiNet.kt`, `AgentService.kt`, `BootReceiver.kt` e o manifesto.** `MainActivity` fica, por ora, só com um botão "Iniciar serviço" e uma linha de estado.
- [x] **Step 6: Rodar os testes.** `cargo test --workspace` e `testDebugUnitTest` → verdes.
- [x] **Step 7: Conferir no aparelho.** `installDebug`, iniciar o serviço e, de um aparelho no Tailscale, abrir `http://<IP Tailscale do S22>:8765/`: a página abre com "Nenhuma máquina configurada". Depois `adb shell am force-stop com.remdesk.agent`, abrir o app de novo e iniciar: volta a funcionar.
- [x] **Step 8: Commit.** `git add -A && git commit -m "feat: ponte JNI e servico Android"`

---

### Task 9: Tela do app e lista de máquinas

**Files:**
- Create: `android/app/src/main/java/com/remdesk/agent/ConfigStore.kt`, `MachineForm.kt`, `TailscaleAddr.kt`, `android/app/src/main/res/layout/activity_main.xml`, `android/app/src/test/java/com/remdesk/agent/MachineFormTest.kt`, `TailscaleAddrTest.kt`
- Modify: `MainActivity.kt`, `AgentService.kt` (passa a ler o `ConfigStore`)

**Interfaces:**
- Produces:
  ```kotlin
  data class Machine(val id: String, val name: String, val mac: String, val ip: String)
  class ConfigStore(dir: File) {                 // arquivo "machines.json" dentro de dir
      fun load(): List<Machine>                  // arquivo ausente ou ilegível → lista vazia
      fun save(machines: List<Machine>)
  }
  object MachineForm {
      fun normalizeMac(input: String): String?   // devolve "AA:BB:CC:DD:EE:FF" ou null
      fun isValidIpv4(input: String): Boolean
      fun newId(name: String, existing: Set<String>): String
  }
  object TailscaleAddr {
      fun isTailscaleV4(addr: ByteArray): Boolean          // 100.64.0.0/10
      fun find(): String?                                   // IPv4 Tailscale do aparelho, ou null
  }
  ```

A tela única mostra, de cima para baixo:
1. **Estado do serviço:** `Ativo` ou `Parado: <erro>`.
2. **Endereço para abrir:** `http://<IPv4 Tailscale>:8765`, com botão de copiar; ou `Tailscale desconectado` quando `TailscaleAddr.find()` devolve null.
3. **Máquinas:** cada uma com nome, MAC, IP, estado atual (lido de `NativeAgent.statusJson()` a cada 2 s enquanto a tela está visível) e os botões `Testar ligar`, `Editar` e `Excluir` (com confirmação).
4. **Botão `Adicionar máquina`**, que abre um diálogo com Nome, MAC e IP. Mensagens de erro: `Informe um nome.`, `MAC inválido. Exemplo: AA:BB:CC:DD:EE:FF`, `IP inválido. Exemplo: 192.168.0.10`.

Ao salvar qualquer mudança, o serviço reinicia o núcleo com a lista nova. Na primeira abertura o app pede a permissão de notificações e a dispensa da economia de bateria, e inicia o serviço.

`newId`: nome em minúsculas, sem acentos, com tudo que não for `a-z0-9` trocado por `-`, sem `-` repetido nem nas pontas; vazio vira `maquina`; se já existir, acrescenta `-2`, `-3`…

- [x] **Step 1: Escrever os testes que falham:**

  ```kotlin
  // MachineFormTest.kt
  @Test fun mac_aceita_tres_formatos() {
      for (s in listOf("aa:bb:cc:dd:ee:ff", "AA-BB-CC-DD-EE-FF", "aabbccddeeff", " AA:BB:CC:DD:EE:FF "))
          assertEquals("AA:BB:CC:DD:EE:FF", MachineForm.normalizeMac(s))
  }
  @Test fun mac_recusa_invalidos() {
      for (s in listOf("", "AA:BB:CC:DD:EE", "GG:BB:CC:DD:EE:FF", "AA:BB-CC:DD:EE:FF", "AABBCCDDEEF"))
          assertNull(s, MachineForm.normalizeMac(s))
  }
  @Test fun ipv4() {
      assertTrue(MachineForm.isValidIpv4("192.168.31.200"))
      for (s in listOf("", "192.168.31", "192.168.31.256", "a.b.c.d", "192.168.31.200 ", "::1"))
          assertFalse(s, MachineForm.isValidIpv4(s))
  }
  @Test fun ids() {
      assertEquals("desktop", MachineForm.newId("Desktop", emptySet()))
      assertEquals("meu-pc-da-sala", MachineForm.newId("  Meu PC da Sala! ", emptySet()))
      assertEquals("escritorio", MachineForm.newId("Escritório", emptySet()))
      assertEquals("desktop-2", MachineForm.newId("Desktop", setOf("desktop")))
      assertEquals("desktop-3", MachineForm.newId("Desktop", setOf("desktop", "desktop-2")))
      assertEquals("maquina", MachineForm.newId("!!!", emptySet()))
  }
  @Test fun store_ida_e_volta_e_arquivo_ruim() {
      /* em pasta temporária: load() == vazio; save(lista); load() == lista;
         escrever lixo no arquivo; load() == vazio (não lança) */
  }
  // TailscaleAddrTest.kt
  @Test fun faixa() {
      assertTrue(TailscaleAddr.isTailscaleV4(byteArrayOf(100, 64, 0, 1)))
      assertTrue(TailscaleAddr.isTailscaleV4(byteArrayOf(100, 127, 255.toByte(), 254.toByte())))
      assertFalse(TailscaleAddr.isTailscaleV4(byteArrayOf(100, 128.toByte(), 0, 1)))
      assertFalse(TailscaleAddr.isTailscaleV4(byteArrayOf(192.toByte(), 168.toByte(), 31, 5)))
  }
  ```

- [x] **Step 2: Rodar e ver falhar.** `android\gradlew.bat -p android testDebugUnitTest`
- [x] **Step 3: Implementar** `ConfigStore`, `MachineForm` e `TailscaleAddr`.
- [x] **Step 4: Rodar e ver passar.**
- [x] **Step 5: Implementar a tela** e ligar o `AgentService` ao `ConfigStore`.
- [x] **Step 6: Conferir no aparelho.** `installDebug`. Adicionar o desktop pela tela (o dono informa MAC e IP, ou digita ele mesmo). Conferir: MAC errado mostra a mensagem; a máquina aparece como "ligado"; a página pelo Tailscale mostra o mesmo cartão; "Testar ligar" com o desktop ligado não muda o estado; excluir pede confirmação.
  - *Em 2026-12-09 o agente conferiu pelo `adb`, com uma máquina fictícia (`AA:BB:CC:DD:EE:FF`, `192.0.2.10`, já apagada): as três mensagens de erro, adicionar, editar, "Testar ligar", o mesmo cartão na página e excluir com confirmação. No mesmo dia o dono concedeu a dispensa de bateria, cadastrou o desktop (apareceu como "ligado"; "Testar ligar" não mudou o estado), viu a página no S25 Ultra e fez o teste sem Wi-Fi; tudo como previsto (detalhes no `AGENTS.md`). Instalação com `assembleDebug` e `adb install -r`, e commits com caminhos exatos, em vez de `installDebug` e `git add -A`.*
- [x] **Step 7: Commit.** `git add -A && git commit -m "feat: tela do app e lista de maquinas"`

---

### Task 10: Verificação final e entrega

**Antes desta tarefa:** executar o plano do vigia, `docs/superpowers/plans/2026-12-09-remdesk-fase1-vigia.md` (acrescentado em 2026-12-09, com o design aprovado pelo dono). O aceite roda com o vigia instalado.

**Files:**
- Modify: `AGENTS.md`

- [x] **Step 1: Rodar tudo.** `cargo test --workspace` e `android\gradlew.bat -p android testDebugUnitTest`. Esperado: tudo verde (teste de aceite 7 do design). Rodar também `cargo clippy --workspace -- -D warnings`. **Feito em 2026-12-10: testes verdes (90, 5, 13 e 46). O clippy acusa um único aviso de estilo, já conhecido (`wol.rs:32`), que ficou como está; ver o `AGENTS.md`.**

- [x] **Step 2: Aceite 3 (quem está fora não entra).** **Feito em 2026-12-10: 403 pela rede de casa, 200 pelo Tailscale.** Deste desktop, **pela rede local**: `curl.exe -i http://<IP do S22 no Wi-Fi>:8765/api/status` → `403`. E `curl.exe -i -X POST -H "X-RemDesk: 1" http://<IP do S22 no Wi-Fi>:8765/api/machines/<id>/wake` → `403`. Se o dono tiver instalado o Tailscale neste desktop, repetir o `GET` pelo IP Tailscale do S22 → `200`.

- [x] **Step 3: Aceite 4 (volta sozinho).** **Feito em 2026-12-10: a página voltou 1 min 56 s depois do `adb reboot`; vigia armado e contador em 0 lidos pelo `adb` depois. O dono atualizou o S22 para o Android 16 no mesmo dia; a volta depois de reiniciar foi vista de novo na versão nova (ver o `AGENTS.md`).** Pré-requisitos, a confirmar com o dono antes: bloqueio de tela do S22 removido; VPN sempre ligada ativada para o Tailscale; e os apps **RemDesk e Tailscale** fora da economia de bateria ("Não restrito" nas configurações de bateria de cada app). Então `adb reboot`, não tocar no aparelho. Em até 5 minutos a página volta a abrir por um aparelho no Tailscale. Se não voltar, investigar com `adb logcat` antes de seguir. Conferir também que o vigia foi armado depois do reinício: quando o `adb` estiver de volta, `adb shell dumpsys alarm` cita `com.remdesk.agent/.WatchdogReceiver`.

- [x] **Step 3b: Caminho do tempo esgotado (parte do aceite 5).** **Feito em 2026-12-10, antes do passo 3 (precisa do `adb`, que o reinício derruba), com o IP `192.0.2.10`: "ligando… n s" até os 3 minutos e depois "não ligou" com a dica.** Sem desligar nada: adicionar no app uma máquina de teste com MAC `AA:BB:CC:DD:EE:FF` e um IP livre da rede de casa, tocar "Ligar" na página e conferir que ela conta "ligando… n s" e, aos 3 minutos, mostra "não ligou" com a dica. Excluir a máquina de teste depois.

- [x] **Step 4: Uma revisão independente do ramo inteiro** contra o design. **Feita em 2026-12-10, antes do passo 3: nenhum problema crítico; resultado e decisões no `AGENTS.md`.** É a única revisão por outro leitor nesta fase (regra do dono). Correções: aplicar aqui mesmo, com teste, sem nova rodada.

- [x] **Step 5: Entregar ao dono a lista do que só ele pode testar,** porque desliga o desktop **(entregue em 2026-12-10; o roteiro detalhado está no `AGENTS.md`, em "Pendências do dono"; os resultados ainda não vieram)**:
  1. **Aceite 1:** desktop desligado pelo "Desligar"; S25 Ultra no 4G/5G com Tailscale; abrir a página, tocar "Ligar"; o desktop liga e a página mostra "ligado".
  2. **Aceite 2:** o mesmo, de um computador fora da rede de casa.
  3. **Aceite 5:** tirar o cabo de rede do desktop desligado, tocar "Ligar"; em 3 minutos a página mostra "não ligou". (O caminho do tempo esgotado já foi conferido no passo 3b; este confirma com o desktop real.)
  4. **R6:** tirar o desktop da tomada, religar a tomada sem ligar o desktop, tocar "Ligar". Anotar se ligou.
  5. **Aceite 6:** deixar o S22 sete dias na tomada e conferir que a página ainda abre. Antes de começar a contar, conferir que o Tailscale do S22 está fora da economia de bateria; se a página parar de abrir, verificar primeiro se o Tailscale ainda está conectado no S22. No fim dos sete dias, ler na tela do app do S22 quantas vezes o vigia religou o agente: a página abrindo não basta, porque o vigia esconde as quedas. **Começou em 2026-12-10 às 13:33, já no Android 16; o contador sozinho também não basta (não vê queda que o Android conserta): o procedimento completo do fim está no `AGENTS.md`, em "Próximos passos".**

- [x] **Step 6: Atualizar o `AGENTS.md`** com o estado final, o que o dono ainda precisa testar e como instalar o app de novo. Commit: `git commit -am "docs: fase 1 entregue para testes do dono"`.

- [x] **Step 7: Decidir a integração.** **Em 2026-12-10 o dono escolheu juntar ao `main` agora; o `main` avançou direto para o ponto do `fase1-ligar`.** Usar a habilidade `superpowers:finishing-a-development-branch` para perguntar ao dono como juntar o ramo `fase1-ligar` ao `main`.
