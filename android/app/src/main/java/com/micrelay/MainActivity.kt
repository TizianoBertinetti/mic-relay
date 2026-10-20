package com.micrelay

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import com.micrelay.ui.ChoiceList
import com.micrelay.ui.FormRow
import com.micrelay.ui.KeyButton
import com.micrelay.ui.KeyStyle
import com.micrelay.ui.Mic
import com.micrelay.ui.MicField
import com.micrelay.ui.MicTheme
import com.micrelay.ui.Note
import com.micrelay.ui.OptionGrid
import com.micrelay.ui.Panel
import com.micrelay.ui.Seal
import com.micrelay.ui.Segmented
import com.micrelay.ui.StatusBadge

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Pairing.parse(intent?.data)?.let { Pairing.requests.value = it }
        setContent { MicTheme { MainScreen() } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        Pairing.parse(intent.data)?.let { Pairing.requests.value = it }
    }

    override fun onResume() {
        super.onResume()
        AppState.visible = true
        Discovery.start(applicationContext)
    }

    override fun onPause() {
        AppState.visible = false
        Discovery.stop()
        super.onPause()
    }
}

@Composable
private fun MainScreen() {
    val c = Mic.colors
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("mic", Context.MODE_PRIVATE) }
    var host by rememberSaveable { mutableStateOf(prefs.getString("host", "") ?: "") }
    var micPort by rememberSaveable { mutableStateOf(prefs.getString("port", "5005") ?: "5005") }
    var camPort by rememberSaveable { mutableStateOf(prefs.getString("cam_port", "5006") ?: "5006") }
    var front by rememberSaveable { mutableStateOf(prefs.getBoolean("front", false)) }
    var height by rememberSaveable { mutableStateOf(prefs.getInt("height", 720)) }
    var fps by rememberSaveable { mutableStateOf(prefs.getInt("fps", 30)) }
    var audioMode by rememberSaveable { mutableStateOf(prefs.getString("audio_mode", "pcm") ?: "pcm") }
    var micKey by rememberSaveable { mutableStateOf(prefs.getString("mic_key", MicDevices.AUTO) ?: MicDevices.AUTO) }
    var mics by remember { mutableStateOf(MicDevices.list(context)) }
    DisposableEffect(Unit) {
        val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val callback = object : AudioDeviceCallback() {
            override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>?) { mics = MicDevices.list(context) }
            override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>?) { mics = MicDevices.list(context) }
        }
        audio.registerAudioDeviceCallback(callback, null)
        onDispose { audio.unregisterAudioDeviceCallback(callback) }
    }
    var spkPort by rememberSaveable { mutableStateOf(prefs.getString("spk_port", "5008") ?: "5008") }
    var codec by rememberSaveable { mutableStateOf(prefs.getString("codec", "h264") ?: "h264") }

    val found by Discovery.found.collectAsState()
    val ctlState by ControlService.state.collectAsState()
    var ctlPort by rememberSaveable { mutableStateOf(prefs.getString("ctl_port", "5009") ?: "5009") }
    var remoteEnabled by rememberSaveable { mutableStateOf(prefs.getBoolean("remote", false)) }
    var userProfiles by remember { mutableStateOf(Profiles.loadUser(prefs)) }
    var profileName by rememberSaveable { mutableStateOf("") }
    var selectedProfile by rememberSaveable { mutableStateOf("") }
    val allProfiles = Profiles.BUILTIN + userProfiles

    val micState by StreamService.state.collectAsState()
    val camState by VideoService.state.collectAsState()
    val spkState by SpeakerService.state.collectAsState()
    val micActive = micState.phase != Phase.IDLE
    val camActive = camState.phase != Phase.IDLE
    val spkActive = spkState.phase != Phase.IDLE

    // Lo que ofrece la cámara elegida: resoluciones 16:9 y fps (según la resolución).
    val caps = remember(front) { CameraCaps.query(context, front) }
    val sizes = if (codec == "jpeg") caps.sizes.filter { it.height <= CameraCaps.MAX_JPEG_HEIGHT } else caps.sizes
    val shownHeight = sizes.minByOrNull { kotlin.math.abs(it.height - height) }?.height ?: height
    val fpsOptions = caps.fpsOptionsFor(shownHeight)
    val shownFps = fpsOptions.lastOrNull { it <= fps } ?: fpsOptions.first()

    // La entrada guardada solo vale si sigue conectada; si no, Automático
    val shownMic = if (mics.any { it.key == micKey }) micKey else MicDevices.AUTO

    val micPortNumber = micPort.toIntOrNull()
    val camPortNumber = camPort.toIntOrNull()
    val spkPortNumber = spkPort.toIntOrNull()
    val hostOk = host.isNotBlank()
    val canStartMic = hostOk && micPortNumber != null && micPortNumber in 1..65535
    val canStartCam = hostOk && camPortNumber != null && camPortNumber in 1..65535
    val canStartSpk = hostOk && spkPortNumber != null && spkPortNumber in 1..65535

    fun save() {
        prefs.edit()
            .putString("host", host.trim()).putString("port", micPort).putString("cam_port", camPort)
            .putBoolean("front", front).putInt("height", shownHeight).putInt("fps", shownFps).putString("codec", codec).putString("spk_port", spkPort).putString("ctl_port", ctlPort).putBoolean("remote", remoteEnabled).putString("audio_mode", audioMode).putString("mic_key", shownMic).apply()
    }

    var pairMessage by remember { mutableStateOf<String?>(null) }

    fun applyPc(pc: FoundPc) {
        if (pc.key.isEmpty() && pc.id.isNotEmpty() && pc.id != Auth.pairedId(context)) {
            pairMessage = "${pc.name} no está emparejada: escaneá su QR"
        }
        host = pc.host
        micPort = pc.mic.toString()
        camPort = pc.cam.toString()
        spkPort = pc.spk.toString()
        ctlPort = pc.ctl.toString()
    }

    fun applyProfile(p: Profile) {
        selectedProfile = p.name
        audioMode = p.audioMode
        micKey = p.micKey
        front = p.front
        height = p.height
        fps = p.fps
        codec = p.codec
    }

    // Lo que la PC cambie por control remoto se refleja acá
    val prefsListener = remember {
        android.content.SharedPreferences.OnSharedPreferenceChangeListener { p, key ->
            when (key) {
                "front" -> front = p.getBoolean("front", false)
                "height" -> height = p.getInt("height", 720)
                "fps" -> fps = p.getInt("fps", 30)
                "codec" -> codec = p.getString("codec", "h264") ?: "h264"
                "audio_mode" -> audioMode = p.getString("audio_mode", "pcm") ?: "pcm"
                "mic_key" -> micKey = p.getString("mic_key", "") ?: ""
            }
        }
    }
    DisposableEffect(Unit) {
        prefs.registerOnSharedPreferenceChangeListener(prefsListener)
        onDispose { prefs.unregisterOnSharedPreferenceChangeListener(prefsListener) }
    }

    // Control remoto: mientras esté activado y haya PC, se mantiene la conexión de control
    LaunchedEffect(remoteEnabled, host, ctlPort) {
        val port = ctlPort.toIntOrNull()
        if (remoteEnabled && host.isNotBlank() && port != null && port in 1..65535) {
            ContextCompat.startForegroundService(
                context,
                Intent(context, ControlService::class.java)
                    .setAction(ControlService.ACTION_START)
                    .putExtra(ControlService.EXTRA_HOST, host.trim())
                    .putExtra(ControlService.EXTRA_PORT, port),
            )
        } else if (ControlService.state.value.phase != Phase.IDLE) {
            context.startService(Intent(context, ControlService::class.java).setAction(ControlService.ACTION_STOP))
        }
    }

    // QR escaneado o enlace micrelay://pair abierto: cualquier página o app puede abrir el enlace,
    // así que se pide confirmación y no se cambia de PC con transmisiones activas
    val pairing by Pairing.requests.collectAsState()
    var pendingPair by remember { mutableStateOf<FoundPc?>(null) }
    LaunchedEffect(pairing) {
        pairing?.let {
            Pairing.requests.value = null
            if (micActive || camActive || spkActive) {
                pairMessage = "Detené las transmisiones antes de cambiar de PC"
            } else {
                pendingPair = it
            }
        }
    }
    pendingPair?.let { pc ->
        fun cancel() {
            pendingPair = null
            pairMessage = "Emparejamiento cancelado"
        }
        AlertDialog(
            onDismissRequest = { cancel() },
            containerColor = c.panel,
            title = { Text("¿Usar esta PC?", color = c.ink) },
            text = {
                Text(
                    "${pc.name} (${pc.host}). El micrófono, la cámara y el parlante se van a conectar a esta PC. " +
                        "Si no escaneaste vos el QR ni abriste el enlace, cancelá.",
                    color = c.ink2,
                )
            },
            confirmButton = {
                KeyButton(
                    text = "Usar esta PC",
                    modifier = Modifier.width(150.dp),
                    onClick = {
                        Auth.save(context, pc.key)
                        applyPc(pc)
                        save()
                        pendingPair = null
                        pairMessage = "Emparejado con ${pc.name} (${pc.host})"
                    },
                )
            },
            dismissButton = {
                KeyButton(text = "Cancelar", style = KeyStyle.Ghost, modifier = Modifier.width(120.dp), onClick = { cancel() })
            },
        )
    }

    // Si hay una sola PC a la vista y todavía no hay IP, se completa sola
    LaunchedEffect(found) {
        if (host.isBlank() && found.size == 1) applyPc(found[0])
    }

    fun startMic() {
        save()
        ContextCompat.startForegroundService(
            context,
            Intent(context, StreamService::class.java)
                .setAction(StreamService.ACTION_START)
                .putExtra(StreamService.EXTRA_HOST, host.trim())
                .putExtra(StreamService.EXTRA_PORT, micPortNumber)
                .putExtra(StreamService.EXTRA_MIC, shownMic)
                .putExtra(
                    StreamService.EXTRA_MODE,
                    when (audioMode) {
                        "opus" -> StreamService.MODE_OPUS_TCP
                        "udp" -> StreamService.MODE_OPUS_UDP
                        else -> StreamService.MODE_PCM_TCP
                    },
                ),
        )
    }

    fun startSpk() {
        save()
        ContextCompat.startForegroundService(
            context,
            Intent(context, SpeakerService::class.java)
                .setAction(SpeakerService.ACTION_START)
                .putExtra(SpeakerService.EXTRA_HOST, host.trim())
                .putExtra(SpeakerService.EXTRA_PORT, spkPortNumber),
        )
    }

    fun startCam() {
        save()
        ContextCompat.startForegroundService(
            context,
            Intent(context, VideoService::class.java)
                .setAction(VideoService.ACTION_START)
                .putExtra(VideoService.EXTRA_HOST, host.trim())
                .putExtra(VideoService.EXTRA_PORT, camPortNumber)
                .putExtra(VideoService.EXTRA_FRONT, front)
                .putExtra(VideoService.EXTRA_HEIGHT, shownHeight)
                .putExtra(VideoService.EXTRA_FPS, shownFps)
                .putExtra(VideoService.EXTRA_CODEC, if (codec == "jpeg") VideoService.CODEC_JPEG else VideoService.CODEC_H264),
        )
    }

    val micPermissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { granted -> if (granted[Manifest.permission.RECORD_AUDIO] == true) startMic() }
    val camPermissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { granted -> if (granted[Manifest.permission.CAMERA] == true) startCam() }

    fun requestThen(permission: String, launcher: ActivityResultLauncher<Array<String>>, start: () -> Unit) {
        val needed = buildList {
            add(permission)
            if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
        }
        val missing = needed.filter {
            ContextCompat.checkSelfPermission(context, it) != PackageManager.PERMISSION_GRANTED
        }
        if (missing.isEmpty()) start() else launcher.launch(missing.toTypedArray())
    }

    val overall = listOf(micState, camState, spkState).let { states ->
        states.firstOrNull { it.phase == Phase.STREAMING }
            ?: states.firstOrNull { it.phase == Phase.RETRYING }
            ?: states.firstOrNull { it.phase == Phase.CONNECTING }
            ?: StreamState(Phase.IDLE)
    }

    Column(
        Modifier
            .fillMaxSize()
            .background(c.paper)
            .systemBarsPadding()
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(Modifier.padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Seal()
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    "Mic Relay",
                    color = c.ink,
                    style = TextStyle(fontSize = 24.sp, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Serif),
                )
                Text("Micrófono y cámara del celular", color = c.ink2, style = TextStyle(fontSize = 13.sp))
            }
            StatusBadge(overall.phase, if (overall.phase == Phase.IDLE) "Detenido" else phaseLabel(overall.phase))
        }

        Panel("Conexión") {
            FormRow("IP de la PC") {
                MicField(
                    value = host,
                    onChange = { host = it.filter { ch -> ch.isDigit() || ch == '.' || ch.isLetter() || ch == '-' } },
                    placeholder = "192.168.0.64",
                    enabled = !micActive && !camActive,
                    keyboardType = KeyboardType.Uri,
                    mono = true,
                )
            }
            found.forEach { pc ->
                KeyButton(
                    text = "${pc.name} · ${pc.host}",
                    style = if (pc.host == host.trim()) KeyStyle.Primary else KeyStyle.Ghost,
                    enabled = !micActive && !camActive && !spkActive,
                    onClick = { applyPc(pc) },
                )
            }
            KeyButton(
                text = "Escanear QR de la PC",
                style = KeyStyle.Ghost,
                enabled = !micActive && !camActive && !spkActive,
                onClick = { Pairing.scan(context) { pairMessage = it } },
            )
            pairMessage?.let { Note(it) }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Control desde la PC", color = c.ink, modifier = Modifier.weight(1f))
                StatusBadge(ctlState.phase, if (ctlState.phase == Phase.STREAMING) "Conectado" else phaseLabel(ctlState.phase).replace("Transmitiendo", "Conectado"))
            }
            KeyButton(
                text = if (remoteEnabled) "Desactivar control desde la PC" else "Activar control desde la PC",
                style = if (remoteEnabled) KeyStyle.Danger else KeyStyle.Ghost,
                enabled = hostOk,
                onClick = { remoteEnabled = !remoteEnabled; save() },
            )
            Note("Deja que la PC inicie, detenga y cambie la cámara, el micrófono y el parlante. Para iniciar desde cero, la app tiene que estar abierta.")
            Note(
                if (found.isEmpty()) "Buscando PCs con Mic Relay abierto en este WiFi… Si no aparece, escribí la IP a mano."
                else "PCs con Mic Relay abierto en este WiFi. Tocá una para usarla."
            )
        }

        Panel("Perfiles") {
            OptionGrid(
                allProfiles.map { it.name to it.name },
                selected = selectedProfile,
                onSelect = { name -> allProfiles.firstOrNull { it.name == name }?.let(::applyProfile) },
                enabled = !micActive && !camActive,
                perRow = 2,
            )
            Note("Un perfil guarda el modo de audio, el micrófono y los ajustes de cámara. Tocalo para aplicarlo.")
            FormRow("Nombre") {
                MicField(profileName, { profileName = it.take(30) }, placeholder = "Mi perfil")
            }
            KeyButton(
                text = "Guardar ajustes actuales como perfil",
                style = KeyStyle.Ghost,
                enabled = profileName.isNotBlank() && allProfiles.none { it.builtin && it.name == profileName.trim() },
                onClick = {
                    val name = profileName.trim()
                    val p = Profile(name, audioMode, shownMic, front, shownHeight, shownFps, codec)
                    userProfiles = userProfiles.filter { it.name != name } + p
                    Profiles.saveUser(prefs, userProfiles)
                    selectedProfile = name
                    profileName = ""
                },
            )
            if (userProfiles.any { it.name == selectedProfile }) {
                KeyButton(
                    text = "Eliminar «$selectedProfile»",
                    style = KeyStyle.Danger,
                    onClick = {
                        userProfiles = userProfiles.filter { it.name != selectedProfile }
                        Profiles.saveUser(prefs, userProfiles)
                        selectedProfile = ""
                    },
                )
            }
        }

        Panel("Micrófono", trailing = { StatusBadge(micState.phase, phaseLabel(micState.phase)) }) {
            FormRow("Micrófono") {
                ChoiceList(
                    listOf(MicDevices.AUTO to "Automático") + mics.map { it.key to it.label },
                    selected = shownMic,
                    onSelect = { micKey = it },
                    enabled = !micActive,
                )
            }
            Note("Con auriculares Bluetooth conectados, elegí «Micrófono del teléfono» para seguir usando el del celular.")
            FormRow("Modo") {
                OptionGrid(
                    listOf("pcm" to "PCM · TCP", "opus" to "Opus · TCP", "udp" to "Opus · UDP"),
                    selected = audioMode,
                    onSelect = { audioMode = it },
                    enabled = !micActive,
                    perRow = 2,
                )
            }
            Note("PCM: máxima calidad. Opus usa ~10 veces menos datos. UDP tiene menos demora pero tolera peor una red con pérdidas.")
            FormRow("Puerto") {
                MicField(micPort, { micPort = it.filter(Char::isDigit).take(5) }, enabled = !micActive,
                    keyboardType = KeyboardType.Number, mono = true)
            }
            KeyButton(
                text = if (micActive) "Detener micrófono" else "Iniciar micrófono",
                style = if (micActive) KeyStyle.Danger else KeyStyle.Primary,
                enabled = micActive || canStartMic,
                onClick = {
                    if (micActive) context.startService(
                        Intent(context, StreamService::class.java).setAction(StreamService.ACTION_STOP)
                    ) else requestThen(Manifest.permission.RECORD_AUDIO, micPermissions, ::startMic)
                },
            )
            detailNote(micState)?.let { Note(it) }
        }

        Panel("Cámara", trailing = { StatusBadge(camState.phase, phaseLabel(camState.phase)) }) {
            FormRow("Lente") {
                Segmented(
                    listOf("back" to "Trasera", "front" to "Frontal"),
                    selected = if (front) "front" else "back",
                    onSelect = { front = it == "front" },
                    enabled = !camActive,
                )
            }
            FormRow("Resolución") {
                OptionGrid(
                    sizes.map { it.height.toString() to "${it.height}p" },
                    selected = shownHeight.toString(),
                    onSelect = { height = it.toInt() },
                    enabled = !camActive,
                )
            }
            FormRow("Cuadros/s") {
                OptionGrid(
                    fpsOptions.map { it.toString() to "$it fps" },
                    selected = shownFps.toString(),
                    onSelect = { fps = it.toInt() },
                    enabled = !camActive,
                )
            }
            FormRow("Códec") {
                Segmented(
                    listOf("h264" to "H.264", "jpeg" to "JPEG"),
                    selected = codec,
                    onSelect = { codec = it },
                    enabled = !camActive,
                )
            }
            Note("H.264 usa mucho menos WiFi y batería. JPEG es el modo de compatibilidad.")
            Note("Solo se ofrece lo que esta cámara soporta. Más resolución y fps usan más WiFi y más batería.")
            FormRow("Puerto") {
                MicField(camPort, { camPort = it.filter(Char::isDigit).take(5) }, enabled = !camActive,
                    keyboardType = KeyboardType.Number, mono = true)
            }
            KeyButton(
                text = if (camActive) "Detener cámara" else "Iniciar cámara",
                style = if (camActive) KeyStyle.Danger else KeyStyle.Primary,
                enabled = camActive || canStartCam,
                onClick = {
                    if (camActive) context.startService(
                        Intent(context, VideoService::class.java).setAction(VideoService.ACTION_STOP)
                    ) else requestThen(Manifest.permission.CAMERA, camPermissions, ::startCam)
                },
            )
            detailNote(camState)?.let { Note(it) }
        }

        Panel("Parlante", trailing = { StatusBadge(spkState.phase, phaseLabel(spkState.phase)) }) {
            Note("Reproduce en este teléfono el audio de la PC. En la PC, Mic Relay tiene que estar abierto con «Enviar el audio de la PC al teléfono» activado.")
            FormRow("Puerto") {
                MicField(spkPort, { spkPort = it.filter(Char::isDigit).take(5) }, enabled = !spkActive,
                    keyboardType = KeyboardType.Number, mono = true)
            }
            KeyButton(
                text = if (spkActive) "Detener parlante" else "Iniciar parlante",
                style = if (spkActive) KeyStyle.Danger else KeyStyle.Primary,
                enabled = spkActive || canStartSpk,
                onClick = {
                    if (spkActive) context.startService(
                        Intent(context, SpeakerService::class.java).setAction(SpeakerService.ACTION_STOP)
                    ) else startSpk()
                },
            )
            detailNote(spkState)?.let { Note(it.replace("Enviando a", "Reproduciendo desde")) }
        }

        Panel("Sesiones largas") {
            Note("Para que Android no corte la transmisión con la pantalla apagada, permití la excepción de batería.")
            KeyButton(
                text = "Evitar que Android corte la transmisión",
                style = KeyStyle.Ghost,
                onClick = { requestIgnoreBatteryOptimizations(context) },
            )
        }
    }
}

private fun phaseLabel(phase: Phase): String = when (phase) {
    Phase.IDLE -> "Detenido"
    Phase.CONNECTING -> "Conectando"
    Phase.STREAMING -> "Transmitiendo"
    Phase.RETRYING -> "Sin conexión"
}

private fun detailNote(state: StreamState): String? = when (state.phase) {
    Phase.IDLE -> null
    Phase.CONNECTING -> "Conectando a ${state.detail}…"
    Phase.STREAMING -> "Enviando a ${state.detail}."
    Phase.RETRYING -> "${state.detail}. Reintentando…"
}

private fun requestIgnoreBatteryOptimizations(context: Context) {
    val power = context.getSystemService(Context.POWER_SERVICE) as PowerManager
    val intent = if (power.isIgnoringBatteryOptimizations(context.packageName)) {
        Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)
    } else {
        Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${context.packageName}"))
    }
    context.startActivity(intent)
}
