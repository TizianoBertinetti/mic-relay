package com.micrelay

import android.content.Context
import android.content.SharedPreferences

/**
 * Preferencias de la app y sus claves. Los valores ya están guardados en los teléfonos: no renombrarlos.
 * Las de la clave de emparejamiento viven en [Auth].
 */
object Prefs {
    private const val FILE = "mic"

    fun of(context: Context): SharedPreferences = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    /** Un puerto guardado que no sirve haría caer el servicio: se usa el de siempre. */
    fun port(saved: String?, default: Int): Int = saved?.toIntOrNull()?.takeIf { it in 1..65535 } ?: default

    const val HOST = "host"
    const val MIC_PORT = "port"
    const val CAM_PORT = "cam_port"
    const val SPK_PORT = "spk_port"
    const val CTL_PORT = "ctl_port"
    const val CAMERA_ID = "camera_id"
    const val ASPECT = "aspect"
    const val FRONT = "front"
    const val HEIGHT = "height"
    const val FPS = "fps"
    const val CODEC = "codec"
    const val AUDIO_MODE = "audio_mode"
    const val MIC_KEY = "mic_key"
    const val REMOTE = "remote"
    const val UI_THEME = "ui_theme"
    const val CAM_QUALITY = "cam_quality"
    const val CAM_ZOOM = "cam_zoom"
    const val CAM_TORCH = "cam_torch"
    const val CAM_AE_LOCK = "cam_ae_lock"
    const val CAM_EV = "cam_ev"
    const val CAM_WB = "cam_wb"
    const val CAM_STAB = "cam_stab"
    const val CAM_BITRATE_PROFILE = "cam_bitrate_profile"
    const val CAM_FOCUS_MODE = "cam_focus_mode"
    const val CAM_FOCUS_DIST = "cam_focus_dist"
    const val CAM_ANTIBANDING = "cam_antibanding"
    const val CAM_NR_MODE = "cam_nr_mode"
    const val CAM_ISO = "cam_iso"
    const val CAM_SHUTTER_US = "cam_shutter_us"
    const val CAM_AWB_LOCK = "cam_awb_lock"
    const val CAM_WB_K = "cam_wb_k"
    const val CAM_WB_TINT = "cam_wb_tint"
}
