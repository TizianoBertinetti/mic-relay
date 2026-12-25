package com.micrelay

import java.net.InetSocketAddress
import java.net.Socket
import android.content.Context
import android.net.Uri
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import kotlinx.coroutines.flow.MutableStateFlow

/** Solicitudes de emparejamiento recibidas (QR escaneado o enlace micrelay://pair abierto). */
object Pairing {
    val requests = MutableStateFlow<FoundPc?>(null)

    /** micrelay://pair?host=...&mic=...&cam=...&spk=...&ctl=...&name=...&key=... (sin clave no se acepta) */
    fun parse(uri: Uri?): FoundPc? = uri?.let { parse(it.scheme, it.host, it::getQueryParameter) }

    /** Igual que [parse] pero sin depender de `android.net.Uri` (se puede probar en la JVM). */
    internal fun parse(scheme: String?, authority: String?, query: (String) -> String?): FoundPc? {
        if (scheme != "micrelay" || authority != "pair") return null
        val host = query("host")?.trim()?.takeIf { isPrivateIpv4(it) } ?: return null
        val key = query("key")?.trim()?.takeIf { Auth.decodeKey(it) != null } ?: return null
        fun port(name: String, default: Int) = query(name)?.toIntOrNull()?.takeIf { it in 1..65535 } ?: default
        return FoundPc(
            name = query("name") ?: host,
            host = host,
            mic = port("mic", 5005),
            cam = port("cam", 5006),
            spk = port("spk", 5008),
            ctl = port("ctl", 5009),
            id = Auth.fingerprint(key),
            key = key,
        )
    }

    /**
     * Si la PC emparejada dejó de anunciarse en [currentHost] y aparece en otra IP, esa es la nueva; si no,
     * null. El anuncio no está autenticado: quien lo imite no tiene la clave y el saludo lo rechaza.
     * Con USB (127.0.0.1) solo se cambia si [failing]: sacaron el cable y la PC sigue en el WiFi.
     */
    fun movedTo(currentHost: String, pairedId: String, found: List<FoundPc>, failing: Boolean = false): FoundPc? {
        val host = currentHost.trim()
        if (pairedId.isEmpty() || host.isEmpty() || (isUsb(host) && !failing)) return null
        val mine = found.filter { it.id == pairedId }
        if (mine.any { it.host == host }) return null
        return mine.firstOrNull { isPrivateIpv4(it.host) && !it.host.startsWith("127.") }
    }

    /**
     * Solo se aceptan PCs de la red local (IPv4 privadas o loopback): un enlace no puede
     * mandar el micrófono o la cámara a un servidor de Internet.
     */
    fun isPrivateIpv4(host: String): Boolean {
        val parts = host.split('.')
        if (parts.size != 4) return false
        val b = parts.map { p -> p.toIntOrNull()?.takeIf { it in 0..255 && p == it.toString() } ?: return false }
        return b[0] == 10 ||
            (b[0] == 172 && b[1] in 16..31) ||
            (b[0] == 192 && b[1] == 168) ||
            b[0] == 127
    }

    /** Si algo contesta en [host]: sin el cable, `adb reverse` ya no está y la conexión se rechaza al instante. */
    fun answers(host: String, port: Int): Boolean =
        runCatching { Socket().use { it.connect(InetSocketAddress(host.trim(), port), 1_500) } }.isSuccess

    /** Por cable la PC es `127.0.0.1`: `adb reverse` lleva solo TCP. */
    fun isUsb(host: String): Boolean = host.trim().startsWith("127.")

    /** Abre el escáner de QR del sistema (Google Play Services; no pide permiso de cámara). */
    fun scan(context: Context, onError: (String) -> Unit) {
        val options = GmsBarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_QR_CODE).build()
        GmsBarcodeScanning.getClient(context, options).startScan()
            .addOnSuccessListener { barcode ->
                val pc = parse(barcode.rawValue?.let(Uri::parse))
                if (pc != null) requests.value = pc else onError("Ese QR no es de Mic Relay")
            }
            .addOnFailureListener { onError(it.message ?: "No se pudo abrir el escáner") }
    }
}
