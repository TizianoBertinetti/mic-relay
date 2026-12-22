package com.micrelay

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.IOException
import java.security.MessageDigest

class UpdaterTest {
    @get:Rule
    val tmp = TemporaryFolder()

    private val apk = ByteArray(1000) { (it * 7).toByte() }
    private fun sha(b: ByteArray) = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }
    private fun offer(size: Long = apk.size.toLong(), sum: String = sha(apk), code: Long = 5) =
        UpdateOffer(size, sum, code, "1.4")

    @Test
    fun soloAceptaVersionesMasNuevas() {
        assertNull(offer(code = 5).problem(installed = 4))
        assertNotNull(offer(code = 5).problem(installed = 5))
        assertNotNull(offer(code = 5).problem(installed = 6))
    }

    @Test
    fun rechazaOfertasInvalidas() {
        assertNotNull(offer(size = 0).problem(1))
        assertNotNull(offer(size = -1).problem(1))
        assertNotNull(offer(size = UpdateOffer.MAX_SIZE + 1).problem(1))
        assertNotNull(offer(sum = "../update").problem(1))
        assertNotNull(offer().copy(version = "1.4\n").problem(1))
    }

    @Test
    fun armaElArchivoEnOrden() {
        val d = UpdateDownload(offer(), tmp.newFile())
        d.append(0, apk.copyOfRange(0, 600))
        assertFalse(d.complete)
        assertEquals(600, d.received)
        d.append(600, apk.copyOfRange(600, 1000))
        assertTrue(d.complete)
        assertArrayEquals(apk, d.file.readBytes())
    }

    @Test
    fun rechazaPedazosSalteadosVaciosODeMas() {
        val d = UpdateDownload(offer(), tmp.newFile())
        assertThrows(IOException::class.java) { d.append(10, apk.copyOfRange(10, 20)) }
        assertThrows(IOException::class.java) { d.append(0, ByteArray(0)) }
        assertThrows(IOException::class.java) { d.append(0, ByteArray(1001)) }
    }

    @Test
    fun borraElArchivoSiNoCoincideLaSuma() {
        val d = UpdateDownload(offer(sum = sha(ByteArray(3))), tmp.newFile())
        assertThrows(IOException::class.java) { d.append(0, apk) }
        assertFalse(d.file.exists())
    }
}
