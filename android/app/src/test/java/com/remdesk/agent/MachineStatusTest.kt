package com.remdesk.agent

import org.junit.Assert.assertEquals
import org.junit.Test

class MachineStatusTest {
    private fun maquina(id: String, estado: String, ligandoHa: String = "null") =
        """{"id":"$id","name":"PC","ip":"192.0.2.10","state":"$estado","waking_elapsed_secs":$ligandoHa,"last_wake":null}"""

    private fun resposta(vararg maquinas: String) =
        """{"agent":{"version":"0.1.0","uptime_secs":12},"machines":[${maquinas.joinToString(",")}]}"""

    /** Os mesmos textos da página. */
    @Test
    fun um_texto_por_estado() = assertEquals(
        mapOf(
            "a" to "verificando…",
            "b" to "desligado",
            "c" to "ligando… 7 s",
            "d" to "ligado",
            "e" to "não ligou",
        ),
        machineStateTexts(
            resposta(
                maquina("a", "unknown"),
                maquina("b", "off"),
                maquina("c", "waking", "7"),
                maquina("d", "on"),
                maquina("e", "failed"),
            ),
        ),
    )

    @Test
    fun ultimo_comando_nao_atrapalha() = assertEquals(
        mapOf("pc" to "ligado"),
        machineStateTexts(
            """{"agent":{"version":"0.1.0","uptime_secs":12},"machines":[{"id":"pc","name":"PC","ip":"192.0.2.10",""" +
                """"state":"on","waking_elapsed_secs":null,"last_wake":{"at_unix":1000,"result":{"kind":"answered","after_secs":38}}}]}""",
        ),
    )

    @Test
    fun estado_que_a_tela_nao_conhece_vira_verificando() =
        assertEquals(mapOf("pc" to "verificando…"), machineStateTexts(resposta(maquina("pc", "novo"))))

    @Test
    fun ligando_sem_contagem_comeca_do_zero() =
        assertEquals(mapOf("pc" to "ligando… 0 s"), machineStateTexts(resposta(maquina("pc", "waking"))))

    /** Com o núcleo parado, `NativeAgent.statusJson()` devolve texto vazio. */
    @Test
    fun nucleo_parado_ou_resposta_estranha_nao_tem_estado() {
        for (texto in listOf("", "lixo", "[]", "{}", """{"machines":7}""", """{"machines":[{"id":"pc"}]}""")) {
            assertEquals(texto, emptyMap<String, String>(), machineStateTexts(texto))
        }
    }
}
