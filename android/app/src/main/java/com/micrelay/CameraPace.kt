package com.micrelay

/** El zoom pedido: en aumentos si [exact] es mayor que cero; si no, [linear] de 0 a 1. */
data class Zoom(val exact: Float, val linear: Float)

/** Lo último que se le pidió a la cámara, para no repetirle lo que ya tiene. */
class AppliedControls {
    private val last = HashMap<String, Any?>()

    /** Verdadero si [value] es distinto de lo último que se pidió con [name], y lo recuerda. */
    fun changed(name: String, value: Any?): Boolean {
        if (name in last && last[name] == value) return false
        last[name] = value
        return true
    }

    fun clear() = last.clear()
}

/**
 * Hace un pedido por vez. Los que llegan mientras tanto no se acumulan: queda solo el más nuevo.
 * [start] tiene que avisar cuándo terminó. Se usa siempre desde el mismo hilo.
 */
class LatestWins<T : Any>(private val start: (T, done: () -> Unit) -> Unit) {
    private var busy = false
    private var waiting: T? = null
    private var round = 0

    fun offer(value: T) {
        if (busy) {
            waiting = value
            return
        }
        busy = true
        val mine = ++round
        start(value) {
            // Un aviso repetido, o de antes de empezar de nuevo, no cuenta
            if (mine == round && busy) {
                busy = false
                waiting?.let {
                    waiting = null
                    offer(it)
                }
            }
        }
    }

    /** Olvida lo pendiente. */
    fun reset() {
        busy = false
        waiting = null
        round++
    }
}
