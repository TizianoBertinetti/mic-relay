package com.micrelay

import android.content.Context
import java.io.DataInputStream
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.Socket
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Emparejamiento autenticado y cifrado (ver pc/auth.py): la clave llega solo en el QR de la PC.
 *
 * TCP ("MRA3"): la PC manda "MRA3" + su reto (16 bytes); el teléfono responde
 * HMAC-SHA256(clave, "micrelay3|phone|canal|" + reto PC + reto teléfono) y su reto (16 bytes); la PC prueba
 * que también tiene la clave con HMAC-SHA256(clave, "micrelay3|pc|canal|" + los dos retos), y el teléfono
 * abre con un primer registro cifrado "MRA3 ok". Desde ahí todo va en registros AES-256-GCM ([SecureLink]).
 * UDP: la clave es de la sesión TCP del micrófono ([SecureLink.udpKey]); cada datagrama es nonce (4 bytes en
 * cero + contador de 8 bytes) + AES-256-GCM. La PC descarta los contadores repetidos.
 */
object Auth {
    const val PREF_KEY = "pair_key"
    const val PREF_ID = "pair_id"
    private const val MAGIC = "MRA3"
    private val CONFIRM = "MRA3 ok".toByteArray()
    private const val NONCE_SIZE = 16
    const val UDP_NONCE_SIZE = 12
    const val GCM_TAG_SIZE = 16
    const val MAX_RECORD = 1 shl 20
    private val random = SecureRandom()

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
    fun key(context: Context): ByteArray {
        val prefs = context.getSharedPreferences("mic", Context.MODE_PRIVATE)
        val stored = prefs.getString(PREF_KEY, null) ?: throw NotPaired()
        val text = unseal(stored) ?: throw NotPaired()
        if (!stored.startsWith(KS_PREFIX)) save(context, text) // guardada en claro por una versión vieja
        return decodeKey(text) ?: throw NotPaired()
    }

    /** True si el Keystore falló y la clave quedó guardada sin cifrar: la app lo avisa. */
    fun storedInClear(context: Context): Boolean =
        context.getSharedPreferences("mic", Context.MODE_PRIVATE).getString(PREF_KEY, null)
            ?.startsWith(KS_PREFIX) == false

    fun save(context: Context, keyText: String) {
        context.getSharedPreferences("mic", Context.MODE_PRIVATE).edit()
            .putString(PREF_KEY, seal(keyText)).putString(PREF_ID, fingerprint(keyText)).apply()
    }

    // La clave se guarda cifrada con una clave del Keystore de Android, que no sale del teléfono
    private const val KS_ALIAS = "micrelay_pair"
    private const val KS_PREFIX = "ks:"

    private fun keystoreKey(): javax.crypto.SecretKey {
        val store = java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(KS_ALIAS, null) as? javax.crypto.SecretKey)?.let { return it }
        val generator = javax.crypto.KeyGenerator.getInstance(
            android.security.keystore.KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore",
        )
        generator.init(
            android.security.keystore.KeyGenParameterSpec.Builder(
                KS_ALIAS,
                android.security.keystore.KeyProperties.PURPOSE_ENCRYPT or
                    android.security.keystore.KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(android.security.keystore.KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(android.security.keystore.KeyProperties.ENCRYPTION_PADDING_NONE)
                .build(),
        )
        return generator.generateKey()
    }

    /** Si el Keystore falla (algunos teléfonos), queda como antes, en las preferencias privadas de la app. */
    private fun seal(text: String): String = try {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, keystoreKey())
        KS_PREFIX + Base64.getEncoder().encodeToString(cipher.iv + cipher.doFinal(text.toByteArray()))
    } catch (e: java.security.GeneralSecurityException) {
        text
    } catch (e: java.io.IOException) {
        text
    }

    private fun unseal(stored: String): String? {
        if (!stored.startsWith(KS_PREFIX)) return stored
        return try {
            val raw = Base64.getDecoder().decode(stored.substring(KS_PREFIX.length))
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, keystoreKey(), GCMParameterSpec(128, raw, 0, 12))
            String(cipher.doFinal(raw, 12, raw.size - 12))
        } catch (e: java.security.GeneralSecurityException) {
            null
        } catch (e: IllegalArgumentException) {
            null
        } catch (e: java.io.IOException) {
            null
        }
    }

    fun pairedId(context: Context): String =
        context.getSharedPreferences("mic", Context.MODE_PRIVATE).getString(PREF_ID, "") ?: ""

    private fun hmac(key: ByteArray, vararg parts: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(key, "HmacSHA256"))
        parts.forEach { mac.update(it) }
        return mac.doFinal()
    }

    /** Prueba de que [who] ("phone" o "pc") tiene la clave, atada al canal y a los dos retos. */
    fun response(key: ByteArray, who: String, channel: String, noncePc: ByteArray, noncePhone: ByteArray): ByteArray =
        hmac(key, "micrelay3|$who|$channel|".toByteArray(), noncePc, noncePhone)

    fun sessionKey(key: ByteArray, channel: String, sender: String, noncePc: ByteArray, noncePhone: ByteArray): ByteArray =
        hmac(key, "micrelay|enc|$channel|$sender|".toByteArray(), noncePc, noncePhone)

    fun udpKey(key: ByteArray, noncePc: ByteArray, noncePhone: ByteArray): ByteArray =
        hmac(key, "micrelay3|enc|mic-udp|".toByteArray(), noncePc, noncePhone)

    /**
     * Responde el reto de la PC y devuelve la conexión cifrada. Va justo después de conectar, antes de
     * cualquier otro byte: desde ahí se lee y se escribe solo por [SecureLink.input] y [SecureLink.output].
     */
    fun handshake(socket: Socket, channel: String, key: ByteArray): SecureLink {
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
            throw IOException("La PC usa otra versión del emparejamiento: actualizá Mic Relay en la PC y en el teléfono")
        }
        val noncePc = head.copyOfRange(MAGIC.length, head.size)
        val noncePhone = ByteArray(NONCE_SIZE).also { random.nextBytes(it) }
        val out = socket.getOutputStream()
        out.write(response(key, "phone", channel, noncePc, noncePhone) + noncePhone)
        out.flush()
        val proof = ByteArray(32)
        try {
            socket.soTimeout = 5_000
            DataInputStream(socket.getInputStream()).readFully(proof)
        } catch (e: java.net.SocketTimeoutException) {
            throw IOException("La PC no confirmó el emparejamiento")
        } finally {
            socket.soTimeout = previous
        }
        // Una PC que no tiene la clave no puede probarlo: no se le manda nada
        if (!MessageDigest.isEqual(proof, response(key, "pc", channel, noncePc, noncePhone))) {
            throw IOException("Esa PC no tiene la clave de este emparejamiento: escaneá su QR")
        }
        val link = SecureLink(
            socket.getInputStream(), out,
            sendKey = sessionKey(key, channel, "phone", noncePc, noncePhone),
            recvKey = sessionKey(key, channel, "pc", noncePc, noncePhone),
            udpKey = udpKey(key, noncePc, noncePhone),
        )
        link.output.write(CONFIRM)
        link.output.flush()
        return link
    }

    /** Cifra un datagrama del micrófono con la clave UDP de la sesión; [counter] no se repite nunca. */
    fun udpSeal(udpKey: ByteArray, packet: ByteArray, length: Int, counter: Long): ByteArray {
        val iv = ByteArray(UDP_NONCE_SIZE).also { for (i in 0 until 8) it[4 + i] = (counter shr (56 - 8 * i)).toByte() }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, SecretKeySpec(udpKey, "AES"), GCMParameterSpec(128, iv))
        return iv + cipher.doFinal(packet, 0, length)
    }
}

/**
 * Registros AES-256-GCM sobre un socket: largo (4 bytes) + cifrado + etiqueta, con un contador por sentido
 * como nonce. [output] junta lo escrito y lo manda como un registro en cada `flush()`; [input] entrega el
 * texto descifrado. Un registro alterado o fuera de orden tira IOException y corta la conexión.
 */
class SecureLink(
    rawIn: InputStream,
    private val rawOut: OutputStream,
    sendKey: ByteArray,
    recvKey: ByteArray,
    /** Clave del UDP de esta sesión (solo la usa el micrófono en modo UDP). */
    val udpKey: ByteArray = ByteArray(0),
) {
    private val sendSpec = SecretKeySpec(sendKey, "AES")
    private val recvSpec = SecretKeySpec(recvKey, "AES")
    private val sendCipher = Cipher.getInstance("AES/GCM/NoPadding")
    private val recvCipher = Cipher.getInstance("AES/GCM/NoPadding")
    private var sendCounter = 0L
    private var recvCounter = 0L
    private val raw = DataInputStream(rawIn)

    private fun nonce(counter: Long) = ByteArray(12).also {
        for (i in 0 until 8) it[4 + i] = (counter shr (56 - 8 * i)).toByte()
    }

    val output: OutputStream = object : OutputStream() {
        private val buffer = java.io.ByteArrayOutputStream()

        override fun write(b: Int) = synchronized(this) { buffer.write(b) }

        override fun write(b: ByteArray, off: Int, len: Int) = synchronized(this) { buffer.write(b, off, len) }

        override fun flush() = synchronized(this) {
            if (buffer.size() > 0) {
                val data = buffer.toByteArray()
                buffer.reset()
                var off = 0
                while (off < data.size) {
                    val len = minOf(Auth.MAX_RECORD, data.size - off)
                    sendCipher.init(Cipher.ENCRYPT_MODE, sendSpec, GCMParameterSpec(128, nonce(sendCounter++)))
                    val sealed = sendCipher.doFinal(data, off, len)
                    rawOut.write(header(sealed.size) + sealed)
                    off += len
                }
            }
            rawOut.flush()
        }

        override fun close() = rawOut.close()
    }

    val input: InputStream = object : InputStream() {
        private var plain = ByteArray(0)
        private var pos = 0

        /** False si la PC cerró justo entre registros. */
        private fun fill(): Boolean {
            while (pos >= plain.size) {
                val length = try {
                    raw.readInt()
                } catch (e: EOFException) {
                    return false
                }
                if (length < Auth.GCM_TAG_SIZE || length > Auth.MAX_RECORD + Auth.GCM_TAG_SIZE) {
                    throw IOException("Registro cifrado inválido")
                }
                val sealed = ByteArray(length)
                raw.readFully(sealed)
                recvCipher.init(Cipher.DECRYPT_MODE, recvSpec, GCMParameterSpec(128, nonce(recvCounter++)))
                plain = try {
                    recvCipher.doFinal(sealed)
                } catch (e: AEADBadTagException) {
                    throw IOException("Registro cifrado alterado")
                }
                pos = 0
            }
            return true
        }

        override fun read(): Int = synchronized(this) {
            if (!fill()) -1 else plain[pos++].toInt() and 0xFF
        }

        override fun read(b: ByteArray, off: Int, len: Int): Int = synchronized(this) {
            if (len == 0) return 0
            if (!fill()) return -1
            val n = minOf(len, plain.size - pos)
            System.arraycopy(plain, pos, b, off, n)
            pos += n
            n
        }

        /**
         * Lo ya descifrado más lo que espera en el socket (cifrado, con unos pocos bytes de cabecera y etiqueta
         * por registro): sirve para medir el atraso, como el parlante, que tira audio viejo si se acumula.
         */
        override fun available(): Int = synchronized(this) { plain.size - pos + raw.available() }

        override fun close() = raw.close()
    }

    private fun header(n: Int) = byteArrayOf((n shr 24).toByte(), (n shr 16).toByte(), (n shr 8).toByte(), n.toByte())
}
