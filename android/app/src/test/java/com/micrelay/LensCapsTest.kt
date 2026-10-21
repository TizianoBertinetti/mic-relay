package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LensCapsTest {
    private val caps = LensCaps(
        sizes = listOf(CamSize(1280, 720, 60), CamSize(1920, 1080, 30), CamSize(3840, 2160, 30)),
        fpsValues = listOf(15, 24, 30, 60),
    )

    @Test
    fun sizeForPicksClosestHeight() {
        assertEquals(1080, caps.sizeFor(1080)?.height)
        assertEquals(720, caps.sizeFor(480)?.height)
        assertEquals(2160, caps.sizeFor(1900)?.height)
    }

    @Test
    fun sizeForEmptyListIsNull() {
        assertNull(LensCaps(emptyList(), listOf(30)).sizeFor(720))
    }

    @Test
    fun fpsOptionsRespectMaxForResolution() {
        assertEquals(listOf(15, 24, 30, 60), caps.fpsOptionsFor(720))
        assertEquals(listOf(15, 24, 30), caps.fpsOptionsFor(1080))
    }

    @Test
    fun fpsOptionsNeverEmpty() {
        val slow = LensCaps(listOf(CamSize(1920, 1080, 10)), listOf(24, 30))
        assertEquals(listOf(24), slow.fpsOptionsFor(1080))
    }

    @Test
    fun fallbackOffersCommonResolutionsAt30fps() {
        assertEquals(listOf(480, 720, 1080), CameraCaps.FALLBACK.sizes.map { it.height })
        assertEquals(listOf(30), CameraCaps.FALLBACK.fpsOptionsFor(1080))
    }
}
