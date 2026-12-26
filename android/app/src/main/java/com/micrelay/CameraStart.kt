package com.micrelay

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences

/** Lo que obliga a volver a abrir la cámara cuando cambia. */
internal data class CameraSetup(
    val id: String, val aspect: String, val front: Boolean, val height: Int, val fps: Int, val codec: String, val quality: String,
)

/** El pedido para abrir la cámara con todos los ajustes guardados. Lo usan el botón del celular y la PC. */
internal fun cameraStart(context: Context, prefs: SharedPreferences, host: String, setup: CameraSetup): Intent =
    Intent(context, VideoService::class.java)
        .setAction(VideoService.ACTION_START)
        .putExtra(VideoService.EXTRA_HOST, host)
        .putExtra(VideoService.EXTRA_PORT, Prefs.port(prefs.getString(Prefs.CAM_PORT, null), 5006))
        .putExtra(VideoService.EXTRA_CAMERA_ID, setup.id)
        .putExtra(VideoService.EXTRA_ASPECT, setup.aspect)
        .putExtra(VideoService.EXTRA_FRONT, setup.front)
        .putExtra(VideoService.EXTRA_QUALITY, setup.quality)
        .putExtra(VideoService.EXTRA_HEIGHT, setup.height)
        .putExtra(VideoService.EXTRA_FPS, setup.fps)
        .putExtra(
            VideoService.EXTRA_CODEC,
            when (setup.codec) {
                "jpeg" -> VideoService.CODEC_JPEG
                "hevc" -> VideoService.CODEC_HEVC
                else -> VideoService.CODEC_H264
            },
        )
        .putExtra(VideoService.EXTRA_ZOOM, prefs.getFloat(Prefs.CAM_ZOOM, 0f))
        .withControls(prefs)

/** Los ajustes que se cambian con la cámara andando, menos el zoom. */
internal fun Intent.withControls(prefs: SharedPreferences) = this
    .putExtra(VideoService.EXTRA_TORCH, prefs.getBoolean(Prefs.CAM_TORCH, false))
    .putExtra(VideoService.EXTRA_AE_LOCK, prefs.getBoolean(Prefs.CAM_AE_LOCK, false))
    .putExtra(VideoService.EXTRA_EV, prefs.getInt(Prefs.CAM_EV, 0))
    .putExtra(VideoService.EXTRA_WB, prefs.getString(Prefs.CAM_WB, "auto"))
    .putExtra(VideoService.EXTRA_STAB, prefs.getBoolean(Prefs.CAM_STAB, true))
    .putExtra(VideoService.EXTRA_BITRATE_PROFILE, prefs.getString(Prefs.CAM_BITRATE_PROFILE, "balanced"))
    .putExtra(VideoService.EXTRA_FOCUS_MODE, prefs.getString(Prefs.CAM_FOCUS_MODE, "auto"))
    .putExtra(VideoService.EXTRA_FOCUS_DIST, prefs.getFloat(Prefs.CAM_FOCUS_DIST, 0f))
    .putExtra(VideoService.EXTRA_ANTIBANDING, prefs.getString(Prefs.CAM_ANTIBANDING, "auto"))
    .putExtra(VideoService.EXTRA_NR_MODE, prefs.getString(Prefs.CAM_NR_MODE, "auto"))
    .putExtra(VideoService.EXTRA_ISO, prefs.getInt(Prefs.CAM_ISO, 0))
    .putExtra(VideoService.EXTRA_SHUTTER_US, prefs.getLong(Prefs.CAM_SHUTTER_US, 0))
    .putExtra(VideoService.EXTRA_AWB_LOCK, prefs.getBoolean(Prefs.CAM_AWB_LOCK, false))
    .putExtra(VideoService.EXTRA_WB_K, prefs.getInt(Prefs.CAM_WB_K, 5000))
    .putExtra(VideoService.EXTRA_WB_TINT, prefs.getInt(Prefs.CAM_WB_TINT, 0))
