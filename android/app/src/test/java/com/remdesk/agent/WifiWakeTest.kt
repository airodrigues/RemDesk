package com.remdesk.agent

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WifiWakeTest {
    private val t0 = 1_000_000L
    private val data = { _: Long -> "12/12/2026, 03:14" }

    private fun step(s: WifiWakeState, now: Long) =
        wifiWakeStep(s, wifiEnabled = true, wifiConnected = false, screenOn = false, nowMillis = now)

    @Test
    fun conectado_zera_a_falta() {
        assertEquals(
            WifiWakeStep(WifiWakeState(0, 7, 2), false),
            wifiWakeStep(WifiWakeState(5, 7, 2), wifiEnabled = true, wifiConnected = true, screenOn = false, nowMillis = t0),
        )
    }

    @Test
    fun primeira_falta_so_anota() {
        assertEquals(WifiWakeStep(WifiWakeState(t0, 0, 0), false), step(WifiWakeState(), t0))
    }

    @Test
    fun acende_aos_3_minutos() {
        assertFalse(step(WifiWakeState(t0), t0 + 179_999).wake)
        assertEquals(WifiWakeStep(WifiWakeState(t0, t0 + 180_000, 1), true), step(WifiWakeState(t0), t0 + 180_000))
    }

    @Test
    fun repete_a_cada_10_minutos() {
        val s = WifiWakeState(t0, t0 + 180_000, 1)
        assertFalse(step(s, t0 + 180_000 + 599_999).wake)
        assertEquals(WifiWakeState(t0, t0 + 780_000, 2), step(s, t0 + 780_000).state)
    }

    @Test
    fun falta_nova_nao_espera_os_10_min() {
        // Acendeu em t0; o Wi-Fi voltou e caiu de novo em t0 + 60 s.
        val s = WifiWakeState(t0 + 60_000, t0, 1)
        assertTrue(step(s, t0 + 60_000 + 180_000).wake)
    }

    @Test
    fun wifi_desligado_nao_acende() {
        assertFalse(
            wifiWakeStep(WifiWakeState(t0), wifiEnabled = false, wifiConnected = false, screenOn = false, nowMillis = t0 + 3_600_000).wake,
        )
    }

    @Test
    fun tela_acesa_nao_acende() {
        val r = wifiWakeStep(WifiWakeState(t0), wifiEnabled = true, wifiConnected = false, screenOn = true, nowMillis = t0 + 3_600_000)
        assertEquals(WifiWakeStep(WifiWakeState(t0, 0, 0), false), r)
    }

    @Test
    fun relogio_para_tras_recomeca() {
        // Falta anotada "no futuro": recomeça agora, não acende.
        assertEquals(WifiWakeStep(WifiWakeState(t0, 0, 0), false), step(WifiWakeState(t0 + 999_999), t0))
        // Última tela "no futuro": conta como nunca.
        assertTrue(step(WifiWakeState(t0, t0 + 999_999_999, 3), t0 + 180_000).wake)
    }

    @Test
    fun texto() {
        assertNull(wifiWakeText(WifiWakeState(), data))
        assertEquals(
            "O vigia acendeu a tela por falta de Wi-Fi 1 vez. Última: 12/12/2026, 03:14",
            wifiWakeText(WifiWakeState(0, 5, 1), data),
        )
        assertEquals(
            "O vigia acendeu a tela por falta de Wi-Fi 2 vezes. Última: 12/12/2026, 03:14",
            wifiWakeText(WifiWakeState(0, 5, 2), data),
        )
    }
}
