package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Test

class ControlCommandsTest {
    @Test
    fun validOrdersPass() {
        assertEquals(null, ControlCommands.problem(height = 1080, fps = 60, codec = "h264", action = "start"))
        assertEquals(null, ControlCommands.problem(mode = "udp", mic = "auto", action = "set"))
        assertEquals(null, ControlCommands.problem())
        assertEquals(null, ControlCommands.problem(quality = "auto", action = "set"))
    }

    @Test
    fun anythingElseIsRejected() {
        assertNotNull(ControlCommands.problem(height = 99999))
        assertNotNull(ControlCommands.problem(fps = 0))
        assertNotNull(ControlCommands.problem(codec = "vp9"))
        assertNotNull(ControlCommands.problem(quality = "max"))
        assertNotNull(ControlCommands.problem(shutterUs = -1))
        assertNotNull(ControlCommands.problem(whiteK = 100))
        assertEquals(null, ControlCommands.problem(shutterUs = 8333, whiteK = 5600))
        assertNotNull(ControlCommands.problem(mode = "raw"))
        assertNotNull(ControlCommands.problem(mic = "x".repeat(500)))
        assertNotNull(ControlCommands.problem(action = "reboot"))
    }
}
