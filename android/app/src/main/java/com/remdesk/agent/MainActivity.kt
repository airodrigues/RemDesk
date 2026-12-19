package com.remdesk.agent

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.app.Dialog
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.DialogInterface
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.view.View
import android.view.WindowInsetsController
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import java.time.Instant
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

/**
 * A tela única do app: o estado do serviço, o endereço da página e a lista de
 * máquinas, que só é editada aqui (a página não mexe nela).
 */
class MainActivity : Activity() {
    /** As partes de uma linha da lista que mudam depois de montada. */
    private class Row(val state: TextView, val note: TextView) {
        /** A cor de texto comum, para voltar a ela depois de mostrar um erro. */
        val plainColor = note.currentTextColor
    }

    /** O resultado do último "Testar ligar" de uma máquina. */
    private class Note(val text: String, val isError: Boolean)

    private lateinit var store: ConfigStore
    private lateinit var watchdogStore: WatchdogStore
    private lateinit var status: TextView
    private lateinit var watchdog: TextView
    private lateinit var start: Button
    private lateinit var battery: View
    private lateinit var address: TextView
    private lateinit var copy: Button
    private lateinit var empty: View
    private lateinit var list: LinearLayout

    /** A lista como está guardada no aparelho. */
    private var machines: List<Machine> = emptyList()
    private val rows = HashMap<String, Row>()
    private val notes = HashMap<String, Note>()
    private var dialog: Dialog? = null

    private val handler = Handler(Looper.getMainLooper())

    /**
     * As chamadas ao núcleo (`NativeAgent`) esperam pela rede e por um
     * reinício em curso: nunca rodam na thread da tela, só aqui.
     */
    private val background = Executors.newSingleThreadExecutor()

    /** Muda toda vez que a tela aparece ou some; uma resposta de outra vez é descartada. */
    private var round = 0

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)
        // O fundo é claro: sem isto o relógio e os ícones do alto da tela ficam brancos sobre branco.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
            window.insetsController?.setSystemBarsAppearance(light, light)
        }
        status = findViewById(R.id.status)
        watchdog = findViewById(R.id.watchdog)
        start = findViewById(R.id.start)
        battery = findViewById(R.id.battery)
        address = findViewById(R.id.address)
        copy = findViewById(R.id.copy)
        empty = findViewById(R.id.empty)
        list = findViewById(R.id.machines)

        start.setOnClickListener { startService() }
        findViewById<Button>(R.id.battery_ask).setOnClickListener { askForBattery() }
        copy.setOnClickListener { copyAddress() }
        findViewById<Button>(R.id.add).setOnClickListener { editMachine(null) }

        // O arquivo é minúsculo: ler aqui mesmo garante que nenhum toque
        // chega antes de a lista estar na tela.
        store = ConfigStore(filesDir)
        watchdogStore = WatchdogStore(this)
        machines = store.load()
        showMachines()

        // Só na primeira vez, não quando o Android remonta a tela (ao girar).
        if (savedInstanceState == null) askOnFirstOpen()
    }

    override fun onResume() {
        super.onResume()
        // Arma o vigia (depois de um "forçar parada" ou de o dono conceder a
        // dispensa de bateria, só aqui ele volta) e inicia o serviço; se o
        // núcleo parou por erro, é também como se tenta de novo.
        WatchdogReceiver.arm(this)
        startService()
        battery.visibility = if (isBatteryExempt()) View.GONE else View.VISIBLE
        refresh(++round)
    }

    override fun onPause() {
        super.onPause()
        // O que estiver agendado para a tela confere `round` e desiste sozinho.
        round++
    }

    override fun onDestroy() {
        handler.removeCallbacksAndMessages(null)
        dialog?.dismiss()
        background.shutdown()
        super.onDestroy()
    }

    /** Iniciar de novo é também como o serviço fica sabendo que a lista mudou. */
    private fun startService() {
        startForegroundService(Intent(this, AgentService::class.java))
    }

    // ---- O que muda sozinho: estado do serviço, endereço e estado das máquinas

    /** Atualiza a tela agora e de novo 2 s depois de cada resposta, enquanto ela está à vista. */
    private fun refresh(myRound: Int) {
        val service = AgentService.state
        status.text = service.label()
        val running = service is AgentService.State.Active || service is AgentService.State.Starting
        start.visibility = if (running) View.GONE else View.VISIBLE
        watchdog.text = watchdogLines()
        inBackground {
            val tailscale = TailscaleAddr.find()
            val states = machineStateTexts(
                try {
                    NativeAgent.statusJson()
                } catch (_: Throwable) {
                    ""
                },
            )
            handler.post {
                if (myRound != round) return@post
                showAddress(tailscale)
                for ((id, row) in rows) row.state.text = states[id] ?: "—"
                handler.postDelayed({ if (myRound == round) refresh(myRound) }, REFRESH_MS)
            }
        }
    }

    /** As linhas do vigia: como ele está e quantas vezes já religou o agente. */
    private fun watchdogLines(): String {
        val lastTick = watchdogStore.lastTickMillis()
        // Nunca negativa: o relógio do aparelho pode ter sido acertado para trás.
        val age = if (lastTick == 0L) null else (System.currentTimeMillis() - lastTick).coerceAtLeast(0)
        val lines = watchdogText(
            WatchdogReceiver.isExempt(this),
            watchdogStore.armedExact(),
            age,
            watchdogStore.load(),
            ::dateTime,
        )
        val wifi = wifiWakeText(watchdogStore.loadWifiWake(), ::dateTime)
        return if (wifi == null) lines else "$lines\n$wifi"
    }

    private fun dateTime(millis: Long): String =
        Instant.ofEpochMilli(millis).atZone(ZoneId.systemDefault()).format(DATE_TIME)

    private fun inBackground(task: () -> Unit) {
        try {
            background.execute(task)
        } catch (_: RejectedExecutionException) {
            // A tela já foi fechada.
        }
    }

    private fun showAddress(tailscale: String?) {
        address.text = if (tailscale != null) "http://$tailscale:${AgentService.PORT}" else "Tailscale desconectado"
        copy.isEnabled = tailscale != null
    }

    private fun copyAddress() {
        val clip = ClipData.newPlainText("Endereço do RemDesk", address.text)
        getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
        // Do Android 13 em diante o próprio sistema mostra o que foi copiado.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            Toast.makeText(this, "Endereço copiado.", Toast.LENGTH_SHORT).show()
        }
    }

    // ---- A lista de máquinas

    /** Remonta as linhas. Só é chamado quando a lista muda; o estado é atualizado no lugar. */
    private fun showMachines() {
        list.removeAllViews()
        rows.clear()
        notes.keys.retainAll(machines.map { it.id }.toSet())
        empty.visibility = if (machines.isEmpty()) View.VISIBLE else View.GONE
        for (machine in machines) {
            val view = layoutInflater.inflate(R.layout.item_machine, list, false)
            view.findViewById<TextView>(R.id.name).text = machine.name
            view.findViewById<TextView>(R.id.details).text = "MAC ${machine.mac}\nIP ${machine.ip}"
            val row = Row(view.findViewById(R.id.state), view.findViewById(R.id.note))
            row.state.text = "—"
            view.findViewById<Button>(R.id.wake).setOnClickListener { testWake(machine) }
            view.findViewById<Button>(R.id.edit).setOnClickListener { editMachine(machine) }
            view.findViewById<Button>(R.id.delete).setOnClickListener { confirmDelete(machine) }
            rows[machine.id] = row
            showNote(machine.id)
            list.addView(view)
        }
    }

    private fun showNote(id: String) {
        val row = rows[id] ?: return
        val note = notes[id]
        row.note.visibility = if (note == null) View.GONE else View.VISIBLE
        if (note == null) return
        row.note.text = note.text
        row.note.setTextColor(if (note.isError) ERROR_COLOR else row.plainColor)
    }

    /** Guarda a lista nova e avisa o serviço, que reinicia o núcleo com ela. */
    private fun saveMachines(changed: List<Machine>): Boolean {
        try {
            store.save(changed)
        } catch (e: Exception) {
            show(
                AlertDialog.Builder(this)
                    .setMessage("Não foi possível guardar a lista: ${e.message ?: e}")
                    .setPositiveButton("OK", null)
                    .create(),
            )
            return false
        }
        machines = changed
        showMachines()
        startService()
        return true
    }

    /**
     * Pede ao núcleo para enviar o pacote de ligar, como a página faz. O
     * resultado fica escrito na linha da máquina até o próximo toque.
     */
    private fun testWake(machine: Machine) {
        notes[machine.id] = Note("Enviando…", false)
        showNote(machine.id)
        inBackground {
            val error = try {
                NativeAgent.wake(machine.id)
            } catch (e: Throwable) {
                e.toString()
            }
            val time = LocalTime.now().format(DateTimeFormatter.ofPattern("HH:mm:ss"))
            handler.post {
                // Se a máquina foi excluída nesse meio-tempo, não há onde mostrar.
                if (machines.none { it.id == machine.id }) return@post
                notes[machine.id] = if (error.isEmpty()) {
                    Note("Pacote de ligar enviado às $time.", false)
                } else {
                    Note(error, true)
                }
                showNote(machine.id)
            }
        }
    }

    /** O formulário de adicionar (`current` nulo) ou de editar uma máquina. */
    private fun editMachine(current: Machine?) {
        val form = layoutInflater.inflate(R.layout.dialog_machine, null)
        val name = form.findViewById<EditText>(R.id.name)
        val mac = form.findViewById<EditText>(R.id.mac)
        val ip = form.findViewById<EditText>(R.id.ip)
        val error = form.findViewById<TextView>(R.id.error)
        if (current != null) {
            name.setText(current.name)
            mac.setText(current.mac)
            ip.setText(current.ip)
        }
        val dialog = AlertDialog.Builder(this)
            .setTitle(if (current == null) "Adicionar máquina" else "Editar máquina")
            .setView(form)
            .setPositiveButton("Salvar", null)
            .setNegativeButton("Cancelar", null)
            .create()
        show(dialog)
        // O botão "Salvar" fecharia o formulário sozinho; com o toque tratado
        // aqui, ele só fecha quando os campos estão certos.
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            when (val checked = MachineForm.check(name.text.toString(), mac.text.toString(), ip.text.toString())) {
                is MachineForm.Checked.Error -> {
                    error.text = checked.message
                    error.visibility = View.VISIBLE
                }
                is MachineForm.Checked.Ok -> {
                    // Editar mantém o identificador: é ele que aparece nos endereços da página.
                    val id = current?.id ?: MachineForm.newId(checked.name, machines.map { it.id }.toSet())
                    val saved = Machine(id, checked.name, checked.mac, checked.ip)
                    val changed = if (current == null) machines + saved else machines.map { if (it === current) saved else it }
                    dialog.dismiss()
                    // O resultado de um "Testar ligar" antigo era da máquina como estava antes.
                    if (saveMachines(changed)) {
                        notes.remove(id)
                        showNote(id)
                    }
                }
            }
        }
    }

    private fun confirmDelete(machine: Machine) {
        show(
            AlertDialog.Builder(this)
                .setTitle("Excluir \"${machine.name}\"?")
                .setMessage("A máquina sai da lista e da página.")
                .setPositiveButton("Excluir") { _, _ -> saveMachines(machines.filter { it !== machine }) }
                .setNegativeButton("Cancelar", null)
                .create(),
        )
    }

    /** Mostra um diálogo de cada vez e lembra dele, para fechá-lo junto com a tela. */
    private fun show(next: Dialog) {
        dialog?.dismiss()
        dialog = next
        next.show()
    }

    // ---- Os dois pedidos da primeira abertura

    /**
     * Pede a permissão de notificações (sem ela o serviço funciona, mas a
     * notificação dele não aparece) e depois a dispensa da economia de bateria.
     */
    private fun askOnFirstOpen() {
        val permission = Manifest.permission.POST_NOTIFICATIONS
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED
        ) {
            // O pedido seguinte espera a resposta deste: um de cada vez na tela.
            requestPermissions(arrayOf(permission), 0)
        } else if (!isBatteryExempt()) {
            askForBattery()
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (!isBatteryExempt()) askForBattery()
    }

    private fun isBatteryExempt(): Boolean =
        getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)

    /**
     * Abre a pergunta do Android "permitir que o app funcione sempre em
     * segundo plano?". Sem essa dispensa o Android pode parar o agente, e o
     * vigia que o religa não funciona.
     */
    private fun askForBattery() {
        try {
            @Suppress("BatteryLife")
            startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")))
        } catch (_: ActivityNotFoundException) {
            // Aparelho sem essa pergunta: abre a lista de apps da economia de bateria.
            try {
                startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
            } catch (_: ActivityNotFoundException) {
                Toast.makeText(this, "Abra as configurações de bateria do RemDesk no Android.", Toast.LENGTH_LONG).show()
            }
        }
    }

    private companion object {
        const val REFRESH_MS = 2000L
        const val ERROR_COLOR = 0xFFB3261E.toInt()
        val DATE_TIME: DateTimeFormatter = DateTimeFormatter.ofPattern("dd/MM/yyyy, HH:mm")
    }
}
