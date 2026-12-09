package com.remdesk.agent

// As regras do vigia, sem nada do Android, para poderem ser testadas no PC.

/** O que o vigia faz em um toque do alarme. */
enum class WatchdogAction { NOTHING, START_SERVICE, RETRY_CORE }

/**
 * Decide o que fazer em um toque.
 *
 * `serviceAlive`: o serviço existe neste processo (mesmo que ainda esteja
 * iniciando). `coreFailed`: o núcleo tentou iniciar e não conseguiu.
 */
fun watchdogAction(serviceAlive: Boolean, coreFailed: Boolean): WatchdogAction = when {
    !serviceAlive -> WatchdogAction.START_SERVICE
    coreFailed -> WatchdogAction.RETRY_CORE
    else -> WatchdogAction.NOTHING
}
