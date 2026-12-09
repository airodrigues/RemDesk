package com.remdesk.agent

import android.app.Activity
import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Bundle
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.net.Inet4Address
import java.net.InetAddress
import kotlin.concurrent.thread

/**
 * PROVISÓRIO (Tarefa 3): tela de teste para validar no aparelho os riscos
 * R3, R4 e R8 do design. Substituída pela tela definitiva na Tarefa 9.
 */
class MainActivity : Activity() {
    private lateinit var log: TextView
    private lateinit var ipField: EditText
    private lateinit var macField: EditText

    /** IP do aparelho no Wi-Fi e o endereço de difusão dessa rede. */
    private data class WifiNet(val ip: String, val broadcast: String)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val prefs = getPreferences(Context.MODE_PRIVATE)

        ipField = EditText(this).apply {
            hint = "IP da máquina (ex.: 192.0.2.10)"
            setSingleLine()
            setText(intent.getStringExtra("ip") ?: prefs.getString("ip", ""))
        }
        macField = EditText(this).apply {
            hint = "MAC da máquina (ex.: AA:BB:CC:DD:EE:FF)"
            setSingleLine()
            setText(intent.getStringExtra("mac") ?: prefs.getString("mac", ""))
        }
        log = TextView(this).apply { setTextIsSelectable(true) }

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            fitsSystemWindows = true
            setPadding(32, 32, 32, 32)
            addView(button("Servir na 8765") { serve() })
            addView(ipField)
            addView(button("Ping") { ping() })
            addView(macField)
            addView(button("Enviar pacote") { wake() })
            addView(
                ScrollView(this@MainActivity).apply { addView(log) },
                LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f),
            )
        }
        setContentView(root, LinearLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))

        if (intent.getBooleanExtra("serve", false)) serve()
    }

    override fun onPause() {
        super.onPause()
        getPreferences(Context.MODE_PRIVATE).edit()
            .putString("ip", ipField.text.toString())
            .putString("mac", macField.text.toString())
            .apply()
    }

    private fun button(label: String, action: () -> Unit) = Button(this).apply {
        text = label
        isAllCaps = false
        layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT)
        setOnClickListener { action() }
    }

    private fun say(line: String) = runOnUiThread { log.append(line + "\n") }

    /** Roda fora da thread da tela, porque as chamadas ao núcleo esperam pela rede. */
    private fun background(work: () -> String) = thread {
        say(
            try {
                work()
            } catch (e: Throwable) {
                "ERRO: $e"
            },
        )
    }

    private fun serve() = background { "Servidor: " + NativeAgent.spikeServe(8765) }

    private fun ping() {
        val ip = ipField.text.toString().trim()
        background {
            if (NativeAgent.spikePing(ip)) "Ping para $ip: respondeu" else "Ping para $ip: NÃO respondeu"
        }
    }

    private fun wake() {
        val mac = macField.text.toString().trim()
        val wifi = wifiNet()
        if (wifi == null) {
            say("Enviar pacote: o aparelho não está no Wi-Fi")
            return
        }
        background {
            val error = NativeAgent.spikeWake(mac, wifi.ip, wifi.broadcast)
            if (error.isEmpty()) {
                "Pacote enviado para $mac, saindo por ${wifi.ip}, difusão ${wifi.broadcast}"
            } else {
                "Enviar pacote: $error"
            }
        }
    }

    /**
     * Procura a rede Wi-Fi entre todas as redes do aparelho. Não usa a "rede
     * ativa", porque com o Tailscale ligado a rede ativa é a VPN.
     */
    @Suppress("DEPRECATION")
    private fun wifiNet(): WifiNet? {
        val cm = getSystemService(ConnectivityManager::class.java)
        for (network in cm.allNetworks) {
            val caps = cm.getNetworkCapabilities(network) ?: continue
            if (!caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) continue
            if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) continue
            val link = cm.getLinkProperties(network) ?: continue
            for (address in link.linkAddresses) {
                val ip = address.address as? Inet4Address ?: continue
                return WifiNet(ip.hostAddress ?: continue, broadcastOf(ip, address.prefixLength))
            }
        }
        return null
    }

    private fun broadcastOf(ip: Inet4Address, prefix: Int): String {
        val bytes = ip.address
        val asInt = bytes.fold(0) { acc, b -> (acc shl 8) or (b.toInt() and 0xFF) }
        val hostMask = if (prefix >= 32) 0 else (-1 ushr prefix)
        val broadcast = asInt or hostMask
        val out = ByteArray(4) { i -> (broadcast ushr (24 - 8 * i)).toByte() }
        return InetAddress.getByAddress(out).hostAddress ?: ""
    }
}
