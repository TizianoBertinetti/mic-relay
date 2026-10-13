package com.micrelay

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.io.IOException
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer

enum class Phase { IDLE, CONNECTING, STREAMING, RETRYING }

data class StreamState(val phase: Phase = Phase.IDLE, val detail: String = "")

/**
 * Captura el micrófono y lo envía por TCP al receptor de la PC.
 * Corre como servicio en primer plano y reconecta solo, sin límite de tiempo.
 *
 * Protocolo: cabecera "MIC1" + sampleRate(int32 BE) + canales(1) + bits(16), luego PCM LE.
 */
class StreamService : Service() {

    companion object {
        const val ACTION_START = "com.micrelay.START"
        const val ACTION_STOP = "com.micrelay.STOP"
        const val EXTRA_HOST = "host"
        const val EXTRA_PORT = "port"

        private const val SAMPLE_RATE = 48_000
        private const val FRAME_MS = 20
        private const val CHANNEL_ID = "mic_stream"
        private const val NOTIFICATION_ID = 1
        private const val MAX_BACKOFF_MS = 5_000L

        private val _state = MutableStateFlow(StreamState())
        val state: StateFlow<StreamState> = _state
    }

    @Volatile private var running = false
    private var worker: Thread? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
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
        startStreaming(host.trim(), port)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        stopStreaming()
        super.onDestroy()
    }

    private fun enterForeground() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Transmisión del micrófono", NotificationManager.IMPORTANCE_LOW)
        )
        val openApp = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getService(
            this, 1, Intent(this, StreamService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification: Notification = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .setContentTitle("Mic Relay")
            .setContentText("Transmitiendo el micrófono a la PC")
            .setContentIntent(openApp)
            .addAction(0, "Detener", stop)
            .setOngoing(true)
            .build()
        val type = if (Build.VERSION.SDK_INT >= 30) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0
        ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, type)
    }

    private fun startStreaming(host: String, port: Int) {
        acquireLocks()
        running = true
        worker = Thread({ streamLoop(host, port) }, "mic-stream").also { it.start() }
    }

    private fun stopStreaming() {
        running = false
        worker?.join(2_000)
        worker = null
        releaseLocks()
        _state.value = StreamState(Phase.IDLE)
    }

    private fun acquireLocks() {
        val power = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "micrelay:stream").apply {
            setReferenceCounted(false)
            acquire()
        }
        val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        val mode = if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY
        else @Suppress("DEPRECATION") WifiManager.WIFI_MODE_FULL_HIGH_PERF
        wifiLock = wifi.createWifiLock(mode, "micrelay:wifi").apply {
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

    private fun streamLoop(host: String, port: Int) {
        var backoffMs = 1_000L
        while (running) {
            _state.value = StreamState(Phase.CONNECTING, "$host:$port")
            var connected = false
            try {
                Socket().use { socket ->
                    socket.tcpNoDelay = true
                    socket.keepAlive = true
                    socket.sendBufferSize = 32 * 1024 // acota la latencia si el WiFi se atasca
                    socket.connect(InetSocketAddress(host, port), 4_000)
                    connected = true
                    val out = socket.getOutputStream()
                    out.write(header())
                    out.flush()
                    capture(out, "$host:$port")
                }
            } catch (e: IOException) {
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

    private fun header(): ByteArray =
        ByteBuffer.allocate(10).put("MIC1".toByteArray()).putInt(SAMPLE_RATE).put(1).put(16).array()

    private fun capture(out: OutputStream, target: String) {
        val frameBytes = SAMPLE_RATE * FRAME_MS / 1000 * 2
        val minBuffer = AudioRecord.getMinBufferSize(
            SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT,
        )
        val record = AudioRecord(
            MediaRecorder.AudioSource.MIC, SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT, maxOf(minBuffer, frameBytes * 4),
        )
        if (record.state != AudioRecord.STATE_INITIALIZED) {
            record.release()
            throw IOException("No se pudo abrir el micrófono")
        }
        try {
            record.startRecording()
            _state.value = StreamState(Phase.STREAMING, target)
            val buffer = ByteArray(frameBytes)
            while (running) {
                val read = record.read(buffer, 0, buffer.size)
                if (read > 0) out.write(buffer, 0, read)
                else if (read < 0) throw IOException("Error de audio ($read)")
            }
        } finally {
            runCatching { record.stop() }
            record.release()
        }
    }
}
