package com.micrelay

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.os.BatteryManager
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
    val blackScreen = MutableStateFlow(false)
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

    private val runner = SessionRunner("control")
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
        _state.value = StreamState(Phase.CONNECTING, "$host:$port")
        val target = host
        runner.start { session -> connectLoop(session, target, port) }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        stopLoop()
        super.onDestroy()
    }

    private fun stopLoop() {
        runner.stop()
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

    private fun publish(session: Session, state: StreamState) = session.ifActive { _state.value = state }

    private fun connectLoop(session: Session, host: String, port: Int) {
        var backoffMs = 1_000L
        while (session.active) {
            var connected = false
            try {
                session.using(Socket()) { socket ->
                    socket.tcpNoDelay = true
                    socket.keepAlive = true
                    socket.connect(InetSocketAddress(host, port), 4_000)
                    val link = Auth.handshake(socket, "ctl", Auth.key(this))
                    connected = true
                    publish(session, StreamState(Phase.STREAMING, "$host:$port"))
                    serve(session, socket, link)
                }
            } catch (e: IOException) {
                publish(session, StreamState(Phase.RETRYING, Errors.human(e)))
                // Sin la clave del QR no tiene sentido reintentar: se para y la app pide escanearlo
                if (e is Auth.NotPaired) {
                    stopSelf()
                    return
                }
            } catch (e: RuntimeException) {
                // Un error del sistema de audio o del códec no debe cerrar la app: se reintenta
                publish(session, StreamState(Phase.RETRYING, e.message ?: e.javaClass.simpleName))
            }
            if (connected) backoffMs = 1_000L
            var waited = 0L
            while (session.active && waited < backoffMs) {
                Thread.sleep(100)
                waited += 100
            }
            backoffMs = minOf(backoffMs * 2, MAX_BACKOFF_MS)
        }
    }

    private fun serve(session: Session, socket: Socket, link: SecureLink) {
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
                while (session.active && alive.get()) {
                    val line = input.readLine() ?: break
                    if (!session.active) break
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
        while (session.active && alive.get()) {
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

    private var lastBattCheckMs = 0L
    private var cachedBattery: JSONObject = JSONObject()

    private fun readBattery(): JSONObject {
        val now = System.currentTimeMillis()
        if (now - lastBattCheckMs < 5_000 && cachedBattery.length() > 0) return cachedBattery
        lastBattCheckMs = now
        val intent = runCatching { registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) }.getOrNull()
            ?: return cachedBattery
        val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
        val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100).coerceAtLeast(1)
        val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
        val tempTenths = intent.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0)
        val pct = if (level >= 0) (level * 100) / scale else -1
        val charging = status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL
        cachedBattery = JSONObject()
            .put("pct", pct)
            .put("charging", charging)
            .put("temp_c", tempTenths / 10.0)
        return cachedBattery
    }

    private fun hello(): JSONObject {
        fun lens(front: Boolean): JSONObject {
            val caps = CameraCaps.query(this, front)
            val (minZ, maxZ) = CameraCaps.zoomRange(this, front)
            return JSONObject()
                .put("sizes", JSONArray(caps.sizes.map { JSONArray(listOf(it.width, it.height, it.maxFps)) }))
                .put("sizes_4_3", JSONArray(caps.sizes43.map { JSONArray(listOf(it.width, it.height, it.maxFps)) }))
                .put("fps", JSONArray(caps.fpsValues))
                .put("has_flash", !front)
                .put("zoom_range", JSONArray(listOf(minZ.toDouble(), maxZ.toDouble())))
        }
        val camerasJson = JSONArray(
            CameraCaps.listCameras(this).map { cam ->
                JSONObject()
                    .put("id", cam.id)
                    .put("front", cam.front)
                    .put("label", cam.label)
                    .put("sizes", JSONArray(cam.sizes.map { JSONArray(listOf(it.width, it.height, it.maxFps)) }))
                    .put("sizes_4_3", JSONArray(cam.sizes43.map { JSONArray(listOf(it.width, it.height, it.maxFps)) }))
                    .put("fps", JSONArray(cam.fpsValues))
                    .put("has_flash", cam.hasFlash)
                    .put("zoom_range", JSONArray(listOf(cam.minZoom.toDouble(), cam.maxZoom.toDouble())))
                    .put("ev_range", JSONArray(listOf(cam.evMin, cam.evMax)))
                    .put("min_focus_dist", cam.minFocusDist.toDouble())
                    .put("iso_range", JSONArray(listOf(cam.isoMin, cam.isoMax)))
                    .put("has_ois", cam.hasOis)
                    .put("has_eis", cam.hasEis)
            }
        )
        return JSONObject()
            .put("evt", "hello")
            .put("name", Build.MODEL)
            .put("caps", JSONObject().put("back", lens(false)).put("front", lens(true)))
            .put("cameras", camerasJson)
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
                    .put("camera_id", prefs.getString("camera_id", ""))
                    .put("aspect", prefs.getString("aspect", "16:9"))
                    .put("front", prefs.getBoolean("front", false))
                    .put("height", prefs.getInt("height", 720))
                    .put("fps", prefs.getInt("fps", 30))
                    .put("codec", prefs.getString("codec", "h264"))
                    .put("audio_mode", prefs.getString("audio_mode", "pcm"))
                    .put("mic_key", prefs.getString("mic_key", ""))
                    .put("zoom", prefs.getFloat("cam_zoom", 0f).toDouble())
                    .put("torch", prefs.getBoolean("cam_torch", false))
                    .put("ae_lock", prefs.getBoolean("cam_ae_lock", false))
                    .put("ev", prefs.getInt("cam_ev", 0))
                    .put("wb", prefs.getString("cam_wb", "auto"))
                    .put("stab", prefs.getBoolean("cam_stab", true))
                    .put("bitrate_profile", prefs.getString("cam_bitrate_profile", "balanced"))
                    .put("focus_mode", prefs.getString("cam_focus_mode", "auto"))
                    .put("focus_dist", prefs.getFloat("cam_focus_dist", 0f).toDouble())
                    .put("antibanding", prefs.getString("cam_antibanding", "auto"))
                    .put("nr_mode", prefs.getString("cam_nr_mode", "auto"))
                    .put("iso", prefs.getInt("cam_iso", 0))
                    .put("black_screen", AppState.blackScreen.value),
            )
            .put("battery", readBattery())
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
            "display" -> {
                if (cmd.has("black_screen")) {
                    AppState.blackScreen.value = cmd.getBoolean("black_screen")
                }
                result(true, if (AppState.blackScreen.value) "Pantalla negra activada" else "Pantalla restaurada")
            }
            "camera" -> {
                if (action == "stop") return stop(VideoService::class.java, VideoService.ACTION_STOP, "la cámara")
                if (action == "refocus") {
                    if (VideoService.state.value.phase != Phase.IDLE) {
                        startService(Intent(this, VideoService::class.java).setAction(VideoService.ACTION_REFOCUS))
                    }
                    return result(true, "Reenfocando cámara")
                }
                val hasStreamChange = cmd.has("camera_id") || cmd.has("aspect") || cmd.has("front") || cmd.has("height") || cmd.has("fps") || cmd.has("codec")
                val prevCamId = prefs.getString("camera_id", "") ?: ""
                val prevAspect = prefs.getString("aspect", "16:9") ?: "16:9"
                val prevFront = prefs.getBoolean("front", false)
                val prevHeight = prefs.getInt("height", 720)
                val prevFps = prefs.getInt("fps", 30)
                val prevCodec = prefs.getString("codec", "h264")
                val edit = prefs.edit()
                if (cmd.has("camera_id")) edit.putString("camera_id", cmd.getString("camera_id"))
                if (cmd.has("aspect")) edit.putString("aspect", if (cmd.getString("aspect") == "4:3") "4:3" else "16:9")
                if (cmd.has("front")) edit.putBoolean("front", cmd.getBoolean("front"))
                if (cmd.has("height")) edit.putInt("height", cmd.getInt("height"))
                if (cmd.has("fps")) edit.putInt("fps", cmd.getInt("fps"))
                if (cmd.has("codec")) edit.putString("codec", cmd.getString("codec"))
                if (cmd.has("zoom")) edit.putFloat("cam_zoom", cmd.getDouble("zoom").toFloat().coerceIn(0f, 1f))
                if (cmd.has("torch")) edit.putBoolean("cam_torch", cmd.getBoolean("torch"))
                if (cmd.has("ae_lock")) edit.putBoolean("cam_ae_lock", cmd.getBoolean("ae_lock"))
                if (cmd.has("ev")) edit.putInt("cam_ev", cmd.getInt("ev").coerceIn(-12, 12))
                if (cmd.has("wb")) edit.putString("cam_wb", cmd.getString("wb"))
                if (cmd.has("stab")) edit.putBoolean("cam_stab", cmd.getBoolean("stab"))
                if (cmd.has("bitrate_profile")) edit.putString("cam_bitrate_profile", cmd.getString("bitrate_profile"))
                if (cmd.has("focus_mode")) edit.putString("cam_focus_mode", cmd.getString("focus_mode"))
                if (cmd.has("focus_dist")) edit.putFloat("cam_focus_dist", cmd.getDouble("focus_dist").toFloat().coerceIn(0f, 1f))
                if (cmd.has("antibanding")) edit.putString("cam_antibanding", cmd.getString("antibanding"))
                if (cmd.has("nr_mode")) edit.putString("cam_nr_mode", cmd.getString("nr_mode"))
                if (cmd.has("iso")) edit.putInt("cam_iso", cmd.getInt("iso").coerceIn(0, 12800))
                edit.apply()
                val running = VideoService.state.value.phase != Phase.IDLE
                if (action == "set" && !running) return result(true, "Ajustes guardados")
                val streamChanged = hasStreamChange && (
                    (prefs.getString("camera_id", "") ?: "") != prevCamId ||
                    (prefs.getString("aspect", "16:9") ?: "16:9") != prevAspect ||
                    prefs.getBoolean("front", false) != prevFront ||
                    prefs.getInt("height", 720) != prevHeight ||
                    prefs.getInt("fps", 30) != prevFps ||
                    prefs.getString("codec", "h264") != prevCodec
                )
                if (action == "set" && running && !streamChanged) {
                    val adj = Intent(this, VideoService::class.java)
                        .setAction(VideoService.ACTION_ADJUST)
                        .putExtra(VideoService.EXTRA_TORCH, prefs.getBoolean("cam_torch", false))
                        .putExtra(VideoService.EXTRA_AE_LOCK, prefs.getBoolean("cam_ae_lock", false))
                        .putExtra(VideoService.EXTRA_EV, prefs.getInt("cam_ev", 0))
                        .putExtra(VideoService.EXTRA_WB, prefs.getString("cam_wb", "auto"))
                        .putExtra(VideoService.EXTRA_STAB, prefs.getBoolean("cam_stab", true))
                        .putExtra(VideoService.EXTRA_BITRATE_PROFILE, prefs.getString("cam_bitrate_profile", "balanced"))
                        .putExtra(VideoService.EXTRA_FOCUS_MODE, prefs.getString("cam_focus_mode", "auto"))
                        .putExtra(VideoService.EXTRA_FOCUS_DIST, prefs.getFloat("cam_focus_dist", 0f))
                        .putExtra(VideoService.EXTRA_ANTIBANDING, prefs.getString("cam_antibanding", "auto"))
                        .putExtra(VideoService.EXTRA_NR_MODE, prefs.getString("cam_nr_mode", "auto"))
                        .putExtra(VideoService.EXTRA_ISO, prefs.getInt("cam_iso", 0))
                    if (cmd.has("zoom_ratio")) {
                        adj.putExtra(VideoService.EXTRA_ZOOM_RATIO, cmd.getDouble("zoom_ratio").toFloat())
                    } else if (cmd.has("zoom")) {
                        adj.putExtra(VideoService.EXTRA_ZOOM, prefs.getFloat("cam_zoom", 0f))
                    }
                    startService(adj)
                    return result(true, "Controles aplicados")
                }
                val codecCode = when (prefs.getString("codec", "h264")) {
                    "jpeg" -> VideoService.CODEC_JPEG
                    "hevc" -> VideoService.CODEC_HEVC
                    else -> VideoService.CODEC_H264
                }
                val intent = Intent(this, VideoService::class.java)
                    .setAction(VideoService.ACTION_START)
                    .putExtra(VideoService.EXTRA_HOST, host)
                    .putExtra(VideoService.EXTRA_PORT, prefs.getString("cam_port", "5006")?.toIntOrNull() ?: 5006)
                    .putExtra(VideoService.EXTRA_CAMERA_ID, prefs.getString("camera_id", "") ?: "")
                    .putExtra(VideoService.EXTRA_ASPECT, prefs.getString("aspect", "16:9") ?: "16:9")
                    .putExtra(VideoService.EXTRA_FRONT, prefs.getBoolean("front", false))
                    .putExtra(VideoService.EXTRA_HEIGHT, prefs.getInt("height", 720))
                    .putExtra(VideoService.EXTRA_FPS, prefs.getInt("fps", 30))
                    .putExtra(VideoService.EXTRA_CODEC, codecCode)
                    .putExtra(VideoService.EXTRA_ZOOM, prefs.getFloat("cam_zoom", 0f))
                    .putExtra(VideoService.EXTRA_TORCH, prefs.getBoolean("cam_torch", false))
                    .putExtra(VideoService.EXTRA_AE_LOCK, prefs.getBoolean("cam_ae_lock", false))
                    .putExtra(VideoService.EXTRA_EV, prefs.getInt("cam_ev", 0))
                    .putExtra(VideoService.EXTRA_WB, prefs.getString("cam_wb", "auto"))
                    .putExtra(VideoService.EXTRA_STAB, prefs.getBoolean("cam_stab", true))
                    .putExtra(VideoService.EXTRA_BITRATE_PROFILE, prefs.getString("cam_bitrate_profile", "balanced"))
                    .putExtra(VideoService.EXTRA_FOCUS_MODE, prefs.getString("cam_focus_mode", "auto"))
                    .putExtra(VideoService.EXTRA_FOCUS_DIST, prefs.getFloat("cam_focus_dist", 0f))
                    .putExtra(VideoService.EXTRA_ANTIBANDING, prefs.getString("cam_antibanding", "auto"))
                    .putExtra(VideoService.EXTRA_NR_MODE, prefs.getString("cam_nr_mode", "auto"))
                    .putExtra(VideoService.EXTRA_ISO, prefs.getInt("cam_iso", 0))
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
