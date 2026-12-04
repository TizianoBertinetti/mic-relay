package com.micrelay

import android.content.SharedPreferences
import android.media.AudioDeviceInfo
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * Lo que se elige en pantalla, con las preferencias como respaldo: cada cambio se guarda con [save], así
 * sobrevive a que Android recree la actividad. [mics] se actualiza al conectar o quitar dispositivos.
 */
internal class MainForm(
    private val prefs: SharedPreferences,
    val cameras: List<CameraDesc>,
    initialMics: List<MicOption>,
    capsFor: (cameraId: String, front: Boolean) -> LensCaps,
) {
    var host by mutableStateOf(text("host", ""))
    var micPort by mutableStateOf(text("port", "5005"))
    var camPort by mutableStateOf(text("cam_port", "5006"))
    var spkPort by mutableStateOf(text("spk_port", "5008"))
    var ctlPort by mutableStateOf(text("ctl_port", "5009"))
    var front by mutableStateOf(prefs.getBoolean("front", false))
    var aspect by mutableStateOf(text("aspect", "16:9"))
    var cameraId by mutableStateOf(
        prefs.getString("camera_id", "")?.takeIf { id -> id.isNotBlank() && cameras.any { it.id == id } }
            ?: cameras.firstOrNull { it.front == front }?.id
            ?: "",
    )
    var height by mutableStateOf(prefs.getInt("height", 720))
    var fps by mutableStateOf(prefs.getInt("fps", 30))
    var audioMode by mutableStateOf(text("audio_mode", "pcm"))
    var micKey by mutableStateOf(text("mic_key", MicDevices.AUTO))
    var codec by mutableStateOf(text("codec", "h264"))
    var remoteEnabled by mutableStateOf(prefs.getBoolean("remote", false))
    var mics by mutableStateOf(initialMics)

    val activeCam: CameraDesc? get() = cameras.firstOrNull { it.id == cameraId }
    private val caps by derivedStateOf { activeCam?.toLensCaps() ?: capsFor(cameraId, front) }
    val sizes: List<CamSize>
        get() = caps.sizesFor(aspect).let { all ->
            if (codec == "jpeg") all.filter { it.height <= CameraCaps.MAX_JPEG_HEIGHT } else all
        }
    val shownHeight: Int get() = sizes.minByOrNull { kotlin.math.abs(it.height - height) }?.height ?: height
    val fpsOptions: List<Int> get() = caps.fpsOptionsFor(shownHeight, aspect)
    val shownFps: Int get() = fpsOptions.let { options -> options.lastOrNull { it <= fps } ?: options.first() }
    val shownMic: String get() = if (mics.any { it.key == micKey }) micKey else MicDevices.AUTO

    fun save() {
        prefs.edit()
            .putString("host", host.trim()).putString("port", micPort).putString("cam_port", camPort)
            .putString("camera_id", cameraId).putString("aspect", aspect).putBoolean("front", front)
            .putInt("height", shownHeight).putInt("fps", shownFps).putString("codec", codec)
            .putString("spk_port", spkPort).putString("ctl_port", ctlPort).putBoolean("remote", remoteEnabled)
            .putString("audio_mode", audioMode).putString("mic_key", shownMic).apply()
    }

    fun applyPc(pc: FoundPc) {
        host = pc.host
        micPort = pc.mic.toString()
        camPort = pc.cam.toString()
        spkPort = pc.spk.toString()
        ctlPort = pc.ctl.toString()
        save()
    }

    /** El control remoto cambia preferencias desde el servicio: se reflejan en pantalla. */
    fun reload(key: String?) {
        when (key) {
            "camera_id" -> cameraId = text("camera_id", "")
            "aspect" -> aspect = text("aspect", "16:9")
            "front" -> front = prefs.getBoolean("front", false)
            "height" -> height = prefs.getInt("height", 720)
            "fps" -> fps = prefs.getInt("fps", 30)
            "codec" -> codec = text("codec", "h264")
            "audio_mode" -> audioMode = text("audio_mode", "pcm")
            "mic_key" -> micKey = text("mic_key", "")
        }
    }

    private fun text(key: String, default: String): String = prefs.getString(key, default) ?: default
}
