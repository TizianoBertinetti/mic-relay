package com.micrelay

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VideoFlowTest {
    @Test
    fun goingManualKeepsTheBrightness() {
        fun exposure(iso: Int, shutterNs: Long, light: Float = 2f, fps: Int = 30, ab: String = "auto") =
            CameraTiming.manualExposure(iso, shutterNs, light, fps, 100..16000, 100_000L..160_000_000L, ab)
        assertEquals(400 to 5_000_000L, exposure(400, 0)) // 400 por 5 ms = 2
        assertEquals(500, exposure(0, 4_000_000).first)
        assertEquals(800 to 1_000_000L, exposure(800, 1_000_000))
        // Nunca más largo que un cuadro, aunque falte luz
        assertEquals(16_666_666L, exposure(100, 0, light = 50f, fps = 60).second)
        assertEquals(30_000_000L, exposure(100, 0, light = 50f, ab = "50hz").second)
        assertEquals(33_333_333L, exposure(100, 900_000_000).second)
        // Sin medición previa, algo razonable
        assertEquals(400, exposure(0, 10_000_000, light = 0f).first)
        assertEquals(16000, exposure(0, 100_000, light = 50f).first)
    }

    private val ms = 1_000_000L

    private fun packet(id: Int, atMs: Long, flags: Int = 0) = SendQueue.Packet(byteArrayOf(id.toByte()), flags, atMs * ms)

    @Test
    fun queueStartsWithAKeyFrame() {
        val q = SendQueue()
        assertEquals(SendQueue.Offer.QUEUED, q.offer(packet(0, 0, VideoPackets.FLAG_CONFIG)))
        assertEquals(SendQueue.Offer.SKIPPED, q.offer(packet(1, 0)))
        assertEquals(SendQueue.Offer.QUEUED, q.offer(packet(2, 33, VideoPackets.FLAG_KEY)))
        assertEquals(SendQueue.Offer.QUEUED, q.offer(packet(3, 66)))
        assertArrayEquals(byteArrayOf(0), q.poll()?.data)
        assertArrayEquals(byteArrayOf(2), q.poll()?.data)
        assertArrayEquals(byteArrayOf(3), q.poll()?.data)
        assertNull(q.poll())
    }

    @Test
    fun staleFramesAreDroppedUntilTheNextKeyFrame() {
        val q = SendQueue(maxAgeNs = 100 * ms)
        q.offer(packet(1, 0, VideoPackets.FLAG_KEY))
        q.offer(packet(9, 10, VideoPackets.FLAG_CONFIG))
        q.offer(packet(2, 90))
        assertEquals(SendQueue.Offer.FLUSHED, q.offer(packet(3, 120)))
        assertEquals(SendQueue.Offer.SKIPPED, q.offer(packet(4, 150)))
        assertEquals(SendQueue.Offer.QUEUED, q.offer(packet(5, 180, VideoPackets.FLAG_KEY)))
        assertArrayEquals("la configuración no se tira", byteArrayOf(9), q.poll()?.data)
        assertArrayEquals(byteArrayOf(5), q.poll()?.data)
    }

    @Test
    fun aKeyFrameReplacesAStaleQueue() {
        val q = SendQueue(maxAgeNs = 100 * ms)
        q.offer(packet(1, 0, VideoPackets.FLAG_KEY))
        assertEquals(SendQueue.Offer.QUEUED, q.offer(packet(2, 200, VideoPackets.FLAG_KEY)))
        assertArrayEquals(byteArrayOf(2), q.poll()?.data)
    }

    @Test
    fun closingWakesTheSender() {
        val q = SendQueue()
        val sender = Thread { while (q.take() != null) Unit }
        sender.start()
        q.close()
        sender.join(2_000)
        assertFalse(sender.isAlive)
    }

    /** Un enlace que lleva [mbps] según el segundo, con un búfer de socket; pasos de 1 ms. */
    private class Result(val delays: List<Pair<Long, Long>>, val shown: Int, val bitrate: Int) {
        fun p95(from: Long, to: Long) = delays.filter { it.first in from until to }.map { it.second }.sorted().let { it[it.size * 95 / 100] }
    }

    private fun simulate(seconds: Int, mbps: (Long) -> Double): Result {
        val target = 10_000_000
        val socketBuffer = target / 80
        val q = SendQueue()
        val control = BitrateControl(target)
        val wire = ArrayDeque<LongArray>() // bytes que faltan, nacimiento
        var inSocket = 0L
        var writing: SendQueue.Packet? = null
        var left = 0L
        var wantKey = true
        var credit = 0.0
        val delays = mutableListOf<Pair<Long, Long>>()
        for (t in 1L..seconds * 1000L) {
            if (t % 33 == 0L) {
                val key = wantKey || t / 33 % 60 == 0L
                val size = control.current / 8 / 30 * if (key) 4 else 1
                val r = q.offer(SendQueue.Packet(ByteArray(size), if (key) VideoPackets.FLAG_KEY else 0, t * ms))
                wantKey = r == SendQueue.Offer.FLUSHED
            }
            credit += mbps(t / 1000) * 125
            while (credit > 0 && wire.isNotEmpty()) {
                val head = wire.first()
                val n = minOf(credit, head[0].toDouble()).toLong().coerceAtLeast(1)
                head[0] -= n
                inSocket -= n
                credit -= n
                if (head[0] <= 0L) {
                    wire.removeFirst()
                    if (head[1] > 0) delays.add(t to t - head[1])
                }
            }
            if (wire.isEmpty()) credit = 0.0
            while (true) {
                val p = writing ?: q.poll()?.also { writing = it; left = it.data.size.toLong() } ?: break
                val n = minOf(left, socketBuffer - inSocket)
                if (n <= 0) break
                left -= n
                inSocket += n
                wire.addLast(longArrayOf(n, if (left == 0L) p.bornNs / ms else 0))
                if (left > 0) break
                writing = null
                control.onSent(p.data.size, t * ms - p.bornNs, t * ms)
            }
        }
        return Result(delays, delays.size, control.current)
    }

    @Test
    fun aSlowNetworkDoesNotPileUpDelay() {
        val r = simulate(40) { s -> if (s in 10 until 25) 3.0 else 40.0 }
        assertTrue("con buena red: ${r.p95(2_000, 10_000)} ms", r.p95(2_000, 10_000) < 60)
        assertTrue("al caer: ${r.p95(10_000, 13_000)} ms", r.p95(10_000, 13_000) < 900)
        assertTrue("estable en 3 Mbps: ${r.p95(14_000, 25_000)} ms", r.p95(14_000, 25_000) < 450)
        assertTrue("al volver: ${r.p95(27_000, 40_000)} ms", r.p95(27_000, 40_000) < 60)
        assertTrue("cuadros: ${r.shown}", r.shown > 40 * 30 * 85 / 100)
    }

    @Test
    fun aGoodNetworkKeepsEveryFrameAndTheFullBitrate() {
        val r = simulate(20) { 40.0 }
// El último puede estar todavía en camino
        assertTrue("${r.shown}", r.shown >= 20_000 / 33 - 1)
        assertEquals(10_000_000, r.bitrate)
    }

    @Test
    fun bitrateFallsAtOnceAndRisesSlowly() {
        val c = BitrateControl(10_000_000)
        assertNull(c.onSent(40_000, 5 * ms, 1_000 * ms))
        // 500 ms con 100 kB llevados: la red dio 1,6 Mbps, pero no se baja de la mitad de una vez
        assertEquals(5_000_000, c.onSent(60_000, 300 * ms, 1_500 * ms))
        var changes = 0
        for (s in 2L..6L) if (c.onSent(1_000, 5 * ms, (500 + s * 1_000) * ms) != null) changes++
        assertEquals(1, changes)
        assertEquals(6_500_000, c.current)
        repeat(50) { c.onSent(1_000, 900 * ms, (10_000L + it * 1_000) * ms) }
        assertEquals(800_000, c.current)
    }

    private fun accepted(clock: FrameClock, times: List<Double>, fps: Int) = times.filter { clock.accept((it * 1e6).toLong() + 1, fps) }

    @Test
    fun frameClockKeepsAJitteryCameraAtItsRate() {
        val jitter = listOf(0.0, 6.0, -5.0, 7.0, -7.0, 3.0)
        val times = (1..300).map { it * 1000 / 30.0 + jitter[it % 6] }
        assertEquals(300, accepted(FrameClock(), times, 30).size)
    }

    @Test
    fun frameClockLimitsAFasterCamera() {
        val times = (1..600).map { it * 1000 / 60.0 }
        assertEquals(300, accepted(FrameClock(), times, 30).size, 4)
        assertEquals(240, accepted(FrameClock(), times, 24).size, 6)
    }

    private fun assertEquals(expected: Int, actual: Int, margin: Int) = assertTrue("$actual", actual in expected - margin..expected + margin)

    @Test
    fun frameClockLosesNothingAfterAHiccup() {
        // Un cuadro llega 50 ms tarde (falta el siguiente): los que vienen a tiempo pasan todos
        val times = listOf(33.3, 66.7, 100.0, 183.3, 200.0, 233.3, 266.7, 300.0)
        val got = accepted(FrameClock(), times, 30)
        assertTrue("$got", got.containsAll(listOf(183.3, 200.0, 233.3, 266.7, 300.0)))
    }

    @Test
    fun sensorRangePrefersFixedAndNeverStaysUnlimited() {
        val ranges = listOf(15..15, 7..30, 15..30, 30..30, 30..60)
        assertEquals(30..30, CameraTiming.pickRange(ranges, 30))
        assertEquals(30..60, CameraTiming.pickRange(ranges, 60))
        assertEquals(15..30, CameraTiming.pickRange(ranges, 24))
        assertNull(CameraTiming.pickRange(ranges, 120))
    }

    @Test
    fun manualExposureFollowsTheMains() {
        assertEquals(30 * ms, CameraTiming.manualExposureNs(30, "50hz"))
        assertEquals(10 * ms, CameraTiming.manualExposureNs(60, "50hz"))
        assertEquals(33_333_332L, CameraTiming.manualExposureNs(30, "60hz"))
        assertEquals(33_333_333L, CameraTiming.manualExposureNs(30, "auto"))
        assertTrue(CameraTiming.manualExposureNs(60, "60hz") <= 1_000_000_000L / 60)
    }

    @Test
    fun heatLowersTheFrameRate() {
        assertEquals(60, CameraTiming.coolFps(60, 2))
        assertEquals(30, CameraTiming.coolFps(60, 3))
        assertEquals(24, CameraTiming.coolFps(24, 3))
        assertEquals(15, CameraTiming.coolFps(60, 4))
    }
}
