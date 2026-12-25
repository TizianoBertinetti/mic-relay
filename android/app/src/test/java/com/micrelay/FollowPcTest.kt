package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class FollowPcTest {
    private fun pc(host: String, id: String = "mia") = FoundPc("PC", host, 5005, 5006, 5008, 5009, id)

    @Test
    fun followsThePairedPcToItsNewAddress() {
        val found = listOf(pc("192.168.0.9", "otra"), pc("192.168.0.20"))
        assertEquals("192.168.0.20", Pairing.movedTo("192.168.0.10", "mia", found)?.host)
    }

    @Test
    fun staysWhileTheCurrentAddressStillAnnounces() {
        val found = listOf(pc("10.0.0.2"), pc("192.168.0.10"))
        assertNull(Pairing.movedTo("192.168.0.10", "mia", found))
    }

    @Test
    fun withoutTheCableItGoesOnOverWifi() {
        val found = listOf(pc("192.168.0.9", "otra"), pc("192.168.0.20"))
        assertEquals("192.168.0.20", Pairing.movedTo("127.0.0.1", "mia", found, failing = true)?.host)
    }

    @Test
    fun ignoresOtherPcsPublicAddressesUsbAndUnpaired() {
        assertNull(Pairing.movedTo("192.168.0.10", "mia", listOf(pc("192.168.0.20", "otra"))))
        assertNull(Pairing.movedTo("192.168.0.10", "mia", listOf(pc("8.8.8.8"), pc("127.0.0.1"))))
        assertNull(Pairing.movedTo("127.0.0.1", "mia", listOf(pc("192.168.0.20"))))
        assertNull(Pairing.movedTo("", "mia", listOf(pc("192.168.0.20"))))
        assertNull(Pairing.movedTo("192.168.0.10", "", listOf(pc("192.168.0.20", ""))))
    }
}
