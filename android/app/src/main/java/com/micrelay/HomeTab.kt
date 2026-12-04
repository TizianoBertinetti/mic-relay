package com.micrelay

import android.content.Intent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.micrelay.ui.KeyButton
import com.micrelay.ui.KeyStyle
import com.micrelay.ui.Mic
import com.micrelay.ui.MicType
import com.micrelay.ui.Note
import com.micrelay.ui.Panel
import com.micrelay.ui.StatusBadge

/** Inicio: conectar y encender cada canal. */
@Composable
internal fun HomeTab(
    form: MainForm,
    found: List<FoundPc>,
    micState: StreamState,
    camState: StreamState,
    spkState: StreamState,
    ctlState: StreamState,
    onScan: () -> Unit,
    onStartMic: () -> Unit,
    onStartCam: () -> Unit,
    onStartSpk: () -> Unit,
) {
    with(form) {
        val context = LocalContext.current
        val hostOk = host.isNotBlank()
        val micActive = micState.phase != Phase.IDLE
        val camActive = camState.phase != Phase.IDLE
        val spkActive = spkState.phase != Phase.IDLE
        val busy = micActive || camActive || spkActive
        val micSummary = buildString {
            append(
                when (audioMode) {
                    "opus" -> "Opus liviano"
                    "udp" -> "Opus UDP"
                    else -> "PCM máxima calidad"
                },
            )
            val lbl = mics.firstOrNull { it.key == shownMic }?.label ?: "Automático"
            append(" · $lbl")
        }
        val camSummary = buildString {
            append(activeCam?.label ?: if (front) "Frontal" else "Trasera")
            append(" · ${shownHeight}p ${shownFps}fps · $aspect · ${codec.uppercase()}")
        }
        val canStartMic = canStart(micPort)
        val canStartCam = canStart(camPort)
        val canStartSpk = canStart(spkPort)

        if (!hostOk) {
            Panel("Conectar a tu PC") {
                Note("Escaneá el QR que muestra Mic Relay en tu PC o tocá una PC detectada en este WiFi.")
                found.forEach { pc ->
                    KeyButton(
                        text = "${pc.name} · ${pc.host}",
                        style = KeyStyle.Primary,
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
            }
        }

        // Tarjeta Micrófono
        QuickServiceCard(
            title = "Micrófono",
            subtitle = micSummary,
            state = micState,
            active = micActive,
            canStart = canStartMic,
            startLabel = "Iniciar micrófono",
            stopLabel = "Detener micrófono",
            onStart = onStartMic,
            onStop = { context.startService(Intent(context, StreamService::class.java).setAction(StreamService.ACTION_STOP)) },
        )

        // Tarjeta Cámara
        QuickServiceCard(
            title = "Cámara",
            subtitle = camSummary,
            state = camState,
            active = camActive,
            canStart = canStartCam,
            startLabel = "Iniciar cámara",
            stopLabel = "Detener cámara",
            onStart = onStartCam,
            onStop = { context.startService(Intent(context, VideoService::class.java).setAction(VideoService.ACTION_STOP)) },
        )

        // Tarjeta Parlante
        QuickServiceCard(
            title = "Parlante",
            subtitle = "Escuchá el audio de la PC en el teléfono",
            state = spkState,
            active = spkActive,
            canStart = canStartSpk,
            startLabel = "Iniciar parlante",
            stopLabel = "Detener parlante",
            detailPrefix = "Reproduciendo · ",
            onStart = onStartSpk,
            onStop = { context.startService(Intent(context, SpeakerService::class.java).setAction(SpeakerService.ACTION_STOP)) },
        )

        // Control remoto desde PC (visible directo!)
        Panel(
            "Control desde la PC",
            trailing = {
                StatusBadge(
                    ctlState.phase,
                    if (ctlState.phase == Phase.STREAMING) "Conectado" else phaseLabel(ctlState.phase),
                )
            },
        ) {
            Note("Permite cambiar lente, zoom, foco, ISO, linterna y pantalla negra directo desde la PC.")
            KeyButton(
                text = if (remoteEnabled) "Desactivar control remoto" else "Activar control remoto",
                style = if (remoteEnabled) KeyStyle.Danger else KeyStyle.Ghost,
                enabled = hostOk,
                onClick = { remoteEnabled = !remoteEnabled; save() },
            )
        }

        if (busy) {
            KeyButton(
                text = "Pantalla negra (ahorro OLED)",
                style = KeyStyle.Ghost,
                onClick = { AppState.blackScreen.value = true },
            )
        }
    }
}

@Composable
private fun QuickServiceCard(
    title: String,
    subtitle: String,
    state: StreamState,
    active: Boolean,
    canStart: Boolean,
    startLabel: String,
    stopLabel: String,
    onStart: () -> Unit,
    onStop: () -> Unit,
    detailPrefix: String = "",
) {
    val c = Mic.colors
    Panel(title, trailing = { StatusBadge(state.phase, phaseLabel(state.phase)) }) {
        Text(
            statusLine(state, detailPrefix) ?: subtitle,
            color = if (state.phase == Phase.RETRYING) c.errInk else c.ink2,
            style = TextStyle(fontSize = MicType.body),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        KeyButton(
            text = if (active) stopLabel else startLabel,
            style = if (active) KeyStyle.Danger else KeyStyle.Primary,
            enabled = active || canStart,
            onClick = { if (active) onStop() else onStart() },
        )
    }
}

private fun statusLine(state: StreamState, prefix: String = ""): String? = when (state.phase) {
    Phase.IDLE -> null
    Phase.CONNECTING -> "Conectando a ${state.detail}…"
    Phase.STREAMING -> prefix + state.detail
    Phase.RETRYING -> "${state.detail}. Reintentando…"
}

internal fun phaseLabel(phase: Phase): String = when (phase) {
    Phase.IDLE -> "Detenido"
    Phase.CONNECTING -> "Conectando"
    Phase.STREAMING -> "En vivo"
    Phase.RETRYING -> "Sin conexión"
}

internal fun MainForm.canStart(port: String): Boolean = host.isNotBlank() && port.toIntOrNull()?.let { it in 1..65535 } == true
