package com.micrelay

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.ImageFormat
import android.graphics.Rect
import android.graphics.YuvImage
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.CaptureResult
import android.hardware.camera2.TotalCaptureResult
import android.hardware.camera2.params.ColorSpaceTransform
import android.hardware.camera2.params.RggbChannelVector
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.util.Size
import android.view.Surface
import androidx.camera.camera2.interop.Camera2CameraControl
import androidx.camera.camera2.interop.Camera2CameraInfo
import androidx.camera.camera2.interop.Camera2Interop
import androidx.camera.camera2.interop.CaptureRequestOptions
import androidx.camera.camera2.interop.ExperimentalCamera2Interop
import androidx.camera.core.AspectRatio
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceOrientedMeteringPointFactory
import androidx.camera.core.SurfaceRequest
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleService
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.util.concurrent.Executors

/**
 * Manda la cámara a la PC por TCP, en H.264 (codificador por hardware) o en JPEG (compatibilidad).
 * Corre en primer plano y reconecta solo.
 *
 * Protocolo "CAM2": "CAM2" + codec(u8: 0 = JPEG, 1 = H.264, 2 = H.265) y luego, por paquete:
 * longitud(u32 BE) + rotación(u16 BE, grados horarios para verlo derecho) + flags(u8) + datos.
 * flags: bit0 = cámara frontal, bit1 = cuadro clave, bit2 = configuración (SPS/PPS de H.264),
 * bit3 = este teléfono entiende los pedidos de la PC.
 * La PC contesta [VideoPackets.REJECT_CODEC] si no puede con el códec (se sigue con el próximo) y
 * [VideoPackets.REQUEST_KEY] si necesita un cuadro clave.
 */
@androidx.annotation.OptIn(ExperimentalCamera2Interop::class)
class VideoService : LifecycleService() {

    companion object {
        const val ACTION_START = "com.micrelay.CAM_START"
        const val ACTION_ADJUST = "com.micrelay.CAM_ADJUST"
        const val ACTION_REFOCUS = "com.micrelay.CAM_REFOCUS"
        const val ACTION_STOP = "com.micrelay.CAM_STOP"
        const val EXTRA_HOST = "host"
        const val EXTRA_PORT = "port"
        const val EXTRA_CAMERA_ID = "camera_id"
        const val EXTRA_ASPECT = "aspect"
        const val EXTRA_FRONT = "front"
        const val EXTRA_QUALITY = "quality"
        const val EXTRA_HEIGHT = "height"
        const val EXTRA_FPS = "fps"
        const val EXTRA_CODEC = "codec"
        const val EXTRA_ZOOM = "zoom"
        const val EXTRA_ZOOM_RATIO = "zoom_ratio"
        const val EXTRA_TORCH = "torch"
        const val EXTRA_AE_LOCK = "ae_lock"
        const val EXTRA_EV = "ev"
        const val EXTRA_WB = "wb"
        const val EXTRA_STAB = "stab"
        const val EXTRA_BITRATE_PROFILE = "bitrate_profile"
        const val EXTRA_FOCUS_MODE = "focus_mode"
        const val EXTRA_FOCUS_DIST = "focus_dist"
        const val EXTRA_ANTIBANDING = "antibanding"
        const val EXTRA_NR_MODE = "nr_mode"
        const val EXTRA_ISO = "iso"
        const val EXTRA_SHUTTER_US = "shutter_us"
        const val EXTRA_AWB_LOCK = "awb_lock"
        const val EXTRA_WB_K = "wb_k"
        const val EXTRA_WB_TINT = "wb_tint"

        const val CODEC_JPEG = 0
        const val CODEC_H264 = 1
        const val CODEC_HEVC = 2

        private const val CHANNEL_ID = "cam_stream"
        private const val NOTIFICATION_ID = 2
        private const val MAX_BACKOFF_MS = 5_000L

        private const val JPEG_QUALITY_MAX = 82
        private const val JPEG_QUALITY_MIN = 40

        /** Sin PC durante este tiempo se suelta la cámara: grabar para nadie gasta batería y calienta. */
        private const val PARK_AFTER_NS = 30_000_000_000L

        private const val CAMERA_RETRY_MIN_MS = 2_000L
        private const val CAMERA_RETRY_MAX_MS = 10_000L
        private val _state = MutableStateFlow(StreamState())
        val state: StateFlow<StreamState> = _state

        /** Lo que la cámara está usando de verdad; null si no transmite. [focus] va de 0 (lejos) a 1 (cerca). */
        class Live(val iso: Int, val shutterNs: Long, val focus: Float)

        @Volatile var live: Live? = null
            private set

        /** Lo que eligió el modo automático en esta transmisión, en palabras; vacío si no hay o es manual. */
        @Volatile var autoText = ""
            private set
    }

    /** Conexión viva: la usan el analizador/codificador para escribir paquetes. */
    private class Sink(val socket: Socket, val out: OutputStream, val codec: Int) {
        @Volatile var alive = true
        @Volatile var rejected = false
        /** Solo con H.264 y H.265: el codificador no espera a la red. */
        val queue = SendQueue()
    }

    @Volatile private var running = false
    private var foregrounded = false
    @Volatile private var sink: Sink? = null
    private val sendLock = Any()
    private val runner = SessionRunner("cam-stream")
    private val analysisExecutor = Executors.newSingleThreadExecutor()
    private var cameraProvider: ProcessCameraProvider? = null
    private var boundCamera: Camera? = null
    private val applied = AppliedControls()
    private val zoomQueue = LatestWins<Zoom> { zoom, done -> sendZoom(zoom, done) }

    // Ajustes de la sesión
    private var cameraId = ""
    private var aspect = "16:9"
    private var front = false
    private var targetFps = 30
    private var targetHeight = 720
    @Volatile private var codec = CODEC_H264
    /** Se muestra al lado del estado si la PC no pudo con el códec elegido. */
    @Volatile private var codecNote = ""
    @Volatile private var zoomRatio = 0f
    @Volatile private var zoomRatioExact = 0f
    @Volatile private var torchEnabled = false
    @Volatile private var aeLockEnabled = false
    @Volatile private var evIndex = 0
    @Volatile private var wbMode = "auto"
    @Volatile private var stabEnabled = true
    @Volatile private var bitrateProfile = "balanced"
    @Volatile private var focusMode = "auto"
    @Volatile private var focusDist = 0f
    @Volatile private var antibandingMode = "auto"
    @Volatile private var nrMode = "auto"
    @Volatile private var manualIso = 0
    @Volatile private var manualShutterNs = 0L
    @Volatile private var awbLocked = false
    @Volatile private var whiteK = 5000
    @Volatile private var whiteTint = 0
    private var manual = ManualCaps()
    /** Pasa el color del sensor a sRGB: sale del balance automático y hace falta para el manual. */
    @Volatile private var colorTransform: ColorSpaceTransform? = null
    private var minFocusDist = 0f
    private var target = ""
    @Volatile private var rotation = 0
    private var hasOis = false

    /** Lo pedido, o menos si el celular está caliente. */
    @Volatile private var activeFps = 30
    /** Tope del sensor: si es mayor que [activeFps], el codificador descarta los cuadros de más. */
    @Volatile private var sensorFps = 0
    /** La cámara se soltó porque no hay PC (solo se toca en el hilo principal). */
    private var parked = false
    private var thermalListener: PowerManager.OnThermalStatusChangedListener? = null

    // Estadísticas (resolución, fps y Mbps reales)
    private var outW = 0
    private var outH = 0
    private var statFrames = 0
    private var statBytes = 0L
    private var statStartNs = 0L

    // Calidad automática
    private var quality = AutoQuality.MANUAL
    private var lens = CameraCaps.FALLBACK
    private var guard = AutoGuard()
    private var usableCodecs = Encoders.preferred
    private var hasFineModes = false
    /** ISO por segundos de exposición que está usando la cámara: mide cuánta luz falta. */
    @Volatile private var light = 0f

    // JPEG
    private val jpegClock = FrameClock()
    private var jpegQuality = JPEG_QUALITY_MAX
    private var fastFrames = 0
    private var nv21 = ByteArray(0)
    private val jpegOut = ByteArrayOutputStream(512 * 1024)

    // H.264
    private var encoder: MediaCodec? = null
    private var encSurface: Surface? = null
    private var encThread: Thread? = null
    @Volatile private var encRunning = false
    @Volatile private var encId = 0
    @Volatile private var configBytes: ByteArray? = null
    @Volatile private var bitrate = BitrateControl(0)

    override fun onCreate() {
        super.onCreate()
        if (Build.VERSION.SDK_INT >= 29) {
            val listener = PowerManager.OnThermalStatusChangedListener(::onThermalStatus)
            getSystemService(PowerManager::class.java).addThermalStatusListener(mainExecutor, listener)
            thermalListener = listener
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        super.onStartCommand(intent, flags, startId)
        if (intent?.action == ACTION_STOP) {
            stopStreaming()
            stopSelf()
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_REFOCUS) {
            ContextCompat.getMainExecutor(this).execute { triggerRefocus() }
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_ADJUST) {
            if (intent.hasExtra(EXTRA_ZOOM)) {
                zoomRatio = intent.getFloatExtra(EXTRA_ZOOM, zoomRatio)
                zoomRatioExact = 0f
            }
            if (intent.hasExtra(EXTRA_ZOOM_RATIO)) {
                zoomRatioExact = intent.getFloatExtra(EXTRA_ZOOM_RATIO, 0f)
            }
            if (intent.hasExtra(EXTRA_TORCH)) torchEnabled = intent.getBooleanExtra(EXTRA_TORCH, torchEnabled)
            if (intent.hasExtra(EXTRA_AE_LOCK)) aeLockEnabled = intent.getBooleanExtra(EXTRA_AE_LOCK, aeLockEnabled)
            if (intent.hasExtra(EXTRA_EV)) evIndex = intent.getIntExtra(EXTRA_EV, evIndex)
            if (intent.hasExtra(EXTRA_WB)) wbMode = intent.getStringExtra(EXTRA_WB) ?: wbMode
            if (intent.hasExtra(EXTRA_STAB)) stabEnabled = intent.getBooleanExtra(EXTRA_STAB, stabEnabled)
            if (intent.hasExtra(EXTRA_FOCUS_MODE)) focusMode = intent.getStringExtra(EXTRA_FOCUS_MODE) ?: focusMode
            if (intent.hasExtra(EXTRA_FOCUS_DIST)) focusDist = intent.getFloatExtra(EXTRA_FOCUS_DIST, focusDist).coerceIn(0f, 1f)
            if (intent.hasExtra(EXTRA_ANTIBANDING)) antibandingMode = intent.getStringExtra(EXTRA_ANTIBANDING) ?: antibandingMode
            if (intent.hasExtra(EXTRA_NR_MODE)) nrMode = intent.getStringExtra(EXTRA_NR_MODE) ?: nrMode
            if (intent.hasExtra(EXTRA_ISO)) manualIso = intent.getIntExtra(EXTRA_ISO, manualIso).coerceAtLeast(0)
            readManual(intent)
            if (intent.hasExtra(EXTRA_BITRATE_PROFILE)) {
                val bp = intent.getStringExtra(EXTRA_BITRATE_PROFILE) ?: bitrateProfile
                if (bp != bitrateProfile) {
                    bitrateProfile = bp
                    if (outW > 0 && outH > 0) {
                        bitrate.retarget(bitrateFor(outW, outH))
                        setEncoderBitrate(bitrate.target)
                    }
                }
            }
            ContextCompat.getMainExecutor(this).execute { applyCameraControls() }
            return START_NOT_STICKY
        }
        val host = intent?.getStringExtra(EXTRA_HOST)
        val port = intent?.getIntExtra(EXTRA_PORT, 0) ?: 0
        if (host.isNullOrBlank() || port !in 1..65535) {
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
        stopStreaming()
        cameraId = intent?.getStringExtra(EXTRA_CAMERA_ID) ?: ""
        aspect = intent?.getStringExtra(EXTRA_ASPECT) ?: "16:9"
        front = intent?.getBooleanExtra(EXTRA_FRONT, false) ?: false
        targetHeight = intent?.getIntExtra(EXTRA_HEIGHT, 720) ?: 720
        targetFps = (intent?.getIntExtra(EXTRA_FPS, 30) ?: 30).coerceIn(1, 120)
        codec = intent?.getIntExtra(EXTRA_CODEC, CODEC_H264) ?: CODEC_H264
        codecNote = ""
        quality = intent?.getStringExtra(EXTRA_QUALITY)?.takeIf { it in AutoQuality.MODES } ?: AutoQuality.MANUAL
        lens = CameraCaps.queryById(this, cameraId, front)
        hasFineModes = CameraCaps.hasFineModes(this, cameraId, front)
        usableCodecs = Encoders.preferred
        guard = AutoGuard().apply { onHeat(thermalStatus()) }
        light = 0f
        if (quality == AutoQuality.MANUAL) autoText = "" else applyPick()
        activeFps = CameraTiming.coolFps(targetFps, thermalStatus())
        zoomRatio = intent?.getFloatExtra(EXTRA_ZOOM, 0f) ?: 0f
        zoomRatioExact = intent?.getFloatExtra(EXTRA_ZOOM_RATIO, 0f) ?: 0f
        torchEnabled = intent?.getBooleanExtra(EXTRA_TORCH, false) ?: false
        aeLockEnabled = intent?.getBooleanExtra(EXTRA_AE_LOCK, false) ?: false
        evIndex = intent?.getIntExtra(EXTRA_EV, 0) ?: 0
        wbMode = intent?.getStringExtra(EXTRA_WB) ?: "auto"
        stabEnabled = intent?.getBooleanExtra(EXTRA_STAB, true) ?: true
        bitrateProfile = intent?.getStringExtra(EXTRA_BITRATE_PROFILE) ?: "balanced"
        focusMode = intent?.getStringExtra(EXTRA_FOCUS_MODE) ?: "auto"
        focusDist = intent?.getFloatExtra(EXTRA_FOCUS_DIST, 0f)?.coerceIn(0f, 1f) ?: 0f
        antibandingMode = intent?.getStringExtra(EXTRA_ANTIBANDING) ?: "auto"
        nrMode = intent?.getStringExtra(EXTRA_NR_MODE) ?: "auto"
        manualIso = intent?.getIntExtra(EXTRA_ISO, 0)?.coerceAtLeast(0) ?: 0
        manualShutterNs = 0
        awbLocked = false
        intent?.let(::readManual)
        startStreaming(host.trim(), port)
        return START_NOT_STICKY
    }

    private fun readManual(intent: Intent) {
        if (intent.hasExtra(EXTRA_SHUTTER_US)) manualShutterNs = intent.getLongExtra(EXTRA_SHUTTER_US, 0) * 1000
        if (intent.hasExtra(EXTRA_AWB_LOCK)) awbLocked = intent.getBooleanExtra(EXTRA_AWB_LOCK, false)
        if (intent.hasExtra(EXTRA_WB_K)) whiteK = intent.getIntExtra(EXTRA_WB_K, 5000)
        if (intent.hasExtra(EXTRA_WB_TINT)) whiteTint = intent.getIntExtra(EXTRA_WB_TINT, 0)
    }

    override fun onDestroy() {
        if (Build.VERSION.SDK_INT >= 29) {
            thermalListener?.let { getSystemService(PowerManager::class.java).removeThermalStatusListener(it) }
        }
        stopStreaming()
        analysisExecutor.shutdown()
        super.onDestroy()
    }

    // ------------------------------------------------------------------ servicio

    private fun enterForeground() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, getString(R.string.channel_camera), NotificationManager.IMPORTANCE_LOW)
        )
        val openApp = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getService(
            this, 2, Intent(this, VideoService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification: Notification = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_menu_camera)
            .setContentTitle("Mic Relay")
            .setContentText(getString(R.string.notif_camera))
            .setContentIntent(openApp)
            .addAction(0, getString(R.string.stop), stop)
            .setOngoing(true)
            .build()
        val type = if (Build.VERSION.SDK_INT >= 30) ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA else 0
        ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, type)
    }

    private fun startStreaming(host: String, port: Int) {
        running = true
        parked = false
        resetStats()
        jpegQuality = JPEG_QUALITY_MAX
        _state.value = StreamState(Phase.CONNECTING, "$host:$port")
        bindCamera()
        var locks: SessionLocks? = null
        runner.start(setup = { locks = it.track(SessionLocks(this, "cam")) }) { session ->
            connectLoop(session, locks!!, host, port)
        }
    }

    private fun stopStreaming() {
        running = false
        main.removeCallbacks(retryCamera)
        cameraRetryMs = CAMERA_RETRY_MIN_MS
        runner.stop() // cierra el socket y suelta los locks sin esperar al hilo
        sink?.let {
            it.alive = false
            it.queue.close()
        }
        sink = null
        ContextCompat.getMainExecutor(this).execute {
            boundCamera = null
            cameraProvider?.unbindAll()
            cameraProvider = null
            stopEncoder()
        }
        autoText = ""
        live = null
        _state.value = StreamState(Phase.IDLE)
    }

    // ------------------------------------------------------------------ cámara

    private fun thermalStatus(): Int =
        if (Build.VERSION.SDK_INT >= 29) getSystemService(PowerManager::class.java).currentThermalStatus else 0

    /** Con el celular muy caliente baja los fps antes de que el sistema corte la cámara; al enfriarse vuelve. */
    private fun onThermalStatus(status: Int) {
        if (guard.onHeat(status) && quality != AutoQuality.MANUAL) return replan()
        val fps = CameraTiming.coolFps(targetFps, status)
        // Recién sube cuando se enfrió de verdad: si no, estaría cambiando a cada rato
        if (!running || fps == activeFps || (fps > activeFps && status > PowerManager.THERMAL_STATUS_LIGHT)) return
        activeFps = fps
        if (!parked) bindCamera()
    }

    /** Pone lo que corresponde a las condiciones de ahora. Devuelve si hay que rearmar la cámara. */
    private fun applyPick(): Boolean {
        val pick = autoPick(quality, lens, aspect, usableCodecs, guard.limits)
        autoText = describe(pick)
        val fps = CameraTiming.coolFps(pick.fps, guard.limits.heat)
        if (pick.size.height == targetHeight && fps == activeFps && pick.codec == codec) return false
        targetHeight = pick.size.height
        targetFps = pick.fps
        activeFps = fps
        codec = pick.codec
        return true
    }

    private fun replan() {
        if (!running) return
        if (!applyPick()) applyCameraControls() else if (!parked) bindCamera()
    }

    /** Un códec que no se puede usar acá o en la PC. Devuelve el que sigue, o null si ya no queda ninguno. */
    private fun skipCodec(bad: Int): Int? {
        if (quality == AutoQuality.MANUAL) return VideoPackets.fallback(bad)
        if (bad == CODEC_JPEG) return null
        usableCodecs = usableCodecs - bad
        applyPick()
        return codec
    }

    /** Anota cuánta luz junta la cámara; alcanza con mirar un cuadro cada tanto. */
    private val lightMeter = object : CameraCaptureSession.CaptureCallback() {
        override fun onCaptureCompleted(session: CameraCaptureSession, request: CaptureRequest, result: TotalCaptureResult) {
            if (result.frameNumber % 15 != 0L) return
            val iso = result.get(CaptureResult.SENSOR_SENSITIVITY) ?: return
            val exposure = result.get(CaptureResult.SENSOR_EXPOSURE_TIME) ?: return
            val focus = if (minFocusDist > 0f) (result.get(CaptureResult.LENS_FOCUS_DISTANCE) ?: 0f) / minFocusDist else 0f
            live = Live(iso, exposure, focus.coerceIn(0f, 1f))
            result.get(CaptureResult.COLOR_CORRECTION_TRANSFORM)?.let {
                if (result.get(CaptureResult.CONTROL_AWB_MODE) != CaptureResult.CONTROL_AWB_MODE_OFF) {
                    val first = colorTransform == null
                    colorTransform = it
                    // El balance a mano necesita esta matriz, que recién llega con los primeros cuadros
                    if (first && wbMode == "manual") main.post { applyCameraControls() }
                }
            }
            // A mano, lo que junta la cámara no dice cuánta luz hay
            if (result.get(CaptureResult.CONTROL_AE_MODE) == CaptureResult.CONTROL_AE_MODE_OFF) return
            val boost = result.get(CaptureResult.CONTROL_POST_RAW_SENSITIVITY_BOOST) ?: 100
            light = iso * (boost / 100f) * (exposure / 1e9f)
        }
    }

    private fun parkCamera() {
        if (!running || parked) return
        parked = true
        boundCamera = null
        cameraProvider?.unbindAll()
    }

    private fun unparkCamera() {
        if (!running || !parked) return
        parked = false
        bindCamera()
    }

    private val main = android.os.Handler(android.os.Looper.getMainLooper())
    private val retryCamera = Runnable { if (running && !parked) bindCamera() }
    private var cameraRetryMs = CAMERA_RETRY_MIN_MS

    /** Otra app puede tener la cámara: se vuelve a probar sola, cada vez más espaciado. */
    private fun cameraFailed(e: Exception) {
        _state.value = StreamState(Phase.RETRYING, e.message ?: "No se pudo abrir la cámara")
        main.removeCallbacks(retryCamera)
        main.postDelayed(retryCamera, cameraRetryMs)
        cameraRetryMs = (cameraRetryMs * 2).coerceAtMost(CAMERA_RETRY_MAX_MS)
    }

    private fun bindCamera() {
        main.removeCallbacks(retryCamera)
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            if (!running || parked) return@addListener
            val provider = try {
                future.get()
            } catch (e: Exception) {
                return@addListener cameraFailed(e)
            }
            guard.restarted()
            cameraProvider = provider
            val is43 = aspect == "4:3"
            val size = lens.sizeFor(targetHeight, aspect)
            val fallbackW = if (is43) targetHeight * 4 / 3 else targetHeight * 16 / 9
            val requested = Size(size?.width ?: fallbackW, size?.height ?: targetHeight)
            val aspectRatio = if (is43) AspectRatio.RATIO_4_3 else AspectRatio.RATIO_16_9
            val selector = ResolutionSelector.Builder()
                .setAspectRatioStrategy(AspectRatioStrategy(aspectRatio, AspectRatioStrategy.FALLBACK_RULE_AUTO))
                .setResolutionStrategy(ResolutionStrategy(requested, ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
                .build()
            val range = CameraCaps.fpsRange(this, front, activeFps, cameraId)
            sensorFps = range?.upper ?: 0
            hasOis = CameraCaps.hasOis(this, cameraId, front)
            minFocusDist = CameraCaps.minFocusDistance(this, cameraId, front)
            manual = CameraCaps.manual(this, cameraId, front)
            val camera = if (cameraId.isNotBlank()) {
                val wantedId = cameraId
                val wantedFacing = if (front) CameraCharacteristics.LENS_FACING_FRONT else CameraCharacteristics.LENS_FACING_BACK
                CameraSelector.Builder()
                    .addCameraFilter { cameras ->
                        val exact = cameras.filter {
                            runCatching { Camera2CameraInfo.from(it).cameraId == wantedId }.getOrDefault(false)
                        }
                        if (exact.isNotEmpty()) {
                            exact
                        } else {
                            cameras.filter {
                                runCatching {
                                    Camera2CameraInfo.from(it).getCameraCharacteristic(CameraCharacteristics.LENS_FACING) == wantedFacing
                                }.getOrDefault(false)
                            }.take(1)
                        }
                    }
                    .build()
            } else {
                if (front) CameraSelector.DEFAULT_FRONT_CAMERA else CameraSelector.DEFAULT_BACK_CAMERA
            }
            try {
                provider.unbindAll()
                if (codec == CODEC_H264 || codec == CODEC_HEVC) {
                    val builder = Preview.Builder().setResolutionSelector(selector)
                    val interop = Camera2Interop.Extender(builder)
                    range?.let { interop.setCaptureRequestOption(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it) }
                    interop.setSessionCaptureCallback(lightMeter)
                    val preview = builder.build()
                    preview.setSurfaceProvider(analysisExecutor, ::onSurfaceRequest)
                    boundCamera = provider.bindToLifecycle(this, camera, preview)
                } else {
                    val builder = ImageAnalysis.Builder()
                        .setResolutionSelector(selector)
                        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    val interop = Camera2Interop.Extender(builder)
                    range?.let { interop.setCaptureRequestOption(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it) }
                    interop.setSessionCaptureCallback(lightMeter)
                    val analysis = builder.build()
                    analysis.setAnalyzer(analysisExecutor, ::onJpegFrame)
                    boundCamera = provider.bindToLifecycle(this, camera, analysis)
                }
                // Una cámara recién abierta no tiene ninguno de los ajustes
                applied.clear()
                zoomQueue.reset()
                applyCameraControls()
                cameraRetryMs = CAMERA_RETRY_MIN_MS
            } catch (e: Exception) {
                cameraFailed(e)
            }
        }, ContextCompat.getMainExecutor(this))
    }

    private fun triggerRefocus() {
        val cam = boundCamera ?: return
        runCatching {
            val factory = SurfaceOrientedMeteringPointFactory(1f, 1f)
            val center = factory.createPoint(0.5f, 0.5f)
            val action = FocusMeteringAction.Builder(center, FocusMeteringAction.FLAG_AF or FocusMeteringAction.FLAG_AE)
                .build()
            cam.cameraControl.startFocusAndMetering(action)
        }
    }

    private fun sendZoom(zoom: Zoom, done: () -> Unit) {
        val cam = boundCamera ?: return done()
        val sent = runCatching {
            if (zoom.exact > 0f) {
                val zs = cam.cameraInfo.zoomState.value
                val minZ = zs?.minZoomRatio ?: 1f
                val maxZ = zs?.maxZoomRatio ?: 4f
                cam.cameraControl.setZoomRatio(zoom.exact.coerceIn(minZ, maxZ))
            } else {
                cam.cameraControl.setLinearZoom(zoom.linear.coerceIn(0f, 1f))
            }
        }.getOrNull() ?: return done()
        // Avisa cuando la cámara ya entrega cuadros con ese zoom, o si lo descartó
        sent.addListener({ done() }, ContextCompat.getMainExecutor(this))
    }

    /** Le manda a la cámara solo lo que cambió: cada pedido ocupa cuadros, y repetirlos atrasa al zoom que se arrastra. */
    private fun applyCameraControls() {
        val cam = boundCamera ?: return
        val zoom = Zoom(zoomRatioExact, zoomRatio)
        if (applied.changed("zoom", zoom)) zoomQueue.offer(zoom)
        runCatching {
            if (cam.cameraInfo.hasFlashUnit() && applied.changed("torch", torchEnabled)) {
                cam.cameraControl.enableTorch(torchEnabled)
            }
        }
        val byHand = (manualIso > 0 || manualShutterNs > 0) && !manual.shutterNs.isEmpty()
        if (!byHand) {
            runCatching {
                val exp = cam.cameraInfo.exposureState
                if (exp.isExposureCompensationSupported) {
                    val r = exp.exposureCompensationRange
                    val index = evIndex.coerceIn(r.lower, r.upper)
                    if (applied.changed("ev", index)) cam.cameraControl.setExposureCompensationIndex(index)
                }
            }
        }
        runCatching {
            val white = if (wbMode == "manual") manual.color?.let { ManualColor.gains(it, whiteK, whiteTint) } else null
            val transform = colorTransform
            val awb = when (if (white != null && transform != null) "manual" else wbMode) {
                "manual" -> if (white == null || transform == null) CaptureRequest.CONTROL_AWB_MODE_AUTO else CaptureRequest.CONTROL_AWB_MODE_OFF
                "daylight" -> CaptureRequest.CONTROL_AWB_MODE_DAYLIGHT
                "cloudy" -> CaptureRequest.CONTROL_AWB_MODE_CLOUDY_DAYLIGHT
                "incandescent" -> CaptureRequest.CONTROL_AWB_MODE_INCANDESCENT
                "fluorescent" -> CaptureRequest.CONTROL_AWB_MODE_FLUORESCENT
                "shade" -> CaptureRequest.CONTROL_AWB_MODE_SHADE
                else -> CaptureRequest.CONTROL_AWB_MODE_AUTO
            }
            // Las dos a la vez se molestan (documentado en Camera2). La óptica no recorta ni agrega demora
            val stab = if (stabEnabled && !hasOis) {
                CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE_ON
            } else {
                CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE_OFF
            }
            val ois = if (stabEnabled && hasOis) {
                CaptureRequest.LENS_OPTICAL_STABILIZATION_MODE_ON
            } else {
                CaptureRequest.LENS_OPTICAL_STABILIZATION_MODE_OFF
            }
            val ab = when (antibandingMode) {
                "50hz" -> CaptureRequest.CONTROL_AE_ANTIBANDING_MODE_50HZ
                "60hz" -> CaptureRequest.CONTROL_AE_ANTIBANDING_MODE_60HZ
                "off" -> CaptureRequest.CONTROL_AE_ANTIBANDING_MODE_OFF
                else -> CaptureRequest.CONTROL_AE_ANTIBANDING_MODE_AUTO
            }
            // Los modos finos pueden bajar los fps: solo a pedido o si se eligió nitidez y se comprobó que rinden
            val sharp = quality == AutoQuality.SHARP && nrMode == "auto" && !guard.limits.plain
            val fine = hasFineModes && (nrMode == "hq" || sharp)
            val edge = if (fine) CaptureRequest.EDGE_MODE_HIGH_QUALITY else CaptureRequest.EDGE_MODE_FAST
            val nr = if (fine) CaptureRequest.NOISE_REDUCTION_MODE_HIGH_QUALITY else when (nrMode) {
                "off" -> CaptureRequest.NOISE_REDUCTION_MODE_OFF
                else -> CaptureRequest.NOISE_REDUCTION_MODE_FAST
            }
            val builder = CaptureRequestOptions.Builder()
                .setCaptureRequestOption(CaptureRequest.CONTROL_AWB_MODE, awb)
                .setCaptureRequestOption(CaptureRequest.CONTROL_AWB_LOCK, awbLocked)
                .setCaptureRequestOption(CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE, stab)
                .setCaptureRequestOption(CaptureRequest.LENS_OPTICAL_STABILIZATION_MODE, ois)
                .setCaptureRequestOption(CaptureRequest.CONTROL_AE_ANTIBANDING_MODE, ab)
                .setCaptureRequestOption(CaptureRequest.NOISE_REDUCTION_MODE, nr)
                .setCaptureRequestOption(CaptureRequest.EDGE_MODE, edge)

            if (white != null && transform != null) {
                builder
                    .setCaptureRequestOption(CaptureRequest.COLOR_CORRECTION_MODE, CaptureRequest.COLOR_CORRECTION_MODE_TRANSFORM_MATRIX)
                    .setCaptureRequestOption(CaptureRequest.COLOR_CORRECTION_TRANSFORM, transform)
                    .setCaptureRequestOption(
                        CaptureRequest.COLOR_CORRECTION_GAINS, RggbChannelVector(white[0], white[1], white[1], white[2]),
                    )
            }
            val exposure = if (byHand) {
                val (iso, shutter) = CameraTiming.manualExposure(
                    manualIso, manualShutterNs, light, activeFps, manual.iso, manual.shutterNs, antibandingMode,
                )
                builder
                    .setCaptureRequestOption(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_OFF)
                    .setCaptureRequestOption(CaptureRequest.SENSOR_SENSITIVITY, iso)
                    .setCaptureRequestOption(CaptureRequest.SENSOR_EXPOSURE_TIME, shutter)
                    // Sin exposición automática el rango de fps no rige: el ritmo sale de acá
                    .setCaptureRequestOption(CaptureRequest.SENSOR_FRAME_DURATION, 1_000_000_000L / activeFps)
                listOf(iso, shutter, activeFps)
            } else {
                builder
                    .setCaptureRequestOption(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_ON)
                    .setCaptureRequestOption(CaptureRequest.CONTROL_AE_LOCK, aeLockEnabled)
                listOf(aeLockEnabled)
            }

            val focus = if (focusMode == "manual" && minFocusDist > 0f) focusDist.coerceIn(0f, 1f) * minFocusDist else null
            if (focus != null) {
                builder
                    .setCaptureRequestOption(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_OFF)
                    .setCaptureRequestOption(CaptureRequest.LENS_FOCUS_DISTANCE, focus)
            } else {
                builder.setCaptureRequestOption(
                    CaptureRequest.CONTROL_AF_MODE,
                    CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO,
                )
            }
            val options = listOf(awb, awbLocked, stab, ois, ab, nr, edge, white?.toList(), transform, exposure, focus)
            if (applied.changed("options", options)) {
                Camera2CameraControl.from(cam.cameraControl).setCaptureRequestOptions(builder.build())
            }
        }
    }

    // ------------------------------------------------------------------ H.264

    private fun onSurfaceRequest(request: SurfaceRequest) {
        val res = request.resolution
        val surface = try {
            startEncoder(res.width, res.height)
        } catch (e: Exception) {
            null
        }
        if (surface == null) {  // si H.265 falla, bajar a H.264; si H.264 falla, caer a JPEG
            request.willNotProvideSurface()
            ContextCompat.getMainExecutor(this).execute {
                codec = skipCodec(codec) ?: CODEC_JPEG
                if (running) bindCamera()
            }
            return
        }
        outW = res.width
        outH = res.height
        request.setTransformationInfoListener(analysisExecutor) { info -> rotation = info.rotationDegrees }
        val myId = encId
        // Cuando CameraX suelta esta superficie, detener solo este codificador (no uno más nuevo)
        request.provideSurface(surface, analysisExecutor) { if (encId == myId) stopEncoder() }
    }

    /** ~10 Mbps a 1080p30 en modo equilibrado, proporcional a píxeles, fps y perfil de bitrate. */
    private fun bitrateFor(w: Int, h: Int): Int {
        val mult = when {
            bitrateProfile == "eco" -> 0.55
            bitrateProfile == "high" || quality == AutoQuality.SHARP -> 1.45
            else -> 1.0
        }
        val hevcMult = if (codec == CODEC_HEVC) 0.72 else 1.0
        val scaled = 10_000_000.0 * (w.toLong() * h) / (1920.0 * 1080.0) * (activeFps / 30.0) * mult * hevcMult
        val top = minOf(60_000_000, Encoders.bitrateRange(codec)?.last ?: Int.MAX_VALUE)
        return scaled.toInt().coerceIn(900_000, maxOf(900_000, top))
    }

    @Synchronized
    private fun startEncoder(w: Int, h: Int): Surface {
        stopEncoder()
        val mime = if (codec == CODEC_HEVC) MediaFormat.MIMETYPE_VIDEO_HEVC else MediaFormat.MIMETYPE_VIDEO_AVC
        // Si el equipo no acepta los ajustes finos, vale más H.264 común que caer a JPEG
        return runCatching { openEncoder(mime, w, h, tuned = true) }.getOrElse { openEncoder(mime, w, h, tuned = false) }
    }

    private fun openEncoder(mime: String, w: Int, h: Int, tuned: Boolean): Surface {
        val control = BitrateControl(bitrateFor(w, h))
        val c = MediaCodec.createEncoderByType(mime)
        try {
            val format = MediaFormat.createVideoFormat(mime, w, h).apply {
                setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
                setInteger(MediaFormat.KEY_BIT_RATE, control.target)
                setInteger(MediaFormat.KEY_FRAME_RATE, activeFps)
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2)
                setInteger(MediaFormat.KEY_PRIORITY, 0)  // tiempo real
                if (Build.VERSION.SDK_INT >= 29) setInteger(MediaFormat.KEY_PREPEND_HEADER_TO_SYNC_FRAMES, 1)
                if (Build.VERSION.SDK_INT >= 29 && sensorFps > activeFps) {
                    setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, activeFps.toFloat())
                }
                if (tuned) tune(c.codecInfo.getCapabilitiesForType(mime))
            }
            c.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            val surface = c.createInputSurface()
            c.start()
            encoder = c
            encSurface = surface
            encRunning = true
            encId++
            bitrate = control
            val mine = codec
            encThread = Thread({ drainLoop(c, mine) }, "cam-enc").also { it.start() }
            return surface
        } catch (e: Exception) {
            runCatching { c.release() }
            throw e
        }
    }

    /** Bitrate constante y salida sin espera, si el codificador los ofrece. */
    private fun MediaFormat.tune(caps: MediaCodecInfo.CodecCapabilities) {
        val cbr = MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_CBR
        if (caps.encoderCapabilities?.isBitrateModeSupported(cbr) == true) setInteger(MediaFormat.KEY_BITRATE_MODE, cbr)
        if (Build.VERSION.SDK_INT >= 30) setInteger(MediaFormat.KEY_LATENCY, 1)
    }

    private fun setEncoderBitrate(value: Int) {
        runCatching {
            encoder?.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, value) })
        }
    }

    @Synchronized
    private fun stopEncoder() {
        if (encoder == null) return
        encRunning = false
        encThread?.join(1_000)
        encThread = null
        runCatching { encoder?.stop() }
        runCatching { encoder?.release() }
        runCatching { encSurface?.release() }
        encoder = null
        encSurface = null
        configBytes = null
    }

    private fun requestKeyFrame() {
        if (codec != CODEC_H264 && codec != CODEC_HEVC) return
        runCatching {
            encoder?.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) })
        }
    }

    /** [mine] es el códec de este codificador: si cambió, lo que todavía salga no va a la conexión nueva. */
    private fun drainLoop(c: MediaCodec, mine: Int) {
        val info = MediaCodec.BufferInfo()
        try {
            while (encRunning) {
                val index = c.dequeueOutputBuffer(info, 100_000)
                if (index < 0) continue
                val data = ByteArray(info.size)
                c.getOutputBuffer(index)?.let {
                    it.position(info.offset)
                    it.limit(info.offset + info.size)
                    it.get(data)
                }
                c.releaseOutputBuffer(index, false)
                if (info.size == 0 || codec != mine) continue
                if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                    configBytes = data
                    enqueue(data, VideoPackets.FLAG_CONFIG)
                } else {
                    val key = info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                    enqueue(data, if (key) VideoPackets.FLAG_KEY else 0)
                }
            }
        } catch (e: IllegalStateException) {
            // Si lo detuvimos nosotros, salir. Si falló solo, rearmar la cámara con un codificador nuevo
            if (encRunning && c === encoder) main.post { if (running && c === encoder) cameraFailed(e) }
        }
    }

    private fun enqueue(data: ByteArray, flags: Int) {
        val s = sink ?: return
        // El códec va en la cabecera de la conexión: si cambió (falló el codificador), hay que reconectar
        if (VideoPackets.mustReconnect(s.codec, codec)) return drop(s)
        if (s.queue.offer(SendQueue.Packet(data, flags, System.nanoTime())) == SendQueue.Offer.FLUSHED) requestKeyFrame()
    }

    /** Saca la cola a la red en su propio hilo y ajusta el bitrate con lo que tarda. Termina al cerrarse la cola. */
    private fun startSender(s: Sink) {
        Thread({
            while (true) {
                val packet = s.queue.take() ?: break
                if (synchronized(sendLock) { writeLocked(s, packet.data, packet.flags) } < 0) break
                if (packet.flags and VideoPackets.FLAG_CONFIG != 0) continue
                val now = System.nanoTime()
                countFrame(packet.data.size + 7)
                bitrate.onSent(packet.data.size + 7, now - packet.bornNs, now)?.let(::setEncoderBitrate)
            }
        }, "cam-send").apply { isDaemon = true }.start()
    }

    // ------------------------------------------------------------------ JPEG

    private fun onJpegFrame(image: ImageProxy) {
        image.use {
            val s = sink ?: return
            val interval = 1_000_000_000L / activeFps
            if (!jpegClock.accept(System.nanoTime(), activeFps)) return

            outW = image.width
            outH = image.height
            val jpeg = encodeJpeg(image)
            rotation = image.imageInfo.rotationDegrees
            if (VideoPackets.mustReconnect(s.codec, codec)) return drop(s)
            val write = synchronized(sendLock) { writeLocked(s, jpeg, VideoPackets.FLAG_KEY) }
            if (write < 0) return
            countFrame(jpeg.size + 7)
            // Calidad adaptativa: baja si el WiFi se atasca, sube cuando hay margen
            if (write > interval * 8 / 10) {
                jpegQuality = maxOf(JPEG_QUALITY_MIN, jpegQuality - 8)
                fastFrames = 0
            } else if (write < interval * 3 / 10 && ++fastFrames >= 60) {
                jpegQuality = minOf(JPEG_QUALITY_MAX, jpegQuality + 4)
                fastFrames = 0
            }
        }
    }

    /** YUV_420_888 -> NV21 -> JPEG. Camino rápido: en casi todos los teléfonos el plano V ya viene como VUVU... */
    private fun encodeJpeg(image: ImageProxy): ByteArray {
        val w = image.width
        val h = image.height
        val size = w * h * 3 / 2
        if (nv21.size != size) nv21 = ByteArray(size)
        val (y, u, v) = image.planes

        val yBuf = y.buffer
        if (y.rowStride == w) {
            yBuf.get(nv21, 0, w * h)
        } else {
            for (row in 0 until h) {
                yBuf.position(row * y.rowStride)
                yBuf.get(nv21, row * w, w)
            }
        }

        val uBuf = u.buffer
        val vBuf = v.buffer
        if (v.pixelStride == 2 && u.pixelStride == 2 && v.rowStride == w && vBuf.remaining() >= w * h / 2 - 1) {
            vBuf.get(nv21, w * h, minOf(w * h / 2, vBuf.remaining()))
            nv21[size - 1] = uBuf.get(uBuf.limit() - 1)  // al plano V le falta el último byte de U
        } else {
            var pos = w * h
            for (row in 0 until h / 2) {
                for (col in 0 until w / 2) {
                    nv21[pos++] = vBuf.get(row * v.rowStride + col * v.pixelStride)
                    nv21[pos++] = uBuf.get(row * u.rowStride + col * u.pixelStride)
                }
            }
        }

        jpegOut.reset()
        YuvImage(nv21, ImageFormat.NV21, w, h, null).compressToJpeg(Rect(0, 0, w, h), jpegQuality, jpegOut)
        return jpegOut.toByteArray()
    }

    // ------------------------------------------------------------------ red

    private fun drop(s: Sink) {
        s.alive = false
        s.queue.close()
        runCatching { s.socket.close() }
    }

    /** Escribe un paquete a la PC (con [sendLock]). Devuelve cuánto tardó (ns), o -1 si no hay conexión. */
    private fun writeLocked(s: Sink, data: ByteArray, flags: Int): Long {
        if (!s.alive) return -1
        val t0 = System.nanoTime()
        return try {
            val header = ByteBuffer.allocate(7)
                .putInt(data.size)
                .putShort(rotation.toShort())
                .put((flags or VideoPackets.FLAG_REQUESTS or if (front) VideoPackets.FLAG_FRONT else 0).toByte())
                .array()
            s.out.write(header)
            s.out.write(data)
            s.out.flush()
            System.nanoTime() - t0
        } catch (e: IOException) {
            drop(s)
            -1
        }
    }

    private fun resetStats() {
        statFrames = 0
        statBytes = 0
        statStartNs = 0
    }

    /** Cada segundo publica resolución, fps y Mbps reales (los que salen de verdad, no los pedidos). */
    private fun countFrame(bytes: Int) {
        val now = System.nanoTime()
        if (statStartNs == 0L) statStartNs = now
        statFrames++
        statBytes += bytes
        val elapsed = now - statStartNs
        if (elapsed >= 1_000_000_000L) {
            val fps = (statFrames * 1e9 / elapsed).toInt()
            val mbps = statBytes * 8 / (elapsed / 1e3)
            val name = VideoPackets.codecName(codec)
            val heatNote = when {
                autoText.isNotEmpty() -> " · $autoText"
                activeFps < targetFps -> getString(R.string.heat_note)
                else -> ""
            }
            if (running) _state.value = StreamState(Phase.STREAMING, "$target · ${outW}×${outH} · $fps fps · ${"%.1f".format(mbps)} Mbps · $name$codecNote$heatNote")
            if (running && quality != AutoQuality.MANUAL) {
                val share = if (codec != CODEC_JPEG && bitrate.target > 0) bitrate.current.toFloat() / bitrate.target else 1f
                val fine = quality == AutoQuality.SHARP && hasFineModes && nrMode == "auto"
                if (guard.onSecond(fps, activeFps, share, light, fine)) {
                    ContextCompat.getMainExecutor(this).execute(::replan)
                }
            }
            statFrames = 0
            statBytes = 0
            statStartNs = now
        }
    }

    private fun publish(session: Session, state: StreamState) = session.ifActive { _state.value = state }

    /** Atiende lo que pide la PC (ver [VideoPackets]). Termina al cerrarse el socket. */
    private fun watchPc(link: SecureLink, s: Sink) {
        Thread({
            try {
                var msg = link.input.read()
                while (msg == VideoPackets.REQUEST_KEY) {
                    requestKeyFrame()
                    msg = link.input.read()
                }
                s.rejected = msg == VideoPackets.REJECT_CODEC
            } catch (e: IOException) {
                // cerrada o cortada
            }
            drop(s) // cerrar el socket destraba una escritura en curso
        }, "cam-watch").apply { isDaemon = true }.start()
    }

    /** La PC no puede decodificar [rejected]: se rearma la cámara con el siguiente y se reconecta. */
    private fun useNextCodec(session: Session, rejected: Int) {
        val next = skipCodec(rejected)
        val name = VideoPackets.codecName(rejected)
        if (next == null) {
            publish(session, StreamState(Phase.RETRYING, getString(R.string.codec_rejected_last, name)))
            return
        }
        session.ifActive {
            codecNote = getString(R.string.codec_rejected_note, name)
            if (codec == rejected || quality != AutoQuality.MANUAL) {
                codec = next
                configBytes = null
                ContextCompat.getMainExecutor(this).execute { if (running) bindCamera() }
            }
            _state.value = StreamState(
                Phase.RETRYING, getString(R.string.codec_rejected, name, VideoPackets.codecName(next)),
            )
        }
    }

    private fun connectLoop(session: Session, locks: SessionLocks, host: String, port: Int) {
        var backoffMs = 1_000L
        var lastPcNs = System.nanoTime()
        while (session.active) {
            if (System.nanoTime() - lastPcNs > PARK_AFTER_NS) ContextCompat.getMainExecutor(this).execute { parkCamera() }
            publish(session, StreamState(Phase.CONNECTING, "$host:$port"))
            var connected = false
            var own: Sink? = null
            try {
                session.using(Socket()) { socket ->
                    socket.tcpNoDelay = true
                    socket.keepAlive = true
                    // Unos 100 ms de video: más grande solo junta cuadros que van a llegar tarde
                    socket.sendBufferSize = (bitrate.target / 80).coerceIn(128 * 1024, 256 * 1024)
                    socket.connect(InetSocketAddress(host, port), 4_000)
                    DeadPeer.watch(socket)
                    val link = Auth.handshake(socket, "cam", Auth.key(this))
                    val out = link.output
                    val s = Sink(socket, out, codec)
                    own = s
                    synchronized(sendLock) {
                        out.write("CAM2".toByteArray())
                        out.write(s.codec)
                        out.flush()
                    }
                    // Primero [sink]: una configuración que salga justo ahora no se pierde (repetirla no molesta)
                    session.ifActive { sink = s }
                    configBytes?.let { s.queue.offer(SendQueue.Packet(it, VideoPackets.FLAG_CONFIG, System.nanoTime())) }
                    if (s.codec != CODEC_JPEG) startSender(s)
                    watchPc(link, s)
                    ContextCompat.getMainExecutor(this).execute { unparkCamera() }
                    requestKeyFrame()
                    connected = true
                    locks.update(true)
                    target = "$host:$port"
                    resetStats()
                    publish(session, StreamState(Phase.STREAMING, target))
                    while (session.active && s.alive) {
                        Thread.sleep(200)
                        locks.update(true)
                    }
                    if (s.rejected) useNextCodec(session, s.codec)
                    else publish(session, StreamState(Phase.RETRYING, "Se perdió la conexión"))
                }
            } catch (e: IOException) {
                publish(session, StreamState(Phase.RETRYING, Errors.human(e)))
                // Sin la clave del QR no tiene sentido reintentar: se para y la app pide escanearlo
                if (e is Auth.NotPaired) {
                    stopSelf()
                    return
                }
            } catch (e: RuntimeException) {
                // Un error del sistema no debe cerrar la app: se reintenta
                publish(session, StreamState(Phase.RETRYING, e.message ?: e.javaClass.simpleName))
            } finally {
                own?.queue?.close()
                if (sink === own) sink = null // nunca la conexión de una sesión más nueva
            }
            if (connected) {
                backoffMs = 1_000L
                lastPcNs = System.nanoTime()
            }
            var waited = 0L
            while (session.active && waited < backoffMs) {
                Thread.sleep(100)
                waited += 100
                locks.update(false)
            }
            backoffMs = minOf(backoffMs * 2, MAX_BACKOFF_MS)
        }
    }
}
