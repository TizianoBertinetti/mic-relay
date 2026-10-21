package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PairingTest {
    /** Simula `Uri.getQueryParameter` a partir de un mapa. */
    private fun parse(params: Map<String, String>, scheme: String = "micrelay", authority: String = "pair") =
        Pairing.parse(scheme, authority) { params[it] }

    @Test
    fun parsesFullPairingLink() {
        val pc = parse(mapOf("host" to "192.168.0.10", "name" to "Escritorio", "mic" to "6005", "cam" to "6006", "spk" to "6008", "ctl" to "6009"))
        assertEquals(FoundPc("Escritorio", "192.168.0.10", 6005, 6006, 6008, 6009), pc)
    }

    @Test
    fun missingPortsUseDefaults() {
        val pc = parse(mapOf("host" to "10.0.0.2"))
        assertEquals(FoundPc("10.0.0.2", "10.0.0.2", 5005, 5006, 5008, 5009), pc)
    }

    @Test
    fun invalidPortsUseDefaults() {
        val pc = parse(mapOf("host" to "10.0.0.2", "mic" to "0", "cam" to "70000", "spk" to "abc"))!!
        assertEquals(5005, pc.mic)
        assertEquals(5006, pc.cam)
        assertEquals(5008, pc.spk)
    }

    @Test
    fun rejectsOtherSchemesOrPaths() {
        assertNull(parse(mapOf("host" to "10.0.0.2"), scheme = "https"))
        assertNull(parse(mapOf("host" to "10.0.0.2"), authority = "connect"))
    }

    @Test
    fun rejectsMissingOrBlankHost() {
        assertNull(parse(emptyMap()))
        assertNull(parse(mapOf("host" to "  ")))
    }
}
