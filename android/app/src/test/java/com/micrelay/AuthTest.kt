package com.micrelay

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket

/** Mismos vectores que pc-rust/src/auth.rs: si cambian de un lado, falla acá. */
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
        val noncePc = ByteArray(16) { it.toByte() }
        val noncePhone = ByteArray(16) { (it + 16).toByte() }
        assertEquals(
            "b120c09f791a8c91ce303470c76df61eccb22a4bfbc8a44026261c9802edec62",
            hex(Auth.response(key, "phone", "mic", noncePc, noncePhone)),
        )
        assertEquals(
            "6a587c069b06b4d658b8ca537db9574140dfd50fa61ef0d77e61da81b399d64a",
            hex(Auth.response(key, "pc", "mic", noncePc, noncePhone)),
        )
    }

    @Test
    fun encryptionMatchesThePc() {
        val noncePc = ByteArray(16) { it.toByte() }
        val noncePhone = ByteArray(16) { (it + 16).toByte() }
        val sessionKey = Auth.sessionKey(key, "cam", "phone", noncePc, noncePhone)
        assertEquals("558ea7a51473a42a8594c24f075ac10f9a6b27341d9bc3c6999cd0c4c005cc29", hex(sessionKey))
        val udpKey = Auth.udpKey(key, noncePc, noncePhone)
        assertEquals("ea6efbfa529a104c897f98442d7468f91e27aaf06651881b8c5e868d101bb94e", hex(udpKey))
        val packet = "MU".toByteArray() + byteArrayOf(0, 1) + "opus".toByteArray()
        assertEquals(
            "0000000000000000000000078576dcbaa0ec27a4d4d387ecb187d1c0d60b9d27a2fc1009",
            hex(Auth.udpSeal(udpKey, packet, packet.size, 7)),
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
    fun availableCountsAudioStillWaitingInTheSocket() {
        // N2: el parlante mide el atraso con available(); tiene que ver los registros que todavía no se leyeron
        val a = ByteArray(32) { 1 }
        val b = ByteArray(32) { 2 }
        val wire = ByteArrayOutputStream()
        val sender = SecureLink(ByteArrayInputStream(ByteArray(0)), wire, a, b)
        repeat(25) { sender.output.write(ByteArray(3840)); sender.output.flush() }   // 500 ms de 48 kHz estéreo
        val receiver = SecureLink(ByteArrayInputStream(wire.toByteArray()), ByteArrayOutputStream(), b, a)
        receiver.input.read()
        assert(receiver.input.available() >= 24 * 3840) { "available() = ${receiver.input.available()}" }
    }

    /** Una PC de prueba en otro hilo: reta, verifica, prueba (o no) que tiene la clave y lee el primer registro. */
    private fun fakePc(pcKey: ByteArray, channel: String, result: java.util.concurrent.atomic.AtomicReference<String>): ServerSocket {
        val server = ServerSocket(0, 1, InetAddress.getLoopbackAddress())
        Thread {
            server.accept().use { conn ->
                val noncePc = ByteArray(16) { (it * 3).toByte() }
                conn.getOutputStream().write("MRA3".toByteArray() + noncePc)
                val answer = ByteArray(48).also { DataInputStream(conn.getInputStream()).readFully(it) }
                val noncePhone = answer.copyOfRange(32, 48)
                val phoneOk = answer.copyOf(32).contentEquals(Auth.response(pcKey, "phone", channel, noncePc, noncePhone))
                conn.getOutputStream().write(Auth.response(pcKey, "pc", channel, noncePc, noncePhone))
                val link = SecureLink(
                    conn.getInputStream(), conn.getOutputStream(),
                    Auth.sessionKey(pcKey, channel, "pc", noncePc, noncePhone),
                    Auth.sessionKey(pcKey, channel, "phone", noncePc, noncePhone),
                )
                val first = runCatching { ByteArray(7).also { DataInputStream(link.input).readFully(it) } }.getOrNull()
                result.set("$phoneOk ${first?.let { String(it) }}")
            }
        }.start()
        return server
    }

    @Test
    fun handshakeIsMutualAndConfirmed() {
        val result = java.util.concurrent.atomic.AtomicReference<String>()
        fakePc(key, "cam", result).use { server ->
            Socket(InetAddress.getLoopbackAddress(), server.localPort).use { Auth.handshake(it, "cam", key) }
        }
        repeat(50) { if (result.get() == null) Thread.sleep(20) }
        assertEquals("true MRA3 ok", result.get())
    }

    @Test
    fun aPcWithoutTheKeyIsRefused() {
        val result = java.util.concurrent.atomic.AtomicReference<String>()
        val otherKey = ByteArray(32) { 7 }
        fakePc(otherKey, "cam", result).use { server ->
            Socket(InetAddress.getLoopbackAddress(), server.localPort).use { socket ->
                assertThrows(java.io.IOException::class.java) { Auth.handshake(socket, "cam", key) }
            }
        }
        repeat(50) { if (result.get() == null) Thread.sleep(20) }
        assertEquals("false null", result.get())   // no recibió ningún registro del teléfono
    }
}
