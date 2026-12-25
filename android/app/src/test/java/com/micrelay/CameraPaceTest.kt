package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CameraPaceTest {
    @Test
    fun soloSePideLoQueCambio() {
        val applied = AppliedControls()
        assertTrue(applied.changed("torch", false))
        assertFalse(applied.changed("torch", false))
        assertTrue(applied.changed("ev", 0))
        assertTrue(applied.changed("torch", true))
        assertTrue("también cuenta la primera vez que no hay valor", applied.changed("focus", null))
        assertFalse(applied.changed("focus", null))
        assertTrue(applied.changed("options", listOf(1, null)))
        assertFalse(applied.changed("options", listOf(1, null)))
        applied.clear()
        assertTrue("una cámara nueva no tiene nada", applied.changed("torch", true))
    }

    @Test
    fun mientrasUnoEstaEnCursoQuedaSoloElMasNuevo() {
        val started = mutableListOf<Int>()
        val finish = mutableListOf<() -> Unit>()
        val queue = LatestWins<Int> { value, done -> started += value; finish += done }
        (1..5).forEach(queue::offer)
        assertEquals(listOf(1), started)
        finish[0]()
        assertEquals("el último siempre llega", listOf(1, 5), started)
        finish[0]()
        assertEquals("un aviso repetido no adelanta nada", listOf(1, 5), started)
        finish[1]()
        queue.offer(6)
        assertEquals(listOf(1, 5, 6), started)
    }

    @Test
    fun siTerminaEnElMomentoNoSeTraba() {
        val started = mutableListOf<Int>()
        val queue = LatestWins<Int> { value, done -> started += value; done() }
        (1..3).forEach(queue::offer)
        assertEquals(listOf(1, 2, 3), started)
    }

    @Test
    fun alCambiarDeCamaraNoQuedaEsperandoALaAnterior() {
        val started = mutableListOf<Int>()
        val finish = mutableListOf<() -> Unit>()
        val queue = LatestWins<Int> { value, done -> started += value; finish += done }
        queue.offer(1)
        queue.offer(2)
        queue.reset()
        queue.offer(3)
        finish[0]()
        queue.offer(4)
        assertEquals("el aviso viejo no libera al nuevo", listOf(1, 3), started)
        finish[1]()
        assertEquals(listOf(1, 3, 4), started)
    }
}
