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

const val WATCHDOG_NO_EXEMPTION = "Vigia: sem a dispensa de bateria, o agente não volta sozinho se cair."

/** Sem toque do alarme por mais tempo que isto, a tela deixa de dizer "ativo". */
const val WATCHDOG_SILENCE_MS = 180_000L

/** O que o vigia já fez. Fica guardado no aparelho e sobrevive a reinícios. */
data class WatchdogRecord(
    /** Quantas vezes o serviço nasceu de um pedido do vigia. */
    val revivals: Int = 0,
    /** A hora do último religamento; 0 se nunca houve. */
    val lastRevivalMillis: Long = 0,
    /** Recusas seguidas do Android, desde a última vez que o serviço nasceu. */
    val refusals: Int = 0,
    val lastRefusal: String = "",
) {
    /**
     * O serviço nasceu. Só conta como religamento se o pedido veio do vigia;
     * por qualquer caminho, as recusas voltam a zero, porque o problema acabou.
     */
    fun born(byWatchdog: Boolean, nowMillis: Long): WatchdogRecord = copy(
        revivals = if (byWatchdog) revivals + 1 else revivals,
        lastRevivalMillis = if (byWatchdog) nowMillis else lastRevivalMillis,
        refusals = 0,
        lastRefusal = "",
    )

    /** O Android recusou o início pedido pelo vigia. Nunca conta como religamento. */
    fun refused(reason: String): WatchdogRecord = copy(
        refusals = refusals + 1,
        // O motivo é texto do sistema e pode vir com quebras de linha: vira uma linha só.
        lastRefusal = reason.trim().replace(Regex("\\s+"), " "),
    )
}

/**
 * Uma vida do serviço, do `onCreate` em diante: diz o que cada pedido de
 * início muda no registro do vigia.
 *
 * O primeiro pedido anota o nascimento (as recusas voltam a zero). O pedido
 * que traz a marca do vigia conta um religamento, uma vez só por vida, mesmo
 * que não seja o primeiro: quando o Android tem um reinício do serviço
 * pendente, ele entrega antes o pedido vazio dele, e só depois o do vigia.
 */
class WatchdogBirth {
    private var first = true
    private var counted = false

    /** A mudança que este pedido faz no registro; nulo se não muda nada. */
    fun onStart(fromWatchdog: Boolean, nowMillis: Long): ((WatchdogRecord) -> WatchdogRecord)? {
        val isFirst = first
        first = false
        val counts = fromWatchdog && !counted
        if (counts) counted = true
        return when {
            counts -> { record -> record.born(byWatchdog = true, nowMillis = nowMillis) }
            isFirst -> { record -> record.born(byWatchdog = false, nowMillis = nowMillis) }
            else -> null
        }
    }
}

/**
 * As duas linhas do vigia na tela: como ele está e o que já fez.
 *
 * Só diz "ativo" com prova de que o alarme está tocando. `exempt`: o app está
 * fora da economia de bateria. `armedExact`: o último alarme armado foi exato.
 * `tickAgeMillis`: há quanto tempo foi o último toque; nulo se nunca houve.
 * `date` escreve uma hora (em milissegundos) do jeito que a tela mostra.
 */
fun watchdogText(
    exempt: Boolean,
    armedExact: Boolean,
    tickAgeMillis: Long?,
    record: WatchdogRecord,
    date: (Long) -> String,
): String {
    val status = when {
        !exempt -> WATCHDOG_NO_EXEMPTION
        !armedExact -> "Vigia: sem alarme exato, o agente pode levar mais de 10 minutos para voltar se cair."
        record.refusals > 0 ->
            "Vigia: o Android recusou religar o agente ${times(record.refusals)}. Motivo: ${record.lastRefusal}"
        tickAgeMillis == null -> "Vigia: armado, à espera do primeiro sinal (até 2 minutos)."
        tickAgeMillis > WATCHDOG_SILENCE_MS -> "Vigia: sem sinal do alarme há mais de 3 minutos."
        else -> "Vigia: ativo"
    }
    val history = if (record.revivals == 0) {
        "O vigia ainda não precisou agir."
    } else {
        "O vigia religou o agente ${times(record.revivals)}. Última: ${date(record.lastRevivalMillis)}"
    }
    return "$status\n$history"
}

internal fun times(n: Int): String = if (n == 1) "1 vez" else "$n vezes"
