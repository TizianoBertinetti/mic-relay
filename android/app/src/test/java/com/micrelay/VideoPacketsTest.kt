package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VideoPacketsTest {
    @Test
    fun reconnectsOnlyWhenCodecChanged() {
        assertFalse(VideoPackets.mustReconnect(VideoService.CODEC_H264, VideoService.CODEC_H264))
        assertTrue(VideoPackets.mustReconnect(VideoService.CODEC_HEVC, VideoService.CODEC_H264))
        assertTrue(VideoPackets.mustReconnect(VideoService.CODEC_H264, VideoService.CODEC_JPEG))
    }

    @Test
    fun namesEveryCodec() {
        assertEquals("H.264", VideoPackets.codecName(VideoService.CODEC_H264))
        assertEquals("H.265", VideoPackets.codecName(VideoService.CODEC_HEVC))
        assertEquals("JPEG", VideoPackets.codecName(VideoService.CODEC_JPEG))
    }
}
