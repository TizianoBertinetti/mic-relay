package com.micrelay

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.SharedPreferences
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
 * Control remoto: mantiene una conexión con la PC (JSON por líneas, ver pc-rust/src/control.rs), le cuenta qué
 * soporta el teléfono y en qué estado está, y ejecuta lo que la PC pide (iniciar/detener/cambiar
 * cámara, micrófono y parlante).
 */
class ControlService : Service() {

    companion object {
        const val ACTION_START = "com.micrelay.CTL_START"
        const val ACTION_STOP = "com.micrelay.CTL_STOP"
        const val EXTRA_HOST = "host"
        /** La persona lo apagó desde la notificación: no se vuelve a prender solo al abrir la app. */
        const val EXTRA_FORGET = "forget"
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
    private val updater by lazy { Updater(this) }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            if (intent.getBooleanExtra(EXTRA_FORGET, false)) Prefs.of(this).edit().putBoolean(Prefs.REMOTE, false).apply()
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
            NotificationChannel(CHANNEL_ID, getString(R.string.remote_title), NotificationManager.IMPORTANCE_LOW)
        )
        val openApp = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getService(
            this, 4, Intent(this, ControlService::class.java).setAction(ACTION_STOP).putExtra(EXTRA_FORGET, true),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification: Notification = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_menu_manage)
            .setContentTitle("Mic Relay")
            .setContentText(getString(R.string.notif_remote))
            .setContentIntent(openApp)
            .addAction(0, getString(R.string.disable), stop)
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
                    DeadPeer.watch(socket)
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
                updater.cancel()
                alive.set(false)
                runCatching { socket.close() }
            }
        }, "control-reader").also { it.start() }

        var last = ""
        var lastSent = 0L
        var mics = MicDevices.list(this)
        var lastMicsCheck = System.currentTimeMillis()
        while (session.active && alive.get()) {
            while (true) {
                val problem = Updater.outcomes.poll() ?: break
                send(JSONObject().put("evt", "update_error").put("msg", problem))
            }
            val json = stateJson()
            val text = json.toString()
            val now = System.currentTimeMillis()
            if (text != last || now - lastSent > 4_000) {
                send(json)
                last = text
                lastSent = now
            }
            // Un auricular recién conectado tiene que aparecer también en la PC
            if (now - lastMicsCheck > 3_000) {
                lastMicsCheck = now
                val current = MicDevices.list(this)
                if (current != mics) {
                    mics = current
                    send(JSONObject().put("evt", "mics").put("mics", micsJson(current)))
                }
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
                    .put("ev_step", cam.manual.evStep.toDouble())
                    .put("wb_manual", cam.manual.color != null)
                    .apply {
                        val shutter = cam.manual.shutterNs
                        if (!shutter.isEmpty()) put("shutter_range_us", JSONArray(listOf(shutter.first / 1000, shutter.last / 1000)))
                    }
                    .put("has_ois", cam.hasOis)
                    .put("has_eis", cam.hasEis)
            }
        )
        val (versionCode, version) = Updater.installedVersion(this)
        return JSONObject()
            .put("evt", "hello")
            .put("name", Build.MODEL)
            .put("version_code", versionCode)
            .put("version", version)
            .put("caps", JSONObject().put("back", lens(false)).put("front", lens(true)))
            .put("cameras", camerasJson)
            .put("mics", micsJson(MicDevices.list(this)))
    }

    private fun micsJson(mics: List<MicOption>) =
        JSONArray(mics.map { JSONObject().put("key", it.key).put("label", it.label) })

    private fun stateJson(): JSONObject {
        val prefs = Prefs.of(this)
        fun st(s: StreamState) = JSONObject().put("phase", s.phase.name).put("detail", s.detail)
        return JSONObject()
            .put("evt", "state")
            .put("mic", st(StreamService.state.value))
            .put("cam", st(VideoService.state.value))
            .put("spk", st(SpeakerService.state.value))
            .put(
                "cfg",
                JSONObject()
                    .put("camera_id", prefs.getString(Prefs.CAMERA_ID, ""))
                    .put("aspect", prefs.getString(Prefs.ASPECT, "16:9"))
                    .put("front", prefs.getBoolean(Prefs.FRONT, false))
                    .put("height", prefs.getInt(Prefs.HEIGHT, 720))
                    .put("fps", prefs.getInt(Prefs.FPS, 30))
                    .put("codec", prefs.getString(Prefs.CODEC, "h264"))
                    .put("quality", savedQuality(prefs))
                    .put("audio_mode", prefs.getString(Prefs.AUDIO_MODE, "pcm"))
                    .put("mic_key", prefs.getString(Prefs.MIC_KEY, ""))
                    .put("zoom", prefs.getFloat(Prefs.CAM_ZOOM, 0f).toDouble())
                    .put("torch", prefs.getBoolean(Prefs.CAM_TORCH, false))
                    .put("ae_lock", prefs.getBoolean(Prefs.CAM_AE_LOCK, false))
                    .put("ev", prefs.getInt(Prefs.CAM_EV, 0))
                    .put("wb", prefs.getString(Prefs.CAM_WB, "auto"))
                    .put("stab", prefs.getBoolean(Prefs.CAM_STAB, true))
                    .put("bitrate_profile", prefs.getString(Prefs.CAM_BITRATE_PROFILE, "balanced"))
                    .put("focus_mode", prefs.getString(Prefs.CAM_FOCUS_MODE, "auto"))
                    .put("focus_dist", prefs.getFloat(Prefs.CAM_FOCUS_DIST, 0f).toDouble())
                    .put("antibanding", prefs.getString(Prefs.CAM_ANTIBANDING, "auto"))
                    .put("nr_mode", prefs.getString(Prefs.CAM_NR_MODE, "auto"))
                    .put("iso", prefs.getInt(Prefs.CAM_ISO, 0))
                    .put("shutter_us", prefs.getLong(Prefs.CAM_SHUTTER_US, 0))
                    .put("awb_lock", prefs.getBoolean(Prefs.CAM_AWB_LOCK, false))
                    .put("wb_k", prefs.getInt(Prefs.CAM_WB_K, 5000))
                    .put("wb_tint", prefs.getInt(Prefs.CAM_WB_TINT, 0))
                    .put("black_screen", AppState.blackScreen.value),
            )
            .put("cam_auto", autoText(prefs))
            .put("cam_live", VideoService.live?.let {
                JSONObject().put("iso", it.iso).put("shutter_us", it.shutterNs / 1000).put("focus", it.focus.toDouble())
            })
            .put("battery", readBattery())
            .put("visible", AppState.visible)
    }

    @Volatile private var plannedAuto: Pair<String, String>? = null

    /** Lo que eligió el modo automático, o lo que va a elegir al arrancar; vacío en manual. */
    private fun autoText(prefs: SharedPreferences): String {
        val mode = savedQuality(prefs)
        if (mode == AutoQuality.MANUAL) return ""
        return VideoService.autoText.ifEmpty {
            val id = prefs.getString(Prefs.CAMERA_ID, "") ?: ""
            val front = prefs.getBoolean(Prefs.FRONT, false)
            val aspect = prefs.getString(Prefs.ASPECT, "16:9") ?: "16:9"
            // Se pregunta tres veces por segundo: solo se recalcula si cambió algo
            val key = "$mode|$id|$front|$aspect"
            plannedAuto?.takeIf { it.first == key }?.second
                ?: describe(autoPick(mode, CameraCaps.queryById(this, id, front), aspect)).also { plannedAuto = key to it }
        }
    }

    private fun result(ok: Boolean, msg: String) = JSONObject().put("evt", "result").put("ok", ok).put("msg", msg)

    // ------------------------------------------------------------------ órdenes

    private fun handle(cmd: JSONObject): JSONObject? {
        val prefs = Prefs.of(this)
        val action = cmd.optString("action")
        // Lista blanca de valores: aunque la PC esté autenticada, no se guarda cualquier cosa en las preferencias
        ControlCommands.problem(
            height = if (cmd.has("height")) cmd.optInt("height", -1) else null,
            fps = if (cmd.has("fps")) cmd.optInt("fps", -1) else null,
            codec = if (cmd.has("codec")) cmd.optString("codec") else null,
            mode = if (cmd.has("mode")) cmd.optString("mode") else null,
            mic = if (cmd.has("mic")) cmd.optString("mic") else null,
            shutterUs = if (cmd.has("shutter_us")) cmd.optLong("shutter_us", -1) else null,
            whiteK = if (cmd.has("wb_k")) cmd.optInt("wb_k", -1) else null,
            quality = if (cmd.has("quality")) cmd.optString("quality") else null,
            action = action,
        )?.let { return result(false, it) }
        return when (cmd.optString("cmd")) {
            "get_state" -> null
            "update" -> updater.handle(cmd)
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
                val hasStreamChange = cmd.has("camera_id") || cmd.has("aspect") || cmd.has("front") || cmd.has("height") || cmd.has("fps") || cmd.has("codec") || cmd.has("quality")
                val prevCamId = prefs.getString(Prefs.CAMERA_ID, "") ?: ""
                val prevAspect = prefs.getString(Prefs.ASPECT, "16:9") ?: "16:9"
                val prevFront = prefs.getBoolean(Prefs.FRONT, false)
                val prevHeight = prefs.getInt(Prefs.HEIGHT, 720)
                val prevFps = prefs.getInt(Prefs.FPS, 30)
                val prevCodec = prefs.getString(Prefs.CODEC, "h264")
                val prevQuality = savedQuality(prefs)
                val edit = prefs.edit()
                if (cmd.has("camera_id")) edit.putString(Prefs.CAMERA_ID, cmd.getString("camera_id"))
                if (cmd.has("aspect")) edit.putString(Prefs.ASPECT, if (cmd.getString("aspect") == "4:3") "4:3" else "16:9")
                if (cmd.has("front")) edit.putBoolean(Prefs.FRONT, cmd.getBoolean("front"))
                if (cmd.has("height")) edit.putInt(Prefs.HEIGHT, cmd.getInt("height"))
                if (cmd.has("fps")) edit.putInt(Prefs.FPS, cmd.getInt("fps"))
                if (cmd.has("codec")) edit.putString(Prefs.CODEC, cmd.getString("codec"))
                // Una PC anterior no conoce «quality»: si cambia algo de esto, quiere manejarlo a mano
                val byHand = cmd.has("height") && cmd.getInt("height") != prevHeight ||
                    cmd.has("fps") && cmd.getInt("fps") != prevFps || cmd.has("codec") && cmd.getString("codec") != prevCodec
                val quality = if (cmd.has("quality")) cmd.getString("quality") else if (byHand) AutoQuality.MANUAL else prevQuality
                edit.putString(Prefs.CAM_QUALITY, quality)
                if (cmd.has("zoom")) edit.putFloat(Prefs.CAM_ZOOM, cmd.getDouble("zoom").toFloat().coerceIn(0f, 1f))
                if (cmd.has("torch")) edit.putBoolean(Prefs.CAM_TORCH, cmd.getBoolean("torch"))
                if (cmd.has("ae_lock")) edit.putBoolean(Prefs.CAM_AE_LOCK, cmd.getBoolean("ae_lock"))
                if (cmd.has("ev")) edit.putInt(Prefs.CAM_EV, cmd.getInt("ev").coerceIn(-60, 60))
                if (cmd.has("wb")) edit.putString(Prefs.CAM_WB, cmd.getString("wb"))
                if (cmd.has("stab")) edit.putBoolean(Prefs.CAM_STAB, cmd.getBoolean("stab"))
                if (cmd.has("bitrate_profile")) edit.putString(Prefs.CAM_BITRATE_PROFILE, cmd.getString("bitrate_profile"))
                if (cmd.has("focus_mode")) edit.putString(Prefs.CAM_FOCUS_MODE, cmd.getString("focus_mode"))
                if (cmd.has("focus_dist")) edit.putFloat(Prefs.CAM_FOCUS_DIST, cmd.getDouble("focus_dist").toFloat().coerceIn(0f, 1f))
                if (cmd.has("antibanding")) edit.putString(Prefs.CAM_ANTIBANDING, cmd.getString("antibanding"))
                if (cmd.has("nr_mode")) edit.putString(Prefs.CAM_NR_MODE, cmd.getString("nr_mode"))
                if (cmd.has("iso")) edit.putInt(Prefs.CAM_ISO, cmd.getInt("iso").coerceIn(0, 102_400))
                if (cmd.has("shutter_us")) edit.putLong(Prefs.CAM_SHUTTER_US, cmd.getLong("shutter_us"))
                if (cmd.has("awb_lock")) edit.putBoolean(Prefs.CAM_AWB_LOCK, cmd.getBoolean("awb_lock"))
                if (cmd.has("wb_k")) edit.putInt(Prefs.CAM_WB_K, cmd.getInt("wb_k"))
                if (cmd.has("wb_tint")) edit.putInt(Prefs.CAM_WB_TINT, cmd.getInt("wb_tint").coerceIn(-100, 100))
                edit.apply()
                val running = VideoService.state.value.phase != Phase.IDLE
                if (action == "set" && !running) return result(true, "Ajustes guardados")
                val streamChanged = hasStreamChange && (
                    (prefs.getString(Prefs.CAMERA_ID, "") ?: "") != prevCamId ||
                    (prefs.getString(Prefs.ASPECT, "16:9") ?: "16:9") != prevAspect ||
                    prefs.getBoolean(Prefs.FRONT, false) != prevFront ||
                    prefs.getInt(Prefs.HEIGHT, 720) != prevHeight ||
                    prefs.getInt(Prefs.FPS, 30) != prevFps ||
                    prefs.getString(Prefs.CODEC, "h264") != prevCodec ||
                    quality != prevQuality
                )
                if (action == "set" && running && !streamChanged) {
                    val adj = Intent(this, VideoService::class.java)
                        .setAction(VideoService.ACTION_ADJUST)
                        .putExtra(VideoService.EXTRA_TORCH, prefs.getBoolean(Prefs.CAM_TORCH, false))
                        .putExtra(VideoService.EXTRA_AE_LOCK, prefs.getBoolean(Prefs.CAM_AE_LOCK, false))
                        .putExtra(VideoService.EXTRA_EV, prefs.getInt(Prefs.CAM_EV, 0))
                        .putExtra(VideoService.EXTRA_WB, prefs.getString(Prefs.CAM_WB, "auto"))
                        .putExtra(VideoService.EXTRA_STAB, prefs.getBoolean(Prefs.CAM_STAB, true))
                        .putExtra(VideoService.EXTRA_BITRATE_PROFILE, prefs.getString(Prefs.CAM_BITRATE_PROFILE, "balanced"))
                        .putExtra(VideoService.EXTRA_FOCUS_MODE, prefs.getString(Prefs.CAM_FOCUS_MODE, "auto"))
                        .putExtra(VideoService.EXTRA_FOCUS_DIST, prefs.getFloat(Prefs.CAM_FOCUS_DIST, 0f))
                        .putExtra(VideoService.EXTRA_ANTIBANDING, prefs.getString(Prefs.CAM_ANTIBANDING, "auto"))
                        .putExtra(VideoService.EXTRA_NR_MODE, prefs.getString(Prefs.CAM_NR_MODE, "auto"))
                        .putExtra(VideoService.EXTRA_ISO, prefs.getInt(Prefs.CAM_ISO, 0))
                        .putExtra(VideoService.EXTRA_SHUTTER_US, prefs.getLong(Prefs.CAM_SHUTTER_US, 0))
                        .putExtra(VideoService.EXTRA_AWB_LOCK, prefs.getBoolean(Prefs.CAM_AWB_LOCK, false))
                        .putExtra(VideoService.EXTRA_WB_K, prefs.getInt(Prefs.CAM_WB_K, 5000))
                        .putExtra(VideoService.EXTRA_WB_TINT, prefs.getInt(Prefs.CAM_WB_TINT, 0))
                    if (cmd.has("zoom_ratio")) {
                        adj.putExtra(VideoService.EXTRA_ZOOM_RATIO, cmd.getDouble("zoom_ratio").toFloat())
                    } else if (cmd.has("zoom")) {
                        adj.putExtra(VideoService.EXTRA_ZOOM, prefs.getFloat(Prefs.CAM_ZOOM, 0f))
                    }
                    startService(adj)
                    return result(true, "Controles aplicados")
                }
                val codecCode = when (prefs.getString(Prefs.CODEC, "h264")) {
                    "jpeg" -> VideoService.CODEC_JPEG
                    "hevc" -> VideoService.CODEC_HEVC
                    else -> VideoService.CODEC_H264
                }
                val intent = Intent(this, VideoService::class.java)
                    .setAction(VideoService.ACTION_START)
                    .putExtra(VideoService.EXTRA_HOST, host)
                    .putExtra(VideoService.EXTRA_PORT, Prefs.port(prefs.getString(Prefs.CAM_PORT, null), 5006))
                    .putExtra(VideoService.EXTRA_CAMERA_ID, prefs.getString(Prefs.CAMERA_ID, "") ?: "")
                    .putExtra(VideoService.EXTRA_ASPECT, prefs.getString(Prefs.ASPECT, "16:9") ?: "16:9")
                    .putExtra(VideoService.EXTRA_FRONT, prefs.getBoolean(Prefs.FRONT, false))
                    .putExtra(VideoService.EXTRA_QUALITY, quality)
                    .putExtra(VideoService.EXTRA_HEIGHT, prefs.getInt(Prefs.HEIGHT, 720))
                    .putExtra(VideoService.EXTRA_FPS, prefs.getInt(Prefs.FPS, 30))
                    .putExtra(VideoService.EXTRA_CODEC, codecCode)
                    .putExtra(VideoService.EXTRA_ZOOM, prefs.getFloat(Prefs.CAM_ZOOM, 0f))
                    .putExtra(VideoService.EXTRA_TORCH, prefs.getBoolean(Prefs.CAM_TORCH, false))
                    .putExtra(VideoService.EXTRA_AE_LOCK, prefs.getBoolean(Prefs.CAM_AE_LOCK, false))
                    .putExtra(VideoService.EXTRA_EV, prefs.getInt(Prefs.CAM_EV, 0))
                    .putExtra(VideoService.EXTRA_WB, prefs.getString(Prefs.CAM_WB, "auto"))
                    .putExtra(VideoService.EXTRA_STAB, prefs.getBoolean(Prefs.CAM_STAB, true))
                    .putExtra(VideoService.EXTRA_BITRATE_PROFILE, prefs.getString(Prefs.CAM_BITRATE_PROFILE, "balanced"))
                    .putExtra(VideoService.EXTRA_FOCUS_MODE, prefs.getString(Prefs.CAM_FOCUS_MODE, "auto"))
                    .putExtra(VideoService.EXTRA_FOCUS_DIST, prefs.getFloat(Prefs.CAM_FOCUS_DIST, 0f))
                    .putExtra(VideoService.EXTRA_ANTIBANDING, prefs.getString(Prefs.CAM_ANTIBANDING, "auto"))
                    .putExtra(VideoService.EXTRA_NR_MODE, prefs.getString(Prefs.CAM_NR_MODE, "auto"))
                    .putExtra(VideoService.EXTRA_ISO, prefs.getInt(Prefs.CAM_ISO, 0))
                    .putExtra(VideoService.EXTRA_SHUTTER_US, prefs.getLong(Prefs.CAM_SHUTTER_US, 0))
                    .putExtra(VideoService.EXTRA_AWB_LOCK, prefs.getBoolean(Prefs.CAM_AWB_LOCK, false))
                    .putExtra(VideoService.EXTRA_WB_K, prefs.getInt(Prefs.CAM_WB_K, 5000))
                    .putExtra(VideoService.EXTRA_WB_TINT, prefs.getInt(Prefs.CAM_WB_TINT, 0))
                launch(intent, running, "la cámara")
            }
            "mic" -> {
                if (action == "stop") return stop(StreamService::class.java, StreamService.ACTION_STOP, "el micrófono")
                val edit = prefs.edit()
                if (cmd.has("mode")) edit.putString(Prefs.AUDIO_MODE, cmd.getString("mode"))
                if (cmd.has("mic")) edit.putString(Prefs.MIC_KEY, cmd.getString("mic"))
                edit.apply()
                val running = StreamService.state.value.phase != Phase.IDLE
                if (action == "set" && !running) return result(true, "Ajustes guardados")
                val intent = Intent(this, StreamService::class.java)
                    .setAction(StreamService.ACTION_START)
                    .putExtra(StreamService.EXTRA_HOST, host)
                    .putExtra(StreamService.EXTRA_PORT, Prefs.port(prefs.getString(Prefs.MIC_PORT, null), 5005))
                    .putExtra(StreamService.EXTRA_MIC, prefs.getString(Prefs.MIC_KEY, "") ?: "")
                    .putExtra(
                        StreamService.EXTRA_MODE,
                        when (prefs.getString(Prefs.AUDIO_MODE, "pcm")) {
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
                    .putExtra(SpeakerService.EXTRA_PORT, Prefs.port(prefs.getString(Prefs.SPK_PORT, null), 5008))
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
