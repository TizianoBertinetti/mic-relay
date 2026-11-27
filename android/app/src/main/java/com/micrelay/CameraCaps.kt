package com.micrelay

import android.content.Context
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.util.Range
import kotlin.math.abs
import kotlin.math.roundToInt

/** Una resolución 16:9 soportada y los fps máximos que la cámara da con ella. */
data class CamSize(val width: Int, val height: Int, val maxFps: Int)

data class LensCaps(val sizes: List<CamSize>, val fpsValues: List<Int>) {
    fun sizeFor(height: Int): CamSize? = sizes.minByOrNull { abs(it.height - height) }

    /** fps ofrecidos para una resolución: los que la cámara soporta y no superan su máximo con ese tamaño. */
    fun fpsOptionsFor(height: Int): List<Int> {
        val max = sizeFor(height)?.maxFps ?: 30
        return fpsValues.filter { it <= max }.ifEmpty { listOf(fpsValues.minOrNull() ?: 30) }
    }
}

/** Consulta a Camera2 qué resoluciones y fps soporta la cámara elegida (no requiere el permiso de cámara). */
object CameraCaps {
    // 2160p solo se ofrece con H.264 (por hardware); JPEG por CPU no rinde más allá de 1440p
    private val HEIGHTS = listOf(360, 480, 540, 720, 1080, 1440, 2160)
    const val MAX_JPEG_HEIGHT = 1440
    private val FPS_CANDIDATES = listOf(15, 24, 30, 60)
    private const val ASPECT_16_9 = 16.0 / 9.0

    val FALLBACK = LensCaps(
        listOf(CamSize(854, 480, 30), CamSize(1280, 720, 30), CamSize(1920, 1080, 30)),
        listOf(30),
    )

    private fun characteristics(context: Context, front: Boolean): CameraCharacteristics? {
        val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val facing = if (front) CameraCharacteristics.LENS_FACING_FRONT else CameraCharacteristics.LENS_FACING_BACK
        return manager.cameraIdList.asSequence()
            .map { manager.getCameraCharacteristics(it) }
            .firstOrNull { it.get(CameraCharacteristics.LENS_FACING) == facing }
    }

    fun query(context: Context, front: Boolean): LensCaps = try {
        val chars = characteristics(context, front)
        val map = chars?.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
        if (chars == null || map == null) {
            FALLBACK
        } else {
            val sizes = map.getOutputSizes(ImageFormat.YUV_420_888).orEmpty()
                .filter { abs(it.width.toDouble() / it.height - ASPECT_16_9) < 0.04 && it.height in HEIGHTS }
                .groupBy { it.height }
                .map { (_, group) -> group.minBy { abs(it.width.toDouble() / it.height - ASPECT_16_9) } }
                .map { size ->
                    val duration = map.getOutputMinFrameDuration(ImageFormat.YUV_420_888, size)
                    CamSize(size.width, size.height, if (duration > 0) (1e9 / duration).roundToInt() else 30)
                }
                .sortedBy { it.height }
            val ranges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty()
            val fps = FPS_CANDIDATES.filter { c -> ranges.any { c in it.lower..it.upper } }
            LensCaps(sizes.ifEmpty { FALLBACK.sizes }, fps.ifEmpty { listOf(30) })
        }
    } catch (e: Exception) {
        FALLBACK
    }

    /** Rango de zoom óptico/digital soportado (API 30+: incluye 0.5x ultra gran angular si existe). */
    fun zoomRange(context: Context, front: Boolean): Pair<Float, Float> = try {
        val chars = characteristics(context, front)
        if (android.os.Build.VERSION.SDK_INT >= 30 && chars != null) {
            val r = chars.get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE)
            if (r != null) r.lower to r.upper else 1f to 4f
        } else {
            val max = chars?.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM) ?: 4f
            1f to max.coerceAtLeast(1f)
        }
    } catch (e: Exception) {
        1f to 4f
    }

    /** Rango de AE para pedir `fps`: el fijo [fps, fps] si existe; si no, el de mayor mínimo que llegue a `fps`. */
    fun fpsRange(context: Context, front: Boolean, fps: Int): Range<Int>? = try {
        val ranges = characteristics(context, front)
            ?.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty()
        ranges.firstOrNull { it.lower == fps && it.upper == fps }
            ?: ranges.filter { it.upper == fps }.maxByOrNull { it.lower }
    } catch (e: Exception) {
        null
    }
}
