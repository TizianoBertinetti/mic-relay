package com.micrelay

/** Reglas del envío de video que no dependen de Android (se prueban en la JVM). */
internal object VideoPackets {
    fun mustReconnect(announcedCodec: Int, currentCodec: Int): Boolean = announcedCodec != currentCodec

    const val FLAG_FRONT = 1
    const val FLAG_KEY = 2
    const val FLAG_CONFIG = 4

    /** Este teléfono entiende [REQUEST_KEY]. Una PC vieja ignora la marca. */
    const val FLAG_REQUESTS = 8

    /** Mensajes de la PC por el canal de la cámara: no puede decodificar el códec anunciado. */
    const val REJECT_CODEC = 1

    /** Perdió la imagen y necesita un cuadro clave ya. Solo lo manda si vio [FLAG_REQUESTS]. */
    const val REQUEST_KEY = 2

    /** El que sigue cuando uno no se puede usar; null si ya no queda otro. */
    fun fallback(codec: Int): Int? = when (codec) {
        VideoService.CODEC_HEVC -> VideoService.CODEC_H264
        VideoService.CODEC_H264 -> VideoService.CODEC_JPEG
        else -> null
    }

    fun codecName(codec: Int): String = when (codec) {
        VideoService.CODEC_H264 -> "H.264"
        VideoService.CODEC_HEVC -> "H.265"
        else -> "JPEG"
    }
}
