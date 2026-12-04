package com.micrelay

import android.content.Context
import android.net.wifi.WifiManager
import android.os.SystemClock
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONObject
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.SocketTimeoutException

/**
 * Una PC con Mic Relay abierto. [id] es la huella de su clave (la anuncia); [key] solo viene en el QR.
 */
data class FoundPc(
    val name: String,
    val host: String,
    val mic: Int,
    val cam: Int,
    val spk: Int,
    val ctl: Int,
    val id: String = "",
    val key: String = "",
)

/**
 * Escucha los anuncios que manda la PC (UDP de difusión al puerto 5010, un JSON cada 2 s) y mantiene la
 * lista de PCs encontradas. Una PC se da por perdida si no se la oye durante 8 segundos.
 */
object Discovery {
    private const val PORT = 5010
    private const val EXPIRE_MS = 8_000L

    private val _found = MutableStateFlow<List<FoundPc>>(emptyList())
    val found: StateFlow<List<FoundPc>> = _found

    private val runner = SessionRunner("discovery")
    private var running = false
    private var lock: WifiManager.MulticastLock? = null

    @Synchronized
    fun start(context: Context) {
        if (running) return
        running = true
        val wifi = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        lock = wifi.createMulticastLock("micrelay:discovery").apply {
            setReferenceCounted(false)
            acquire()
        }
        runner.start(body = ::listen)
    }

    @Synchronized
    fun stop() {
        running = false
        runner.stop() // cierra el socket: no hay que esperar al hilo
        lock?.takeIf { it.isHeld }?.release()
        lock = null
        _found.value = emptyList()
    }

    private fun listen(session: Session) {
        val seen = LinkedHashMap<String, Pair<FoundPc, Long>>()
        try {
            session.using(DatagramSocket(null)) { socket ->
                socket.reuseAddress = true
                socket.broadcast = true
                socket.bind(InetSocketAddress(PORT))
                socket.soTimeout = 1_000
                val buffer = ByteArray(1024)
                while (session.active) {
                    try {
                        val packet = DatagramPacket(buffer, buffer.size)
                        socket.receive(packet)
                        val json = JSONObject(String(packet.data, 0, packet.length))
                        val host = packet.address.hostAddress
                        if (json.optString("app") == "micrelay" && host != null) {
                            seen[host] = FoundPc(
                                name = json.optString("name", host),
                                host = host,
                                mic = json.optInt("mic", 5005),
                                cam = json.optInt("cam", 5006),
                                spk = json.optInt("spk", 5008),
                                ctl = json.optInt("ctl", 5009),
                                id = json.optString("id", ""),
                            ) to SystemClock.elapsedRealtime()
                        }
                    } catch (e: SocketTimeoutException) {
                        // sin anuncios este segundo
                    } catch (e: org.json.JSONException) {
                        // datagrama ajeno: ignorar
                    }
                    val now = SystemClock.elapsedRealtime()
                    seen.values.removeAll { now - it.second > EXPIRE_MS }
                    val list = seen.values.map { it.first }
                    session.ifActive { if (list != _found.value) _found.value = list }
                }
            }
        } catch (e: IOException) {
            // sin red, puerto ocupado o socket cerrado al detener
        }
    }
}
