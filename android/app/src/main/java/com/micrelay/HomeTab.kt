package com.micrelay

import com.micrelay.R
import androidx.compose.ui.res.stringResource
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
                    "opus" -> stringResource(R.string.mode_opus)
                    "udp" -> stringResource(R.string.mode_udp)
                    else -> stringResource(R.string.mode_pcm)
                },
            )
            val lbl = mics.firstOrNull { it.key == shownMic }?.label ?: stringResource(R.string.automatic)
            append(" · $lbl")
        }
        val camSummary = buildString {
            append(activeCam?.label ?: if (front) stringResource(R.string.lens_front) else stringResource(R.string.lens_back))
            append(" · ")
            append(plan?.let(context::describe) ?: "${shownHeight}p ${shownFps}fps · $aspect · ${codec.uppercase()}")
        }
        val canStartMic = canStart(micPort)
        val canStartCam = canStart(camPort)
        val canStartSpk = canStart(spkPort)

        if (!hostOk) {
            Panel(stringResource(R.string.home_connect_title)) {
                Note(stringResource(R.string.home_connect_note))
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
            }
        }

        // Tarjeta Micrófono
        QuickServiceCard(
            title = stringResource(R.string.mic),
            subtitle = micSummary,
            state = micState,
            active = micActive,
            canStart = canStartMic,
            startLabel = stringResource(R.string.start_mic),
            stopLabel = stringResource(R.string.stop_mic),
            onStart = onStartMic,
            onStop = { context.startService(Intent(context, StreamService::class.java).setAction(StreamService.ACTION_STOP)) },
        )

        // Tarjeta Cámara
        QuickServiceCard(
            title = stringResource(R.string.camera),
            subtitle = camSummary,
            state = camState,
            active = camActive,
            canStart = canStartCam,
            startLabel = stringResource(R.string.start_camera),
            stopLabel = stringResource(R.string.stop_camera),
            onStart = onStartCam,
            onStop = { context.startService(Intent(context, VideoService::class.java).setAction(VideoService.ACTION_STOP)) },
        )

        // Tarjeta Parlante
        QuickServiceCard(
            title = stringResource(R.string.speaker),
            subtitle = stringResource(R.string.speaker_hint),
            state = spkState,
            active = spkActive,
            canStart = canStartSpk,
            startLabel = stringResource(R.string.start_speaker),
            stopLabel = stringResource(R.string.stop_speaker),
            detailPrefix = stringResource(R.string.playing_prefix),
            onStart = onStartSpk,
            onStop = { context.startService(Intent(context, SpeakerService::class.java).setAction(SpeakerService.ACTION_STOP)) },
        )

        // Control remoto desde PC (visible directo!)
        Panel(
            stringResource(R.string.remote_title),
            trailing = {
                StatusBadge(
                    ctlState.phase,
                    if (ctlState.phase == Phase.STREAMING) stringResource(R.string.connected) else phaseLabel(ctlState.phase),
                )
            },
        ) {
            Note(stringResource(R.string.remote_note))
            KeyButton(
                text = if (remoteEnabled) stringResource(R.string.remote_off) else stringResource(R.string.remote_on),
                style = if (remoteEnabled) KeyStyle.Danger else KeyStyle.Ghost,
                enabled = hostOk,
                onClick = { remoteEnabled = !remoteEnabled; save() },
            )
        }

        if (busy) {
            KeyButton(
                text = stringResource(R.string.black_screen_button),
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

@Composable
private fun statusLine(state: StreamState, prefix: String = ""): String? = when (state.phase) {
    Phase.IDLE -> null
    Phase.CONNECTING -> stringResource(R.string.status_connecting, state.detail)
    Phase.STREAMING -> prefix + state.detail
    Phase.RETRYING -> stringResource(R.string.status_retrying, state.detail)
}

@Composable
internal fun phaseLabel(phase: Phase): String = when (phase) {
    Phase.IDLE -> stringResource(R.string.phase_idle)
    Phase.CONNECTING -> stringResource(R.string.phase_connecting)
    Phase.STREAMING -> stringResource(R.string.phase_streaming)
    Phase.RETRYING -> stringResource(R.string.phase_retrying)
}

internal fun MainForm.canStart(port: String): Boolean = host.isNotBlank() && port.toIntOrNull()?.let { it in 1..65535 } == true
