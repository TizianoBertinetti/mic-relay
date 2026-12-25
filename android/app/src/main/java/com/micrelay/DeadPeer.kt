package com.micrelay

import android.os.ParcelFileDescriptor
import android.system.Os
import java.net.Socket

/**
 * Corta la conexión si la PC no confirma nada en [LIMIT_MS]. Tras un bache del WiFi el aviso de cierre se puede
 * perder, y sin esto el teléfono seguía «Conectado» a una sesión muerta hasta que Android se cansaba (minutos).
 */
internal object DeadPeer {
    private const val LIMIT_MS = 10_000

    // Valores de Linux: OsConstants no los tiene en todas las versiones de Android que soporta la app
    private const val IPPROTO_TCP = 6
    private const val TCP_KEEPIDLE = 4
    private const val TCP_KEEPINTVL = 5
    private const val TCP_USER_TIMEOUT = 18

    /** Para un socket ya conectado. Si el sistema no lo permite, queda como antes. */
    fun watch(socket: Socket) {
        runCatching {
            ParcelFileDescriptor.fromSocket(socket).use {
                val fd = it.fileDescriptor
                Os.setsockoptInt(fd, IPPROTO_TCP, TCP_KEEPIDLE, 5)
                Os.setsockoptInt(fd, IPPROTO_TCP, TCP_KEEPINTVL, 3)
                Os.setsockoptInt(fd, IPPROTO_TCP, TCP_USER_TIMEOUT, LIMIT_MS)
            }
        }
    }
}
