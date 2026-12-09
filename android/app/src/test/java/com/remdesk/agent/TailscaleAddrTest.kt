package com.remdesk.agent

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TailscaleAddrTest {
    @Test
    fun faixa() {
        assertTrue(TailscaleAddr.isTailscaleV4(byteArrayOf(100, 64, 0, 1)))
        assertTrue(TailscaleAddr.isTailscaleV4(byteArrayOf(100, 127, 255.toByte(), 254.toByte())))
        assertFalse(TailscaleAddr.isTailscaleV4(byteArrayOf(100, 128.toByte(), 0, 1)))
        assertFalse(TailscaleAddr.isTailscaleV4(byteArrayOf(192.toByte(), 168.toByte(), 31, 5)))
    }

    @Test
    fun fora_da_faixa_por_pouco() {
        assertFalse(TailscaleAddr.isTailscaleV4(byteArrayOf(100, 63, 255.toByte(), 255.toByte())))
        assertFalse(TailscaleAddr.isTailscaleV4(byteArrayOf(101, 64, 0, 1)))
    }

    /** Um endereço IPv6 tem 16 bytes; não pode ser confundido. */
    @Test
    fun so_vale_para_quatro_bytes() {
        assertFalse(TailscaleAddr.isTailscaleV4(ByteArray(16).also { it[0] = 100; it[1] = 64 }))
        assertFalse(TailscaleAddr.isTailscaleV4(byteArrayOf(100, 64, 0)))
        assertFalse(TailscaleAddr.isTailscaleV4(ByteArray(0)))
    }
}
