package com.micrelay

/** Valores que la PC puede mandar por el control remoto (S6): lo demás se rechaza con un mensaje. */
object ControlCommands {
    /** Las alturas y los fps los ofrece la cámara (CameraCaps): se acota el rango, no una lista fija. */
    val HEIGHTS = 144..4320
    val FPS = 1..240
    val CODECS = setOf("h264", "hevc", "jpeg")
    val MODES = setOf("pcm", "opus", "udp")
    val ACTIONS = setOf("", "start", "stop", "set", "refocus", "offer", "data")
    private const val MAX_MIC_KEY = 120

    /** null si la orden se puede aplicar; si no, por qué no. */
    fun problem(
        height: Int? = null,
        fps: Int? = null,
        codec: String? = null,
        mode: String? = null,
        mic: String? = null,
        quality: String? = null,
        shutterUs: Long? = null,
        whiteK: Int? = null,
        action: String = "",
    ): String? = when {
        action !in ACTIONS -> "Acción desconocida: $action"
        height != null && height !in HEIGHTS -> "Resolución no permitida: $height"
        fps != null && fps !in FPS -> "Cuadros por segundo no permitidos: $fps"
        codec != null && codec !in CODECS -> "Códec no permitido: $codec"
        quality != null && quality !in AutoQuality.MODES -> "Calidad no permitida: $quality"
        shutterUs != null && shutterUs !in 0L..1_000_000L -> "Velocidad no permitida: $shutterUs"
        whiteK != null && whiteK !in ManualColor.KELVIN -> "Temperatura no permitida: $whiteK"
        mode != null && mode !in MODES -> "Modo de audio no permitido: $mode"
        mic != null && (mic.length > MAX_MIC_KEY || mic.any { it.isISOControl() }) -> "Entrada de micrófono no válida"
        else -> null
    }
}
