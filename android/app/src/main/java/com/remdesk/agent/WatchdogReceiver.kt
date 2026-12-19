package com.remdesk.agent

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log

/**
 * O vigia: um alarme de 1 minuto que o Android guarda fora do app. Se o
 * processo do app morre, o alarme toca do mesmo jeito (o Android cria um
 * processo novo só para entregar o toque) e o vigia pede o início do serviço.
 *
 * Roda na thread principal: nunca chama o `NativeAgent`, que espera pela rede.
 */
class WatchdogReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // Primeiro o próximo alarme: a corrente não quebra se o resto falhar.
        arm(context)
        val store = WatchdogStore(context)
        // A hora do toque é a prova, para a tela, de que o alarme está tocando.
        store.tick(System.currentTimeMillis())
        if (Log.isLoggable(TAG, Log.DEBUG)) Log.d(TAG, "vigia: toque")

        val state = AgentService.state
        val action = watchdogAction(
            serviceAlive = state != AgentService.State.Stopped,
            coreFailed = state is AgentService.State.Failed,
        )
        when (action) {
            WatchdogAction.START_SERVICE -> {
                Log.i(TAG, "vigia: serviço parado; pedindo o início")
                try {
                    context.startForegroundService(
                        Intent(context, AgentService::class.java).putExtra(EXTRA_FROM_WATCHDOG, true),
                    )
                } catch (e: RuntimeException) {
                    // O Android pode recusar um início vindo do segundo plano. Sem travar,
                    // e sem contar como religamento: a recusa fica guardada à parte.
                    val refused = store.update { it.refused(e.message ?: e.toString()) }
                    Log.w(TAG, "vigia: o Android recusou o início: ${refused.lastRefusal}")
                }
            }
            WatchdogAction.RETRY_CORE -> {
                Log.i(TAG, "vigia: núcleo parado por erro; tentando de novo")
                try {
                    // Cai no `onStartCommand` do serviço vivo, que tenta pela thread de trabalho.
                    context.startService(Intent(context, AgentService::class.java))
                } catch (e: RuntimeException) {
                    Log.w(TAG, "vigia: o Android recusou a nova tentativa: ${e.message ?: e}")
                }
            }
            WatchdogAction.NOTHING -> Unit
        }

        try {
            checkWifi(context, store)
        } catch (e: RuntimeException) {
            Log.w(TAG, "vigia: não foi possível conferir o Wi-Fi: ${e.message ?: e}")
        }
    }

    /**
     * Se o Wi-Fi sumiu e não volta, acende a tela por alguns segundos: com a
     * tela acesa o Android procura a rede ele mesmo (ver `WifiWake.kt`).
     * Lê o Wi-Fi direto do Android, sem depender do serviço do agente.
     */
    private fun checkWifi(context: Context, store: WatchdogStore) {
        val power = context.getSystemService(PowerManager::class.java)
        val now = System.currentTimeMillis()
        val step = wifiWakeStep(
            store.loadWifiWake(),
            wifiEnabled = context.getSystemService(WifiManager::class.java).isWifiEnabled,
            wifiConnected = hasWifi(context),
            screenOn = power.isInteractive,
            nowMillis = now,
        )
        store.saveWifiWake(step.state)
        if (!step.wake) return
        val minutes = (now - step.state.lostSinceMillis) / 60_000
        Log.i(TAG, "vigia: sem Wi-Fi há $minutes min; acendendo a tela")
        // Só acende com a permissão TURN_SCREEN_ON, concedida pelo adb.
        @Suppress("DEPRECATION")
        power.newWakeLock(PowerManager.SCREEN_DIM_WAKE_LOCK or PowerManager.ACQUIRE_CAUSES_WAKEUP, "remdesk:sem-wifi")
            .acquire(WIFI_WAKE_HOLD_MS)
    }

    /** Há uma rede Wi-Fi que não é a VPN? O mesmo critério de `AgentService.snapshotWifi`. */
    private fun hasWifi(context: Context): Boolean {
        val connectivity = context.getSystemService(ConnectivityManager::class.java)
        @Suppress("DEPRECATION")
        return connectivity.allNetworks.any { network ->
            val capabilities = connectivity.getNetworkCapabilities(network) ?: return@any false
            capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
                !capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN)
        }
    }

    companion object {
        const val INTERVAL_MS = 60_000L

        /** Marca, no pedido de início, que ele veio do vigia. */
        const val EXTRA_FROM_WATCHDOG = "do_vigia"

        private const val TAG = "RemDesk"

        /**
         * Arma o próximo toque, daqui a 1 minuto, no lugar do que estiver
         * armado (é sempre o mesmo alarme). Devolve se o alarme é exato.
         *
         * O alarme exato só é permitido com o app fora da economia de bateria.
         * Sem isso fica um alarme folgado, que o Android pode atrasar 10
         * minutos ou mais. Nunca lança.
         */
        fun arm(context: Context): Boolean {
            val exact = setAlarm(context)
            try {
                WatchdogStore(context).armed(exact)
            } catch (e: RuntimeException) {
                Log.w(TAG, "vigia: não foi possível guardar o estado do alarme: ${e.message ?: e}")
            }
            return exact
        }

        private fun setAlarm(context: Context): Boolean {
            return try {
                val alarms = context.getSystemService(AlarmManager::class.java)
                val tick = PendingIntent.getBroadcast(
                    context,
                    0,
                    Intent(context, WatchdogReceiver::class.java),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
                val at = SystemClock.elapsedRealtime() + INTERVAL_MS
                val exactAllowed = Build.VERSION.SDK_INT < Build.VERSION_CODES.S || alarms.canScheduleExactAlarms()
                if (exactAllowed) {
                    try {
                        alarms.setExactAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, at, tick)
                        return true
                    } catch (_: SecurityException) {
                        // A permissão caiu entre a pergunta e o pedido: segue com o folgado.
                    }
                }
                alarms.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, at, tick)
                false
            } catch (e: RuntimeException) {
                Log.w(TAG, "vigia: não foi possível armar o alarme: ${e.message ?: e}")
                false
            }
        }

        /** O app está fora da economia de bateria? Sem isso o vigia não cumpre o prazo. */
        fun isExempt(context: Context): Boolean =
            context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName)
    }
}
