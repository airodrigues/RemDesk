package com.remdesk.agent

/**
 * Leitor e escritor mínimos de JSON, em Kotlin puro.
 *
 * A biblioteca de JSON do Android (`org.json`) não funciona nos testes que
 * rodam no PC; com este arquivo, o código que os testes exercitam é o mesmo
 * que roda no aparelho. Só é usado para ler o que o próprio RemDesk escreveu:
 * a lista de máquinas e a resposta do núcleo.
 */

/**
 * Lê um texto JSON inteiro. Objeto vira `Map<String, Any?>`, lista vira
 * `List<Any?>`, texto vira `String`, número inteiro vira `Long`, número com
 * casas vira `Double`, e há ainda `Boolean` e `null`.
 *
 * Lança `IllegalArgumentException` se o texto não for JSON válido.
 */
fun parseJson(text: String): Any? {
    val reader = JsonReader(text)
    val value = reader.value(0)
    reader.skipSpaces()
    if (!reader.atEnd()) reader.fail("sobrou texto")
    return value
}

/** O texto entre aspas, com os escapes do JSON. */
fun jsonString(text: String): String {
    val out = StringBuilder(text.length + 2).append('"')
    for (c in text) {
        when {
            c == '"' -> out.append("\\\"")
            c == '\\' -> out.append("\\\\")
            c == '\n' -> out.append("\\n")
            c == '\r' -> out.append("\\r")
            c == '\t' -> out.append("\\t")
            c < ' ' -> out.append("\\u").append(c.code.toString(16).padStart(4, '0'))
            else -> out.append(c)
        }
    }
    return out.append('"').toString()
}

private class JsonReader(private val text: String) {
    private var at = 0

    fun atEnd() = at >= text.length

    fun fail(why: String): Nothing = throw IllegalArgumentException("JSON inválido na posição $at: $why")

    fun skipSpaces() {
        while (at < text.length && (text[at] == ' ' || text[at] == '\n' || text[at] == '\r' || text[at] == '\t')) at++
    }

    /** `depth` limita o aninhamento, para um arquivo estragado não estourar a pilha. */
    fun value(depth: Int): Any? {
        if (depth > MAX_DEPTH) fail("aninhado demais")
        skipSpaces()
        if (atEnd()) fail("acabou antes da hora")
        return when (val c = text[at]) {
            '{' -> obj(depth)
            '[' -> list(depth)
            '"' -> string()
            't' -> word("true", true)
            'f' -> word("false", false)
            'n' -> word("null", null)
            else -> if (c == '-' || c in '0'..'9') number() else fail("caractere inesperado")
        }
    }

    private fun obj(depth: Int): Map<String, Any?> {
        at++
        val map = LinkedHashMap<String, Any?>()
        skipSpaces()
        if (take('}')) return map
        while (true) {
            skipSpaces()
            if (atEnd() || text[at] != '"') fail("esperava o nome de um campo")
            val key = string()
            skipSpaces()
            if (!take(':')) fail("esperava ':'")
            map[key] = value(depth + 1)
            skipSpaces()
            if (take('}')) return map
            if (!take(',')) fail("esperava ',' ou '}'")
        }
    }

    private fun list(depth: Int): List<Any?> {
        at++
        val list = ArrayList<Any?>()
        skipSpaces()
        if (take(']')) return list
        while (true) {
            list.add(value(depth + 1))
            skipSpaces()
            if (take(']')) return list
            if (!take(',')) fail("esperava ',' ou ']'")
        }
    }

    private fun take(c: Char): Boolean {
        if (at < text.length && text[at] == c) {
            at++
            return true
        }
        return false
    }

    private fun word(word: String, value: Any?): Any? {
        if (!text.startsWith(word, at)) fail("palavra desconhecida")
        at += word.length
        return value
    }

    private fun number(): Any {
        val start = at
        if (text[at] == '-') at++
        while (at < text.length && (text[at] in '0'..'9' || text[at] in ".eE+-")) at++
        val literal = text.substring(start, at)
        return literal.toLongOrNull() ?: literal.toDoubleOrNull() ?: fail("número inválido")
    }

    private fun string(): String {
        at++
        val out = StringBuilder()
        while (true) {
            if (atEnd()) fail("texto sem fim")
            val c = text[at++]
            when {
                c == '"' -> return out.toString()
                c == '\\' -> out.append(escape())
                c < ' ' -> fail("caractere de controle dentro do texto")
                else -> out.append(c)
            }
        }
    }

    private fun escape(): Char {
        if (atEnd()) fail("texto sem fim")
        return when (text[at++]) {
            '"' -> '"'
            '\\' -> '\\'
            '/' -> '/'
            'b' -> '\b'
            'f' -> '\u000C'
            'n' -> '\n'
            'r' -> '\r'
            't' -> '\t'
            'u' -> {
                if (at + 4 > text.length) fail("escape \\u incompleto")
                val hex = text.substring(at, at + 4)
                if (!hex.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }) fail("escape \\u inválido")
                at += 4
                hex.toInt(16).toChar()
            }
            else -> fail("escape desconhecido")
        }
    }

    private companion object {
        const val MAX_DEPTH = 32
    }
}
