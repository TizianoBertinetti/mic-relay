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
    var host by mutableStateOf(text(Prefs.HOST, ""))
    var micPort by mutableStateOf(text(Prefs.MIC_PORT, "5005"))
    var camPort by mutableStateOf(text(Prefs.CAM_PORT, "5006"))
    var spkPort by mutableStateOf(text(Prefs.SPK_PORT, "5008"))
    var ctlPort by mutableStateOf(text(Prefs.CTL_PORT, "5009"))
    var front by mutableStateOf(prefs.getBoolean(Prefs.FRONT, false))
    var aspect by mutableStateOf(text(Prefs.ASPECT, "16:9"))
    var cameraId by mutableStateOf(
        prefs.getString(Prefs.CAMERA_ID, "")?.takeIf { id -> id.isNotBlank() && cameras.any { it.id == id } }
            ?: cameras.firstOrNull { it.front == front }?.id
            ?: "",
    )
    var height by mutableStateOf(prefs.getInt(Prefs.HEIGHT, 720))
    var fps by mutableStateOf(prefs.getInt(Prefs.FPS, 30))
    var audioMode by mutableStateOf(text(Prefs.AUDIO_MODE, "pcm"))
    var micKey by mutableStateOf(text(Prefs.MIC_KEY, MicDevices.AUTO))
    var codec by mutableStateOf(text(Prefs.CODEC, "h264"))
    var remoteEnabled by mutableStateOf(prefs.getBoolean(Prefs.REMOTE, false))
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
            .putString(Prefs.HOST, host.trim()).putString(Prefs.MIC_PORT, micPort).putString(Prefs.CAM_PORT, camPort)
            .putString(Prefs.CAMERA_ID, cameraId).putString(Prefs.ASPECT, aspect).putBoolean(Prefs.FRONT, front)
            .putInt(Prefs.HEIGHT, shownHeight).putInt(Prefs.FPS, shownFps).putString(Prefs.CODEC, codec)
            .putString(Prefs.SPK_PORT, spkPort).putString(Prefs.CTL_PORT, ctlPort).putBoolean(Prefs.REMOTE, remoteEnabled)
            .putString(Prefs.AUDIO_MODE, audioMode).putString(Prefs.MIC_KEY, shownMic).apply()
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
            Prefs.CAMERA_ID -> cameraId = text(Prefs.CAMERA_ID, "")
            Prefs.ASPECT -> aspect = text(Prefs.ASPECT, "16:9")
            Prefs.FRONT -> front = prefs.getBoolean(Prefs.FRONT, false)
            Prefs.HEIGHT -> height = prefs.getInt(Prefs.HEIGHT, 720)
            Prefs.FPS -> fps = prefs.getInt(Prefs.FPS, 30)
            Prefs.CODEC -> codec = text(Prefs.CODEC, "h264")
            Prefs.AUDIO_MODE -> audioMode = text(Prefs.AUDIO_MODE, "pcm")
            Prefs.MIC_KEY -> micKey = text(Prefs.MIC_KEY, "")
        }
    }

    private fun text(key: String, default: String): String = prefs.getString(key, default) ?: default
}
