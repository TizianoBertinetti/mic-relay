package com.micrelay

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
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
    fun encryptionMatchesThePc() {
        val noncePc = ByteArray(16) { it.toByte() }
        val noncePhone = ByteArray(16) { (it + 16).toByte() }
        val sessionKey = Auth.sessionKey(key, "cam", "phone", noncePc, noncePhone)
        assertEquals("558ea7a51473a42a8594c24f075ac10f9a6b27341d9bc3c6999cd0c4c005cc29", hex(sessionKey))
        val packet = "MU".toByteArray() + byteArrayOf(0, 1) + "opus".toByteArray()
        assertEquals(
            "00000000000000000000000046b1ee4c8d8e2b3e8547e6f25b0ed71642a1ccf928ab4fdd",
            hex(Auth.udpSeal(Auth.udpKey(key), packet, packet.size, ByteArray(12))),
        )
        // segundo registro (contador 1): mismo cable que arma la PC
        val wire = ByteArrayOutputStream()
        val link = SecureLink(ByteArrayInputStream(ByteArray(0)), wire, sessionKey, ByteArray(32))
        link.output.write("x".toByteArray())
        link.output.flush()
        wire.reset()
        link.output.write("hola".toByteArray())
        link.output.flush()
        assertEquals("000000144d5364fe45b207995f4aea9fd55b9edad5286b5f", hex(wire.toByteArray()))
    }

    @Test
    fun recordsRoundTripAndRejectTampering() {
        val a = ByteArray(32) { 1 }
        val b = ByteArray(32) { 2 }
        val wire = ByteArrayOutputStream()
        val sender = SecureLink(ByteArrayInputStream(ByteArray(0)), wire, a, b)
        val big = ByteArray(Auth.MAX_RECORD + 5000) { it.toByte() }
        sender.output.write("hola PC".toByteArray())
        sender.output.flush()
        sender.output.write(big)
        sender.output.flush()
        val bytes = wire.toByteArray()
        assertEquals(-1, String(bytes, Charsets.ISO_8859_1).indexOf("hola PC"))
        val receiver = SecureLink(ByteArrayInputStream(bytes), ByteArrayOutputStream(), b, a)
        val input = java.io.DataInputStream(receiver.input)
        val first = ByteArray(7).also { input.readFully(it) }
        assertEquals("hola PC", String(first))
        val second = ByteArray(big.size).also { input.readFully(it) }
        assertArrayEquals(big, second)
        assertEquals(-1, receiver.input.read())
        bytes[10] = (bytes[10].toInt() xor 1).toByte()
        val tampered = SecureLink(ByteArrayInputStream(bytes), ByteArrayOutputStream(), b, a)
        assertThrows(java.io.IOException::class.java) { tampered.input.read() }
    }

    @Test
    fun handshakeAnswersTheChallenge() {
        val nonce = ByteArray(16) { (it * 3).toByte() }
        val sent = ByteArrayOutputStream()
        val socket = object : Socket() {
            private var timeout = 0
            private val input = ByteArrayInputStream("MRA2".toByteArray() + nonce)
            override fun getInputStream() = input
            override fun getOutputStream() = sent
            override fun getSoTimeout() = timeout
            override fun setSoTimeout(t: Int) { timeout = t }
        }
        Auth.handshake(socket, "cam", key)
        val answer = sent.toByteArray()
        assertEquals(48, answer.size) // respuesta + reto del teléfono
        assertArrayEquals(Auth.response(key, "cam", nonce), answer.copyOf(32))
    }
}
