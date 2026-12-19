package com.remdesk.agent

// Acender a tela quando o Wi-Fi não volta. Com a tela apagada, a busca pela
// rede fica com o chip de Wi-Fi; em 2026-12-15 ele não achou o roteador de
// volta por 3,5 dias, e o S22 reconectou 2 s depois de a tela acender.
// As regras, sem nada do Android, para poderem ser testadas no PC.

/** Sem Wi-Fi por este tempo, o vigia acende a tela. */
const val WIFI_WAKE_AFTER_MS = 180_000L

/** Enquanto o Wi-Fi não volta, acende de novo depois deste tempo. */
const val WIFI_WAKE_EVERY_MS = 600_000L

/** Quanto tempo a trava mantém a tela acesa; depois ela apaga no tempo normal. */
const val WIFI_WAKE_HOLD_MS = 10_000L

/**
 * O que o vigia guarda sobre a falta de Wi-Fi. Horas do relógio, em
 * milissegundos; 0 quer dizer "com Wi-Fi" (`lostSinceMillis`) ou "nunca".
 */
data class WifiWakeState(
    val lostSinceMillis: Long = 0,
    val lastWakeMillis: Long = 0,
    /** Quantas vezes o vigia já acendeu a tela por falta de Wi-Fi. */
    val wakes: Int = 0,
)

/** O estado novo e se é para acender a tela agora. */
data class WifiWakeStep(val state: WifiWakeState, val wake: Boolean)

/**
 * Um toque do vigia. `wifiEnabled`: o Wi-Fi está ligado no aparelho (desligado,
 * acender não adianta). `wifiConnected`: há uma rede Wi-Fi que não é a VPN.
 * `screenOn`: a tela já está acesa (aí o Android já procura a rede sozinho).
 *
 * Uma hora guardada no futuro (relógio acertado para trás) conta como recomeço,
 * nunca como "há muito tempo".
 */
fun wifiWakeStep(
    state: WifiWakeState,
    wifiEnabled: Boolean,
    wifiConnected: Boolean,
    screenOn: Boolean,
    nowMillis: Long,
): WifiWakeStep {
    if (wifiConnected) return WifiWakeStep(state.copy(lostSinceMillis = 0), wake = false)
    val lost = if (state.lostSinceMillis == 0L || state.lostSinceMillis > nowMillis) nowMillis else state.lostSinceMillis
    val lastWake = if (state.lastWakeMillis > nowMillis) 0L else state.lastWakeMillis
    val wake = wifiEnabled && !screenOn &&
        nowMillis - lost >= WIFI_WAKE_AFTER_MS &&
        (lastWake == 0L || lastWake < lost || nowMillis - lastWake >= WIFI_WAKE_EVERY_MS)
    val next = if (wake) {
        state.copy(lostSinceMillis = lost, lastWakeMillis = nowMillis, wakes = state.wakes + 1)
    } else {
        state.copy(lostSinceMillis = lost)
    }
    return WifiWakeStep(next, wake)
}

/** A linha da tela do app; nula enquanto o vigia nunca acendeu a tela. */
fun wifiWakeText(state: WifiWakeState, date: (Long) -> String): String? {
    if (state.wakes == 0) return null
    return "O vigia acendeu a tela por falta de Wi-Fi ${times(state.wakes)}. Última: ${date(state.lastWakeMillis)}"
}
