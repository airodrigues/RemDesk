package com.remdesk.agent

import org.junit.Assert.assertEquals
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
}
