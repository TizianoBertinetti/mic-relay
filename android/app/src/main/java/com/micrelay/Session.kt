package com.micrelay

import java.io.Closeable

/**
 * Una corrida de un servicio (conectar, transmitir, reintentar) con todo lo que hay que cerrar para frenarla.
 * [cancel] no espera: cierra los sockets, y eso destraba al hilo.
 */
internal class Session {
    @Volatile var active = true
        private set

    private val resources = mutableListOf<Closeable>()

    /** Lo registrado se cierra al cancelar; si ya se canceló, se cierra en el acto. */
    @Synchronized
    fun <T : Closeable> track(resource: T): T {
        if (active) resources.add(resource) else runCatching { resource.close() }
        return resource
    }

    @Synchronized
    private fun untrack(resource: Closeable) {
        resources.remove(resource)
    }

    /** Como `use`, pero además [cancel] puede cerrar el recurso desde otro hilo. */
    fun <T : Closeable, R> using(resource: T, block: (T) -> R): R {
        track(resource)
        return try {
            resource.use(block)
        } finally {
            untrack(resource)
        }
    }

    /** Para publicar estado: una sesión cancelada no puede pisar el de la nueva. */
    @Synchronized
    fun ifActive(block: () -> Unit) {
        if (active) block()
    }

    @Synchronized
    fun cancel() {
        active = false
        resources.forEach { runCatching { it.close() } }
        resources.clear()
    }
}

/** Una sesión viva a la vez. La nueva espera, ya fuera del hilo principal, a que la anterior suelte el hardware. */
internal class SessionRunner(private val name: String) {
    private var session: Session? = null
    private var thread: Thread? = null

    @Synchronized
    fun start(setup: (Session) -> Unit = {}, body: (Session) -> Unit) {
        stop()
        val previous = thread
        val next = Session()
        session = next
        setup(next)
        thread = Thread({
            previous?.join(PREVIOUS_WAIT_MS)
            if (next.active) body(next)
        }, name).also { it.start() }
    }

    /** No bloquea. */
    @Synchronized
    fun stop() {
        session?.cancel()
        session = null
    }

    private companion object {
        const val PREVIOUS_WAIT_MS = 6_000L // más que el timeout de conexión
    }
}
