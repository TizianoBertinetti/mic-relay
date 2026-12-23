package com.micrelay

import com.micrelay.AutoQuality.AUTO
import com.micrelay.AutoQuality.SHARP
import com.micrelay.AutoQuality.Why
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AutoQualityTest {
    private val hevc = VideoService.CODEC_HEVC
    private val h264 = VideoService.CODEC_H264

    // moto g72, leído con dumpsys: principal, frontal, ultra gran angular y macro
    private val main = LensCaps(
        listOf(CamSize(1280, 720, 30), CamSize(1920, 1080, 60), CamSize(2560, 1440, 30), CamSize(3840, 2160, 30)),
        listOf(15, 24, 30, 60),
    )
    private val frontal = LensCaps(listOf(CamSize(1280, 720, 30), CamSize(1920, 1080, 30)), listOf(15, 30))
    private val wide = LensCaps(
        listOf(CamSize(1280, 720, 30), CamSize(1920, 1080, 30), CamSize(2560, 1440, 20)),
        listOf(15, 24, 30),
    )
    private val macro = LensCaps(listOf(CamSize(1280, 720, 30)), listOf(15, 24, 30))

    /** Su codificador: hasta 1440p, y en 1080p H.264 se queda corto para 60. */
    private fun moto(codec: Int, size: CamSize, fps: Int): Boolean {
        val pace = (if (codec == hevc) 74.0 else 44.0) * 1920 * 1080 / (size.width * size.height)
        return size.height <= 1440 && pace >= fps
    }

    private fun pick(mode: String, lens: LensCaps, limits: Limits = Limits(), codecs: List<Int> = listOf(hevc, h264)) =
        AutoQuality.pick(mode, lens, "16:9", codecs, limits, ::moto)

    private fun check(p: AutoQuality.Pick, height: Int, fps: Int, codec: Int, why: Why) =
        assertEquals(listOf(height, fps, codec, why), listOf(p.size.height, p.fps, p.codec, p.why))

    @Test
    fun automaticOnEachMotoLens() {
        check(pick(AUTO, main), 1080, 60, hevc, Why.SMOOTH)
        check(pick(AUTO, frontal), 1080, 30, hevc, Why.LENS)
        check(pick(AUTO, wide), 1080, 30, hevc, Why.LENS)
        check(pick(AUTO, macro), 720, 30, hevc, Why.LENS)
    }

    @Test
    fun sharpUsesTheBiggestSizeThatCanBeEncoded() {
        check(pick(SHARP, main), 1440, 30, hevc, Why.SHARP)
        check(pick(SHARP, wide), 1080, 30, hevc, Why.SHARP) // 1440p da solo 20 fps
        val strong = AutoQuality.pick(SHARP, main, "16:9", listOf(hevc, h264)) { _, _, _ -> true }
        check(strong, 2160, 30, hevc, Why.SHARP)
    }

    @Test
    fun limitsLowerTheQuality() {
        check(pick(AUTO, main, Limits(dark = true)), 1080, 30, hevc, Why.DARK)
        check(pick(AUTO, main, Limits(strain = 1)), 1080, 30, hevc, Why.STRAIN)
        check(pick(AUTO, main, Limits(strain = 2)), 720, 30, hevc, Why.STRAIN)
        check(pick(AUTO, main, Limits(heat = 3)), 1080, 30, hevc, Why.HOT)
        check(pick(SHARP, main, Limits(heat = 3)), 1080, 30, hevc, Why.HOT)
        check(pick(AUTO, frontal, Limits(dark = true)), 1080, 30, hevc, Why.LENS) // no cambiaba nada
    }

    @Test
    fun withoutHevcOrWithoutVideoCodecs() {
        check(pick(AUTO, main, codecs = listOf(h264)), 1080, 30, h264, Why.LENS)
        check(pick(AUTO, main, codecs = emptyList()), 720, 30, VideoService.CODEC_JPEG, Why.LENS)
    }

    private fun AutoGuard.seconds(n: Int, fps: Int = 60, wanted: Int = 60, share: Float = 1f, light: Float = 1f, fine: Boolean = false): Boolean {
        var changed = false
        repeat(n) { changed = onSecond(fps, wanted, share, light, fine) || changed }
        return changed
    }

    @Test
    fun darknessNeedsTimeAndMargin() {
        val g = AutoGuard()
        assertFalse(g.seconds(5, light = 30f)) // recién arranca
        assertFalse(g.seconds(2, light = 30f))
        assertTrue(g.seconds(1, light = 30f))
        assertTrue(g.limits.dark)
        g.restarted()
        assertFalse(g.seconds(100, fps = 30, wanted = 30, light = 10f)) // aclaró, pero no lo suficiente
        assertFalse(g.seconds(9, fps = 30, wanted = 30, light = 5f))
        assertTrue(g.seconds(1, fps = 30, wanted = 30, light = 5f))
        assertFalse(g.limits.dark)
        // La segunda vez espera el doble
        g.restarted()
        g.seconds(8, light = 30f)
        g.restarted()
        assertFalse(g.seconds(5 + 19, fps = 30, wanted = 30, light = 5f))
        assertTrue(g.seconds(1, fps = 30, wanted = 30, light = 5f))
    }

    @Test
    fun flickeringLightNeverSwitches() {
        val g = AutoGuard()
        repeat(200) { assertFalse(g.onSecond(60, 60, 1f, if (it % 3 == 0) 5f else 30f, false)) }
    }

    @Test
    fun strainDropsInStepsAndRecoversSlowly() {
        val g = AutoGuard()
        assertTrue(g.seconds(13, fps = 40))
        assertEquals(1, g.limits.strain)
        g.restarted()
        assertFalse(g.seconds(60, fps = 20, wanted = 30)) // pocos fps no justifican bajar la resolución
        assertTrue(g.seconds(8, fps = 30, wanted = 30, share = 0.2f))
        assertEquals(2, g.limits.strain)
        g.restarted()
        assertFalse(g.seconds(64, fps = 30, wanted = 30))
        assertTrue(g.seconds(1, fps = 30, wanted = 30))
        assertEquals(1, g.limits.strain)
    }

    @Test
    fun fineProcessingGoesFirst() {
        val g = AutoGuard()
        assertTrue(g.seconds(10, fps = 20, wanted = 30, fine = true))
        assertEquals(Limits(plain = true), g.limits)
    }

    @Test
    fun heatDropsAtOnceAndWaitsToCoolDown() {
        val g = AutoGuard()
        assertFalse(g.onHeat(2))
        assertTrue(g.onHeat(3))
        assertFalse(g.onHeat(2))
        assertTrue(g.onHeat(1))
        assertEquals(1, g.limits.heat)
    }
}
