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
    fun fallsBackUntilJpeg() {
        assertEquals(VideoService.CODEC_H264, VideoPackets.fallback(VideoService.CODEC_HEVC))
        assertEquals(VideoService.CODEC_JPEG, VideoPackets.fallback(VideoService.CODEC_H264))
        assertEquals(null, VideoPackets.fallback(VideoService.CODEC_JPEG))
    }

    @Test
    fun usbIsDetectedByLoopback() {
        assertTrue(Pairing.isUsb(" 127.0.0.1 "))
        assertFalse(Pairing.isUsb("192.168.1.127"))
    }

    @Test
    fun namesEveryCodec() {
        assertEquals("H.264", VideoPackets.codecName(VideoService.CODEC_H264))
        assertEquals("H.265", VideoPackets.codecName(VideoService.CODEC_HEVC))
        assertEquals("JPEG", VideoPackets.codecName(VideoService.CODEC_JPEG))
    }
}
