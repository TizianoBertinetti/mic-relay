package com.micrelay

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.io.DataInputStream
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket

/**
 * Usa el teléfono como parlante de la PC: se conecta a la PC y reproduce el audio que ella captura.
 * Corre como servicio en primer plano y reconecta solo.
 *
 * Protocolo: "SPK1" + sampleRate(u32 BE) + canales(u8) + bits(u8 = 16), y luego PCM 16-bit LE entrelazado.
 */
class SpeakerService : Service() {

    companion object {
        const val ACTION_START = "com.micrelay.SPK_START"
        const val ACTION_STOP = "com.micrelay.SPK_STOP"
        const val EXTRA_HOST = "host"
        const val EXTRA_PORT = "port"

        private const val CHANNEL_ID = "spk_stream"
        private const val NOTIFICATION_ID = 3
        private const val MAX_BACKOFF_MS = 5_000L
        private const val CHUNK_MS = 20
        private const val MAX_BACKLOG_MS = 150  // si se acumula más que esto, se descarta lo viejo
        private const val KEEP_BACKLOG_MS = 40

        private val _state = MutableStateFlow(StreamState())
        val state: StateFlow<StreamState> = _state
    }

    @Volatile private var running = false
    private var foregrounded = false
    private var worker: Thread? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopPlayback()
            stopSelf()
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
        stopPlayback()
        acquireLocks()
        running = true
        _state.value = StreamState(Phase.CONNECTING, "${host.trim()}:$port")
        worker = Thread({ playLoop(host.trim(), port) }, "speaker").also { it.start() }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        stopPlayback()
        super.onDestroy()
    }

    private fun enterForeground() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Parlante", NotificationManager.IMPORTANCE_LOW)
        )
        val openApp = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getService(
            this, 3, Intent(this, SpeakerService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification: Notification = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_lock_silent_mode_off)
            .setContentTitle("Mic Relay")
            .setContentText("Reproduciendo el audio de la PC")
            .setContentIntent(openApp)
            .addAction(0, "Detener", stop)
            .setOngoing(true)
            .build()
        val type = if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK else 0
        ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, type)
    }

    private fun stopPlayback() {
        running = false
        worker?.join(2_000)
        worker = null
        releaseLocks()
        _state.value = StreamState(Phase.IDLE)
    }

    private fun playLoop(host: String, port: Int) {
        var backoffMs = 1_000L
        val target = "$host:$port"
        while (running) {
            _state.value = StreamState(Phase.CONNECTING, target)
            var connected = false
            try {
                Socket().use { socket ->
                    socket.tcpNoDelay = true
                    socket.keepAlive = true
                    socket.soTimeout = 5_000
                    socket.connect(InetSocketAddress(host, port), 4_000)
                    val link = Auth.handshake(socket, "spk", Auth.key(this))
                    connected = true
                    play(DataInputStream(link.input), target)
                }
            } catch (e: IOException) {
                // Sin la clave del QR no tiene sentido reintentar: se para y la app pide escanearlo
                if (e is Auth.NotPaired) {
                    running = false
                    stopSelf()
                }
                _state.value = StreamState(Phase.RETRYING, e.message ?: e.javaClass.simpleName)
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

    private fun play(input: DataInputStream, target: String) {
        val magic = ByteArray(4).also { input.readFully(it) }
        if (String(magic) != "SPK1") throw IOException("La PC no respondió como parlante")
        val rate = input.readInt()
        val channels = input.readUnsignedByte()
        input.readUnsignedByte()  // bits: siempre 16
        if (rate !in 8_000..192_000 || channels !in 1..2) throw IOException("La PC mandó un formato de audio inválido")
        val mask = if (channels >= 2) AudioFormat.CHANNEL_OUT_STEREO else AudioFormat.CHANNEL_OUT_MONO
        val frameBytes = (if (channels >= 2) 2 else 1) * 2
        val minBuffer = AudioTrack.getMinBufferSize(rate, mask, AudioFormat.ENCODING_PCM_16BIT)
        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build()
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setSampleRate(rate)
                    .setChannelMask(mask)
                    .build()
            )
            .setBufferSizeInBytes(maxOf(minBuffer, rate * frameBytes / 10))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
            .build()
        val chunk = ByteArray(rate * CHUNK_MS / 1000 * frameBytes)
        val maxBacklog = rate * MAX_BACKLOG_MS / 1000 * frameBytes
        val keepBacklog = rate * KEEP_BACKLOG_MS / 1000 * frameBytes
        try {
            track.play()
            _state.value = StreamState(
                Phase.STREAMING, "$target · ${rate / 1000} kHz · ${if (channels >= 2) "estéreo" else "mono"}"
            )
            while (running) {
                // Si el WiFi entregó una ráfaga y se acumuló audio, tirar lo viejo para no sumar demora
                val available = input.available()
                if (available > maxBacklog) {
                    val drop = (available - keepBacklog) / frameBytes * frameBytes
                    var left = drop.toLong()
                    while (left > 0) {
                        val skipped = input.skip(left)
                        if (skipped <= 0) break
                        left -= skipped
                    }
                }
                input.readFully(chunk)  // bloques completos: no se desalinean los canales
                track.write(chunk, 0, chunk.size)
            }
        } finally {
            runCatching { track.stop() }
            track.release()
        }
    }

    private fun acquireLocks() {
        val power = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "micrelay:speaker").apply {
            setReferenceCounted(false)
            acquire(10 * 60 * 60 * 1000L) // tope de 10 h: si algo falla, no queda tomado para siempre
        }
        val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        val mode = if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY
        else @Suppress("DEPRECATION") WifiManager.WIFI_MODE_FULL_HIGH_PERF
        wifiLock = wifi.createWifiLock(mode, "micrelay:spkwifi").apply {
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
