package com.remdesk.agent

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView

/**
 * PROVISÓRIO (Tarefa 8): só inicia o serviço e mostra o estado dele.
 * A tela definitiva, com a lista de máquinas, vem na Tarefa 9.
 */
class MainActivity : Activity() {
    private lateinit var status: TextView
    private val handler = Handler(Looper.getMainLooper())

    /** Relê o estado do serviço a cada segundo, enquanto a tela está à vista. */
    private val refresh = object : Runnable {
        override fun run() {
            status.text = AgentService.state.label()
            handler.postDelayed(this, 1000)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        status = TextView(this).apply {
            textSize = 20f
            setTextIsSelectable(true)
            setPadding(0, 0, 0, 48)
        }
        val start = Button(this).apply {
            text = "Iniciar serviço"
            isAllCaps = false
            textSize = 18f
            layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT)
            setOnClickListener { startService() }
        }
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(48, 48, 48, 48)
            addView(status)
            addView(start)
        }
        // A moldura de fora desconta as barras do sistema; por isso a margem
        // fica no painel de dentro (as duas coisas no mesmo painel não convivem).
        val root = FrameLayout(this).apply {
            fitsSystemWindows = true
            addView(content, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        }
        setContentView(root, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        askForNotifications()
    }

    override fun onResume() {
        super.onResume()
        handler.post(refresh)
    }

    override fun onPause() {
        super.onPause()
        handler.removeCallbacks(refresh)
    }

    private fun startService() {
        startForegroundService(Intent(this, AgentService::class.java))
    }

    /** Sem essa permissão o serviço funciona, mas a notificação dele não aparece. */
    private fun askForNotifications() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val permission = Manifest.permission.POST_NOTIFICATIONS
        if (checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(permission), 0)
        }
    }
}
