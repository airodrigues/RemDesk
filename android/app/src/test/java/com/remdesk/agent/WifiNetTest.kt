package com.remdesk.agent

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test

class WifiNetTest {
    @Test
    fun difusao_de_24() = assertArrayEquals(
        byteArrayOf(192.toByte(), 168.toByte(), 31, 255.toByte()),
        broadcastOf(byteArrayOf(192.toByte(), 168.toByte(), 31, 50), 24),
    )

    @Test
    fun difusao_de_20() = assertArrayEquals(
        byteArrayOf(10, 0, 15, 255.toByte()),
        broadcastOf(byteArrayOf(10, 0, 5, 7), 20),
    )

    @Test
    fun difusao_de_32_e_o_proprio_endereco() = assertArrayEquals(
        byteArrayOf(10, 0, 5, 7),
        broadcastOf(byteArrayOf(10, 0, 5, 7), 32),
    )

    @Test
    fun difusao_de_0_e_a_geral() = assertArrayEquals(
        ByteArray(4) { 255.toByte() },
        broadcastOf(byteArrayOf(10, 0, 5, 7), 0),
    )

    @Test
    fun rede_wifi_em_texto() = assertEquals(
        WifiNet("192.0.2.7", "192.0.2.255"),
        wifiNetOf(byteArrayOf(192.toByte(), 0, 2, 7), 24),
    )

    @Test
    fun config_com_wifi_diz_por_onde_o_pacote_sai() = assertEquals(
        """{"port":8765,"bind_ip":"192.0.2.7","broadcast":"192.0.2.255","machines":[]}""",
        agentConfigJson(8765, WifiNet("192.0.2.7", "192.0.2.255"), "[]"),
    )

    /** Sem `bind_ip` o núcleo recusa os pedidos de ligar (ver `runner.rs`). */
    @Test
    fun config_sem_wifi_nao_tem_bind_ip() = assertEquals(
        """{"port":8765,"broadcast":"255.255.255.255","machines":[]}""",
        agentConfigJson(8765, null, "[]"),
    )
}
