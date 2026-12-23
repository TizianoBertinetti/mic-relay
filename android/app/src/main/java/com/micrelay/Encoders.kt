package com.micrelay

import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import kotlin.math.sqrt

/** Qué tamaños y fps puede codificar de verdad este celular (la cámara suele dar más que el codificador). */
internal object Encoders {
    private val avc by lazy { find(MediaFormat.MIMETYPE_VIDEO_AVC) }
    private val hevc by lazy { find(MediaFormat.MIMETYPE_VIDEO_HEVC) }

    /** Del preferido al último: H.265 da más detalle con la misma red. */
    val preferred = listOf(VideoService.CODEC_HEVC, VideoService.CODEC_H264)

    private fun find(mime: String): MediaCodecInfo.VideoCapabilities? = runCatching {
        MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos
            .filter { it.isEncoder && it.supportedTypes.any { t -> t.equals(mime, ignoreCase = true) } }
            .firstOrNull { Build.VERSION.SDK_INT < 29 || it.isHardwareAccelerated }
            ?.getCapabilitiesForType(mime)?.videoCapabilities
    }.getOrNull()

    private fun caps(codec: Int) = if (codec == VideoService.CODEC_HEVC) hevc else avc

    /** Compara contra el lado más largo permitido: algunos solo declaran el alto apaisado o el vertical. */
    fun accepts(codec: Int, size: CamSize): Boolean {
        val video = caps(codec) ?: return false
        return size.width <= maxOf(video.supportedWidths.upper, video.supportedHeights.upper) &&
            size.height <= minOf(video.supportedWidths.upper, video.supportedHeights.upper)
    }

    /** Si algún códec de video puede con ese tamaño. Sin datos del celular no se descarta nada. */
    fun acceptsAny(size: CamSize): Boolean = (avc == null && hevc == null) || preferred.any { accepts(it, size) }

    /**
     * Si además sostiene [fps]. Android publica lo que el fabricante garantiza y un rango medido; el centro de ese
     * rango separa al que llega con aire del que llega justo. Si después no alcanza, lo corrige [AutoGuard].
     */
    fun fits(codec: Int, size: CamSize, fps: Int): Boolean {
        val video = caps(codec) ?: return false
        if (!accepts(codec, size)) return false
        if (Build.VERSION.SDK_INT >= 29) {
            val wanted = MediaCodecInfo.VideoCapabilities.PerformancePoint(size.width, size.height, fps)
            if (video.supportedPerformancePoints.orEmpty().any { it.covers(wanted) }) return true
        }
        val measured = runCatching { video.getAchievableFrameRatesFor(size.width, size.height) }.getOrNull()
            ?: return runCatching { video.areSizeAndRateSupported(size.width, size.height, fps.toDouble()) }.getOrDefault(false)
        return sqrt(measured.lower * measured.upper) >= fps
    }

    fun bitrateRange(codec: Int): IntRange? = caps(codec)?.bitrateRange?.let { it.lower..it.upper }
}
