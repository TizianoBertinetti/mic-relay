package com.micrelay

import android.content.Context
import android.net.Uri
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import kotlinx.coroutines.flow.MutableStateFlow

/** Solicitudes de emparejamiento recibidas (QR escaneado o enlace micrelay://pair abierto). */
object Pairing {
    val requests = MutableStateFlow<FoundPc?>(null)

    /** micrelay://pair?host=...&mic=...&cam=...&spk=...&ctl=...&name=... */
    fun parse(uri: Uri?): FoundPc? = uri?.let { parse(it.scheme, it.host, it::getQueryParameter) }

    /** Igual que [parse] pero sin depender de `android.net.Uri` (se puede probar en la JVM). */
    internal fun parse(scheme: String?, authority: String?, query: (String) -> String?): FoundPc? {
        if (scheme != "micrelay" || authority != "pair") return null
        val host = query("host")?.takeIf { it.isNotBlank() } ?: return null
        fun port(name: String, default: Int) = query(name)?.toIntOrNull()?.takeIf { it in 1..65535 } ?: default
        return FoundPc(
            name = query("name") ?: host,
            host = host,
            mic = port("mic", 5005),
            cam = port("cam", 5006),
            spk = port("spk", 5008),
            ctl = port("ctl", 5009),
        )
    }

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
