package com.micrelay

import kotlin.math.roundToLong

/**
 * Cuadros codificados que esperan salir por la red. Si el más viejo pasa de [maxAgeNs] se tiran todos y se
 * espera un cuadro clave: es mejor un salto corto que una imagen que llega cada vez más tarde.
 */
internal class SendQueue(private val maxAgeNs: Long = 400_000_000L) {
    class Packet(val data: ByteArray, val flags: Int, val bornNs: Long)

    enum class Offer {
        QUEUED,

        /** Depende de un cuadro que no se mandó: no sirve hasta el próximo cuadro clave. */
        SKIPPED,

        /** Se vació la cola: hay que pedirle un cuadro clave al codificador. */
        FLUSHED,
    }

    private val lock = Object()
    private val items = ArrayDeque<Packet>()
    private var needKey = true
    private var closed = false

    fun offer(packet: Packet): Offer = synchronized(lock) {
        if (packet.flags and VideoPackets.FLAG_CONFIG == 0) {
            val key = packet.flags and VideoPackets.FLAG_KEY != 0
            val oldest = items.firstOrNull { it.flags and VideoPackets.FLAG_CONFIG == 0 }
            if (oldest != null && packet.bornNs - oldest.bornNs > maxAgeNs) {
                items.removeAll { it.flags and VideoPackets.FLAG_CONFIG == 0 }
                needKey = true
                if (!key) return Offer.FLUSHED
            }
            if (key) needKey = false else if (needKey) return Offer.SKIPPED
        }
        items.addLast(packet)
        lock.notify()
        Offer.QUEUED
    }

    /** Espera el siguiente paquete; null si se cerró. */
    fun take(): Packet? = synchronized(lock) {
        while (items.isEmpty() && !closed) lock.wait()
        items.removeFirstOrNull()
    }

    /** Como [take], sin esperar. */
    fun poll(): Packet? = synchronized(lock) { items.removeFirstOrNull() }

    fun close() = synchronized(lock) {
        closed = true
        items.clear()
        lock.notifyAll()
    }
}

/**
 * Bitrate según lo que tarda cada cuadro desde que sale del codificador hasta que la red lo acepta.
 * Baja enseguida, hacia lo que la red demostró llevar, y sube de a poco; si una suba falla, espera más.
 */
internal class BitrateControl(target: Int, private val min: Int = 800_000) {
    var target = target
        private set
    var current = target
        private set

    private var startNs = 0L
    private var bytes = 0L
    private var maxAgeNs = 0L
    private var goodSeconds = 0
    private var patience = MIN_PATIENCE
    private var raised = false

    @Synchronized
    fun retarget(value: Int) {
        target = value
        current = value
    }

    /** Anota un cuadro mandado. Devuelve el bitrate nuevo, o null si no cambia. */
    @Synchronized
    fun onSent(size: Int, ageNs: Long, nowNs: Long): Int? {
        if (startNs == 0L) startNs = nowNs - ageNs
        bytes += size
        maxAgeNs = maxOf(maxAgeNs, ageNs)
        val elapsed = nowNs - startNs
        val slow = maxAgeNs > SLOW_NS
        val roomy = maxAgeNs < ROOMY_NS
        if (elapsed < if (slow) 400_000_000L else 1_000_000_000L) return null
        val carried = (bytes * 8e9 / elapsed).toInt()
        startNs = nowNs
        bytes = 0
        maxAgeNs = 0
        val next = if (slow) {
            if (raised) patience = minOf(patience * 2, MAX_PATIENCE)
            raised = false
            goodSeconds = 0
            maxOf(min, minOf(current / 4 * 3, maxOf(carried / 100 * 85, current / 2)))
        } else if (++goodSeconds >= patience && current < target) {
            // La suba anterior aguantó: la red está mejor
            if (raised) patience = MIN_PATIENCE
            raised = true
            goodSeconds = 0
            minOf(target, current / 100 * if (roomy) 130 else 115)
        } else {
            current
        }
        if (next == current) return null
        current = next
        return next
    }

    private companion object {
        const val SLOW_NS = 100_000_000L
        const val ROOMY_NS = 30_000_000L
        const val MIN_PATIENCE = 3
        const val MAX_PATIENCE = 8
    }
}

/**
 * Límite de fps. Si la cámara ya viene al ritmo pedido (o hasta un 10 % más) pasa todo: comparar cada cuadro
 * contra un reloj tiraba los que llegaban apenas antes por el temblor de la cámara.
 */
internal class FrameClock {
    private var lastNs = 0L
    private var nextNs = 0L

    /** Separación media entre cuadros, en intervalos pedidos (1 = justo al ritmo). */
    private var spacing = 1.0

    fun accept(nowNs: Long, fps: Int): Boolean {
        val interval = 1_000_000_000L / fps
        if (lastNs != 0L) spacing += (minOf((nowNs - lastNs).toDouble() / interval, 2.0) - spacing) / 16
        lastNs = nowNs
        if (spacing >= 0.9) {
            nextNs = nowNs + interval
            return true
        }
        if (nextNs - nowNs > interval * 2) nextNs = nowNs
        if (nowNs < nextNs - interval / 4) return false
        // Mantiene el compás; si se atrasó más de un intervalo, arranca de nuevo desde acá
        nextNs = (if (nowNs > nextNs + interval) nowNs else nextNs) + interval
        return true
    }
}

internal object CameraTiming {
    /**
     * Rango de fps para pedirle al sensor: el fijo si existe, después el que tope en `fps` y, si no hay,
     * el que lo incluye con el tope más cercano (los cuadros de más se descartan antes de codificar).
     */
    fun pickRange(ranges: List<IntRange>, fps: Int): IntRange? =
        ranges.firstOrNull { it.first == fps && it.last == fps }
            ?: ranges.filter { it.last == fps }.maxByOrNull { it.first }
            ?: ranges.filter { fps in it }.minWithOrNull(compareBy({ it.last }, { -it.first }))

    /**
     * Exposición con ISO manual: lo que dura un cuadro, recortado a un múltiplo del parpadeo de la luz
     * (100 veces por segundo con red de 50 Hz, 120 con 60 Hz) para que no aparezcan bandas.
     */
    fun manualExposureNs(fps: Int, antibanding: String): Long {
        val frame = 1_000_000_000L / fps
        val pulse = when (antibanding) {
            "50hz" -> 1_000_000_000L / 100
            "60hz" -> 1_000_000_000L / 120
            else -> return frame
        }
        return maxOf(1, frame / pulse) * pulse
    }

    /**
     * Con uno solo a mano, el otro sale de la luz que había en automático ([light], ISO por segundos): así pasar a
     * manual no cambia de golpe la imagen. La exposición nunca dura más que un cuadro.
     */
    fun manualExposure(
        iso: Int, shutterNs: Long, light: Float, fps: Int, isoRange: IntRange, shutterRange: LongRange, antibanding: String,
    ): Pair<Int, Long> {
        val longest = minOf(shutterRange.last, 1_000_000_000L / fps)
        fun shutter(ns: Long) = ns.coerceIn(minOf(shutterRange.first, longest), longest)
        if (shutterNs > 0) {
            val fixed = shutter(shutterNs)
            val auto = if (light > 0) (light / (fixed / 1e9)).toInt() else isoRange.first * 4
            return (if (iso > 0) iso else auto).coerceIn(isoRange) to fixed
        }
        val fixed = iso.coerceIn(isoRange)
        val frame = manualExposureNs(fps, antibanding)
        return fixed to shutter(if (light > 0) minOf((light / fixed * 1e9).roundToLong(), frame) else frame)
    }

    /** fps con el celular caliente ([status] de PowerManager): 3 es severo, 4 crítico. */
    fun coolFps(fps: Int, status: Int): Int = when {
        status >= 4 -> minOf(fps, 15)
        status >= 3 -> minOf(fps, 30)
        else -> fps
    }
}
