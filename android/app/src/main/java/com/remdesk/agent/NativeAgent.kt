package com.remdesk.agent

/**
 * PROVISÓRIO (Tarefa 3): funções de teste do núcleo em Rust.
 * Substituído pela ponte definitiva na Tarefa 8.
 */
object NativeAgent {
    init {
        System.loadLibrary("remdesk_agent_jni")
    }

    /** Devolve onde está escutando, ou um texto que começa com "ERRO:". */
    @JvmStatic
    external fun spikeServe(port: Int): String

    /** Texto vazio significa sucesso; senão é a mensagem de erro. */
    @JvmStatic
    external fun spikeWake(mac: String, bindIp: String, broadcast: String): String

    /** Verdadeiro se a máquina respondeu ao ping. */
    @JvmStatic
    external fun spikePing(ip: String): Boolean
}
