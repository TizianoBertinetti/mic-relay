package com.micrelay

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.micrelay.ui.FormRow
import com.micrelay.ui.KeyButton
import com.micrelay.ui.KeyStyle
import com.micrelay.ui.MicField
import com.micrelay.ui.Note
import com.micrelay.ui.Panel

/** Ajustes: PC, puertos, batería y apariencia. */
@Composable
internal fun SettingsTab(
    form: MainForm,
    found: List<FoundPc>,
    busy: Boolean,
    darkTheme: Boolean,
    onToggleTheme: () -> Unit,
    onScan: () -> Unit,
) {
    with(form) {
        val context = LocalContext.current

        Panel("Conexión con la PC") {
            FormRow("IP de la PC") {
                MicField(
                    value = host,
                    onChange = { host = it.filter { ch -> ch.isDigit() || ch == '.' || ch == '-' || ch.isLetter() } },
                    placeholder = "192.168.0.64",
                    enabled = !busy,
                    keyboardType = KeyboardType.Uri,
                    mono = true,
                )
            }
            found.forEach { pc ->
                KeyButton(
                    text = "${pc.name} · ${pc.host}",
                    style = if (pc.host == host.trim()) KeyStyle.Primary else KeyStyle.Ghost,
                    enabled = !busy,
                    onClick = { applyPc(pc) },
                )
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                KeyButton(
                    text = "Escanear QR",
                    style = KeyStyle.Primary,
                    enabled = !busy,
                    modifier = Modifier.weight(1f),
                    onClick = onScan,
                )
                KeyButton(
                    text = "USB (127.0.0.1)",
                    style = KeyStyle.Ghost,
                    enabled = !busy,
                    modifier = Modifier.weight(1f),
                    onClick = { host = "127.0.0.1"; save() },
                )
            }
            if (busy) Note("Detené las transmisiones para cambiar de PC.")
        }

        Panel("Puertos") {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                FormRow("Micrófono", Modifier.weight(1f)) {
                    MicField(micPort, { micPort = it.filter(Char::isDigit).take(5); save() }, enabled = !busy, keyboardType = KeyboardType.Number, mono = true)
                }
                FormRow("Cámara", Modifier.weight(1f)) {
                    MicField(camPort, { camPort = it.filter(Char::isDigit).take(5); save() }, enabled = !busy, keyboardType = KeyboardType.Number, mono = true)
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                FormRow("Parlante", Modifier.weight(1f)) {
                    MicField(spkPort, { spkPort = it.filter(Char::isDigit).take(5); save() }, enabled = !busy, keyboardType = KeyboardType.Number, mono = true)
                }
                FormRow("Control", Modifier.weight(1f)) {
                    MicField(ctlPort, { ctlPort = it.filter(Char::isDigit).take(5); save() }, enabled = !busy, keyboardType = KeyboardType.Number, mono = true)
                }
            }
        }

        Panel("Batería y apariencia") {
            KeyButton(
                text = if (darkTheme) "Cambiar a tema claro" else "Cambiar a tema oscuro",
                style = KeyStyle.Ghost,
                onClick = onToggleTheme,
            )
            if (Auth.storedInClear(context)) {
        Note("Este teléfono no pudo cifrar la clave de emparejamiento: quedó guardada sin cifrar.")
            }
            Note("Para sesiones largas, permití la excepción de batería así Android no corta el audio ni la cámara en segundo plano.")
            KeyButton(
                text = "Evitar cortes de batería en Android",
                style = KeyStyle.Ghost,
                onClick = { requestIgnoreBatteryOptimizations(context) },
            )
        }
    }
}

private fun requestIgnoreBatteryOptimizations(context: Context) {
    val intents = listOf(
        Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}")),
    )
    for (intent in intents) {
        try {
            context.startActivity(intent)
            return
        } catch (_: Exception) {
        }
    }
}
