package com.micrelay

/** Reglas del envío de video que no dependen de Android (se prueban en la JVM). */
internal object VideoPackets {
    fun mustReconnect(announcedCodec: Int, currentCodec: Int): Boolean = announcedCodec != currentCodec

    /** Único mensaje de la PC por el canal de la cámara: no puede decodificar el códec anunciado. */
    const val REJECT_CODEC = 1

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
