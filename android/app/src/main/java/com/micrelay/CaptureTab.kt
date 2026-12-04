package com.micrelay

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

        Panel("Cámara", trailing = { StatusBadge(camState.phase, phaseLabel(camState.phase)) }) {
            if (camActive) {
                Note("La cámara está transmitiendo. Detenela en Inicio para editar acá (o cambiala en vivo desde Control en la PC).")
            }
            FormRow("Cámara / Lente") {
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
                        listOf("back" to "Trasera", "front" to "Frontal"),
                        selected = if (front) "front" else "back",
                        onSelect = { front = it == "front"; save() },
                        enabled = !camActive,
                    )
                }
            }
            FormRow("Formato") {
                Segmented(
                    listOf("16:9" to "16:9", "4:3" to "4:3"),
                    selected = aspect,
                    onSelect = { aspect = it; save() },
                    enabled = !camActive,
                )
            }
            FormRow("Resolución") {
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
            FormRow("Cuadros por segundo") {
                OptionGrid(
                    fpsOptions.map { it.toString() to "$it fps" },
                    selected = shownFps.toString(),
                    onSelect = { fps = it.toInt(); save() },
                    enabled = !camActive,
                    perRow = 3,
                )
            }
            FormRow("Códec de video") {
                Segmented(
                    listOf("h264" to "H.264", "hevc" to "H.265", "jpeg" to "JPEG"),
                    selected = codec,
                    onSelect = { codec = it; save() },
                    enabled = !camActive,
                )
            }
            Note("H.264 es el más compatible; H.265 usa ~35% menos WiFi; JPEG es respaldo.")
        }

        Panel("Micrófono", trailing = { StatusBadge(micState.phase, phaseLabel(micState.phase)) }) {
            if (micActive) {
                Note("Detené el micrófono en Inicio para cambiar la entrada o el modo.")
            }
            FormRow("Entrada de audio") {
                ChoiceList(
                    listOf(MicDevices.AUTO to "Automático") + mics.map { it.key to it.label },
                    selected = shownMic,
                    onSelect = { micKey = it; save() },
                    enabled = !micActive,
                )
            }
            FormRow("Calidad y latencia") {
                OptionGrid(
                    listOf("pcm" to "Máxima (PCM)", "opus" to "Liviano (Opus)", "udp" to "Mínima demora"),
                    selected = audioMode,
                    onSelect = { audioMode = it; save() },
                    enabled = !micActive,
                    perRow = 2,
                )
            }
        }
    }
}
