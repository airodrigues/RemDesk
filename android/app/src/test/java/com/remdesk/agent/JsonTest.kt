package com.remdesk.agent

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.fail
import org.junit.Test

class JsonTest {
    @Test
    fun le_objeto_com_lista_texto_numero_e_logicos() = assertEquals(
        mapOf(
            "a" to listOf(1L, -2L, 3.5),
            "b" to "texto",
            "c" to true,
            "d" to false,
            "e" to null,
            "f" to emptyMap<String, Any?>(),
            "g" to emptyList<Any?>(),
        ),
        parseJson(""" { "a" : [1, -2, 3.5], "b":"texto", "c":true,"d":false, "e":null, "f":{}, "g":[ ] } """),
    )

    @Test
    fun le_valores_soltos() {
        assertEquals("x", parseJson("\"x\""))
        assertEquals(12L, parseJson("12"))
        assertEquals(1500.0, parseJson("1.5e3"))
        assertEquals(true, parseJson("true"))
    }

    @Test
    fun le_nulo() {
        assertNull(parseJson("null"))
        assertEquals(listOf<Any?>(null), parseJson("[null]"))
    }

    @Test
    fun le_escapes_do_texto() = assertEquals(
        "aspas \" barra \\ outra / linha \n tab \t é \uD83D\uDE00 fim",
        parseJson(""""aspas \" barra \\ outra \/ linha \n tab \t \u00e9 \ud83d\ude00 fim""""),
    )

    @Test
    fun le_texto_com_acentos_sem_escape() = assertEquals("Escritório 😀", parseJson("\"Escritório 😀\""))

    @Test
    fun recusa_json_invalido() {
        val ruins = listOf(
            "", "   ", "{", "[1,", "[1 2]", "{\"a\"}", "{\"a\":}", "{a:1}", "\"sem fim", "\"\\x\"", "\"\\u12\"",
            "tru", "nulo", "1 2", "[1],", "{\"a\":1,}", "[1,]", "-", "lixo que não é JSON", "\"quebra\nde linha\"",
        )
        for (texto in ruins) {
            try {
                val valor = parseJson(texto)
                fail("aceitou <$texto> como $valor")
            } catch (_: IllegalArgumentException) {
                // esperado
            }
        }
    }

    @Test
    fun escreve_texto_com_escapes() = assertEquals(
        """"aspas \" barra \\ linha \n tab \t sino \u0007 é 😀"""",
        jsonString("aspas \" barra \\ linha \n tab \t sino \u0007 é 😀"),
    )

    @Test
    fun o_que_escreve_ele_le_de_volta() {
        val texto = "Meu \"PC\" \\ da\nsala\r\u0001 é 😀 </script>"
        assertEquals(texto, parseJson(jsonString(texto)))
    }
}
