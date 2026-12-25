package com.micrelay

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ManualColorTest {
    // XYZ a sRGB lineal: un sensor «ideal», donde la luz de 6500 K ya es blanca
    private val srgb = floatArrayOf(3.2406f, -1.5372f, -0.4986f, -0.9689f, 1.8758f, 0.0415f, 0.0557f, -0.2040f, 1.0570f)
    private val ideal = SensorColor(srgb, 21, srgb, 21)

    @Test
    fun chromaticityMatchesKnownLights() {
        val (x, y) = ManualColor.chromaticity(6500)
        assertEquals(0.3135, x, 0.002)
        assertEquals(0.3237, y, 0.002)
        val (xa, ya) = ManualColor.chromaticity(2856)
        assertEquals(0.4476, xa, 0.002)
        assertEquals(0.4074, ya, 0.002)
    }

    @Test
    fun warmLightNeedsMoreBlue() {
        assertArrayEquals(floatArrayOf(1f, 1f, 1f), ManualColor.gains(ideal, 6500, 0)!!, 0.08f)
        var last = 0f
        for (k in listOf(9000, 6500, 5000, 4000, 3000)) {
            val g = ManualColor.gains(ideal, k, 0)!!
            val ratio = g[2] / g[0]
            assertTrue("$k: $ratio", ratio > last)
            assertTrue(g.all { it in 1f..8f })
            last = ratio
        }
    }

    /** Las cámaras traen dos calibraciones, para luz cálida (17) y de día (21): en cada punta vale solo la suya. */
    @Test
    fun eachCalibrationRulesAtItsOwnLight() {
        val other = FloatArray(9) { srgb[it] * if (it < 3) 1.3f else 1f }
        val both = SensorColor(srgb, 17, other, 21)
        assertArrayEquals(ManualColor.gains(SensorColor(srgb, 21, srgb, 21), 2856, 0)!!, ManualColor.gains(both, 2856, 0)!!, 0.01f)
        assertArrayEquals(ManualColor.gains(SensorColor(other, 21, other, 21), 6504, 0)!!, ManualColor.gains(both, 6504, 0)!!, 0.01f)
    }

    @Test
    fun tintMovesOnlyGreen() {
        val base = ManualColor.gains(ideal, 5000, 0)!!
        val magenta = ManualColor.gains(ideal, 5000, 100)!!
        assertTrue(magenta[1] / magenta[0] < base[1] / base[0])
        assertEquals(base[2] / base[0], magenta[2] / magenta[0], 0.01f)
    }

    @Test
    fun brokenCalibrationIsRefused() {
        assertNull(ManualColor.gains(SensorColor(FloatArray(9), 21, FloatArray(9), 21), 5000, 0))
    }
}
