package com.micrelay

import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build

/** Una entrada de audio elegible. `key` identifica el dispositivo (tipo + dirección); "" es Automático. */
data class MicOption(val key: String, val label: String, val type: Int)

/** Entradas de audio del teléfono: micrófono propio, auriculares con cable, USB y Bluetooth. */
object MicDevices {
    const val AUTO = ""

    // getAddress() es de Android 9 (API 28); en 8.x se identifica solo por tipo
    fun key(d: AudioDeviceInfo) = "${d.type}|${if (Build.VERSION.SDK_INT >= 28) d.address else ""}"

    private fun name(d: AudioDeviceInfo): String =
        d.productName?.toString()?.takeIf { it.isNotBlank() } ?: "dispositivo"

    fun list(context: Context): List<MicOption> {
        val manager = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val options = mutableListOf<MicOption>()
        var hasBuiltin = false
        for (d in manager.getDevices(AudioManager.GET_DEVICES_INPUTS)) {
            val label = when {
                d.type == AudioDeviceInfo.TYPE_BUILTIN_MIC -> {
                    if (hasBuiltin) continue  // hay varios micrófonos internos: se ofrece uno
                    hasBuiltin = true
                    "Micrófono del teléfono"
                }
                d.type == AudioDeviceInfo.TYPE_WIRED_HEADSET -> "Auriculares con cable"
                d.type == AudioDeviceInfo.TYPE_USB_HEADSET || d.type == AudioDeviceInfo.TYPE_USB_DEVICE ->
                    "USB: ${name(d)}"
                d.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO -> "Bluetooth: ${name(d)}"
                Build.VERSION.SDK_INT >= 31 && d.type == AudioDeviceInfo.TYPE_BLE_HEADSET -> "Bluetooth LE: ${name(d)}"
                else -> continue
            }
            options += MicOption(key(d), label, d.type)
        }
        return options.sortedBy { if (it.type == AudioDeviceInfo.TYPE_BUILTIN_MIC) 0 else 1 }
    }

    /** El dispositivo guardado: el mismo, o uno del mismo tipo. null si ya no está (se usa el automático). */
    fun find(context: Context, key: String): AudioDeviceInfo? {
        if (key.isEmpty()) return null
        val manager = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val devices = manager.getDevices(AudioManager.GET_DEVICES_INPUTS)
        return devices.firstOrNull { key(it) == key }
            ?: devices.firstOrNull { it.type == key.substringBefore('|').toIntOrNull() }
    }

    fun isBluetooth(d: AudioDeviceInfo): Boolean =
        d.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO ||
            (Build.VERSION.SDK_INT >= 31 && d.type == AudioDeviceInfo.TYPE_BLE_HEADSET)
}
