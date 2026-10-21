package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ProfilesTest {
    @Test
    fun builtinProfilesAreMarkedAndUnique() {
        assertTrue(Profiles.BUILTIN.all { it.builtin })
        assertEquals(Profiles.BUILTIN.size, Profiles.BUILTIN.map { it.name }.toSet().size)
    }

    @Test
    fun builtinProfilesUseKnownValues() {
        for (p in Profiles.BUILTIN) {
            assertTrue(p.name, p.audioMode in setOf("pcm", "opus", "udp"))
            assertTrue(p.name, p.codec in setOf("h264", "jpeg"))
            assertTrue(p.name, p.fps in setOf(15, 24, 30, 60))
            assertTrue(p.name, p.height in setOf(360, 480, 540, 720, 1080, 1440, 2160))
        }
    }

    @Test
    fun jpegProfilesStayWithinCpuLimit() {
        Profiles.BUILTIN.filter { it.codec == "jpeg" }
            .forEach { assertTrue(it.name, it.height <= CameraCaps.MAX_JPEG_HEIGHT) }
    }
}
