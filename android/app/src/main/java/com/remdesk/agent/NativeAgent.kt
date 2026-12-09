package com.remdesk.agent

/**
 * O núcleo do agente, escrito em Rust (`crates/remdesk-agent-jni`).
 *
 * As chamadas esperam pela rede e pelo fim do núcleo anterior: nunca fazê-las
 * na thread da tela.
 */
object NativeAgent {
    init {
        System.loadLibrary("remdesk_agent_jni")
    }

    /**
     * Inicia o núcleo com a configuração em JSON; se já havia um rodando, ele
     * é parado antes. Texto vazio significa sucesso; senão é a mensagem de
     * erro, e nada fica rodando.
     */
    @JvmStatic
    external fun start(configJson: String): String

    /** Para o núcleo e só volta com a porta liberada. */
    @JvmStatic
    external fun stop()

    /** O mesmo JSON de `GET /api/status`, ou texto vazio com o núcleo parado. */
    @JvmStatic
    external fun statusJson(): String

    /** Pede para ligar a máquina. Texto vazio significa que o pacote saiu. */
    @JvmStatic
    external fun wake(id: String): String
}
