# S22: acender a tela quando o Wi-Fi não volta — plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. **Neste projeto: execução nativa (regra do dono).**

**Goal:** a cada toque do vigia, se o S22 estiver sem Wi-Fi há 3 min, acender a tela por alguns segundos para o Android reconectar.

**Architecture:** uma regra pura em Kotlin (`WifiWake.kt`, testada no PC) decide; o `WatchdogReceiver` lê o Wi-Fi e o estado da tela, aplica a regra, grava o estado no `WatchdogStore` e acende a tela com uma trava `SCREEN_DIM_WAKE_LOCK | ACQUIRE_CAUSES_WAKEUP`. A tela do app mostra uma linha a mais.

**Tech Stack:** Kotlin, Android SDK 36, JUnit 4 (já no projeto). Sem bibliotecas novas.

**Spec:** `docs/superpowers/specs/2026-12-19-remdesk-s22-acender-tela-sem-wifi-design.md`

## Global Constraints

- Limites: agir com 3 min sem Wi-Fi (`180_000` ms); repetir a cada 10 min (`600_000` ms); manter a trava por 10 s (`10_000` ms).
- Permissão `android.permission.TURN_SCREEN_ON` no manifesto; concedida pelo `adb` com `appops set com.remdesk.agent TURN_SCREEN_ON allow`.
- Versão `versionCode = 2`, `versionName = "0.1.1"`.
- Nenhuma falha (de leitura do Wi-Fi ou ao acender) pode lançar exceção para fora do `onReceive`; o alarme continua sendo rearmado primeiro.
- Comentários e textos em português, no tom do código existente.
- Commit ligado ao teste com `&&`, nunca com `;` (erro 12).

## Review Focus

- Relógio do aparelho acertado para trás: horas guardadas no futuro contam como recomeço, nunca como "há muito tempo" (teste `relogio_para_tras_recomeca`).
- O Wi-Fi volta e cai de novo menos de 10 min depois da última tela: a falta nova acende aos 3 min (teste `falta_nova_nao_espera_os_10_min`).
- Wi-Fi desligado no aparelho: nunca acende (teste `wifi_desligado_nao_acende`).
- Tela já acesa: não acende nem conta (teste `tela_acesa_nao_acende`).
- O processo do app morto: o vigia lê o Wi-Fi direto do Android, sem depender do `AgentService` (garantido pela Tarefa 2, que não usa nada do serviço).

---

### Task 1: a regra e o texto

**Files:**
- Create: `android/app/src/main/java/com/remdesk/agent/WifiWake.kt`
- Modify: `android/app/src/main/java/com/remdesk/agent/Watchdog.kt` (tornar `times` `internal`)
- Test: `android/app/src/test/java/com/remdesk/agent/WifiWakeTest.kt`

**Interfaces:**
- Produces:
  - `const val WIFI_WAKE_AFTER_MS = 180_000L`, `const val WIFI_WAKE_EVERY_MS = 600_000L`, `const val WIFI_WAKE_HOLD_MS = 10_000L`
  - `data class WifiWakeState(val lostSinceMillis: Long = 0, val lastWakeMillis: Long = 0, val wakes: Int = 0)` (0 = nunca/agora com Wi-Fi)
  - `data class WifiWakeStep(val state: WifiWakeState, val wake: Boolean)`
  - `fun wifiWakeStep(state: WifiWakeState, wifiEnabled: Boolean, wifiConnected: Boolean, screenOn: Boolean, nowMillis: Long): WifiWakeStep`
  - `fun wifiWakeText(state: WifiWakeState, date: (Long) -> String): String?` (nulo se `wakes == 0`)

- [ ] **Step 1: Escrever os testes**

Com `t0 = 1_000_000L` e `data = { _: Long -> "12/12/2026, 03:14" }`:

```kotlin
@Test fun conectado_zera_a_falta() =
    assertEquals(WifiWakeStep(WifiWakeState(0, 7, 2), false),
        wifiWakeStep(WifiWakeState(5, 7, 2), wifiEnabled = true, wifiConnected = true, screenOn = false, nowMillis = t0))
@Test fun primeira_falta_so_anota() =
    assertEquals(WifiWakeStep(WifiWakeState(t0, 0, 0), false), step(WifiWakeState(), t0))
@Test fun acende_aos_3_minutos() {
    assertFalse(step(WifiWakeState(t0), t0 + 179_999).wake)
    assertEquals(WifiWakeStep(WifiWakeState(t0, t0 + 180_000, 1), true), step(WifiWakeState(t0), t0 + 180_000))
}
@Test fun repete_a_cada_10_minutos() {
    val s = WifiWakeState(t0, t0 + 180_000, 1)
    assertFalse(step(s, t0 + 180_000 + 599_999).wake)
    assertEquals(WifiWakeState(t0, t0 + 780_000, 2), step(s, t0 + 780_000).state)
}
@Test fun falta_nova_nao_espera_os_10_min() {
    // Acendeu em t0; o Wi-Fi voltou e caiu de novo em t0 + 60 s.
    val s = WifiWakeState(t0 + 60_000, t0, 1)
    assertTrue(step(s, t0 + 60_000 + 180_000).wake)
}
@Test fun wifi_desligado_nao_acende() =
    assertFalse(wifiWakeStep(WifiWakeState(t0), wifiEnabled = false, wifiConnected = false, screenOn = false, nowMillis = t0 + 3_600_000).wake)
@Test fun tela_acesa_nao_acende() {
    val r = wifiWakeStep(WifiWakeState(t0), wifiEnabled = true, wifiConnected = false, screenOn = true, nowMillis = t0 + 3_600_000)
    assertEquals(WifiWakeStep(WifiWakeState(t0, 0, 0), false), r)
}
@Test fun relogio_para_tras_recomeca() {
    // Falta anotada "no futuro": recomeça agora, não acende.
    assertEquals(WifiWakeStep(WifiWakeState(t0, 0, 0), false), step(WifiWakeState(t0 + 999_999), t0))
    // Última tela "no futuro": conta como nunca.
    assertTrue(step(WifiWakeState(t0, t0 + 999_999_999, 3), t0 + 180_000).wake)
}
@Test fun texto() {
    assertNull(wifiWakeText(WifiWakeState(), data))
    assertEquals("O vigia acendeu a tela por falta de Wi-Fi 1 vez. Última: 12/12/2026, 03:14", wifiWakeText(WifiWakeState(0, 5, 1), data))
    assertEquals("O vigia acendeu a tela por falta de Wi-Fi 2 vezes. Última: 12/12/2026, 03:14", wifiWakeText(WifiWakeState(0, 5, 2), data))
}
private fun step(s: WifiWakeState, now: Long) =
    wifiWakeStep(s, wifiEnabled = true, wifiConnected = false, screenOn = false, nowMillis = now)
```

- [ ] **Step 2: Rodar e ver falhar**

Run: `android\gradlew.bat -p android testDebugUnitTest --tests com.remdesk.agent.WifiWakeTest`
Expected: falha de compilação (`wifiWakeStep` não existe).

- [ ] **Step 3: Implementar `WifiWake.kt`**

Ordem da regra: com Wi-Fi conectado, só zera `lostSinceMillis`. Sem Wi-Fi: `lost` = `now` se `lostSinceMillis` for 0 ou maior que `now`; `lastWake` = 0 se for maior que `now`; acende se `wifiEnabled && !screenOn && now - lost >= WIFI_WAKE_AFTER_MS && (lastWake == 0L || lastWake < lost || now - lastWake >= WIFI_WAKE_EVERY_MS)`; ao acender, `lastWakeMillis = now` e `wakes + 1`. Sem acender, o estado devolvido guarda o `lost` calculado e o `lastWakeMillis` original. O texto usa `times()` de `Watchdog.kt`.

- [ ] **Step 4: Rodar e ver passar**

Run: `android\gradlew.bat -p android testDebugUnitTest`
Expected: BUILD SUCCESSFUL, todos os testes (os 46 antigos e os novos).

- [ ] **Step 5: Commit**

`git add -- <os 3 arquivos> && git commit -m "feat(s22): regra de acender a tela sem Wi-Fi" -- <os 3 arquivos>`

### Task 2: ligar ao vigia, à tela do app e ao manifesto

**Files:**
- Modify: `android/app/src/main/java/com/remdesk/agent/WatchdogStore.kt`
- Modify: `android/app/src/main/java/com/remdesk/agent/WatchdogReceiver.kt`
- Modify: `android/app/src/main/java/com/remdesk/agent/MainActivity.kt`
- Modify: `android/app/src/main/AndroidManifest.xml`
- Modify: `android/app/build.gradle.kts` (versão)

**Interfaces:**
- Consumes: tudo o que a Tarefa 1 produz.
- Produces: `WatchdogStore.loadWifiWake(): WifiWakeState` e `WatchdogStore.saveWifiWake(state: WifiWakeState)` (chaves `sem_wifi_desde`, `ultima_tela`, `telas_acesas`).

- [ ] **Step 1: `WatchdogStore`:** as duas funções acima, `commit()` na gravação.
- [ ] **Step 2: `WatchdogReceiver`:** depois do `when` atual, chamar `checkWifi(context, store)`, todo dentro de `try/catch (RuntimeException)`, com um `Log.w` em caso de erro. `checkWifi` lê `WifiManager.isWifiEnabled`; Wi-Fi conectado = alguma de `connectivity.allNetworks` com `TRANSPORT_WIFI` e sem `TRANSPORT_VPN` (o mesmo critério de `AgentService.snapshotWifi`); tela = `PowerManager.isInteractive`. Aplica `wifiWakeStep`, grava com `saveWifiWake` e, se `wake`, registra `Log.i(TAG, "vigia: sem Wi-Fi há N min; acendendo a tela")` e faz `newWakeLock(SCREEN_DIM_WAKE_LOCK or ACQUIRE_CAUSES_WAKEUP, "remdesk:sem-wifi").acquire(WIFI_WAKE_HOLD_MS)` (`@Suppress("DEPRECATION")`).
- [ ] **Step 3: Manifesto:** `<uses-permission android:name="android.permission.TURN_SCREEN_ON" />`, com um comentário dizendo que ela é concedida pelo `adb`.
- [ ] **Step 4: `MainActivity.watchdogLines`:** acrescentar `"\n" + texto` quando `wifiWakeText(watchdogStore.loadWifiWake(), ::dateTime)` não for nulo.
- [ ] **Step 5: Versão:** `versionCode = 2`, `versionName = "0.1.1"`.
- [ ] **Step 6: Compilar e testar:** `android\gradlew.bat -p android testDebugUnitTest assembleDebug`. Expected: BUILD SUCCESSFUL; o APK está em `android/app/build/outputs/apk/debug/app-debug.apk`.
- [ ] **Step 7: Commit** dos 5 arquivos, por caminho, ligado ao passo 6 com `&&`.

### Task 3: instalar e testar no S22, com o dono

- [ ] **Step 1: Reserva:** `adb shell pm path com.remdesk.agent` e `adb pull <caminho> ` para o scratchpad da sessão (`remdesk-0.1.0-reserva.apk`); conferir o tamanho.
- [ ] **Step 2: Instalar:** `adb -s <ip:porta> install -r android/app/build/outputs/apk/debug/app-debug.apk`; depois `adb shell appops set com.remdesk.agent TURN_SCREEN_ON allow` e conferir com `adb shell appops get com.remdesk.agent TURN_SCREEN_ON` (esperado: `allow`).
- [ ] **Step 3: Conferir que o agente voltou:** `pidof com.remdesk.agent`, `dumpsys package com.remdesk.agent | grep versionName` (`0.1.1`), `curl.exe -s http://100.69.211.78:8765/api/status` e `run-as com.remdesk.agent cat shared_prefs/vigia.xml` (o toque seguinte grava `ultimo_toque`).
- [ ] **Step 4: Teste com o roteador (dono):** tela do S22 apagada; o dono tira o roteador da tomada por uns 2 min e religa. Depois, ler `logcat -d -v time -s RemDesk` e `dumpsys wifi`. Esperado: a linha `vigia: sem Wi-Fi há N min; acendendo a tela`, um `handleScreenStateChanged: screenOn=true` logo em seguida e o Wi-Fi conectado; a página volta a responder.
- [ ] **Step 5: Se falhar:** reinstalar a reserva (`adb install -r -d <reserva>`) e conferir o agente como no passo 3.
- [ ] **Step 6: Docs:** resultado em `docs/fase1-agente-s22.md` e `docs/SPRINT_ATUAL.md` (e `docs/codigo.md` se ele lista os arquivos do app); commit por caminho.
