package com.remdesk.agent

/** IP do aparelho no Wi-Fi e o endereço de difusão dessa rede, em texto. */
data class WifiNet(val ip: String, val broadcast: String)

/**
 * O endereço de difusão da rede de `ipv4` (4 bytes): o próprio endereço com
 * todos os bits depois do prefixo ligados.
 */
fun broadcastOf(ipv4: ByteArray, prefixLength: Int): ByteArray {
    val address = ipv4.fold(0) { acc, byte -> (acc shl 8) or (byte.toInt() and 0xFF) }
    // Deslocar 32 bits não faz nada em um inteiro de 32: tratar à parte.
    val hostBits = if (prefixLength >= 32) 0 else (-1 ushr prefixLength)
    val broadcast = address or hostBits
    return ByteArray(4) { i -> (broadcast ushr (24 - 8 * i)).toByte() }
}

/** `a.b.c.d` */
private fun dotted(ipv4: ByteArray): String = ipv4.joinToString(".") { (it.toInt() and 0xFF).toString() }

fun wifiNetOf(ipv4: ByteArray, prefixLength: Int): WifiNet =
    WifiNet(dotted(ipv4), dotted(broadcastOf(ipv4, prefixLength)))

/**
 * A configuração que o serviço entrega ao núcleo (o JSON de `AgentConfig`).
 *
 * Com Wi-Fi, `bind_ip` diz por onde o pacote de ligar sai. Sem Wi-Fi o campo
 * não vai, e o núcleo recusa os pedidos de ligar com um erro legível em vez
 * de enviar por outra rede. `machinesJson` é a lista de máquinas, já em JSON.
 */
fun agentConfigJson(port: Int, wifi: WifiNet?, machinesJson: String): String {
    val network = if (wifi != null) {
        """"bind_ip":"${wifi.ip}","broadcast":"${wifi.broadcast}""""
    } else {
        """"broadcast":"255.255.255.255""""
    }
    return """{"port":$port,$network,"machines":$machinesJson}"""
}
