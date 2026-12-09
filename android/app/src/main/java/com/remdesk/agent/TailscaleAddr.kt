package com.remdesk.agent

import java.net.Inet4Address
import java.net.NetworkInterface

/** O endereço deste aparelho na rede do Tailscale. */
object TailscaleAddr {
    /** `100.64.0.0/10`: a faixa de IPv4 que o Tailscale distribui. */
    fun isTailscaleV4(addr: ByteArray): Boolean =
        addr.size == 4 && addr[0].toInt() == 100 && (addr[1].toInt() and 0xC0) == 64

    /** O IPv4 do aparelho no Tailscale, ou nulo se o Tailscale está desconectado. */
    fun find(): String? = try {
        NetworkInterface.getNetworkInterfaces()?.asSequence().orEmpty()
            .flatMap { it.inetAddresses.asSequence() }
            .firstOrNull { it is Inet4Address && isTailscaleV4(it.address) }
            ?.hostAddress
    } catch (_: Exception) {
        null
    }
}
