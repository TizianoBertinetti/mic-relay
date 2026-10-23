package com.micrelay

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.net.InetSocketAddress
import java.net.Socket

/** Dice si la app está a la vista: Android solo deja iniciar cámara/micrófono desde cero en ese caso. */
object AppState {
    @Volatile var visible = false
}

/**
 * Control remoto: mantiene una conexión con la PC (JSON por líneas, ver pc/control_core.py), le cuenta qué
 * soporta el teléfono y en qué estado está, y ejecuta lo que la PC pide (iniciar/detener/cambiar
 * cámara, micrófono y parlante).
 */
class ControlService : Service() {

    companion object {
        const val ACTION_START = "com.micrelay.CTL_START"
        const val ACTION_STOP = "com.micrelay.CTL_STOP"
        const val EXTRA_HOST = "host"
        const val EXTRA_PORT = "port"

        private const val CHANNEL_ID = "ctl"
        private const val NOTIFICATION_ID = 4
        private const val MAX_BACKOFF_MS = 5_000L

        private val _state = MutableStateFlow(StreamState())
        val state: StateFlow<StreamState> = _state
    }

    @Volatile private var running = false
    private var worker: Thread? = null
    private var foregrounded = false
    private var host = ""

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopLoop()
            stopSelf()
            return START_NOT_STICKY
        }
        val h = intent?.getStringExtra(EXTRA_HOST)
        val port = intent?.getIntExtra(EXTRA_PORT, 0) ?: 0
        if (h.isNullOrBlank() || port !in 1..65535) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (!foregrounded) {
            try {
                enterForeground()
                foregrounded = true
            } catch (e: Exception) {
                stopSelf()
                return START_NOT_STICKY
            }
        }
        stopLoop()
        host = h.trim()
        running = true
        _state.value = StreamState(Phase.CONNECTING, "$host:$port")
        worker = Thread({ connectLoop(host, port) }, "control").also { it.start() }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        stopLoop()
        super.onDestroy()
    }

    private fun stopLoop() {
        running = false
        worker?.join(2_000)
        worker = null
        _state.value = StreamState(Phase.IDLE)
    }

    private fun enterForeground() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Control desde la PC", NotificationManager.IMPORTANCE_LOW)
        )
        val openApp = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getService(
            this, 4, Intent(this, ControlService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification: Notification = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_menu_manage)
            .setContentTitle("Mic Relay")
            .setContentText("La PC puede controlar esta app")
            .setContentIntent(openApp)
            .addAction(0, "Desactivar", stop)
            .setOngoing(true)
            .build()
        val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
        ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, type)
    }

    // ------------------------------------------------------------------ conexión

    private fun connectLoop(host: String, port: Int) {
        var backoffMs = 1_000L
        while (running) {
            var connected = false
            try {
                Socket().use { socket ->
                    socket.tcpNoDelay = true
                    socket.keepAlive = true
                    socket.connect(InetSocketAddress(host, port), 4_000)
                    val link = Auth.handshake(socket, "ctl", Auth.key(this))
                    connected = true
                    _state.value = StreamState(Phase.STREAMING, "$host:$port")
                    session(socket, link)
                }
            } catch (e: IOException) {
                // Sin la clave del QR no tiene sentido reintentar: se para y la app pide escanearlo
                if (e is Auth.NotPaired) {
                    running = false
                    stopSelf()
                }
                _state.value = StreamState(Phase.RETRYING, Errors.human(e))
            } catch (e: RuntimeException) {
                // Un error del sistema de audio o del códec no debe cerrar la app: se reintenta
                _state.value = StreamState(Phase.RETRYING, e.message ?: e.javaClass.simpleName)
            }
            if (connected) backoffMs = 1_000L
            var waited = 0L
            while (running && waited < backoffMs) {
                Thread.sleep(100)
                waited += 100
            }
            backoffMs = minOf(backoffMs * 2, MAX_BACKOFF_MS)
        }
    }

    private fun session(socket: Socket, link: SecureLink) {
        val out = link.output
        val lock = Any()
        fun send(json: JSONObject) {
            synchronized(lock) {
                out.write((json.toString() + "\n").toByteArray())
                out.flush()
            }
        }
        send(hello())
        val alive = java.util.concurrent.atomic.AtomicBoolean(true)
        val reader = Thread({
            try {
                val input = BufferedReader(InputStreamReader(link.input))
                while (running && alive.get()) {
                    val line = input.readLine() ?: break
                    val result = try {
                        handle(JSONObject(line))
                    } catch (e: JSONException) {
                        null
                    }
                    if (result != null) send(result)
                }
            } catch (e: IOException) {
                // se cortó la conexión
            } catch (e: RuntimeException) {
                // una orden rara de la PC no debe cerrar la app: se corta y se reconecta
            } finally {
                alive.set(false)
                runCatching { socket.close() }
            }
        }, "control-reader").also { it.start() }

        var last = ""
        var lastSent = 0L
        while (running && alive.get()) {
            val json = stateJson()
            val text = json.toString()
            val now = System.currentTimeMillis()
            if (text != last || now - lastSent > 4_000) {
                send(json)
                last = text
                lastSent = now
            }
            Thread.sleep(300)
        }
        reader.join(500)
    }

    // ------------------------------------------------------------------ mensajes

    private fun hello(): JSONObject {
        fun lens(front: Boolean): JSONObject {
            val caps = CameraCaps.query(this, front)
            return JSONObject()
                .put("sizes", JSONArray(caps.sizes.map { JSONArray(listOf(it.width, it.height, it.maxFps)) }))
                .put("fps", JSONArray(caps.fpsValues))
        }
        return JSONObject()
            .put("evt", "hello")
            .put("name", Build.MODEL)
            .put("caps", JSONObject().put("back", lens(false)).put("front", lens(true)))
            .put(
                "mics",
                JSONArray(MicDevices.list(this).map { JSONObject().put("key", it.key).put("label", it.label) }),
            )
    }

    private fun stateJson(): JSONObject {
        val prefs = getSharedPreferences("mic", Context.MODE_PRIVATE)
        fun st(s: StreamState) = JSONObject().put("phase", s.phase.name).put("detail", s.detail)
        return JSONObject()
            .put("evt", "state")
            .put("mic", st(StreamService.state.value))
            .put("cam", st(VideoService.state.value))
            .put("spk", st(SpeakerService.state.value))
            .put(
                "cfg",
                JSONObject()
                    .put("front", prefs.getBoolean("front", false))
                    .put("height", prefs.getInt("height", 720))
                    .put("fps", prefs.getInt("fps", 30))
                    .put("codec", prefs.getString("codec", "h264"))
                    .put("audio_mode", prefs.getString("audio_mode", "pcm"))
                    .put("mic_key", prefs.getString("mic_key", "")),
            )
            .put("visible", AppState.visible)
    }

    private fun result(ok: Boolean, msg: String) = JSONObject().put("evt", "result").put("ok", ok).put("msg", msg)

    // ------------------------------------------------------------------ órdenes

    private fun handle(cmd: JSONObject): JSONObject? {
        val prefs = getSharedPreferences("mic", Context.MODE_PRIVATE)
        val action = cmd.optString("action")
        // Lista blanca de valores: aunque la PC esté autenticada, no se guarda cualquier cosa en las preferencias
        ControlCommands.problem(
            height = if (cmd.has("height")) cmd.optInt("height", -1) else null,
            fps = if (cmd.has("fps")) cmd.optInt("fps", -1) else null,
            codec = if (cmd.has("codec")) cmd.optString("codec") else null,
            mode = if (cmd.has("mode")) cmd.optString("mode") else null,
            mic = if (cmd.has("mic")) cmd.optString("mic") else null,
            action = action,
        )?.let { return result(false, it) }
        return when (cmd.optString("cmd")) {
            "get_state" -> null
            "camera" -> {
                if (action == "stop") return stop(VideoService::class.java, VideoService.ACTION_STOP, "la cámara")
                val edit = prefs.edit()
                if (cmd.has("front")) edit.putBoolean("front", cmd.getBoolean("front"))
                if (cmd.has("height")) edit.putInt("height", cmd.getInt("height"))
                if (cmd.has("fps")) edit.putInt("fps", cmd.getInt("fps"))
                if (cmd.has("codec")) edit.putString("codec", cmd.getString("codec"))
                edit.apply()
                val running = VideoService.state.value.phase != Phase.IDLE
                if (action == "set" && !running) return result(true, "Ajustes guardados")
                val intent = Intent(this, VideoService::class.java)
                    .setAction(VideoService.ACTION_START)
                    .putExtra(VideoService.EXTRA_HOST, host)
                    .putExtra(VideoService.EXTRA_PORT, prefs.getString("cam_port", "5006")?.toIntOrNull() ?: 5006)
                    .putExtra(VideoService.EXTRA_FRONT, prefs.getBoolean("front", false))
                    .putExtra(VideoService.EXTRA_HEIGHT, prefs.getInt("height", 720))
                    .putExtra(VideoService.EXTRA_FPS, prefs.getInt("fps", 30))
                    .putExtra(
                        VideoService.EXTRA_CODEC,
                        if (prefs.getString("codec", "h264") == "jpeg") VideoService.CODEC_JPEG else VideoService.CODEC_H264,
                    )
                launch(intent, running, "la cámara")
            }
            "mic" -> {
                if (action == "stop") return stop(StreamService::class.java, StreamService.ACTION_STOP, "el micrófono")
                val edit = prefs.edit()
                if (cmd.has("mode")) edit.putString("audio_mode", cmd.getString("mode"))
                if (cmd.has("mic")) edit.putString("mic_key", cmd.getString("mic"))
                edit.apply()
                val running = StreamService.state.value.phase != Phase.IDLE
                if (action == "set" && !running) return result(true, "Ajustes guardados")
                val intent = Intent(this, StreamService::class.java)
                    .setAction(StreamService.ACTION_START)
                    .putExtra(StreamService.EXTRA_HOST, host)
                    .putExtra(StreamService.EXTRA_PORT, prefs.getString("port", "5005")?.toIntOrNull() ?: 5005)
                    .putExtra(StreamService.EXTRA_MIC, prefs.getString("mic_key", "") ?: "")
                    .putExtra(
                        StreamService.EXTRA_MODE,
                        when (prefs.getString("audio_mode", "pcm")) {
                            "opus" -> StreamService.MODE_OPUS_TCP
                            "udp" -> StreamService.MODE_OPUS_UDP
                            else -> StreamService.MODE_PCM_TCP
                        },
                    )
                launch(intent, running, "el micrófono")
            }
            "speaker" -> {
                if (action == "stop") return stop(SpeakerService::class.java, SpeakerService.ACTION_STOP, "el parlante")
                val running = SpeakerService.state.value.phase != Phase.IDLE
                val intent = Intent(this, SpeakerService::class.java)
                    .setAction(SpeakerService.ACTION_START)
                    .putExtra(SpeakerService.EXTRA_HOST, host)
                    .putExtra(SpeakerService.EXTRA_PORT, prefs.getString("spk_port", "5008")?.toIntOrNull() ?: 5008)
                launch(intent, running, "el parlante")
            }
            else -> result(false, "Orden desconocida")
        }
    }

    private fun stop(service: Class<*>, action: String, what: String): JSONObject {
        startService(Intent(this, service).setAction(action))
        return result(true, "Se detuvo $what")
    }

    /** Si el servicio ya corre se le manda la nueva configuración; si no, solo se lo inicia con la app a la vista. */
    private fun launch(intent: Intent, running: Boolean, what: String): JSONObject {
        return try {
            when {
                running -> startService(intent)
                AppState.visible -> ContextCompat.startForegroundService(this, intent)
                else -> return result(false, "Para iniciar $what desde la PC, abrí la app en el teléfono.")
            }
            result(true, "Listo: $what")
        } catch (e: Exception) {
            result(false, "No se pudo iniciar $what: ${e.message ?: e.javaClass.simpleName}")
        }
    }
}
