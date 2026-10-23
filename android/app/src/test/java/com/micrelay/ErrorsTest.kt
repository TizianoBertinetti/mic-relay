package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import java.net.ConnectException
import java.net.SocketTimeoutException

class ErrorsTest {
    @Test
    fun networkErrorsAreExplained() {
        assertTrue(Errors.human(ConnectException("Connection refused")).startsWith("La PC no responde"))
        assertTrue(Errors.human(SocketTimeoutException("timeout")).contains("mismo WiFi"))
        assertEquals("Falta emparejar: escaneá el QR de la PC", Errors.human(Auth.NotPaired()))
        assertEquals("otra cosa", Errors.human(IOException("otra cosa")))
    }
}