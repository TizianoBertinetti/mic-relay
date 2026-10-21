package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PairingTest {
    /** Simula `Uri.getQueryParameter` a partir de un mapa. */
    private fun parse(params: Map<String, String>, scheme: String = "micrelay", authority: String = "pair") =
        Pairing.parse(scheme, authority) { (mapOf("key" to KEY) + params)[it] }

    private val id = Auth.fingerprint(KEY)

    @Test
    fun parsesFullPairingLink() {
        val pc = parse(mapOf("host" to "192.168.0.10", "name" to "Escritorio", "mic" to "6005", "cam" to "6006", "spk" to "6008", "ctl" to "6009"))
        assertEquals(FoundPc("Escritorio", "192.168.0.10", 6005, 6006, 6008, 6009, id, KEY), pc)
    }

    @Test
    fun missingPortsUseDefaults() {
        val pc = parse(mapOf("host" to "10.0.0.2"))
        assertEquals(FoundPc("10.0.0.2", "10.0.0.2", 5005, 5006, 5008, 5009, id, KEY), pc)
    }

    @Test
    fun invalidPortsUseDefaults() {
        val pc = parse(mapOf("host" to "10.0.0.2", "mic" to "0", "cam" to "70000", "spk" to "abc"))!!
        assertEquals(5005, pc.mic)
        assertEquals(5006, pc.cam)
        assertEquals(5008, pc.spk)
    }

    @Test
    fun rejectsLinksWithoutAValidKey() {
        // Un enlace sin la clave del QR (o de una versión vieja) no empareja
        assertNull(parse(mapOf("host" to "10.0.0.2", "key" to "")))
        assertNull(parse(mapOf("host" to "10.0.0.2", "key" to "corta")))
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

    @Test
    fun rejectsHostsOutsideTheLocalNetwork() {
        assertNull(parse(mapOf("host" to "8.8.8.8")))
        assertNull(parse(mapOf("host" to "evil.example.com")))
        assertNull(parse(mapOf("host" to "192.168.0.300")))
        assertNull(parse(mapOf("host" to "172.32.0.1")))
        assertNull(parse(mapOf("host" to "192.168.00.1")))
    }

    @Test
    fun acceptsPrivateRanges() {
        listOf("10.1.2.3", "172.16.0.1", "172.31.255.254", "192.168.1.50", "127.0.0.1").forEach {
            assertEquals(it, parse(mapOf("host" to it))?.host)
        }
    }

    companion object {
        const val KEY = "qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq"
    }
}
