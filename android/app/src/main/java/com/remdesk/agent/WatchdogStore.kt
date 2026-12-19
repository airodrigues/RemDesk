package com.remdesk.agent

import android.content.Context

/**
 * O que o vigia guarda no aparelho: quantas vezes religou o agente, as recusas
 * do Android, e os dois sinais de que o alarme está de pé (se o último armado
 * foi exato e a hora do último toque). Sobrevive a reinícios do aparelho.
 */
class WatchdogStore(context: Context) {
    private val prefs = context.getSharedPreferences("vigia", Context.MODE_PRIVATE)

    fun load(): WatchdogRecord = WatchdogRecord(
        revivals = prefs.getInt(REVIVALS, 0),
        lastRevivalMillis = prefs.getLong(LAST_REVIVAL, 0),
        refusals = prefs.getInt(REFUSALS, 0),
        lastRefusal = prefs.getString(LAST_REFUSAL, "") ?: "",
    )

    /** Lê, muda e grava de uma vez. Só volta com o registro já no disco. */
    fun update(change: (WatchdogRecord) -> WatchdogRecord): WatchdogRecord = synchronized(LOCK) {
        val changed = change(load())
        prefs.edit()
            .putInt(REVIVALS, changed.revivals)
            .putLong(LAST_REVIVAL, changed.lastRevivalMillis)
            .putInt(REFUSALS, changed.refusals)
            .putString(LAST_REFUSAL, changed.lastRefusal)
            .commit()
        changed
    }

    /** Guarda se o último alarme armado foi exato. */
    fun armed(exact: Boolean) = prefs.edit().putBoolean(ARMED_EXACT, exact).apply()

    /** Falso se o alarme nunca foi armado. */
    fun armedExact(): Boolean = prefs.getBoolean(ARMED_EXACT, false)

    /** Guarda a hora (do relógio) do último toque do alarme. */
    fun tick(nowMillis: Long) = prefs.edit().putLong(LAST_TICK, nowMillis).apply()

    /** 0 se o alarme nunca tocou. */
    fun lastTickMillis(): Long = prefs.getLong(LAST_TICK, 0)

    /** O que o vigia guarda sobre a falta de Wi-Fi (ver `WifiWake.kt`). */
    fun loadWifiWake(): WifiWakeState = WifiWakeState(
        lostSinceMillis = prefs.getLong(WIFI_LOST_SINCE, 0),
        lastWakeMillis = prefs.getLong(WIFI_LAST_WAKE, 0),
        wakes = prefs.getInt(WIFI_WAKES, 0),
    )

    fun saveWifiWake(state: WifiWakeState) {
        prefs.edit()
            .putLong(WIFI_LOST_SINCE, state.lostSinceMillis)
            .putLong(WIFI_LAST_WAKE, state.lastWakeMillis)
            .putInt(WIFI_WAKES, state.wakes)
            .commit()
    }

    private companion object {
        const val WIFI_LOST_SINCE = "sem_wifi_desde"
        const val WIFI_LAST_WAKE = "ultima_tela"
        const val WIFI_WAKES = "telas_acesas"
        val LOCK = Any()
        const val REVIVALS = "religamentos"
        const val LAST_REVIVAL = "ultimo_religamento"
        const val REFUSALS = "recusas"
        const val LAST_REFUSAL = "ultima_recusa"
        const val ARMED_EXACT = "alarme_exato"
        const val LAST_TICK = "ultimo_toque"
    }
}
