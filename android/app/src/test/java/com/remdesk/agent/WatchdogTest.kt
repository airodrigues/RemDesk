package com.remdesk.agent

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WatchdogTest {
    @Test
    fun regra() {
        assertEquals(WatchdogAction.START_SERVICE, watchdogAction(serviceAlive = false, coreFailed = false))
        assertEquals(WatchdogAction.START_SERVICE, watchdogAction(serviceAlive = false, coreFailed = true))
        assertEquals(WatchdogAction.RETRY_CORE, watchdogAction(serviceAlive = true, coreFailed = true))
        // Vale também para "Iniciando…": vivo e sem erro.
        assertEquals(WatchdogAction.NOTHING, watchdogAction(serviceAlive = true, coreFailed = false))
    }

    private val data = { _: Long -> "12/12/2026, 03:14" }

    @Test
    fun nascer_pelo_vigia_conta_e_limpa_recusas() {
        assertEquals(
            WatchdogRecord(2, 1000, 0, ""),
            WatchdogRecord(1, 5, 3, "x").born(byWatchdog = true, nowMillis = 1000),
        )
    }

    @Test
    fun nascer_por_outro_caminho_nao_conta_mas_limpa_recusas() {
        assertEquals(WatchdogRecord(1, 5, 0, ""), WatchdogRecord(1, 5, 3, "x").born(byWatchdog = false, nowMillis = 1000))
    }

    @Test
    fun recusa_nao_conta_como_religamento() {
        // O motivo é texto do sistema: quebras de linha e espaços repetidos viram um espaço.
        assertEquals(WatchdogRecord(0, 0, 2, "b c"), WatchdogRecord().refused("a").refused(" b\n   c "))
    }

    @Test
    fun pedido_do_vigia_conta_mesmo_chegando_depois_de_um_pedido_vazio_do_android() {
        // Visto no S22: quando o Android tem um reinício do serviço pendente, ele
        // entrega primeiro o pedido vazio dele e só depois o pedido do vigia.
        val birth = WatchdogBirth()
        var record = WatchdogRecord(1, 5, 3, "x")
        record = birth.onStart(fromWatchdog = false, nowMillis = 1000)!!(record)
        assertEquals(WatchdogRecord(1, 5, 0, ""), record)
        record = birth.onStart(fromWatchdog = true, nowMillis = 2000)!!(record)
        assertEquals(WatchdogRecord(2, 2000, 0, ""), record)
        // Na mesma vida do serviço, mais nada mexe no registro.
        assertNull(birth.onStart(fromWatchdog = true, nowMillis = 3000))
        assertNull(birth.onStart(fromWatchdog = false, nowMillis = 3000))
    }

    @Test
    fun primeiro_pedido_do_vigia_conta_uma_vez_so() {
        val birth = WatchdogBirth()
        val record = birth.onStart(fromWatchdog = true, nowMillis = 1000)!!(WatchdogRecord(1, 5, 3, "x"))
        assertEquals(WatchdogRecord(2, 1000, 0, ""), record)
        // Nova tentativa do núcleo, a tela aparecendo: não contam.
        assertNull(birth.onStart(fromWatchdog = false, nowMillis = 2000))
        assertNull(birth.onStart(fromWatchdog = true, nowMillis = 2000))
    }

    @Test
    fun vida_sem_pedido_do_vigia_nao_conta_e_so_o_primeiro_pedido_limpa_recusas() {
        val birth = WatchdogBirth()
        val record = birth.onStart(fromWatchdog = false, nowMillis = 1000)!!(WatchdogRecord(1, 5, 3, "x"))
        assertEquals(WatchdogRecord(1, 5, 0, ""), record)
        assertNull(birth.onStart(fromWatchdog = false, nowMillis = 2000))
    }

    // Com tudo em ordem: fora da economia de bateria, alarme exato, toque há 30 s.
    private fun texto(record: WatchdogRecord) = watchdogText(true, true, 30_000, record, data)

    @Test
    fun texto_da_tela() {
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

    @Test
    fun texto_da_tela_sem_prova_de_alarme() {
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
}
