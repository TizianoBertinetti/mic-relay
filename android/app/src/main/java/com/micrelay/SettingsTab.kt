package com.micrelay

import com.micrelay.R
import androidx.compose.ui.res.stringResource
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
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

        Panel(stringResource(R.string.settings_pc_title)) {
            FormRow(stringResource(R.string.pc_ip)) {
                MicField(
                    value = host,
                    onChange = { host = it.filter { ch -> ch.isDigit() || ch == '.' || ch == '-' || ch.isLetter() }; save() },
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
                    text = stringResource(R.string.scan_qr),
                    style = KeyStyle.Primary,
                    enabled = !busy,
                    modifier = Modifier.weight(1f),
                    onClick = onScan,
                )
                KeyButton(
                    text = stringResource(R.string.usb_loopback),
                    style = KeyStyle.Ghost,
                    enabled = !busy,
                    modifier = Modifier.weight(1f),
                    onClick = { host = "127.0.0.1"; save() },
                )
            }
            if (busy) Note(stringResource(R.string.busy_pc_note))
        }

        Panel(stringResource(R.string.ports)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                FormRow(stringResource(R.string.mic), Modifier.weight(1f)) {
                    MicField(micPort, { micPort = it.filter(Char::isDigit).take(5); save() }, enabled = !busy, keyboardType = KeyboardType.Number, mono = true)
                }
                FormRow(stringResource(R.string.camera), Modifier.weight(1f)) {
                    MicField(camPort, { camPort = it.filter(Char::isDigit).take(5); save() }, enabled = !busy, keyboardType = KeyboardType.Number, mono = true)
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                FormRow(stringResource(R.string.speaker), Modifier.weight(1f)) {
                    MicField(spkPort, { spkPort = it.filter(Char::isDigit).take(5); save() }, enabled = !busy, keyboardType = KeyboardType.Number, mono = true)
                }
                FormRow(stringResource(R.string.control), Modifier.weight(1f)) {
                    MicField(ctlPort, { ctlPort = it.filter(Char::isDigit).take(5); save() }, enabled = !busy, keyboardType = KeyboardType.Number, mono = true)
                }
            }
        }

        Panel(stringResource(R.string.battery_title)) {
            KeyButton(
                text = if (darkTheme) stringResource(R.string.theme_to_light) else stringResource(R.string.theme_to_dark),
                style = KeyStyle.Ghost,
                onClick = onToggleTheme,
            )
            if (Auth.storedInClear(context)) {
        Note(stringResource(R.string.key_in_clear))
            }
            Note(stringResource(R.string.battery_note))
            KeyButton(
                text = stringResource(R.string.battery_button),
                style = KeyStyle.Ghost,
                onClick = { requestIgnoreBatteryOptimizations(context) },
            )
            Note(stringResource(R.string.app_version, remember { Updater.installedVersion(context).second }))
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
