package com.micrelay

import java.io.EOFException
import java.io.IOException
import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketException
import java.net.SocketTimeoutException
import java.net.UnknownHostException

/** El error de red en palabras de quien usa la app (el detalle técnico no le sirve para arreglarlo). */
object Errors {
    fun human(e: IOException): String = when (e) {
        is Auth.NotPaired -> e.message ?: "Falta emparejar"
        is ConnectException -> "La PC no responde: abrí Mic Relay en la PC y tocá «Empezar a recibir»"
        is SocketTimeoutException -> "La PC tarda en contestar: revisá que estén en el mismo WiFi y el firewall"
        is NoRouteToHostException -> "No se llega a la PC: revisá que estén en el mismo WiFi"
        is UnknownHostException -> "No se encuentra esa PC: escaneá su QR otra vez"
        is EOFException, is SocketException -> "Se cortó la conexión con la PC"
        else -> e.message ?: e.javaClass.simpleName
    }
}
