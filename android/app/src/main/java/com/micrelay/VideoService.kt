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
import android.hardware.camera2.CaptureRequest
import android.graphics.YuvImage
import android.net.wifi.WifiManager
import android.os.Build
import android.os.PowerManager
import android.util.Size
import androidx.camera.camera2.interop.Camera2Interop
import androidx.camera.camera2.interop.ExperimentalCamera2Interop
import androidx.camera.core.AspectRatio
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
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
 * Manda la cámara a la PC como fotogramas JPEG por TCP. Corre en primer plano y reconecta solo.
 *
 * Protocolo: "CAM1" y luego, por cada fotograma: longitud(u32 BE) + rotación(u16 BE, grados que
 * hay que girar para verlo derecho) + flags(u8, bit0 = cámara frontal) + JPEG.
 */
class VideoService : LifecycleService() {

    companion object {
        const val ACTION_START = "com.micrelay.CAM_START"
        const val ACTION_STOP = "com.micrelay.CAM_STOP"
        const val EXTRA_HOST = "host"
        const val EXTRA_PORT = "port"
        const val EXTRA_FRONT = "front"
        const val EXTRA_HEIGHT = "height"
        const val EXTRA_FPS = "fps"

        private const val CHANNEL_ID = "cam_stream"
        private const val NOTIFICATION_ID = 2
        private const val MAX_BACKOFF_MS = 5_000L
        private const val JPEG_QUALITY = 75

        private val _state = MutableStateFlow(StreamState())
        val state: StateFlow<StreamState> = _state
    }

    /** Conexión viva: la usa el analizador de cámara para escribir fotogramas. */
    private class Sink(val socket: Socket, val out: OutputStream) {
        @Volatile var alive = true
    }

    @Volatile private var running = false
    @Volatile private var sink: Sink? = null
    private var worker: Thread? = null
    private val analysisExecutor = Executors.newSingleThreadExecutor()
    private var cameraProvider: ProcessCameraProvider? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var nextDueNs = 0L
    private var front = false
    private var targetFps = 30
    private var target = ""
    private var statFrames = 0
    private var statStartNs = 0L

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        super.onStartCommand(intent, flags, startId)
        if (intent?.action == ACTION_STOP) {
            stopStreaming()
            stopSelf()
            return START_NOT_STICKY
        }
        val host = intent?.getStringExtra(EXTRA_HOST)
        val port = intent?.getIntExtra(EXTRA_PORT, 0) ?: 0
        if (host.isNullOrBlank() || port !in 1..65535) {
            stopSelf()
            return START_NOT_STICKY
        }
        enterForeground()
        stopStreaming()
        front = intent?.getBooleanExtra(EXTRA_FRONT, false) ?: false
        val height = intent?.getIntExtra(EXTRA_HEIGHT, 720) ?: 720
        targetFps = intent?.getIntExtra(EXTRA_FPS, 30) ?: 30
        startStreaming(host.trim(), port, height)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        stopStreaming()
        analysisExecutor.shutdown()
        super.onDestroy()
    }

    private fun enterForeground() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Transmisión de la cámara", NotificationManager.IMPORTANCE_LOW)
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
            .setContentText("Transmitiendo la cámara a la PC")
            .setContentIntent(openApp)
            .addAction(0, "Detener", stop)
            .setOngoing(true)
            .build()
        val type = if (Build.VERSION.SDK_INT >= 30) ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA else 0
        ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, type)
    }

    private fun startStreaming(host: String, port: Int, height: Int) {
        acquireLocks()
        running = true
        _state.value = StreamState(Phase.CONNECTING, "$host:$port")
        bindCamera(height)
        worker = Thread({ connectLoop(host, port) }, "cam-stream").also { it.start() }
    }

    private fun stopStreaming() {
        running = false
        sink?.let { it.alive = false; runCatching { it.socket.close() } }
        worker?.join(2_000)
        worker = null
        sink = null
        ContextCompat.getMainExecutor(this).execute {
            cameraProvider?.unbindAll()
            cameraProvider = null
        }
        releaseLocks()
        _state.value = StreamState(Phase.IDLE)
    }

    @androidx.annotation.OptIn(ExperimentalCamera2Interop::class)
    private fun bindCamera(height: Int) {
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            if (!running) return@addListener
            val provider = future.get()
            cameraProvider = provider
            val size = CameraCaps.query(this, front).sizeFor(height)
            val requested = Size(size?.width ?: (height * 16 / 9), size?.height ?: height)
            val builder = ImageAnalysis.Builder()
            CameraCaps.fpsRange(this, front, targetFps)?.let {
                Camera2Interop.Extender(builder).setCaptureRequestOption(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it)
            }
            val analysis = builder
                .setResolutionSelector(
                    ResolutionSelector.Builder()
                        .setAspectRatioStrategy(AspectRatioStrategy(AspectRatio.RATIO_16_9, AspectRatioStrategy.FALLBACK_RULE_AUTO))
                        .setResolutionStrategy(
                            ResolutionStrategy(requested, ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
                        )
                        .build()
                )
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
            analysis.setAnalyzer(analysisExecutor, ::onFrame)
            val selector = if (front) CameraSelector.DEFAULT_FRONT_CAMERA else CameraSelector.DEFAULT_BACK_CAMERA
            try {
                provider.unbindAll()
                provider.bindToLifecycle(this, selector, analysis)
            } catch (e: Exception) {
                _state.value = StreamState(Phase.RETRYING, e.message ?: "No se pudo abrir la cámara")
            }
        }, ContextCompat.getMainExecutor(this))
    }

    private fun onFrame(image: ImageProxy) {
        image.use {
            val target = sink ?: return
            val now = System.nanoTime()
            // Reloj de cuadros con tolerancia: tolera el jitter de la cámara sin tirar cuadros de más
            val interval = 1_000_000_000L / targetFps
            if (nextDueNs == 0L) nextDueNs = now
            if (now + interval / 4 < nextDueNs) return
            nextDueNs += interval
            if (nextDueNs < now) nextDueNs = now + interval  // se atrasó: resincroniza
            val jpeg = encodeJpeg(image)
            val header = ByteBuffer.allocate(7)
                .putInt(jpeg.size)
                .putShort(image.imageInfo.rotationDegrees.toShort())
                .put(if (front) 1 else 0)
                .array()
            try {
                target.out.write(header)
                target.out.write(jpeg)
                target.out.flush()
                reportStats(image.width, image.height, now)
            } catch (e: IOException) {
                target.alive = false
                runCatching { target.socket.close() }
            }
        }
    }

    /** Cada segundo publica resolución y fps reales (los que salen de verdad, no los pedidos). */
    private fun reportStats(w: Int, h: Int, nowNs: Long) {
        if (statStartNs == 0L) statStartNs = nowNs
        statFrames++
        if (nowNs - statStartNs >= 1_000_000_000L) {
            val fps = (statFrames * 1e9 / (nowNs - statStartNs)).toInt()
            _state.value = StreamState(Phase.STREAMING, "$target · ${w}×${h} · $fps fps")
            statFrames = 0
            statStartNs = nowNs
        }
    }

    private var nv21 = ByteArray(0)
    private val jpegOut = ByteArrayOutputStream(512 * 1024)

    /** YUV_420_888 -> NV21 -> JPEG. Camino rápido: en casi todos los teléfonos el plano V ya viene como VUVU... */
    private fun encodeJpeg(image: ImageProxy): ByteArray {
        val w = image.width
        val h = image.height
        val size = w * h * 3 / 2
        if (nv21.size != size) nv21 = ByteArray(size)
        val (y, u, v) = image.planes

        // Luminancia
        val yBuf = y.buffer
        if (y.rowStride == w) {
            yBuf.get(nv21, 0, w * h)
        } else {
            for (row in 0 until h) {
                yBuf.position(row * y.rowStride)
                yBuf.get(nv21, row * w, w)
            }
        }

        // Crominancia
        val uBuf = u.buffer
        val vBuf = v.buffer
        if (v.pixelStride == 2 && u.pixelStride == 2 && v.rowStride == w && vBuf.remaining() >= w * h / 2 - 1) {
            val chroma = w * h / 2
            vBuf.get(nv21, w * h, minOf(chroma, vBuf.remaining()))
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
        YuvImage(nv21, ImageFormat.NV21, w, h, null).compressToJpeg(Rect(0, 0, w, h), JPEG_QUALITY, jpegOut)
        return jpegOut.toByteArray()
    }

    private fun connectLoop(host: String, port: Int) {
        var backoffMs = 1_000L
        while (running) {
            _state.value = StreamState(Phase.CONNECTING, "$host:$port")
            var connected = false
            var socket: Socket? = null
            try {
                socket = Socket().apply {
                    tcpNoDelay = true
                    keepAlive = true
                    sendBufferSize = 256 * 1024
                    connect(InetSocketAddress(host, port), 4_000)
                }
                val out = socket.getOutputStream()
                out.write("CAM1".toByteArray())
                out.flush()
                val s = Sink(socket, out)
                sink = s
                connected = true
                target = "$host:$port"
                statFrames = 0
                statStartNs = 0L
                _state.value = StreamState(Phase.STREAMING, target)
                while (running && s.alive) Thread.sleep(200)
                if (running) _state.value = StreamState(Phase.RETRYING, "Se perdió la conexión")
            } catch (e: IOException) {
                _state.value = StreamState(Phase.RETRYING, e.message ?: e.javaClass.simpleName)
            } finally {
                sink = null
                runCatching { socket?.close() }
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

    private fun acquireLocks() {
        val power = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "micrelay:cam").apply {
            setReferenceCounted(false)
            acquire()
        }
        val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        val mode = if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY
        else @Suppress("DEPRECATION") WifiManager.WIFI_MODE_FULL_HIGH_PERF
        wifiLock = wifi.createWifiLock(mode, "micrelay:camwifi").apply {
            setReferenceCounted(false)
            acquire()
        }
    }

    private fun releaseLocks() {
        wakeLock?.takeIf { it.isHeld }?.release()
        wifiLock?.takeIf { it.isHeld }?.release()
        wakeLock = null
        wifiLock = null
    }
}
