# RemDesk Fase 1 — Vigia que religa o agente: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task (o dono exige execução nativa: o próprio agente implementa, sem subagentes por tarefa). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Se o processo do app morrer no S22, o agente volta sozinho em até 2 minutos, e a tela do app mostra se o vigia está armado e quantas vezes agiu.

**Architecture:** Um alarme exato de 60 s, guardado pelo Android fora do app, chama o `WatchdogReceiver`. A cada toque ele rearma o alarme e aplica uma regra pura: serviço parado → pede o início; núcleo parado por erro → pede nova tentativa; senão, nada. Quem conta um religamento é o serviço, ao nascer de um pedido marcado como vindo do vigia.

**Tech Stack:** Kotlin (sem AndroidX), `AlarmManager`, `SharedPreferences`, JUnit 4.13.2. Nada muda no Rust nem na página.

**Spec:** `docs/superpowers/specs/2026-12-09-remdesk-fase1-vigia-design.md` (aprovado pelo dono em 2026-12-09). Ler antes de começar, junto com o `AGENTS.md` da raiz.

**Quando executar:** depois da Tarefa 9 do plano da fase 1 (ela cria a tela definitiva e o pedido de dispensa de bateria) e antes da Tarefa 10 (o aceite). No ramo `fase1-ligar`.

## Global Constraints

- Falar com o dono em português, em linguagem simples. Todo texto visível no app é em português.
- Nenhum código do RustDesk é copiado (AGPL-3.0). Nada de subagentes. Teste antes do código.
- Intervalo do vigia: `60` s. Alarme: `setExactAndAllowWhileIdle` com `ELAPSED_REALTIME_WAKEUP`.
- Alvo: o agente volta em até `2` minutos, com o S22 na tomada.
- **Nenhuma permissão nova no manifesto.** O alarme exato depende só de o app estar fora da economia de bateria. `setAlarmClock` e `SCHEDULE_EXACT_ALARM` são a reserva E do design: só com o aval do dono.
- O `WatchdogReceiver` roda na thread principal: nunca chama `NativeAgent`.
- O contador de religamentos só sobe quando o serviço nasce de um pedido do vigia. Pedido recusado nunca conta como religamento.
- **Como medir no S22:** dar o comando, **não mandar nada ao aparelho durante a espera** (nem página, nem `adb shell`, nem `adb logcat` aberto) e só depois ler de uma vez com `adb logcat -d -v time -s RemDesk`. Esperas de mais de 2 minutos rodam em segundo plano no terminal.
- `adb` em `%LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe`, sempre com `-s <ip:porta>` do S22. **Não conectar no S25 Ultra.** Se o S22 não responder, pedir ao dono para religar a depuração por Wi-Fi.
- `ANDROID_NDK_HOME` só na sessão do terminal. Não instalar nada no computador nem mudar configuração do sistema sem pedir ao dono.
- Nunca rodar nada que desligue ou suspenda este desktop.
- Testes Kotlin: `android\gradlew.bat -p android testDebugUnitTest`. Instalar: `android\gradlew.bat -p android assembleDebug` e `adb -s <ip:porta> install -r android\app\build\outputs\apk\debug\app-debug.apk`.
- Commits com `git add` dos caminhos exatos, mensagem em português terminando com a linha de coautoria do agente. Ao fim de cada tarefa, atualizar o `AGENTS.md` no mesmo commit.
- Toda decisão que este plano não cobre vai para o registro de progresso como `Ruling:` e, se o dono puder notar o efeito, para o "Registro de decisões" do `AGENTS.md`.

## Decisões deste plano (além do design)

- **As recusas são uma sequência, não um total.** O número de recusas volta a zero quando o serviço nasce, por qualquer caminho. Assim a linha "o Android recusou…" some sozinha quando o problema acaba.
- **Para pedir nova tentativa** ao serviço vivo, o vigia usa `context.startService(...)`: cai no `onStartCommand`, que já tenta de novo pela thread de trabalho.
- **"Serviço vivo"** é `AgentService.state != State.Stopped`; "núcleo parado por erro" é `AgentService.state is State.Failed`. Não há sinal novo.
- **"Vigia: ativo" só aparece com prova de que o alarme está tocando:** app fora da economia de bateria, alarme exato armado e um toque nos últimos 3 minutos. Para isso o app guarda a hora do último toque e se o último alarme armado foi exato. Fora disso a tela mostra um destes avisos (textos novos, que o design não tinha): `Vigia: sem alarme exato, o agente pode levar mais de 10 minutos para voltar se cair.`, `Vigia: sem sinal do alarme há mais de 3 minutos.` ou, antes do primeiro toque, `Vigia: armado, à espera do primeiro sinal (até 2 minutos).`
- **Limite conhecido: se o alarme sumir com o serviço vivo, ninguém o rearma até a tela do app ser aberta.** A tela mostra o aviso "sem sinal". Não há rearme automático nesse caso porque o design não prevê; se o passo 9.4 da Tarefa 2 mostrar que isso acontece na prática, levar ao dono.
- **Limite conhecido: queda que o próprio Android conserta não entra no contador.** Se o Android recriar o serviço por conta própria (na Tarefa 8 ele não fez isso), o pedido chega sem a marca do vigia. Fica só no registro, como `serviço recriado pelo Android`.
- O toque sem novidade só é registrado se o registro em nível de depuração estiver ligado: `adb shell setprop log.tag.RemDesk DEBUG` (volta ao normal quando o aparelho reinicia).

## Review Focus

Falhas que o design implica mas não detalha, da mais provável para a menos. Cada uma tem um teste ou uma conferência na tarefa dona do código.

1. **Toque durante o "Iniciando…"**: o vigia não pode pedir outro início nem nova tentativa. → Tarefa 1, teste `regra`.
2. **Serviço religado, mas o núcleo não sobe (porta ocupada)**: o contador sobe 1 e as tentativas seguintes não contam. → Tarefa 2, teste `nascer_pelo_vigia_conta_e_limpa_recusas` e passo 9.
3. **Alarme armado de vários lugares** (serviço, toque, início do aparelho, tela): tem de existir um alarme só. → Tarefa 2, passo 8.
4. **Motivo de recusa comprido ou com quebras de linha** (é texto do sistema): vira uma linha só. → Tarefa 2, teste `recusa_nao_conta_como_religamento`.
5. **Atualizar o app** pode apagar o alarme: ele tem de voltar sem ninguém abrir o app. → Tarefa 2, passo 8.
6. **O alarme para de tocar com o serviço vivo** (por exemplo, o Android o apaga quando a dispensa de bateria é retirada): a tela não pode continuar dizendo "ativo". → Tarefa 2, teste `texto_da_tela_sem_prova_de_alarme` e passo 9.4.

---

### Task 1: Regra do vigia, alarme e teste no aparelho (riscos V0 a V3)

**Files:**
- Create: `android/app/src/main/java/com/remdesk/agent/Watchdog.kt` (só lógica pura, sem importar nada do Android)
- Create: `android/app/src/main/java/com/remdesk/agent/WatchdogReceiver.kt`
- Create: `android/app/src/test/java/com/remdesk/agent/WatchdogTest.kt`
- Modify: `android/app/src/main/AndroidManifest.xml`, `android/app/src/main/java/com/remdesk/agent/AgentService.kt`

**Interfaces:**
- Produces:
  ```kotlin
  // Watchdog.kt
  enum class WatchdogAction { NOTHING, START_SERVICE, RETRY_CORE }
  fun watchdogAction(serviceAlive: Boolean, coreFailed: Boolean): WatchdogAction

  // WatchdogReceiver.kt
  class WatchdogReceiver : BroadcastReceiver() {
      companion object {
          const val INTERVAL_MS = 60_000L
          const val EXTRA_FROM_WATCHDOG = "do_vigia"          // Boolean no Intent de início
          fun arm(context: Context): Boolean                   // true se o alarme armado é exato
          fun isExempt(context: Context): Boolean              // fora da economia de bateria?
      }
  }
  ```

- [x] **Step 1: Escrever o teste que falha** em `WatchdogTest.kt`:

  ```kotlin
  @Test fun regra() {
      assertEquals(WatchdogAction.START_SERVICE, watchdogAction(serviceAlive = false, coreFailed = false))
      assertEquals(WatchdogAction.START_SERVICE, watchdogAction(serviceAlive = false, coreFailed = true))
      assertEquals(WatchdogAction.RETRY_CORE, watchdogAction(serviceAlive = true, coreFailed = true))
      // Vale também para "Iniciando…": vivo e sem erro.
      assertEquals(WatchdogAction.NOTHING, watchdogAction(serviceAlive = true, coreFailed = false))
  }
  ```

- [x] **Step 2: Rodar e ver falhar.** `android\gradlew.bat -p android testDebugUnitTest` → erro de compilação (`watchdogAction` não existe).

- [x] **Step 3: Implementar `watchdogAction`** em `Watchdog.kt`. Rodar e ver passar.

- [x] **Step 4: Implementar `WatchdogReceiver`.**
  - `arm`: um `PendingIntent.getBroadcast(context, 0, Intent(context, WatchdogReceiver::class.java), FLAG_UPDATE_CURRENT or FLAG_IMMUTABLE)`, sempre o mesmo, para rearmar substituir o alarme anterior. Disparo em `SystemClock.elapsedRealtime() + INTERVAL_MS`. Se o Android é anterior ao 12 ou `canScheduleExactAlarms()` é verdadeiro: `setExactAndAllowWhileIdle(ELAPSED_REALTIME_WAKEUP, …)` e devolve `true`. Senão, ou se o exato lançar `SecurityException`: `setAndAllowWhileIdle(ELAPSED_REALTIME_WAKEUP, …)` e devolve `false`. Nunca lança.
  - `isExempt`: `PowerManager.isIgnoringBatteryOptimizations(context.packageName)`.
  - `onReceive`, nesta ordem: (1) `arm(context)`; (2) se `Log.isLoggable("RemDesk", Log.DEBUG)`, registra `vigia: toque`; (3) aplica `watchdogAction(AgentService.state != State.Stopped, AgentService.state is State.Failed)`:
    - `START_SERVICE`: registra `vigia: serviço parado; pedindo o início` e chama `startForegroundService` com `EXTRA_FROM_WATCHDOG = true`, dentro de `try`; em `RuntimeException`, registra `vigia: o Android recusou o início: <motivo>` (aviso) e segue. A Tarefa 2 guarda a recusa.
    - `RETRY_CORE`: registra `vigia: núcleo parado por erro; tentando de novo` e chama `context.startService(Intent(context, AgentService::class.java))`, também dentro de `try`.
    - `NOTHING`: nada.

- [x] **Step 5: Ligar ao app.** No manifesto, dentro de `<application>`: `<receiver android:name=".WatchdogReceiver" android:exported="false" />`. Em `AgentService.onCreate`, depois de `showInForeground()`: chamar `WatchdogReceiver.arm(this)` e registrar `vigia armado; alarme exato: sim` ou `… não`.

- [x] **Step 6: Compilar, testar e instalar.** `testDebugUnitTest` verde; `assembleDebug`; `install -r`. Conferir que o agente voltou: `adb logcat -d -v time -s RemDesk` mostra `núcleo iniciado`.

- [x] **Step 7: Conferir a dispensa de bateria e o V0.** `adb -s <s22> shell dumpsys deviceidle whitelist` deve listar `com.remdesk.agent` (o dono concede pela tela da Tarefa 9). Se não listar, pedir ao dono; não contornar. Com a dispensa: abrir o app, forçar o serviço a nascer de novo (`install -r` de novo serve) e ler o registro: tem de aparecer `vigia armado; alarme exato: sim`. **Se aparecer "não": parar e levar ao dono** (ele concederia "Alarmes e lembretes" à mão; é a linha V0 do design).

- [x] **Step 8: V2, o alarme toca de minuto em minuto.** `adb shell setprop log.tag.RemDesk DEBUG`; `adb logcat -c`; apagar a tela do S22; esperar 30 minutos sem mandar nada ao aparelho; ler o registro. Esperado: cerca de 30 linhas `vigia: toque`, com intervalo entre vizinhas de até 75 s. **Se algum intervalo passar de 2 minutos: parar e levar ao dono**, com os horários.

- [x] **Step 9: V1, o alarme religa o serviço.** Rodada sem cronômetro primeiro: `adb shell 'run-as com.remdesk.agent kill -9 $(pidof com.remdesk.agent)'` e em seguida `adb shell dumpsys alarm | grep -B2 -A6 WatchdogReceiver` → o alarme continua agendado. Depois, três rodadas cronometradas com a tela apagada: anotar `adb shell date '+%m-%d %H:%M:%S'`, matar o processo, esperar 3 minutos sem mandar nada, ler o registro. Em cada rodada tem de haver `vigia: serviço parado; pedindo o início` e `núcleo iniciado` até 2 minutos depois da hora anotada. Repetir uma vez trocando o `kill` por `adb shell am crash com.remdesk.agent`.
  **Se o serviço não voltar:** guardar a saída de `dumpsys alarm` (trecho do RemDesk) e de `adb logcat -d` com as linhas que citam `com.remdesk.agent`, parar e levar ao dono a reserva E do design. Não construir a reserva sem o aval dele.

- [x] **Step 10: V3, duas travadas seguidas.** `am crash` duas vezes com poucos segundos entre elas; esperar 3 minutos sem mandar nada; ler o registro. Anotar se o agente voltou. Se não voltou, é limite conhecido: registrar no `AGENTS.md` como voltar (abrir o app) e seguir.

- [x] **Step 11: Registrar e commitar.** No `AGENTS.md`: os tempos medidos em V1, os intervalos de V2, o resultado de V0 e V3. Desligar o registro de depuração (`adb shell setprop log.tag.RemDesk INFO`).
  ```bash
  git add android/app/src/main/java/com/remdesk/agent/Watchdog.kt android/app/src/main/java/com/remdesk/agent/WatchdogReceiver.kt android/app/src/test/java/com/remdesk/agent/WatchdogTest.kt android/app/src/main/AndroidManifest.xml android/app/src/main/java/com/remdesk/agent/AgentService.kt AGENTS.md
  git commit -m "feat: vigia religa o servico por alarme de 1 minuto"
  ```

---

### Task 2: Contador, avisos na tela e na notificação, e aceite no aparelho

**Files:**
- Modify: `android/app/src/main/java/com/remdesk/agent/Watchdog.kt`, `WatchdogReceiver.kt`, `AgentService.kt`, `BootReceiver.kt`, `MainActivity.kt`, `android/app/src/main/res/layout/activity_main.xml` (criado na Tarefa 9)
- Create: `android/app/src/main/java/com/remdesk/agent/WatchdogStore.kt`
- Test: `android/app/src/test/java/com/remdesk/agent/WatchdogTest.kt`
- Modify: `AGENTS.md`

**Interfaces:**
- Consumes: `WatchdogReceiver.arm`, `WatchdogReceiver.isExempt`, `WatchdogReceiver.EXTRA_FROM_WATCHDOG` (Tarefa 1).
- Produces:
  ```kotlin
  // Watchdog.kt (puro)
  const val WATCHDOG_NO_EXEMPTION = "Vigia: sem a dispensa de bateria, o agente não volta sozinho se cair."
  data class WatchdogRecord(
      val revivals: Int = 0,
      val lastRevivalMillis: Long = 0,      // 0 = nunca
      val refusals: Int = 0,                // recusas seguidas, desde o último nascimento do serviço
      val lastRefusal: String = "",
  ) {
      fun born(byWatchdog: Boolean, nowMillis: Long): WatchdogRecord
      fun refused(reason: String): WatchdogRecord
  }
  const val WATCHDOG_SILENCE_MS = 180_000L
  /** `tickAgeMillis`: há quanto tempo foi o último toque; nulo se nunca houve. */
  fun watchdogText(
      exempt: Boolean, armedExact: Boolean, tickAgeMillis: Long?,
      record: WatchdogRecord, date: (Long) -> String,
  ): String

  // WatchdogStore.kt
  class WatchdogStore(context: Context) {          // SharedPreferences "vigia"
      fun load(): WatchdogRecord
      fun update(change: (WatchdogRecord) -> WatchdogRecord): WatchdogRecord   // lê, muda e grava; sincronizado
      fun armed(exact: Boolean)                    // guarda se o último alarme armado foi exato
      fun armedExact(): Boolean                    // falso se nunca armou
      fun tick(nowMillis: Long)                    // guarda a hora (do relógio) do último toque
      fun lastTickMillis(): Long                   // 0 = nunca
  }
  ```

- [x] **Step 1: Escrever os testes que falham** em `WatchdogTest.kt`:

  ```kotlin
  private val data = { _: Long -> "12/12/2026, 03:14" }

  @Test fun nascer_pelo_vigia_conta_e_limpa_recusas() {
      assertEquals(
          WatchdogRecord(2, 1000, 0, ""),
          WatchdogRecord(1, 5, 3, "x").born(byWatchdog = true, nowMillis = 1000),
      )
  }
  @Test fun nascer_por_outro_caminho_nao_conta_mas_limpa_recusas() {
      assertEquals(WatchdogRecord(1, 5, 0, ""), WatchdogRecord(1, 5, 3, "x").born(byWatchdog = false, nowMillis = 1000))
  }
  @Test fun recusa_nao_conta_como_religamento() {
      // O motivo é texto do sistema: quebras de linha e espaços repetidos viram um espaço.
      assertEquals(WatchdogRecord(0, 0, 2, "b c"), WatchdogRecord().refused("a").refused(" b\n   c "))
  }
  // Com tudo em ordem: fora da economia de bateria, alarme exato, toque há 30 s.
  private fun texto(record: WatchdogRecord) = watchdogText(true, true, 30_000, record, data)

  @Test fun texto_da_tela() {
      assertEquals("Vigia: ativo\nO vigia ainda não precisou agir.", texto(WatchdogRecord()))
      assertEquals("Vigia: ativo\nO vigia religou o agente 1 vez. Última: 12/12/2026, 03:14", texto(WatchdogRecord(1, 7)))
      assertEquals("Vigia: ativo\nO vigia religou o agente 2 vezes. Última: 12/12/2026, 03:14", texto(WatchdogRecord(2, 7)))
      assertEquals(
          "Vigia: o Android recusou religar o agente 1 vez. Motivo: m\nO vigia ainda não precisou agir.",
          texto(WatchdogRecord(refusals = 1, lastRefusal = "m")),
      )
      assertEquals(
          "Vigia: o Android recusou religar o agente 14 vezes. Motivo: m\nO vigia religou o agente 2 vezes. Última: 12/12/2026, 03:14",
          texto(WatchdogRecord(2, 7, 14, "m")),
      )
  }
  @Test fun texto_da_tela_sem_prova_de_alarme() {
      val nada = "\nO vigia ainda não precisou agir."
      val r = WatchdogRecord()
      // No limite ainda vale; passou dele, não.
      assertEquals("Vigia: ativo$nada", watchdogText(true, true, WATCHDOG_SILENCE_MS, r, data))
      assertEquals(
          "Vigia: sem sinal do alarme há mais de 3 minutos.$nada",
          watchdogText(true, true, WATCHDOG_SILENCE_MS + 1, r, data),
      )
      assertEquals(
          "Vigia: armado, à espera do primeiro sinal (até 2 minutos).$nada",
          watchdogText(true, true, null, r, data),
      )
      assertEquals(
          "Vigia: sem alarme exato, o agente pode levar mais de 10 minutos para voltar se cair.$nada",
          watchdogText(true, false, 30_000, r, data),
      )
      // A ordem dos avisos: dispensa, alarme exato, recusas, sinal.
      assertEquals("$WATCHDOG_NO_EXEMPTION$nada", watchdogText(false, false, null, WatchdogRecord(refusals = 4, lastRefusal = "m"), data))
      assertEquals(
          "Vigia: o Android recusou religar o agente 4 vezes. Motivo: m$nada",
          watchdogText(true, true, null, WatchdogRecord(refusals = 4, lastRefusal = "m"), data),
      )
  }
  ```

- [x] **Step 2: Rodar e ver falhar** (erro de compilação).

- [x] **Step 3: Implementar** `WatchdogRecord`, `watchdogText` e a constante em `Watchdog.kt`. Rodar e ver passar.

- [x] **Step 4: Implementar `WatchdogStore`** e usá-lo:
  - `WatchdogReceiver.arm`: passa a gravar o resultado com `store.armed(exact)`. `onReceive`, logo depois de armar: `store.tick(System.currentTimeMillis())`.
  - `WatchdogReceiver`, no `catch` do `START_SERVICE`: `store.update { it.refused(e.message ?: e.toString()) }`.
  - `AgentService`: um campo `justCreated = true`, ligado no `onCreate`. No **primeiro** `onStartCommand` depois do `onCreate`: desligar o campo e `store.update { it.born(intent?.getBooleanExtra(EXTRA_FROM_WATCHDOG, false) == true, System.currentTimeMillis()) }`; se foi pelo vigia, registrar `serviço nasceu por pedido do vigia; religamentos: N`. Os `onStartCommand` seguintes (nova tentativa, toque na tela) não mexem no contador. Quando o Android recria o serviço por conta própria o `intent` vem nulo: não conta como vigia; registrar `serviço recriado pelo Android`.
    **Nota da execução (2026-12-09):** olhar só o primeiro pedido não bastou. No S22 o Android às vezes entrega um pedido vazio dele antes do pedido do vigia, e o religamento ficava sem contar. A regra virou a classe pura `WatchdogBirth` (em `Watchdog.kt`, com teste): conta o pedido marcado pelo vigia mesmo que não seja o primeiro, uma vez por vida do serviço. O texto do registro para o pedido vazio passou a ser `pedido de início vazio, do próprio Android`. Detalhes no `AGENTS.md`.

- [x] **Step 5: Aviso na notificação.** Em `AgentService.notification()`: se `!WatchdogReceiver.isExempt(this)`, acrescentar `WATCHDOG_NO_EXEMPTION` ao texto de detalhe, em uma linha a mais (depois do "Sem Wi-Fi…" ou do erro, se houver). No `onStartCommand`, republicar a notificação, para o aviso sumir logo depois de o dono conceder a dispensa.

- [x] **Step 6: Armar em todos os pontos.**
  - `BootReceiver`: chamar `WatchdogReceiver.arm(context)` **antes** de iniciar o serviço, nas duas ações.
  - `MainActivity.onResume`: `WatchdogReceiver.arm(this)` e `startForegroundService(Intent(this, AgentService::class.java))`. Cobre a volta de um "forçar parada" e a volta da tela de dispensa de bateria. Fora da thread da tela não é preciso: nenhuma das duas chamadas espera pela rede.

- [x] **Step 7: Linhas na tela.** Em `activity_main.xml`, logo abaixo do estado do serviço, um `TextView` com id `watchdog`. Na mesma rotina que atualiza a tela a cada 2 s: `watchdogText(WatchdogReceiver.isExempt(this), store.armedExact(), idade, store.load(), ::dataHora)`, onde `idade` é nulo se `store.lastTickMillis()` é 0 e, senão, a hora de agora menos a do último toque (nunca negativa), e `dataHora` formata na hora local como `dd/MM/yyyy, HH:mm`. Rodar `testDebugUnitTest`, `assembleDebug` e instalar.

- [x] **Step 8: Conferir no S22, um alarme só e a volta depois de atualizar.** Abrir e fechar o app três vezes; `adb shell dumpsys alarm | grep -c "com.remdesk.agent/.WatchdogReceiver"` não pode crescer com as aberturas (anotar o número com uma abertura e com três; o `dumpsys` cita cada alarme mais de uma vez, o que importa é não crescer). Depois `install -r` com a tela apagada e sem abrir o app: em até 2 minutos o registro mostra `núcleo iniciado` e `vigia armado`.

- [x] **Step 9: Aceite do design, seção 10, no S22.** Ler a tela com `adb shell uiautomator dump /sdcard/ui.xml` (apagar o arquivo antes) e a notificação com `adb shell dumpsys notification --noredact`.
  1. **Religar (itens 2 e 6):** matar o processo com a tela apagada, esperar 3 minutos sem mandar nada. O registro mostra a volta em até 2 minutos; a tela mostra `O vigia religou o agente 1 vez. Última: <hoje>`.
  2. **Travar (item 3):** `am crash`; o agente volta; o contador vai a 2.
  3. **Porta ocupada (item 5 e Review Focus 2):** `adb shell 'run-as com.remdesk.agent kill -9 $(pidof com.remdesk.agent); nohup nc -L -p 8765 cat >/dev/null 2>&1 &'`. Esperar 4 minutos: a tela mostra `Parado: … Address already in use …`, o contador subiu **1** (não 1 por minuto) e o registro tem `vigia: núcleo parado por erro; tentando de novo` a cada minuto. Liberar a porta (`adb shell 'kill $(pgrep -x nc)'`), esperar 2 minutos sem mandar nada: `núcleo iniciado`, sem toque em "Iniciar serviço".
  4. **Sem a dispensa (item 4):** avisar o dono antes, porque mexe em um ajuste que ele fez. Sem a dispensa o alarme é folgado e pode levar mais de 10 minutos, então as esperas aqui são longas e rodam em segundo plano. **Não abrir o app antes de ler**, porque abrir a tela rearma o alarme e inicia o serviço, e isso esconderia o resultado.
     - `adb shell dumpsys deviceidle whitelist -com.remdesk.agent` e, em seguida, `adb shell dumpsys alarm | grep -B2 -A6 WatchdogReceiver`: anotar se o alarme continua agendado ou se o Android o apagou. Esperar 3 minutos e ler o registro: os toques continuam?
     - **Se o alarme sumiu com o serviço vivo,** é o limite conhecido deste plano acontecendo: anotar e levar ao dono a proposta de o serviço vivo rearmar o alarme.
     - Matar o processo, esperar 15 minutos sem mandar nada e ler `adb logcat -d -v time -s RemDesk`. Anotar o que aconteceu: nenhum toque; toque com início recusado (`vigia: o Android recusou o início: …`); ou o agente voltou. Conferir que não há `FATAL EXCEPTION` do RemDesk (`adb logcat -d | grep -A5 "FATAL EXCEPTION"`). **Se o agente voltou sem a dispensa, o aviso da tela está errado: levar ao dono.**
     - Só agora abrir o app: a tela e a notificação mostram `Vigia: sem a dispensa de bateria, o agente não volta sozinho se cair.`
     - Devolver a dispensa (`whitelist +com.remdesk.agent`), conferir na lista. Sem abrir o app, ler `dumpsys alarm` e esperar 15 minutos: anotar em quanto tempo o registro volta a mostrar toques de minuto em minuto. Depois abrir o app: o aviso sumiu e a linha é `Vigia: ativo`.
  5. **Forçar parada (item 7):** `adb shell am force-stop com.remdesk.agent`, esperar 3 minutos: o agente **não** volta. Abrir o app: o agente volta e `dumpsys alarm` mostra o alarme de novo.

- [x] **Step 10: Atualizar o `AGENTS.md`**: "Estado atual" (o que o vigia faz, tempos medidos, o que não foi conferido), "Próximos passos" (tirar o item do vigia; lembrar que a Tarefa 10 confere o vigia depois do reinício e lê o contador no fim dos sete dias), "Registro de decisões" (as decisões deste plano e os `Ruling:` que o dono pode notar) e "Onde ficam as coisas" (`Watchdog.kt`, `WatchdogReceiver.kt`, `WatchdogStore.kt`).

- [x] **Step 11: Commit.**
  ```bash
  git add android/app/src/main/java/com/remdesk/agent/Watchdog.kt android/app/src/main/java/com/remdesk/agent/WatchdogReceiver.kt android/app/src/main/java/com/remdesk/agent/WatchdogStore.kt android/app/src/main/java/com/remdesk/agent/AgentService.kt android/app/src/main/java/com/remdesk/agent/BootReceiver.kt android/app/src/main/java/com/remdesk/agent/MainActivity.kt android/app/src/main/res/layout/activity_main.xml android/app/src/test/java/com/remdesk/agent/WatchdogTest.kt AGENTS.md
  git commit -m "feat: contador e avisos do vigia na tela e na notificacao"
  ```

Depois deste plano vem a Tarefa 10 do plano da fase 1, em uma sessão nova.
