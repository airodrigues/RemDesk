package com.remdesk.agent

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import java.net.Inet4Address
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

/**
 * Mantém o agente no ar: carrega o núcleo em Rust, acompanha o Wi-Fi e mostra
 * a notificação permanente que o Android exige de um serviço que não pode ser
 * encerrado.
 */
class AgentService : Service() {
    /** O que a tela e a notificação mostram sobre o serviço. */
    sealed interface State {
        /** O serviço não foi iniciado. */
        data object Stopped : State

        data object Starting : State

        /** O núcleo está servindo. `wifi` diz se há por onde enviar o pacote de ligar. */
        data class Active(val wifi: Boolean) : State

        /** O núcleo não iniciou; `error` é o motivo. */
        data class Failed(val error: String) : State

        fun label(): String = when (this) {
            Stopped -> "Parado"
            Starting -> "Iniciando…"
            is Active -> if (wifi) "Ativo na porta $PORT" else "Ativo na porta $PORT\n$NO_WIFI"
            is Failed -> "Parado: $error"
        }
    }

    companion object {
        const val PORT = 8765
        private const val NO_WIFI = "Sem Wi-Fi: não dá para ligar máquinas agora."
        private const val CHANNEL = "agente"
        private const val TAG = "RemDesk"
        private const val NOTIFICATION_ID = 1

        /** Estado atual, para a tela ler. Fica com o último erro de início. */
        @Volatile
        var state: State = State.Stopped
            private set
    }

    /**
     * A única thread que mexe no núcleo. Iniciar e parar esperam pela rede,
     * então não podem rodar na thread da tela; e, um de cada vez, um reinício
     * nunca encontra a própria porta ainda ocupada.
     */
    private val worker = Executors.newSingleThreadExecutor()

    // Os três campos abaixo só são usados na thread `worker`.

    /** As redes Wi-Fi do aparelho e os endereços de cada uma. */
    private val wifiLinks = LinkedHashMap<Network, LinkProperties>()

    /** Verdadeiro enquanto `wifiLinks` só tem a foto tirada ao iniciar. */
    private var onlySnapshot = true

    /** A configuração com que o núcleo está rodando; nulo se ele não está. */
    private var applied: String? = null

    /** A lista de máquinas que a tela guarda. Lida na thread `worker`. */
    private lateinit var store: ConfigStore

    /** Diz o que cada pedido de início desta vida do serviço muda no registro do vigia. */
    private var birth = WatchdogBirth()

    private lateinit var connectivity: ConnectivityManager
    private var wifiLock: WifiManager.WifiLock? = null
    private var cpuLock: PowerManager.WakeLock? = null

    private val wifiCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onLinkPropertiesChanged(network: Network, link: LinkProperties) = onWorker {
            forgetSnapshot()
            wifiLinks[network] = link
            apply()
        }

        override fun onLost(network: Network) = onWorker {
            forgetSnapshot()
            wifiLinks.remove(network)
            apply()
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        birth = WatchdogBirth()
        state = State.Starting
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "Agente", NotificationManager.IMPORTANCE_LOW),
        )
        showInForeground()
        val exact = WatchdogReceiver.arm(this)
        Log.i(TAG, "vigia armado; alarme exato: ${if (exact) "sim" else "não"}")

        store = ConfigStore(filesDir)
        connectivity = getSystemService(ConnectivityManager::class.java)
        keepCpuAwake()
        keepWifiAwake()
        // A foto entra na fila antes do registro: os avisos chegam depois dela.
        onWorker { snapshotWifi() }
        connectivity.registerNetworkCallback(
            NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI).build(),
            wifiCallback,
        )
    }

    /**
     * Chamado a cada pedido de início (a tela aparecendo, a lista de máquinas
     * mudando, o aparelho ligando, o Android recriando o serviço). Inicia o
     * núcleo se ele não está rodando, o que é também o jeito de tentar de
     * novo depois de um erro, e o reinicia se a lista de máquinas mudou.
     */
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        countBirth(intent)
        // De novo a cada pedido: o aviso de falta da dispensa de bateria some
        // logo depois de o dono concedê-la e voltar para a tela do app.
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification())
        onWorker { apply() }
        return START_STICKY
    }

    /**
     * Anota no registro do vigia o que este pedido de início muda. Só o pedido
     * marcado pelo vigia conta como religamento, uma vez por vida do serviço;
     * nova tentativa do núcleo e a tela aparecendo não mexem em nada. Quando o
     * Android recria o serviço por conta própria, o pedido vem vazio: não é do
     * vigia, e sozinho não conta.
     */
    private fun countBirth(intent: Intent?) {
        val byWatchdog = intent?.getBooleanExtra(WatchdogReceiver.EXTRA_FROM_WATCHDOG, false) == true
        // Vem sozinho quando o Android recria o serviço por conta própria, e antes
        // do pedido do vigia quando o Android tinha um reinício do serviço pendente.
        if (intent == null) Log.i(TAG, "pedido de início vazio, do próprio Android")
        val change = birth.onStart(byWatchdog, System.currentTimeMillis()) ?: return
        try {
            val record = WatchdogStore(this).update(change)
            if (byWatchdog) Log.i(TAG, "serviço nasceu por pedido do vigia; religamentos: ${record.revivals}")
        } catch (e: RuntimeException) {
            Log.w(TAG, "vigia: não foi possível guardar o registro: ${e.message ?: e}")
        }
    }

    override fun onDestroy() {
        connectivity.unregisterNetworkCallback(wifiCallback)
        wifiLock?.release()
        cpuLock?.release()
        onWorker {
            NativeAgent.stop()
            applied = null
        }
        worker.shutdown()
        state = State.Stopped
        super.onDestroy()
    }

    private fun onWorker(task: () -> Unit) {
        try {
            worker.execute(task)
        } catch (_: RejectedExecutionException) {
            // O serviço já foi encerrado; um aviso atrasado não importa mais.
        }
    }

    /**
     * Impede o aparelho de suspender o processador com a tela apagada.
     *
     * Medido no S22: sem isto ele suspende mesmo na tomada (a carga fica
     * limitada a 80%, então o carregador não o mantém acordado). Suspenso, o
     * núcleo para de sondar as máquinas, e o relógio que conta o "ligando…"
     * e o tempo no ar fica parado junto. O aparelho vive na tomada: o gasto
     * de energia não importa.
     */
    private fun keepCpuAwake() {
        cpuLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "remdesk:agente")
            .apply {
                setReferenceCounted(false)
                acquire()
            }
    }

    /**
     * Pede ao Android para não pôr o Wi-Fi em economia de energia.
     *
     * No Android 14 em diante este pedido só vale com a tela acesa e o app
     * à vista, ou seja, quase nunca neste aparelho. Fica porque é o que a
     * plataforma oferece e porque vale nas versões anteriores. Medido no S22
     * com a tela apagada: mesmo sem ele, o agente responde em menos de 1 s.
     */
    private fun keepWifiAwake() {
        @Suppress("DEPRECATION")
        val mode = WifiManager.WIFI_MODE_FULL_HIGH_PERF
        wifiLock = applicationContext.getSystemService(WifiManager::class.java)
            .createWifiLock(mode, "remdesk:agente")
            .apply {
                setReferenceCounted(false)
                acquire()
            }
    }

    /**
     * Anota as redes Wi-Fi que já existem. Sem isto, um aparelho que inicia
     * já no Wi-Fi subiria o núcleo "sem Wi-Fi" e o reiniciaria um instante
     * depois, quando chegasse o primeiro aviso.
     *
     * Procura entre todas as redes, e não na "rede ativa", que com o
     * Tailscale ligado é a VPN.
     */
    private fun snapshotWifi() {
        @Suppress("DEPRECATION")
        val networks = connectivity.allNetworks
        for (network in networks) {
            val capabilities = connectivity.getNetworkCapabilities(network) ?: continue
            if (!capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) continue
            if (capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) continue
            wifiLinks[network] = connectivity.getLinkProperties(network) ?: continue
        }
    }

    /** Do primeiro aviso em diante valem só os avisos: eles dizem quando uma rede some. */
    private fun forgetSnapshot() {
        if (!onlySnapshot) return
        onlySnapshot = false
        wifiLinks.clear()
    }

    /** O IPv4 do aparelho no Wi-Fi e a difusão dessa rede, se houver Wi-Fi. */
    private fun currentWifi(): WifiNet? {
        for (link in wifiLinks.values) {
            for (address in link.linkAddresses) {
                val ip = address.address as? Inet4Address ?: continue
                return wifiNetOf(ip.address, address.prefixLength)
            }
        }
        return null
    }

    /**
     * Põe o núcleo para rodar com a rede e a lista de máquinas de agora.
     *
     * O Android avisa várias vezes ao conectar e em mudanças que não importam;
     * se a configuração resultante é a mesma que já está rodando, não faz
     * nada. Reiniciar à toa derrubaria um "ligando" em curso.
     */
    private fun apply() {
        val wifi = currentWifi()
        val machines = store.load()
        val config = agentConfigJson(PORT, wifi, machinesJson(machines))
        if (config == applied) return
        val error = try {
            NativeAgent.start(config)
        } catch (e: Throwable) {
            e.toString()
        }
        if (error.isEmpty()) {
            Log.i(TAG, "núcleo iniciado; Wi-Fi: ${wifi ?: "não há"}; máquinas: ${machines.size}")
            applied = config
            state = State.Active(wifi != null)
        } else {
            // Nada ficou rodando: o próximo aviso ou pedido de início tenta de novo.
            Log.w(TAG, "núcleo não iniciou: $error")
            applied = null
            state = State.Failed(error)
        }
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification())
    }

    private fun showInForeground() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(
                NOTIFICATION_ID,
                notification(),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification())
        }
    }

    private fun notification(): Notification {
        val current = state
        val title = when (current) {
            is State.Active -> "RemDesk ativo na porta $PORT"
            is State.Failed -> "RemDesk parado: ${current.error}"
            else -> "RemDesk iniciando…"
        }
        val about = when (current) {
            is State.Active -> if (current.wifi) null else NO_WIFI
            // O erro pode ser comprido: expandindo a notificação ele aparece inteiro.
            is State.Failed -> current.error
            else -> null
        }
        // Sem a dispensa de bateria o vigia não funciona: o aviso vai em uma linha a mais.
        val warning = if (WatchdogReceiver.isExempt(this)) null else WATCHDOG_NO_EXEMPTION
        val detail = listOfNotNull(about, warning).joinToString("\n").ifEmpty { null }
        val openApp = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_remdesk)
            .setContentTitle(title)
            .setContentText(detail)
            .setStyle(detail?.let { Notification.BigTextStyle().bigText(it) })
            .setContentIntent(openApp)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .build()
    }
}
