package com.remdesk.agent

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * Inicia o agente sem ninguém abrir o app: quando o aparelho liga e quando o
 * app é atualizado (instalar por cima encerra o serviço).
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED ->
                context.startForegroundService(Intent(context, AgentService::class.java))
        }
    }
}
