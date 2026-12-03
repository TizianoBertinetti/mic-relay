package com.micrelay

import android.content.Context
import android.net.wifi.WifiManager
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import java.io.Closeable

/** Los locks se mantienen conectado y un rato más; sin PC por más tiempo, se sueltan para no gastar batería. */
internal class LockPolicy(private val graceMs: Long, startMs: Long) {
    private var lastConnectedMs = startMs

    fun shouldHold(connected: Boolean, nowMs: Long): Boolean {
        if (connected) lastConnectedMs = nowMs
        return connected || nowMs - lastConnectedMs < graceMs
    }
}

/** Wake lock y WiFi lock de una sesión. Con ellos sueltos, la reconexión con la pantalla apagada puede demorar. */
internal class SessionLocks(context: Context, tag: String) : Closeable {
    private val wake = (context.getSystemService(Context.POWER_SERVICE) as PowerManager)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "micrelay:$tag")
        .apply { setReferenceCounted(false) }

    private val wifi = (context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager)
        .createWifiLock(
            if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY
            else @Suppress("DEPRECATION") WifiManager.WIFI_MODE_FULL_HIGH_PERF,
            "micrelay:${tag}wifi",
        )
        .apply { setReferenceCounted(false) }

    private val policy = LockPolicy(GRACE_MS, SystemClock.elapsedRealtime())
    private var closed = false

    init {
        acquire()
    }

    @Synchronized
    fun update(connected: Boolean) {
        if (closed) return
        if (policy.shouldHold(connected, SystemClock.elapsedRealtime())) acquire() else release()
    }

    @Synchronized
    override fun close() {
        closed = true
        release()
    }

    private fun acquire() {
        // Tope de 10 h: si algo falla, no queda tomado para siempre
        if (!wake.isHeld) wake.acquire(10 * 60 * 60 * 1000L)
        if (!wifi.isHeld) wifi.acquire()
    }

    private fun release() {
        if (wake.isHeld) wake.release()
        if (wifi.isHeld) wifi.release()
    }

    private companion object {
        const val GRACE_MS = 2 * 60 * 1000L
    }
}
