package com.remdesk.agent

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MachineFormTest {
    @Test
    fun mac_aceita_tres_formatos() {
        for (s in listOf("aa:bb:cc:dd:ee:ff", "AA-BB-CC-DD-EE-FF", "aabbccddeeff", " AA:BB:CC:DD:EE:FF ")) {
            assertEquals("AA:BB:CC:DD:EE:FF", MachineForm.normalizeMac(s))
        }
    }

    @Test
    fun mac_recusa_invalidos() {
        val ruins = listOf(
            "", "AA:BB:CC:DD:EE", "GG:BB:CC:DD:EE:FF", "AA:BB-CC:DD:EE:FF", "AABBCCDDEEF",
            "AA:BB:CC:DD:EE:FF:00", "AA BB CC DD EE FF", "AA:BB:CC:DD:EE:F", "AABB.CCDD.EEFF", "ＡＡ:BB:CC:DD:EE:FF",
        )
        for (s in ruins) assertNull(s, MachineForm.normalizeMac(s))
    }

    @Test
    fun ipv4() {
        assertTrue(MachineForm.isValidIpv4("192.168.31.200"))
        assertTrue(MachineForm.isValidIpv4("0.0.0.0"))
        assertTrue(MachineForm.isValidIpv4("255.255.255.255"))
        for (s in listOf("", "192.168.31", "192.168.31.256", "a.b.c.d", "192.168.31.200 ", "::1")) {
            assertFalse(s, MachineForm.isValidIpv4(s))
        }
    }

    /** O núcleo recusa estes; se a tela aceitasse, o agente não iniciaria. */
    @Test
    fun ipv4_recusa_o_que_o_nucleo_recusa() {
        val ruins = listOf(
            "192.168.031.200", "01.2.3.4", "1.2.3.4.5", "1..2.3", "1.2.3.", ".1.2.3", "+1.2.3.4", "-1.2.3.4",
            " 1.2.3.4", "1.2.3.4\n", "1,2,3,4", "１.2.3.4", "1.2.3.1000", "0x10.2.3.4",
        )
        for (s in ruins) assertFalse(s, MachineForm.isValidIpv4(s))
    }

    @Test
    fun ids() {
        assertEquals("desktop", MachineForm.newId("Desktop", emptySet()))
        assertEquals("meu-pc-da-sala", MachineForm.newId("  Meu PC da Sala! ", emptySet()))
        assertEquals("escritorio", MachineForm.newId("Escritório", emptySet()))
        assertEquals("desktop-2", MachineForm.newId("Desktop", setOf("desktop")))
        assertEquals("desktop-3", MachineForm.newId("Desktop", setOf("desktop", "desktop-2")))
        assertEquals("maquina", MachineForm.newId("!!!", emptySet()))
    }

    /** O núcleo só aceita `a-z`, `0-9` e `-` no identificador. */
    @Test
    fun ids_so_tem_o_que_o_nucleo_aceita() {
        assertEquals("pc-2", MachineForm.newId("PC_2", emptySet()))
        assertEquals("maquina", MachineForm.newId("", emptySet()))
        assertEquals("maquina-2", MachineForm.newId("😀", setOf("maquina")))
        assertEquals("ca-pc", MachineForm.newId("ÇÃ ß PC", emptySet()))
        assertEquals("istambul", MachineForm.newId("ISTAMBUL", emptySet()))
        assertEquals("pc-2-2", MachineForm.newId("PC 2", setOf("pc-2")))
    }

    @Test
    fun formulario_certo_devolve_os_campos_arrumados() = assertEquals(
        MachineForm.Checked.Ok("Desktop da sala", "AA:BB:CC:DD:EE:FF", "192.0.2.10"),
        MachineForm.check("  Desktop da sala ", "aa-bb-cc-dd-ee-ff ", " 192.0.2.10 "),
    )

    @Test
    fun formulario_sem_nome() {
        val erro = MachineForm.Checked.Error("Informe um nome.")
        assertEquals(erro, MachineForm.check("", "AA:BB:CC:DD:EE:FF", "192.0.2.10"))
        assertEquals(erro, MachineForm.check("   ", "AA:BB:CC:DD:EE:FF", "192.0.2.10"))
    }

    @Test
    fun formulario_com_mac_errado() = assertEquals(
        MachineForm.Checked.Error("MAC inválido. Exemplo: AA:BB:CC:DD:EE:FF"),
        MachineForm.check("Desktop", "AA:BB:CC:DD:EE", "192.0.2.10"),
    )

    @Test
    fun formulario_com_ip_errado() = assertEquals(
        MachineForm.Checked.Error("IP inválido. Exemplo: 192.168.0.10"),
        MachineForm.check("Desktop", "AA:BB:CC:DD:EE:FF", "192.0.2"),
    )

    private fun pastaTemporaria(): File = Files.createTempDirectory("remdesk-teste").toFile()

    private val lista = listOf(
        Machine("desktop", "Desktop", "AA:BB:CC:DD:EE:FF", "192.0.2.10"),
        Machine("meu-pc-2", "Meu \"PC\" \\ da sala\nde cima — é 😀", "00:11:22:33:44:55", "192.0.2.11"),
    )

    @Test
    fun store_ida_e_volta_e_arquivo_ruim() {
        val pasta = pastaTemporaria()
        try {
            val store = ConfigStore(pasta)
            assertEquals(emptyList<Machine>(), store.load())
            store.save(lista)
            assertEquals(lista, store.load())
            assertEquals(lista, ConfigStore(pasta).load())
            File(pasta, "machines.json").writeText("lixo que não é JSON")
            assertEquals(emptyList<Machine>(), store.load())
        } finally {
            pasta.deleteRecursively()
        }
    }

    @Test
    fun store_grava_por_cima_e_nao_deixa_resto() {
        val pasta = pastaTemporaria()
        try {
            val store = ConfigStore(pasta)
            store.save(lista)
            store.save(lista.take(1))
            assertEquals(lista.take(1), store.load())
            store.save(emptyList())
            assertEquals(emptyList<Machine>(), store.load())
            assertEquals(listOf("machines.json"), pasta.list()!!.toList())
        } finally {
            pasta.deleteRecursively()
        }
    }

    /** JSON válido, mas que não é uma lista de máquinas: conta como ilegível. */
    @Test
    fun store_com_json_de_outro_formato_devolve_vazio() {
        val pasta = pastaTemporaria()
        try {
            val store = ConfigStore(pasta)
            val ruins = listOf(
                "{}", "[1]", "null", """[{"id":"pc","name":"PC","mac":"AA:BB:CC:DD:EE:FF"}]""",
                """[{"id":"pc","name":"PC","mac":"AA:BB:CC:DD:EE:FF","ip":7}]""",
            )
            for (texto in ruins) {
                File(pasta, "machines.json").writeText(texto)
                assertEquals(texto, emptyList<Machine>(), store.load())
            }
        } finally {
            pasta.deleteRecursively()
        }
    }

    /** É este texto que vai para o núcleo, no campo `machines` da configuração. */
    @Test
    fun lista_em_json() {
        assertEquals("[]", machinesJson(emptyList()))
        assertEquals(
            """[{"id":"desktop","name":"Meu \"PC\"","mac":"AA:BB:CC:DD:EE:FF","ip":"192.0.2.10"},""" +
                """{"id":"b","name":"B","mac":"00:11:22:33:44:55","ip":"192.0.2.11"}]""",
            machinesJson(
                listOf(
                    Machine("desktop", "Meu \"PC\"", "AA:BB:CC:DD:EE:FF", "192.0.2.10"),
                    Machine("b", "B", "00:11:22:33:44:55", "192.0.2.11"),
                ),
            ),
        )
    }
}
