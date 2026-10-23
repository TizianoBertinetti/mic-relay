package com.micrelay

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaCodecList
import android.media.MediaFormat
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
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer

enum class Phase { IDLE, CONNECTING, STREAMING, RETRYING }

data class StreamState(val phase: Phase = Phase.IDLE, val detail: String = "")

/**
 * Captura el micrófono y lo envía al receptor de la PC. Corre como servicio en primer plano y
 * reconecta solo, sin límite de tiempo.
 *
 * Modos: PCM por TCP (máxima calidad), Opus por TCP (~10x menos datos) y Opus por UDP (menos demora).
 *
 * TCP: cabecera "MIC2" + sampleRate(int32 BE) + canales(1) + bits(16) + códec(0 PCM, 1 Opus), y luego PCM
 * LE sin fin u Opus con cada paquete precedido de su largo (u16 BE).
 * UDP: datagramas "MU" + seq(u16 BE) + paquete Opus.
 */
class StreamService : Service() {

    companion object {
        const val ACTION_START = "com.micrelay.START"
        const val ACTION_STOP = "com.micrelay.STOP"
        const val EXTRA_HOST = "host"
        const val EXTRA_PORT = "port"
        const val EXTRA_MODE = "mode"
        const val EXTRA_MIC = "mic"

        const val MODE_PCM_TCP = 0
        const val MODE_OPUS_TCP = 1
        const val MODE_OPUS_UDP = 2

        private const val SAMPLE_RATE = 48_000
        private const val FRAME_MS = 20
        private const val CHANNEL_ID = "mic_stream"
        private const val NOTIFICATION_ID = 1
        private const val MAX_BACKOFF_MS = 5_000L
        private const val CODEC_OPUS_UDP = 2 // en la cabecera: el audio va por UDP con la clave de esta sesión

        private val _state = MutableStateFlow(StreamState())
        val state: StateFlow<StreamState> = _state
    }

    @Volatile private var running = false
    private var foregrounded = false
    private var mode = MODE_PCM_TCP
    private var micKey = MicDevices.AUTO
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
        mode = intent?.getIntExtra(EXTRA_MODE, MODE_PCM_TCP) ?: MODE_PCM_TCP
        micKey = intent?.getStringExtra(EXTRA_MIC) ?: MicDevices.AUTO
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
            acquire(10 * 60 * 60 * 1000L) // tope de 10 h: si algo falla, no queda tomado para siempre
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

    private fun opusAvailable(): Boolean = Build.VERSION.SDK_INT >= 29 &&
        MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.any { info ->
            info.isEncoder && info.supportedTypes.any { it.equals("audio/opus", ignoreCase = true) }
        }

    private fun streamLoop(host: String, port: Int) {
        var effective = mode
        var note = ""
        if (effective != MODE_PCM_TCP && !opusAvailable()) {
            effective = MODE_PCM_TCP
            note = " (este teléfono no tiene Opus)"
        }
        val label = when (effective) {
            MODE_OPUS_TCP -> "Opus · TCP"
            MODE_OPUS_UDP -> "Opus · UDP"
            else -> "PCM · TCP"
        } + note
        val target = "$host:$port"
        var backoffMs = 1_000L
        while (running) {
            _state.value = StreamState(Phase.CONNECTING, target)
            var connected = false
            try {
                val key = Auth.key(this)
                if (effective == MODE_OPUS_UDP) {
                    // El UDP va con la clave de una sesión TCP del micrófono, que queda abierta mientras dura:
                    // si se corta, la PC deja de aceptar el audio y acá se reconecta.
                    Socket().use { control ->
                        control.keepAlive = true
                        control.connect(InetSocketAddress(host, port), 4_000)
                        val link = Auth.handshake(control, "mic", key)
                        link.output.write(header(CODEC_OPUS_UDP))
                        link.output.flush()
                        val alive = java.util.concurrent.atomic.AtomicBoolean(true)
                        val watcher = Thread({
                            try {
                                while (link.input.read() >= 0) { /* la PC no manda nada: solo se espera el cierre */ }
                            } catch (e: IOException) {
                                // cerrada o cortada: igual que el final
                            }
                            alive.set(false)
                        }, "mic-udp-watch").apply { isDaemon = true; start() }
                        DatagramSocket().use { socket ->
                            socket.connect(InetSocketAddress(host, port))
                            connected = true
                            var seq = 0
                            var counter = 0L
                            capture("$target · $label", effective) { data, len ->
                                if (!alive.get()) throw IOException("La PC cerró la sesión")
                                val packet = ByteArray(4 + len)
                                packet[0] = 'M'.code.toByte()
                                packet[1] = 'U'.code.toByte()
                                packet[2] = (seq shr 8).toByte()
                                packet[3] = seq.toByte()
                                seq = (seq + 1) and 0xFFFF
                                System.arraycopy(data, 0, packet, 4, len)
                                // Cifrado con la clave de la sesión y un contador que la PC no acepta dos veces
                                val sealed = Auth.udpSeal(link.udpKey, packet, packet.size, counter++)
                                socket.send(DatagramPacket(sealed, sealed.size))
                            }
                        }
                        watcher.interrupt()
                    }
                } else {
                    Socket().use { socket ->
                        socket.tcpNoDelay = true
                        socket.keepAlive = true
                        socket.sendBufferSize = 32 * 1024 // acota la latencia si el WiFi se atasca
                        socket.connect(InetSocketAddress(host, port), 4_000)
                        val link = Auth.handshake(socket, "mic", key)
                        connected = true
                        val out = link.output
                        out.write(header(if (effective == MODE_OPUS_TCP) 1 else 0))
                        out.flush()
                        capture("$target · $label", effective) { data, len ->
                            if (effective == MODE_OPUS_TCP) {
                                out.write(byteArrayOf((len shr 8).toByte(), len.toByte()))
                            }
                            out.write(data, 0, len)
                            out.flush() // cada bloque sale como un registro cifrado
                        }
                    }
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

    private fun header(codec: Int): ByteArray =
        ByteBuffer.allocate(11).put("MIC2".toByteArray()).putInt(SAMPLE_RATE).put(1).put(16).put(codec.toByte()).array()

    /** Captura del micrófono en bloques de 20 ms; `send` recibe PCM crudo o, en modo Opus, un paquete Opus. */
    private fun capture(label: String, mode: Int, send: (ByteArray, Int) -> Unit) {
        // El permiso se puede revocar desde Ajustes con el servicio andando: se reintenta en vez de cerrar la app
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            throw IOException("Falta el permiso del micrófono")
        }
        val frameBytes = SAMPLE_RATE * FRAME_MS / 1000 * 2
        val minBuffer = AudioRecord.getMinBufferSize(
            SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT,
        )
        val chosen = MicDevices.find(this, micKey)
        val bluetooth = chosen != null && MicDevices.isBluetooth(chosen)
        val audio = getSystemService(Context.AUDIO_SERVICE) as AudioManager
        if (bluetooth) {  // el micrófono Bluetooth solo funciona en modo comunicación
            audio.mode = AudioManager.MODE_IN_COMMUNICATION
            if (Build.VERSION.SDK_INT >= 31) audio.setCommunicationDevice(chosen!!)
        }
        val record = AudioRecord(
            if (bluetooth) MediaRecorder.AudioSource.VOICE_COMMUNICATION else MediaRecorder.AudioSource.MIC, SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT, maxOf(minBuffer, frameBytes * 4),
        )
        if (record.state != AudioRecord.STATE_INITIALIZED) {
            record.release()
            throw IOException("No se pudo abrir el micrófono")
        }
        // Fuerza la entrada elegida aunque haya otra conectada (p. ej. unos auriculares Bluetooth)
        if (chosen != null) record.setPreferredDevice(chosen)
        val encoder = if (mode != MODE_PCM_TCP) OpusEncoder() else null
        try {
            record.startRecording()
            _state.value = StreamState(Phase.STREAMING, label)
            val buffer = ByteArray(frameBytes)
            while (running) {
                val read = record.read(buffer, 0, buffer.size)
                if (read > 0) {
                    if (encoder != null) encoder.encode(buffer, read) { packet -> send(packet, packet.size) }
                    else send(buffer, read)
                } else if (read < 0) throw IOException("Error de audio ($read)")
            }
        } finally {
            encoder?.release()
            runCatching { record.stop() }
            record.release()
            if (bluetooth) {
                if (Build.VERSION.SDK_INT >= 31) audio.clearCommunicationDevice()
                audio.mode = AudioManager.MODE_NORMAL
            }
        }
    }

    /** Opus de 64 kbps con el codificador del sistema (Android 10+). */
    private class OpusEncoder {
        private val codec: MediaCodec = MediaCodec.createEncoderByType("audio/opus")
        private val info = MediaCodec.BufferInfo()
        private var ptsUs = 0L

        init {
            val format = MediaFormat.createAudioFormat("audio/opus", SAMPLE_RATE, 1)
            format.setInteger(MediaFormat.KEY_BIT_RATE, 64_000)
            codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            codec.start()
        }

        fun encode(pcm: ByteArray, len: Int, emit: (ByteArray) -> Unit) {
            val inIndex = codec.dequeueInputBuffer(10_000)
            if (inIndex >= 0) {
                codec.getInputBuffer(inIndex)?.let { it.clear(); it.put(pcm, 0, len) }
                codec.queueInputBuffer(inIndex, 0, len, ptsUs, 0)
                ptsUs += len / 2 * 1_000_000L / SAMPLE_RATE
            }
            var timeout = 5_000L
            while (true) {
                val index = codec.dequeueOutputBuffer(info, timeout)
                timeout = 0
                when {
                    index >= 0 -> {
                        if (info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                            val data = ByteArray(info.size)
                            codec.getOutputBuffer(index)?.let {
                                it.position(info.offset)
                                it.limit(info.offset + info.size)
                                it.get(data)
                            }
                            emit(data)
                        }
                        codec.releaseOutputBuffer(index, false)
                    }
                    index == MediaCodec.INFO_TRY_AGAIN_LATER -> return
                    // cambio de formato o de búferes: seguir leyendo
                }
            }
        }

        fun release() {
            runCatching { codec.stop() }
            runCatching { codec.release() }
        }
    }
}
