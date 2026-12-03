package com.micrelay

/** Reglas del envío de video que no dependen de Android (se prueban en la JVM). */
internal object VideoPackets {
    fun mustReconnect(announcedCodec: Int, currentCodec: Int): Boolean = announcedCodec != currentCodec

    fun codecName(codec: Int): String = when (codec) {
        VideoService.CODEC_H264 -> "H.264"
        VideoService.CODEC_HEVC -> "H.265"
        else -> "JPEG"
    }
}
