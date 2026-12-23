package com.micrelay

import android.content.Context
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.hardware.camera2.params.ColorSpaceTransform
import android.media.MediaCodec
import android.os.Build
import android.util.Range
import android.util.Size
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt

/** Una resolución 16:9 soportada y los fps máximos que la cámara da con ella. */
data class CamSize(val width: Int, val height: Int, val maxFps: Int)

data class LensCaps(
    val sizes: List<CamSize>,
    val fpsValues: List<Int>,
    val sizes43: List<CamSize> = emptyList(),
) {
    fun sizesFor(aspect: String): List<CamSize> =
        if (aspect == "4:3" && sizes43.isNotEmpty()) sizes43 else sizes

    fun sizeFor(height: Int, aspect: String = "16:9"): CamSize? =
        sizesFor(aspect).minByOrNull { abs(it.height - height) }

    /** fps ofrecidos para una resolución: los que la cámara soporta y no superan su máximo con ese tamaño. */
    fun fpsOptionsFor(height: Int, aspect: String = "16:9"): List<Int> {
        val max = sizeFor(height, aspect)?.maxFps ?: 30
        return fpsValues.filter { it <= max }.ifEmpty { listOf(fpsValues.minOrNull() ?: 30) }
    }
}

/** Descripción completa de cada cámara/lente física o lógica utilizable en el teléfono. */
data class CameraDesc(
    val id: String,
    val front: Boolean,
    val label: String,
    val sizes: List<CamSize>,
    val sizes43: List<CamSize>,
    val fpsValues: List<Int>,
    val hasFlash: Boolean,
    val minZoom: Float,
    val maxZoom: Float,
    val minFocusDist: Float,
    val evMin: Int,
    val evMax: Int,
    val isoMin: Int,
    val isoMax: Int,
    val hasOis: Boolean,
    val hasEis: Boolean,
    val manual: ManualCaps,
) {
    fun toLensCaps(): LensCaps = LensCaps(sizes, fpsValues, sizes43)
}

/** Lo que la lente deja manejar a mano. */
data class ManualCaps(
    /** Vacío si no admite ISO y velocidad a mano. */
    val shutterNs: LongRange = LongRange.EMPTY,
    val iso: IntRange = 100..3200,
    val evStep: Float = 1f / 6,
    /** Para pasar de kelvin a ganancias; null si no admite balance de blancos a mano. */
    val color: SensorColor? = null,
)

/** Consulta a Camera2 qué cámaras, lentes, resoluciones y controles pro soporta el teléfono. */
object CameraCaps {
    private val HEIGHTS = listOf(360, 480, 540, 720, 1080, 1440, 2160)
    private val HEIGHTS_4_3 = listOf(480, 600, 720, 960, 1080, 1200, 1440, 1920, 2160, 2400, 3000)
    const val MAX_JPEG_HEIGHT = 1440
    private val FPS_CANDIDATES = listOf(15, 24, 30, 60)
    private const val ASPECT_16_9 = 16.0 / 9.0
    private const val ASPECT_4_3 = 4.0 / 3.0

    val FALLBACK = LensCaps(
        listOf(CamSize(854, 480, 30), CamSize(1280, 720, 30), CamSize(1920, 1080, 30)),
        listOf(30),
        listOf(CamSize(640, 480, 30), CamSize(1280, 960, 30), CamSize(1440, 1080, 30)),
    )

    private fun extractLensCaps(chars: CameraCharacteristics): LensCaps {
        val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP) ?: return FALLBACK
        val all = map.getOutputSizes(ImageFormat.YUV_420_888).orEmpty()
        /** El menor entre la salida de fotos (JPEG) y la que va directo al codificador. */
        fun maxFps(size: Size): Int {
            val toEncoder = runCatching { map.getOutputMinFrameDuration(MediaCodec::class.java, size) }.getOrDefault(0L)
            val duration = maxOf(map.getOutputMinFrameDuration(ImageFormat.YUV_420_888, size), toEncoder)
            return if (duration > 0) (1e9 / duration).roundToInt() else 30
        }
        fun pick(targetAspect: Double, allowedHeights: List<Int>): List<CamSize> = all
            .filter { abs(it.width.toDouble() / it.height - targetAspect) < 0.05 && it.height in allowedHeights }
            .groupBy { it.height }
            .map { (_, group) -> group.minBy { abs(it.width.toDouble() / it.height - targetAspect) } }
            .map { CamSize(it.width, it.height, maxFps(it)) }
            .filter(Encoders::acceptsAny)
            .sortedBy { it.height }

        val sizes169 = pick(ASPECT_16_9, HEIGHTS)
        val sizes43 = pick(ASPECT_4_3, HEIGHTS_4_3)
        val ranges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty()
        val fps = FPS_CANDIDATES.filter { c -> ranges.any { c in it.lower..it.upper } }
        return LensCaps(
            sizes = sizes169.ifEmpty { FALLBACK.sizes },
            fpsValues = fps.ifEmpty { listOf(30) },
            sizes43 = sizes43.ifEmpty { FALLBACK.sizes43 },
        )
    }

    private fun manualCaps(chars: CameraCharacteristics): ManualCaps {
        val caps = chars.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES) ?: IntArray(0)
        val shutter = chars.get(CameraCharacteristics.SENSOR_INFO_EXPOSURE_TIME_RANGE)
            ?.takeIf { CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_MANUAL_SENSOR in caps }
        val iso = chars.get(CameraCharacteristics.SENSOR_INFO_SENSITIVITY_RANGE)
        fun matrix(key: CameraCharacteristics.Key<ColorSpaceTransform>) = chars.get(key)?.let { m ->
            FloatArray(9) { m.getElement(it % 3, it / 3).toFloat() }
        }
        val color = if (CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_MANUAL_POST_PROCESSING in caps) {
            val first = matrix(CameraCharacteristics.SENSOR_COLOR_TRANSFORM1)
            val light1 = chars.get(CameraCharacteristics.SENSOR_REFERENCE_ILLUMINANT1)
            val second = matrix(CameraCharacteristics.SENSOR_COLOR_TRANSFORM2)
            val light2 = chars.get(CameraCharacteristics.SENSOR_REFERENCE_ILLUMINANT2)?.toInt()
            if (first == null || light1 == null) null else SensorColor(first, light1, second ?: first, light2 ?: light1)
        } else {
            null
        }
        return ManualCaps(
            shutterNs = shutter?.let { it.lower..it.upper } ?: LongRange.EMPTY,
            iso = iso?.let { it.lower..it.upper } ?: 100..3200,
            evStep = chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_STEP)?.toFloat() ?: (1f / 6),
            color = color,
        )
    }

    fun manual(context: Context, cameraId: String, front: Boolean): ManualCaps = try {
        (characteristicsById(context, cameraId) ?: characteristics(context, front))?.let(::manualCaps) ?: ManualCaps()
    } catch (e: Exception) {
        ManualCaps()
    }

    private fun characteristicsById(context: Context, cameraId: String): CameraCharacteristics? = try {
        val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        if (cameraId.isNotBlank() && cameraId in manager.cameraIdList) {
            manager.getCameraCharacteristics(cameraId)
        } else {
            null
        }
    } catch (e: Exception) {
        null
    }

    private fun characteristics(context: Context, front: Boolean): CameraCharacteristics? {
        val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val facing = if (front) CameraCharacteristics.LENS_FACING_FRONT else CameraCharacteristics.LENS_FACING_BACK
        return manager.cameraIdList.asSequence()
            .map { manager.getCameraCharacteristics(it) }
            .firstOrNull { it.get(CameraCharacteristics.LENS_FACING) == facing }
    }

    /** Lista todas las cámaras compatibles con video (trasera principal, ultra gran angular, teleobjetivo, macro, frontal...). */
    fun listCameras(context: Context): List<CameraDesc> = try {
        val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val raw = mutableListOf<CameraDesc>()
        val usedLabels = mutableMapOf<String, Int>()

        for (id in manager.cameraIdList) {
            val chars = runCatching { manager.getCameraCharacteristics(id) }.getOrNull() ?: continue
            val caps = chars.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES) ?: IntArray(0)
            if (CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_BACKWARD_COMPATIBLE !in caps) continue
            val facing = chars.get(CameraCharacteristics.LENS_FACING) ?: continue
            if (facing != CameraCharacteristics.LENS_FACING_BACK && facing != CameraCharacteristics.LENS_FACING_FRONT) continue
            val front = facing == CameraCharacteristics.LENS_FACING_FRONT

            val lensCaps = extractLensCaps(chars)
            val focal = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull() ?: 0f
            val phys = chars.get(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE)
            val focal35 = if (focal > 0f && phys != null && phys.width > 0f && phys.height > 0f) {
                val diag = hypot(phys.width.toDouble(), phys.height.toDouble()).toFloat()
                if (diag > 0f) focal * (43.27f / diag) else 26f
            } else {
                26f
            }

            val minFocus = chars.get(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE) ?: 0f
            val baseLabel = if (front) {
                "Frontal"
            } else {
                when {
                    focal35 < 20f -> "Trasera · Ultra gran angular"
                    focal35 > 42f -> "Trasera · Teleobjetivo"
                    minFocus >= 12f && focal35 in 20f..42f && raw.any { !it.front } -> "Trasera · Macro"
                    else -> "Trasera · Principal"
                }
            }
            val count = (usedLabels[baseLabel] ?: 0) + 1
            usedLabels[baseLabel] = count
            val label = if (count == 1) baseLabel else "$baseLabel #$count"

            val hasFlash = chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true
            val (minZ, maxZ) = if (Build.VERSION.SDK_INT >= 30) {
                val r = chars.get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE)
                if (r != null) r.lower to r.upper else 1f to 4f
            } else {
                1f to (chars.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM) ?: 4f).coerceAtLeast(1f)
            }
            val evRange = chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE)
            val evMin = evRange?.lower ?: -12
            val evMax = evRange?.upper ?: 12
            val isoRange = chars.get(CameraCharacteristics.SENSOR_INFO_SENSITIVITY_RANGE)
            val isoMin = isoRange?.lower ?: 100
            val isoMax = isoRange?.upper ?: 3200
            val oisModes = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_OPTICAL_STABILIZATION) ?: IntArray(0)
            val eisModes = chars.get(CameraCharacteristics.CONTROL_AVAILABLE_VIDEO_STABILIZATION_MODES) ?: IntArray(0)
            val hasOis = CameraCharacteristics.LENS_OPTICAL_STABILIZATION_MODE_ON in oisModes
            val hasEis = CameraCharacteristics.CONTROL_VIDEO_STABILIZATION_MODE_ON in eisModes

            raw.add(
                CameraDesc(
                    id = id,
                    front = front,
                    label = label,
                    sizes = lensCaps.sizes,
                    sizes43 = lensCaps.sizes43,
                    fpsValues = lensCaps.fpsValues,
                    hasFlash = hasFlash,
                    minZoom = minZ,
                    maxZoom = maxZ,
                    minFocusDist = minFocus,
                    evMin = evMin,
                    evMax = evMax,
                    isoMin = isoMin,
                    isoMax = isoMax,
                    hasOis = hasOis,
                    hasEis = hasEis,
                    manual = manualCaps(chars),
                )
            )
        }
        raw
    } catch (e: Exception) {
        emptyList()
    }

    fun query(context: Context, front: Boolean): LensCaps = try {
        val chars = characteristics(context, front)
        if (chars == null) FALLBACK else extractLensCaps(chars)
    } catch (e: Exception) {
        FALLBACK
    }

    fun queryById(context: Context, cameraId: String, front: Boolean): LensCaps = try {
        val chars = characteristicsById(context, cameraId) ?: characteristics(context, front)
        if (chars == null) FALLBACK else extractLensCaps(chars)
    } catch (e: Exception) {
        FALLBACK
    }

    fun minFocusDistance(context: Context, cameraId: String, front: Boolean): Float = try {
        val chars = characteristicsById(context, cameraId) ?: characteristics(context, front)
        chars?.get(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE) ?: 0f
    } catch (e: Exception) {
        0f
    }

    /** Rango de zoom óptico/digital soportado (API 30+: incluye 0.5x ultra gran angular si existe). */
    fun zoomRange(context: Context, front: Boolean): Pair<Float, Float> = try {
        val chars = characteristics(context, front)
        if (Build.VERSION.SDK_INT >= 30 && chars != null) {
            val r = chars.get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE)
            if (r != null) r.lower to r.upper else 1f to 4f
        } else {
            val max = chars?.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM) ?: 4f
            1f to max.coerceAtLeast(1f)
        }
    } catch (e: Exception) {
        1f to 4f
    }

    /** Rango de AE para pedir `fps` (ver [CameraTiming.pickRange]). */
    fun fpsRange(context: Context, front: Boolean, fps: Int, cameraId: String = ""): Range<Int>? = try {
        val ranges = (characteristicsById(context, cameraId) ?: characteristics(context, front))
            ?.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty()
        CameraTiming.pickRange(ranges.map { it.lower..it.upper }, fps)?.let { Range(it.first, it.last) }
    } catch (e: Exception) {
        null
    }

    /** Si la lente ofrece el realce de bordes y la reducción de ruido de más calidad. */
    fun hasFineModes(context: Context, cameraId: String, front: Boolean): Boolean = try {
        val chars = characteristicsById(context, cameraId) ?: characteristics(context, front)
        val edge = chars?.get(CameraCharacteristics.EDGE_AVAILABLE_EDGE_MODES)
        val noise = chars?.get(CameraCharacteristics.NOISE_REDUCTION_AVAILABLE_NOISE_REDUCTION_MODES)
        edge != null && noise != null && CameraCharacteristics.EDGE_MODE_HIGH_QUALITY in edge &&
            CameraCharacteristics.NOISE_REDUCTION_MODE_HIGH_QUALITY in noise
    } catch (e: Exception) {
        false
    }

    /** Si la cámara estabiliza moviendo la lente (OIS). */
    fun hasOis(context: Context, cameraId: String, front: Boolean): Boolean = try {
        val chars = characteristicsById(context, cameraId) ?: characteristics(context, front)
        val modes = chars?.get(CameraCharacteristics.LENS_INFO_AVAILABLE_OPTICAL_STABILIZATION)
        modes != null && CameraCharacteristics.LENS_OPTICAL_STABILIZATION_MODE_ON in modes
    } catch (e: Exception) {
        false
    }
}
