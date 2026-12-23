package com.micrelay

import com.micrelay.R
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import com.micrelay.ui.ChoiceList
import com.micrelay.ui.FormRow
import com.micrelay.ui.Note
import com.micrelay.ui.OptionGrid
import com.micrelay.ui.Panel
import com.micrelay.ui.Segmented
import com.micrelay.ui.StatusBadge

/** Cámara y audio: lo que se elige antes de transmitir. */
@Composable
internal fun CaptureTab(
    form: MainForm,
    micState: StreamState,
    camState: StreamState,
) {
    with(form) {
        val micActive = micState.phase != Phase.IDLE
        val camActive = camState.phase != Phase.IDLE

        Panel(stringResource(R.string.camera), trailing = { StatusBadge(camState.phase, phaseLabel(camState.phase)) }) {
            if (camActive) {
                Note(stringResource(R.string.camera_busy_note))
            }
            FormRow(stringResource(R.string.camera_lens)) {
                if (cameras.isNotEmpty()) {
                    ChoiceList(
                        cameras.map { it.id to it.label },
                        selected = cameraId.ifBlank { cameras.first().id },
                        onSelect = { id ->
                            cameraId = id
                            cameras.firstOrNull { it.id == id }?.let { front = it.front }
                            save()
                        },
                        enabled = !camActive,
                    )
                } else {
                    Segmented(
                        listOf("back" to stringResource(R.string.lens_back), "front" to stringResource(R.string.lens_front)),
                        selected = if (front) "front" else "back",
                        onSelect = { front = it == "front"; save() },
                        enabled = !camActive,
                    )
                }
            }
            FormRow(stringResource(R.string.aspect_label)) {
                Segmented(
                    listOf("16:9" to "16:9", "4:3" to "4:3"),
                    selected = aspect,
                    onSelect = { aspect = it; save() },
                    enabled = !camActive,
                )
            }
            FormRow(stringResource(R.string.quality)) {
                Segmented(
                    listOf(
                        AutoQuality.AUTO to stringResource(R.string.quality_auto),
                        AutoQuality.SHARP to stringResource(R.string.quality_sharp),
                        AutoQuality.MANUAL to stringResource(R.string.quality_manual),
                    ),
                    selected = quality,
                    onSelect = { quality = it; save() },
                    enabled = !camActive,
                )
            }
            plan?.let {
                val note = if (quality == AutoQuality.SHARP) R.string.quality_sharp_note else R.string.quality_auto_note
                Note(stringResource(note, LocalContext.current.describe(it)))
            }
            if (quality == AutoQuality.MANUAL) {
                FormRow(stringResource(R.string.resolution)) {
                    OptionGrid(
                        sizes.map { s ->
                            val mp = (s.width.toDouble() * s.height.toDouble()) / 1_000_000.0
                            s.height.toString() to "${s.height}p · ${"%.1f".format(mp)}MP"
                        },
                        selected = shownHeight.toString(),
                        onSelect = { height = it.toInt(); save() },
                        enabled = !camActive,
                        perRow = 2,
                    )
                }
                FormRow(stringResource(R.string.fps_label)) {
                    OptionGrid(
                        fpsOptions.map { it.toString() to "$it fps" },
                        selected = shownFps.toString(),
                        onSelect = { fps = it.toInt(); save() },
                        enabled = !camActive,
                        perRow = 3,
                    )
                }
                FormRow(stringResource(R.string.video_codec)) {
                    Segmented(
                        listOf("h264" to "H.264", "hevc" to "H.265", "jpeg" to "JPEG"),
                        selected = codec,
                        onSelect = { codec = it; save() },
                        enabled = !camActive,
                    )
                }
                Note(stringResource(R.string.codec_note))
            }
        }

        Panel(stringResource(R.string.mic), trailing = { StatusBadge(micState.phase, phaseLabel(micState.phase)) }) {
            if (micActive) {
                Note(stringResource(R.string.mic_busy_note))
            }
            FormRow(stringResource(R.string.audio_input)) {
                ChoiceList(
                    listOf(MicDevices.AUTO to stringResource(R.string.automatic)) + mics.map { it.key to it.label },
                    selected = shownMic,
                    onSelect = { micKey = it; save() },
                    enabled = !micActive,
                )
            }
            FormRow(stringResource(R.string.quality_latency)) {
                OptionGrid(
                    listOf("pcm" to stringResource(R.string.audio_pcm), "opus" to stringResource(R.string.audio_opus), "udp" to stringResource(R.string.audio_udp)),
                    selected = audioMode,
                    onSelect = { audioMode = it; save() },
                    enabled = !micActive,
                    perRow = 2,
                )
            }
            if (audioMode == "udp" && Pairing.isUsb(host)) Note(stringResource(R.string.udp_usb_note))
        }
    }
}
