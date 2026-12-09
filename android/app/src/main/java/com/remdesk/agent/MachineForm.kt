package com.remdesk.agent

import java.text.Normalizer
import java.util.Locale

/**
 * As regras do formulário de máquina.
 *
 * Elas não podem ser mais frouxas que as do núcleo (`config.rs`): uma
 * configuração que o núcleo recusa deixa o agente parado.
 */
object MachineForm {
    /** O resultado de conferir o formulário. */
    sealed interface Checked {
        /** Os três campos, já arrumados para guardar. */
        data class Ok(val name: String, val mac: String, val ip: String) : Checked

        /** O que mostrar a quem preencheu. */
        data class Error(val message: String) : Checked
    }

    private val macWithSeparators = Regex("[0-9A-Fa-f]{2}([:-])(?:[0-9A-Fa-f]{2}\\1){4}[0-9A-Fa-f]{2}")
    private val macPlain = Regex("[0-9A-Fa-f]{12}")

    /**
     * Aceita `AA:BB:CC:DD:EE:FF`, `AA-BB-CC-DD-EE-FF` e `AABBCCDDEEFF`, em
     * maiúsculas ou minúsculas e com espaços em volta. Devolve
     * `AA:BB:CC:DD:EE:FF`, ou nulo se não for um MAC.
     */
    fun normalizeMac(input: String): String? {
        val text = input.trim()
        if (!macWithSeparators.matches(text) && !macPlain.matches(text)) return null
        return text.filter { it != ':' && it != '-' }.uppercase(Locale.ROOT).chunked(2).joinToString(":")
    }

    /**
     * Quatro números de 0 a 255 separados por ponto, sem espaços e sem zero à
     * esquerda (o núcleo recusa `192.168.031.200`).
     */
    fun isValidIpv4(input: String): Boolean {
        val parts = input.split('.')
        return parts.size == 4 && parts.all { part ->
            part.length in 1..3 &&
                part.all { it in '0'..'9' } &&
                (part.length == 1 || part[0] != '0') &&
                part.toInt() <= 255
        }
    }

    /**
     * O identificador de uma máquina nova, feito do nome: minúsculas, sem
     * acentos, e `-` no lugar de tudo que não for letra ou número. Se já
     * existir, ganha `-2`, `-3`…
     */
    fun newId(name: String, existing: Set<String>): String {
        val base = Normalizer.normalize(name, Normalizer.Form.NFD)
            .replace(Regex("\\p{Mn}+"), "")
            .lowercase(Locale.ROOT)
            .replace(Regex("[^a-z0-9]+"), "-")
            .trim('-')
            .ifEmpty { "maquina" }
        if (base !in existing) return base
        var n = 2
        while ("$base-$n" in existing) n++
        return "$base-$n"
    }

    /** Confere os três campos como foram digitados; espaços em volta não contam. */
    fun check(name: String, mac: String, ip: String): Checked {
        val cleanName = name.trim()
        if (cleanName.isEmpty()) return Checked.Error("Informe um nome.")
        val cleanMac = normalizeMac(mac) ?: return Checked.Error("MAC inválido. Exemplo: AA:BB:CC:DD:EE:FF")
        val cleanIp = ip.trim()
        if (!isValidIpv4(cleanIp)) return Checked.Error("IP inválido. Exemplo: 192.168.0.10")
        return Checked.Ok(cleanName, cleanMac, cleanIp)
    }
}
