package com.micrelay

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.IntentCompat
import androidx.core.content.pm.PackageInfoCompat
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.ConcurrentLinkedQueue

/** Lo que la PC ofrece instalar. */
data class UpdateOffer(val size: Long, val sha256: String, val versionCode: Long, val version: String) {
    companion object {
        const val MAX_SIZE = 200L * 1024 * 1024
        private val SHA = Regex("[0-9a-f]{64}")
        private val NAME = Regex("[0-9A-Za-z._-]{1,30}")
    }

    /** null si se puede bajar; si no, por qué no. */
    fun problem(installed: Long): String? = when {
        size !in 1..MAX_SIZE || !SHA.matches(sha256) || !NAME.matches(version) -> "La actualización que mandó la PC no es válida"
        versionCode <= installed -> "El teléfono ya tiene esa versión o una más nueva"
        else -> null
    }
}

/** Baja en orden, pedido a pedido, y comprueba tamaño y SHA-256 antes de dar el archivo por bueno. */
class UpdateDownload(private val offer: UpdateOffer, val file: File) {
    private val digest = MessageDigest.getInstance("SHA-256")
    private val out = RandomAccessFile(file, "rw").apply { setLength(0) }

    var received = 0L
        private set

    val complete get() = received == offer.size

    /** @throws IOException si el pedazo no es el que se había pedido o no coincide la suma final. */
    fun append(offset: Long, data: ByteArray) {
        if (offset != received || data.isEmpty() || data.size > offer.size - received) {
            throw IOException("La actualización llegó incompleta")
        }
        out.write(data)
        digest.update(data)
        received += data.size
        if (complete) {
            out.close()
            val sum = digest.digest().joinToString("") { "%02x".format(it) }
            if (sum != offer.sha256) {
                file.delete()
                throw IOException("La actualización llegó dañada")
            }
        }
    }

    fun cancel() {
        runCatching { out.close() }
        file.delete()
    }
}

/**
 * Actualiza la app con el APK que manda la PC por el canal de control. Android comprueba que tenga la misma
 * firma que la instalada y siempre le pide confirmación a la persona.
 */
class Updater(private val context: Context) {
    companion object {
        /** Avisos del instalador para la PC: llegan por un BroadcastReceiver, fuera del hilo del control. */
        val outcomes = ConcurrentLinkedQueue<String>()

        fun installedVersion(context: Context): Pair<Long, String> {
            val info = context.packageManager.getPackageInfo(context.packageName, 0)
            return PackageInfoCompat.getLongVersionCode(info) to (info.versionName ?: "")
        }
    }

    private var download: UpdateDownload? = null

    fun handle(cmd: JSONObject): JSONObject = try {
        when (cmd.optString("action")) {
            "offer" -> offer(cmd)
            "data" -> data(cmd)
            else -> error("Orden desconocida")
        }
    } catch (e: IOException) {
        cancel()
        error(e.message ?: "No se pudo bajar la actualización")
    } catch (e: IllegalArgumentException) {
        cancel()
        error("La actualización llegó dañada")
    }

    fun cancel() {
        download?.cancel()
        download = null
    }

    private fun offer(cmd: JSONObject): JSONObject {
        cancel()
        val offer = UpdateOffer(
            size = cmd.optLong("size"),
            sha256 = cmd.optString("sha256"),
            versionCode = cmd.optLong("version_code"),
            version = cmd.optString("version"),
        )
        offer.problem(installedVersion(context).first)?.let { return error(it) }
        // Android solo deja mostrar el instalador si la app está a la vista
        if (!AppState.visible) return error("Abrí Mic Relay en el teléfono y volvé a tocar Actualizar")
        if (!context.packageManager.canRequestPackageInstalls()) {
            context.startActivity(
                Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
            return error("En el teléfono, permití que Mic Relay instale apps y volvé a tocar Actualizar")
        }
        download = UpdateDownload(offer, File(context.cacheDir, "update.apk"))
        return next(0)
    }

    private fun data(cmd: JSONObject): JSONObject {
        val current = download ?: return error("No hay ninguna actualización en curso")
        current.append(cmd.optLong("offset", -1), Base64.getDecoder().decode(cmd.optString("data")))
        if (!current.complete) return next(current.received)
        download = null
        try {
            install(current.file)
        } finally {
            current.file.delete()
        }
        return JSONObject().put("evt", "update_ready")
    }

    private fun next(offset: Long) = JSONObject().put("evt", "update_get").put("offset", offset)

    private fun error(msg: String) = JSONObject().put("evt", "update_error").put("msg", msg)

    private fun install(apk: File) {
        val info = context.packageManager.getPackageArchiveInfo(apk.path, 0)
        if (info?.packageName != context.packageName) throw IOException("Lo que mandó la PC no es Mic Relay")
        val installer = context.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(apk.length())
        installer.openSession(installer.createSession(params)).use { session ->
            session.openWrite("mic-relay.apk", 0, apk.length()).use { out ->
                apk.inputStream().use { it.copyTo(out) }
                session.fsync(out)
            }
            // El instalador completa el Intent con el resultado: por eso tiene que ser mutable
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
            val done = Intent(context, UpdateReceiver::class.java)
            session.commit(PendingIntent.getBroadcast(context, 5, done, flags).intentSender)
        }
    }
}

/** Resultado del instalador: abre la confirmación de Android o le cuenta a la PC por qué no se pudo. */
class UpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_SUCCESS -> Unit
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirm = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)
                try {
                    context.startActivity(confirm!!.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                } catch (e: RuntimeException) {
                    Updater.outcomes.add("Android no dejó abrir el instalador. Abrí Mic Relay en el teléfono y probá de nuevo")
                }
            }
            PackageInstaller.STATUS_FAILURE_ABORTED -> Updater.outcomes.add("Se canceló en el teléfono")
            PackageInstaller.STATUS_FAILURE_CONFLICT, PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> Updater.outcomes.add(
                "La app del teléfono está firmada con otra clave: desinstalala e instalala por USB",
            )
            PackageInstaller.STATUS_FAILURE_STORAGE -> Updater.outcomes.add("No hay lugar en el teléfono")
            else -> Updater.outcomes.add("Android rechazó la actualización")
        }
    }
}
