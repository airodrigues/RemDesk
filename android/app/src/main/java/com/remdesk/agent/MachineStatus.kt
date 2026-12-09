package com.remdesk.agent

/**
 * O estado de cada máquina, por identificador, com os mesmos textos da
 * página. `statusJson` é o que `NativeAgent.statusJson()` devolve: o JSON de
 * `GET /api/status`, ou texto vazio com o núcleo parado (aí ninguém tem
 * estado).
 */
fun machineStateTexts(statusJson: String): Map<String, String> = try {
    val machines = (parseJson(statusJson) as Map<*, *>)["machines"] as List<*>
    machines.associate { machine ->
        machine as Map<*, *>
        machine["id"] as String to stateText(machine["state"] as String, machine["waking_elapsed_secs"] as? Long)
    }
} catch (_: Exception) {
    emptyMap()
}

private fun stateText(state: String, wakingSecs: Long?): String = when (state) {
    "off" -> "desligado"
    "waking" -> "ligando… ${wakingSecs ?: 0} s"
    "on" -> "ligado"
    "failed" -> "não ligou"
    else -> "verificando…"
}
