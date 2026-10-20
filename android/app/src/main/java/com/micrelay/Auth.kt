package com.micrelay

import android.content.Context
import java.io.DataInputStream
import java.io.IOException
import java.net.Socket
import java.security.MessageDigest
import java.util.Base64
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * Emparejamiento autenticado (ver pc/auth.py): la clave llega solo en el QR de la PC.
 *
 * TCP: la PC manda "MRA1" + reto (16 bytes) y el teléfono responde HMAC-SHA256(clave, "micrelay|canal|" + reto).
 * UDP: cada datagrama termina con los primeros 16 bytes de HMAC-SHA256(clave, "micrelay|mic-udp|" + datagrama).
 */
object Auth {
    const val PREF_KEY = "pair_key"
    const val PREF_ID = "pair_id"
    private const val MAGIC = "MRA1"
    private const val NONCE_SIZE = 16
    const val UDP_TAG_SIZE = 16

    class NotPaired : IOException("Falta emparejar: escaneá el QR de la PC")

    fun decodeKey(text: String?): ByteArray? {
        if (text.isNullOrBlank()) return null
        return try {
            Base64.getUrlDecoder().decode(text.trim()).takeIf { it.size == 32 }
        } catch (e: IllegalArgumentException) {
            null
        }
    }

    /** La misma huella que anuncia la PC: dice si la PC encontrada es la emparejada. */
    fun fingerprint(text: String?): String {
        val key = decodeKey(text) ?: return ""
        val digest = MessageDigest.getInstance("SHA-256").digest("micrelay-id|".toByteArray() + key)
        return digest.joinToString("") { "%02x".format(it) }.take(16)
    }

    /** Clave guardada al aceptar el emparejamiento; [NotPaired] si todavía no se escaneó el QR. */
    fun key(context: Context): ByteArray =
        decodeKey(context.getSharedPreferences("mic", Context.MODE_PRIVATE).getString(PREF_KEY, null))
            ?: throw NotPaired()

    fun save(context: Context, keyText: String) {
        context.getSharedPreferences("mic", Context.MODE_PRIVATE).edit()
            .putString(PREF_KEY, keyText).putString(PREF_ID, fingerprint(keyText)).apply()
    }

    fun pairedId(context: Context): String =
        context.getSharedPreferences("mic", Context.MODE_PRIVATE).getString(PREF_ID, "") ?: ""

    private fun hmac(key: ByteArray, vararg parts: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(key, "HmacSHA256"))
        parts.forEach { mac.update(it) }
        return mac.doFinal()
    }

    fun response(key: ByteArray, channel: String, nonce: ByteArray): ByteArray =
        hmac(key, "micrelay|$channel|".toByteArray(), nonce)

    /** Responde el reto de la PC. Va justo después de conectar, antes de cualquier otro byte. */
    fun handshake(socket: Socket, channel: String, key: ByteArray) {
        val head = ByteArray(MAGIC.length + NONCE_SIZE)
        val previous = socket.soTimeout
        socket.soTimeout = 5_000 // una PC vieja no manda el reto: no esperar para siempre
        try {
            DataInputStream(socket.getInputStream()).readFully(head)
        } catch (e: java.net.SocketTimeoutException) {
            throw IOException("La PC no pidió autenticación: actualizá Mic Relay en la PC")
        } finally {
            socket.soTimeout = previous
        }
        if (String(head, 0, MAGIC.length, Charsets.US_ASCII) != MAGIC) {
            throw IOException("La PC no pidió autenticación: actualizá Mic Relay en la PC")
        }
        val out = socket.getOutputStream()
        out.write(response(key, channel, head.copyOfRange(MAGIC.length, head.size)))
        out.flush()
    }

    fun udpTag(key: ByteArray, packet: ByteArray, length: Int): ByteArray =
        hmac(key, "micrelay|mic-udp|".toByteArray(), packet.copyOf(length)).copyOf(UDP_TAG_SIZE)
}
