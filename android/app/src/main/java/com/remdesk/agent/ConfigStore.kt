package com.remdesk.agent

import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

/**
 * Uma máquina que o agente sabe ligar. `id` é o nome curto usado nos
 * endereços da página; `mac` já vem no formato `AA:BB:CC:DD:EE:FF`.
 */
data class Machine(val id: String, val name: String, val mac: String, val ip: String)

/** A lista no formato que o núcleo espera no campo `machines` da configuração. */
fun machinesJson(machines: List<Machine>): String = machines.joinToString(",", "[", "]") {
    """{"id":${jsonString(it.id)},"name":${jsonString(it.name)},"mac":${jsonString(it.mac)},"ip":${jsonString(it.ip)}}"""
}

/** Guarda a lista de máquinas no arquivo `machines.json`, dentro de `dir`. */
class ConfigStore(private val dir: File) {
    private val file = File(dir, "machines.json")

    /** Arquivo ausente ou ilegível devolve lista vazia. */
    fun load(): List<Machine> = try {
        val items = parseJson(file.readText(Charsets.UTF_8)) as List<*>
        items.map { item ->
            item as Map<*, *>
            Machine(item["id"] as String, item["name"] as String, item["mac"] as String, item["ip"] as String)
        }
    } catch (_: Exception) {
        emptyList()
    }

    /**
     * Grava em um arquivo ao lado e troca de uma vez: o serviço lê este
     * arquivo em outra thread e nunca pode encontrar uma lista pela metade.
     */
    fun save(machines: List<Machine>) {
        val draft = File(dir, "machines.json.tmp")
        draft.writeText(machinesJson(machines), Charsets.UTF_8)
        Files.move(
            draft.toPath(),
            file.toPath(),
            StandardCopyOption.REPLACE_EXISTING,
            StandardCopyOption.ATOMIC_MOVE,
        )
    }
}
