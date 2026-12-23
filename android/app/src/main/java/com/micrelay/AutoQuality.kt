package com.micrelay

/** Lo que en este momento obliga a pedir menos que lo mejor. */
internal data class Limits(
    val dark: Boolean = false,
    /** La red o el codificador no llegan: 1 baja a 30 fps y 1080p, 2 baja a 720p. */
    val strain: Int = 0,
    /** Estado térmico de PowerManager (3 severo, 4 crítico). */
    val heat: Int = 0,
    /** El procesado fino de la cámara le bajaba los fps. */
    val plain: Boolean = false,
)

/** Elige resolución, fps y códec según lo que aguantan la lente y el codificador. */
internal object AutoQuality {
    const val AUTO = "auto"
    const val SHARP = "sharp"
    const val MANUAL = "manual"
    val MODES = setOf(AUTO, SHARP, MANUAL)

    enum class Why { SMOOTH, SHARP, LENS, DARK, HOT, STRAIN }

    data class Pick(val size: CamSize, val fps: Int, val codec: Int, val why: Why)

    /**
     * [codecs] va del preferido al último; [fits] dice si el celular codifica ese tamaño a esos fps.
     * Automático prioriza 60 fps en 1080p; Más nitidez, el tamaño más grande que llegue a 24 fps.
     */
    fun pick(
        mode: String,
        lens: LensCaps,
        aspect: String,
        codecs: List<Int>,
        limits: Limits = Limits(),
        fits: (codec: Int, size: CamSize, fps: Int) -> Boolean,
    ): Pick {
        val hot = limits.heat >= 3
        val free = limits.strain == 0 && !hot
        val top = when {
            limits.strain >= 2 || limits.heat >= 4 -> 720
            mode == SHARP && free -> 2160
            else -> 1080
        }
        val all = lens.sizesFor(aspect).sortedByDescending { it.height }
        val sizes = all.filter { it.height <= top }.ifEmpty { all.takeLast(1) }
        fun codecFor(size: CamSize, fps: Int) = codecs.firstOrNull { fits(it, size, fps) }

        var why = if (mode == SHARP) Why.SHARP else Why.LENS
        val best = sizes.firstOrNull()
        if (mode != SHARP && best != null && 60 in lens.fpsValues && best.maxFps >= 60) {
            val codec = codecFor(best, 60)
            if (codec != null) {
                if (free && !limits.dark) return Pick(best, 60, codec, Why.SMOOTH)
                why = Why.DARK
            }
        }
        if (limits.strain > 0) why = Why.STRAIN
        if (hot) why = Why.HOT
        for (size in sizes) {
            val fps = lens.fpsValues.filter { it <= minOf(30, size.maxFps) }.maxOrNull() ?: continue
            if (fps < 24) continue
            val codec = codecFor(size, fps) ?: continue
            return Pick(size, fps, codec, why)
        }
        // Sin códec de video, JPEG: en 720p para que la red lo aguante
        val size = all.filter { it.height <= 720 }.maxByOrNull { it.height } ?: all.lastOrNull() ?: CamSize(1280, 720, 30)
        return Pick(size, minOf(30, size.maxFps), codecs.firstOrNull() ?: VideoService.CODEC_JPEG, why)
    }
}

/**
 * Vigila una transmisión automática, un aviso por segundo, y decide cuándo cambiar de calidad. Baja rápido y sube
 * despacio: cada cambio reinicia la cámara, y si volver a subir no aguanta, la próxima vez espera el doble.
 */
internal class AutoGuard {
    var limits = Limits()
        private set

    private var settling = SETTLE_S
    private var darkFor = 0
    private var brightFor = 0
    private var lateFor = 0
    private var tightFor = 0
    private var calmFor = 0
    private var brightWait = 10
    private var calmWait = 60

    /** La cámara arrancó de nuevo: los primeros segundos no cuentan. */
    @Synchronized
    fun restarted() {
        settling = SETTLE_S
        darkFor = 0
        brightFor = 0
        lateFor = 0
        tightFor = 0
        calmFor = 0
    }

    /** Se calienta: se baja ya. Recién sube cuando se enfrió de verdad. Devuelve si cambió algo. */
    @Synchronized
    fun onHeat(status: Int): Boolean {
        val next = if (status >= 3 || status <= 1) status else limits.heat
        val changed = (next >= 3 || limits.heat >= 3) && next != limits.heat
        limits = limits.copy(heat = next)
        return changed
    }

    /**
     * [light] es ISO por segundos de exposición: lo que la cámara necesita juntar para que se vea bien (0 si no se
     * sabe). [sentFps] son los que salieron de verdad y [bitrateShare], qué parte del bitrate ideal aguanta la red.
     */
    @Synchronized
    fun onSecond(sentFps: Int, wantedFps: Int, bitrateShare: Float, light: Float, fine: Boolean): Boolean {
        if (settling > 0) {
            settling--
            return false
        }
        val before = limits
        darkFor = if (light > DARK) darkFor + 1 else 0
        brightFor = if (light > 0 && light < DARK / 2) brightFor + 1 else 0
        val late = sentFps < wantedFps * 0.8
        lateFor = if (late) lateFor + 1 else 0
        tightFor = if (bitrateShare < 0.35f) tightFor + 1 else 0
        calmFor = if (!late && bitrateShare > 0.95f) calmFor + 1 else 0

        if (!limits.dark && darkFor >= 3) {
            limits = limits.copy(dark = true)
        } else if (limits.dark && brightFor >= brightWait) {
            limits = limits.copy(dark = false)
            brightWait = minOf(brightWait * 2, 160)
        }
        if (fine && !limits.plain && lateFor >= 5) {
            limits = limits.copy(plain = true)
            lateFor = 0
        } else if (lateFor >= 8 && limits.strain == 0 || tightFor >= 8 && limits.strain < 2) {
            limits = limits.copy(strain = limits.strain + 1)
        } else if (limits.strain > 0 && calmFor >= calmWait) {
            limits = limits.copy(strain = limits.strain - 1)
            calmWait = minOf(calmWait * 2, 480)
        }
        return limits != before
    }

    private companion object {
        const val SETTLE_S = 5

        /** ISO 800 a 1/60 s: más oscuro que eso, 60 fps mete ruido y conviene exponer el doble. */
        const val DARK = 800f / 60f
    }
}
