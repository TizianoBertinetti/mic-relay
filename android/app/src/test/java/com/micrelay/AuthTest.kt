package com.micrelay

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.net.Socket

/** Mismos vectores que pc/auth.py: si cambian de un lado, falla acá. */
class AuthTest {
    private val keyText = "q".repeat(43)
    private val key = Auth.decodeKey(keyText)!!

    private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }

    @Test
    fun keysAndFingerprintMatchThePc() {
        assertEquals(32, key.size)
        assertEquals("6c6316e87eaf222e", Auth.fingerprint(keyText))
        assertNull(Auth.decodeKey("corta"))
        assertNull(Auth.decodeKey(""))
        assertEquals("", Auth.fingerprint("corta"))
    }

    @Test
    fun challengeResponseMatchesThePc() {
        val nonce = ByteArray(16) { it.toByte() }
        assertEquals(
            "86c5fa9002e3805c2c7daadc93e12c48b6a58d60f38c5d6ceec088c6b3e3f13e",
            hex(Auth.response(key, "mic", nonce)),
        )
    }

    @Test
    fun udpTagMatchesThePc() {
        val packet = "MU".toByteArray() + byteArrayOf(0, 1) + "opus".toByteArray() + ByteArray(5)
        assertEquals("e2d83a4aced11057d64b2e245c0fd446", hex(Auth.udpTag(key, packet, 8)))
    }

    @Test
    fun handshakeAnswersTheChallenge() {
        val nonce = ByteArray(16) { (it * 3).toByte() }
        val sent = ByteArrayOutputStream()
        val socket = object : Socket() {
            private var timeout = 0
            override fun getInputStream() = ByteArrayInputStream("MRA1".toByteArray() + nonce)
            override fun getOutputStream() = sent
            override fun getSoTimeout() = timeout
            override fun setSoTimeout(t: Int) { timeout = t }
        }
        Auth.handshake(socket, "cam", key)
        assertArrayEquals(Auth.response(key, "cam", nonce), sent.toByteArray())
    }
}
