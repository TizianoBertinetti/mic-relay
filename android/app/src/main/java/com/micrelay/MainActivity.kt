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
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import com.micrelay.ui.ChoiceList
import com.micrelay.ui.Collapsible
import com.micrelay.ui.FormRow
import com.micrelay.ui.KeyButton
import com.micrelay.ui.KeyStyle
import com.micrelay.ui.LinkButton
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
        setContent {
            MicTheme {
                val blackScreen by AppState.blackScreen.collectAsState()
                LaunchedEffect(blackScreen) {
                    val lp = window.attributes
                    lp.screenBrightness = if (blackScreen) 0.01f else -1f
                    window.attributes = lp
                }
                Box(Modifier.fillMaxSize()) {
                    MainScreen()
                    if (blackScreen) {
                        Box(
                            Modifier
                                .fillMaxSize()
                                .background(Color.Black)
                                .pointerInput(Unit) {
                                    detectTapGestures(onDoubleTap = { AppState.blackScreen.value = false })
                                },
                            contentAlignment = Alignment.BottomCenter,
                        ) {
                            Text(
                                "Ahorro OLED activo · doble toque para salir",
                                color = Color(0xFF333333),
                                style = TextStyle(fontSize = 12.sp),
                                modifier = Modifier.padding(bottom = 28.dp),
                            )
                        }
                    }
                }
            }
        }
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
    var editingPc by rememberSaveable { mutableStateOf(false) }
    val ctlState by ControlService.state.collectAsState()
    var ctlPort by rememberSaveable { mutableStateOf(prefs.getString("ctl_port", "5009") ?: "5009") }
    var remoteEnabled by rememberSaveable { mutableStateOf(prefs.getBoolean("remote", false)) }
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
        editingPc = false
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
            // Mientras se escribe la IP o el puerto, cada tecla relanza este efecto: se espera a que pare
            kotlinx.coroutines.delay(800)
            if (runCatching { Auth.key(context) }.isFailure) return@LaunchedEffect
            runCatching {
                ContextCompat.startForegroundService(
                    context,
                    Intent(context, ControlService::class.java)
                        .setAction(ControlService.ACTION_START)
                        .putExtra(ControlService.EXTRA_HOST, host.trim())
                        .putExtra(ControlService.EXTRA_PORT, port),
                )
            }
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
                val replacing = Auth.pairedId(context).let { it.isNotEmpty() && it != Auth.fingerprint(pc.key) }
                Text(
                    (if (replacing) "Atención: ya estás emparejado con otra PC y esta clave la reemplaza. " else "") +
                        "${pc.name} (${pc.host}). El micrófono, la cámara y el parlante se van a conectar a esta PC. " +
                        "Comprobá que la huella ${Auth.fingerprint(pc.key).take(8)} sea la que muestra la PC. " +
                        "Si no escaneaste vos el QR ni abriste el enlace, cancelá.",
                    color = if (replacing) c.shu else c.ink2,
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

    // N6: sin la clave del QR no se arranca nada (el servicio reintentaría para siempre)
    fun pairedOrAsk(): Boolean {
        val paired = runCatching { Auth.key(context) }.isSuccess
        if (!paired) pairMessage = "Primero escaneá el QR de la PC («Escanear QR de la PC»)"
        return paired
    }

    fun launch(intent: Intent) {
        try {
            ContextCompat.startForegroundService(context, intent)
        } catch (e: RuntimeException) {
            pairMessage = "Android no dejó arrancar la transmisión: ${e.message ?: e.javaClass.simpleName}"
        }
    }

    fun startMic() {
        if (!pairedOrAsk()) return
        save()
        launch(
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
        if (!pairedOrAsk()) return
        save()
        launch(
            Intent(context, SpeakerService::class.java)
                .setAction(SpeakerService.ACTION_START)
                .putExtra(SpeakerService.EXTRA_HOST, host.trim())
                .putExtra(SpeakerService.EXTRA_PORT, spkPortNumber),
        )
    }

    fun startCam() {
        if (!pairedOrAsk()) return
        save()
        launch(
            Intent(context, VideoService::class.java)
                .setAction(VideoService.ACTION_START)
                .putExtra(VideoService.EXTRA_HOST, host.trim())
                .putExtra(VideoService.EXTRA_PORT, camPortNumber)
                .putExtra(VideoService.EXTRA_FRONT, front)
                .putExtra(VideoService.EXTRA_HEIGHT, shownHeight)
                .putExtra(VideoService.EXTRA_FPS, shownFps)
                .putExtra(
                    VideoService.EXTRA_CODEC,
                    when (codec) {
                        "jpeg" -> VideoService.CODEC_JPEG
                        "hevc" -> VideoService.CODEC_HEVC
                        else -> VideoService.CODEC_H264
                    },
                )
                .putExtra(VideoService.EXTRA_BITRATE_PROFILE, prefs.getString("cam_bitrate_profile", "balanced") ?: "balanced"),
        )
    }

    val micPermissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { granted ->
        if (granted[Manifest.permission.RECORD_AUDIO] == true) startMic()
        else pairMessage = "Sin permiso del micrófono no se puede transmitir. Activalo en Ajustes › Apps › Mic Relay › Permisos."
    }
    val camPermissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { granted ->
        if (granted[Manifest.permission.CAMERA] == true) startCam()
        else pairMessage = "Sin permiso de la cámara no se puede transmitir. Activalo en Ajustes › Apps › Mic Relay › Permisos."
    }
    // El parlante no necesita permisos propios, pero sí la notificación (Android 13+) para poder detenerlo
    val spkPermissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { startSpk() }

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

    val busy = micActive || camActive || spkActive
    val pcNow = found.firstOrNull { it.host == host.trim() }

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

        // ---- PC: una línea si ya hay una; el campo de IP solo cuando hace falta
        Panel("PC") {
            if (hostOk && !editingPc) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(pcNow?.name ?: host.trim(), color = c.ink, style = TextStyle(fontSize = 16.sp, fontWeight = FontWeight.SemiBold))
                        Text(
                            host.trim() + if (pcNow != null) " · en este WiFi" else "",
                            color = c.ink2, style = TextStyle(fontSize = 13.sp),
                        )
                    }
                    LinkButton("Cambiar", { editingPc = true }, enabled = !busy)
                }
                if (busy) Note("Para cambiar de PC, detené las transmisiones.")
                pairMessage?.let { Note(it) }
            } else {
                FormRow("IP de la PC") {
                    MicField(
                        value = host,
                        onChange = { host = it.filter { ch -> ch.isDigit() || ch == '.' || ch.isLetter() || ch == '-' } },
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
                KeyButton(
                    text = "USB (127.0.0.1)",
                    style = if (host.trim() == "127.0.0.1") KeyStyle.Primary else KeyStyle.Ghost,
                    enabled = !busy,
                    onClick = {
                        host = "127.0.0.1"
                        editingPc = false
                        save()
                    },
                )
                KeyButton(
                    text = "Escanear QR de la PC",
                    style = KeyStyle.Ghost,
                    enabled = !busy,
                    onClick = { Pairing.scan(context) { pairMessage = it } },
                )
                pairMessage?.let { Note(it) }
                Note(
                    if (found.isEmpty()) "Buscando PCs con Mic Relay abierto en este WiFi… o escaneá el QR."
                    else "Tocá la PC para usarla."
                )
                if (hostOk) LinkButton("Listo", { editingPc = false })
            }
        }

        // ---- Micrófono
        ServiceCard(
            title = "Micrófono", state = micState, active = micActive, canStart = canStartMic,
            startLabel = "Iniciar micrófono", stopLabel = "Detener micrófono",
            onStart = { requestThen(Manifest.permission.RECORD_AUDIO, micPermissions, ::startMic) },
            onStop = { context.startService(Intent(context, StreamService::class.java).setAction(StreamService.ACTION_STOP)) },
        ) {
            FormRow("Entrada") {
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
                    listOf("pcm" to "Calidad máxima", "opus" to "Liviano", "udp" to "Menos demora"),
                    selected = audioMode,
                    onSelect = { audioMode = it },
                    enabled = !micActive,
                    perRow = 2,
                )
            }
            Note("Calidad máxima manda el audio sin comprimir (PCM). Liviano usa Opus: unas 10 veces menos datos. " +
                "Menos demora es Opus por UDP: responde más rápido pero tolera peor un WiFi con cortes.")
        }

        // ---- Cámara
        ServiceCard(
            title = "Cámara", state = camState, active = camActive, canStart = canStartCam,
            startLabel = "Iniciar cámara", stopLabel = "Detener cámara",
            onStart = { requestThen(Manifest.permission.CAMERA, camPermissions, ::startCam) },
            onStop = { context.startService(Intent(context, VideoService::class.java).setAction(VideoService.ACTION_STOP)) },
        ) {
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
                    listOf("h264" to "H.264", "hevc" to "H.265", "jpeg" to "JPEG"),
                    selected = codec,
                    onSelect = { codec = it },
                    enabled = !camActive,
                )
            }
            Note("H.264 es el más compatible; H.265 ahorra ~35% de WiFi; JPEG sirve como respaldo.")
        }

        // ---- Parlante
        ServiceCard(
            title = "Parlante", state = spkState, active = spkActive, canStart = canStartSpk,
            startLabel = "Iniciar parlante", stopLabel = "Detener parlante",
            onStart = {
                val notify = Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(
                    context, Manifest.permission.POST_NOTIFICATIONS,
                ) != PackageManager.PERMISSION_GRANTED
                if (notify) spkPermissions.launch(arrayOf(Manifest.permission.POST_NOTIFICATIONS)) else startSpk()
            },
            onStop = { context.startService(Intent(context, SpeakerService::class.java).setAction(SpeakerService.ACTION_STOP)) },
            detailPrefix = "Reproduciendo el audio de la PC · ",
        )

        KeyButton(
            text = "Modo pantalla negra (ahorro OLED)",
            style = KeyStyle.Ghost,
            onClick = { AppState.blackScreen.value = true },
        )

        // ---- Todo lo demás, plegado
        Collapsible("Ajustes avanzados", boxed = true) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Control desde la PC", color = c.ink, modifier = Modifier.weight(1f))
                StatusBadge(
                    ctlState.phase,
                    if (ctlState.phase == Phase.STREAMING) "Conectado" else phaseLabel(ctlState.phase),
                )
            }
            KeyButton(
                text = if (remoteEnabled) "Desactivar control desde la PC" else "Activar control desde la PC",
                style = if (remoteEnabled) KeyStyle.Danger else KeyStyle.Ghost,
                enabled = hostOk,
                onClick = { remoteEnabled = !remoteEnabled; save() },
            )
            Note("Deja que la PC inicie, detenga y cambie la cámara, el micrófono y el parlante. Para iniciar desde cero, la app tiene que estar abierta.")
            FormRow("Puerto micrófono") {
                MicField(micPort, { micPort = it.filter(Char::isDigit).take(5) }, enabled = !busy,
                    keyboardType = KeyboardType.Number, mono = true)
            }
            FormRow("Puerto cámara") {
                MicField(camPort, { camPort = it.filter(Char::isDigit).take(5) }, enabled = !busy,
                    keyboardType = KeyboardType.Number, mono = true)
            }
            FormRow("Puerto parlante") {
                MicField(spkPort, { spkPort = it.filter(Char::isDigit).take(5) }, enabled = !busy,
                    keyboardType = KeyboardType.Number, mono = true)
            }
            FormRow("Puerto control") {
                MicField(ctlPort, { ctlPort = it.filter(Char::isDigit).take(5) }, enabled = !busy,
                    keyboardType = KeyboardType.Number, mono = true)
            }
            Note("Para sesiones largas, permití la excepción de batería: así Android no corta la transmisión con la pantalla apagada.")
            KeyButton(
                text = "Evitar que Android corte la transmisión",
                style = KeyStyle.Ghost,
                onClick = { requestIgnoreBatteryOptimizations(context) },
            )
        }
    }
}

/** Tarjeta de un servicio: un botón grande y una línea de estado; los detalles van en «Opciones». */
@Composable
private fun ServiceCard(
    title: String,
    state: StreamState,
    active: Boolean,
    canStart: Boolean,
    startLabel: String,
    stopLabel: String,
    onStart: () -> Unit,
    onStop: () -> Unit,
    detailPrefix: String = "",
    options: (@Composable ColumnScope.() -> Unit)? = null,
) {
    Panel(title, trailing = { StatusBadge(state.phase, phaseLabel(state.phase)) }) {
        statusLine(state, detailPrefix)?.let { Note(it) }
        KeyButton(
            text = if (active) stopLabel else startLabel,
            style = if (active) KeyStyle.Danger else KeyStyle.Primary,
            enabled = active || canStart,
            onClick = { if (active) onStop() else onStart() },
        )
        if (options != null) Collapsible("Opciones", content = options)
    }
}

private fun statusLine(state: StreamState, prefix: String = ""): String? = when (state.phase) {
    Phase.IDLE -> null
    Phase.CONNECTING -> "Conectando a ${state.detail}…"
    Phase.STREAMING -> prefix + state.detail
    Phase.RETRYING -> "${state.detail}. Reintentando…"
}

private fun phaseLabel(phase: Phase): String = when (phase) {
    Phase.IDLE -> "Detenido"
    Phase.CONNECTING -> "Conectando"
    Phase.STREAMING -> "Transmitiendo"
    Phase.RETRYING -> "Sin conexión"
}

/** Abre la lista de optimización de batería del sistema (o, si este Android no la tiene, los datos de la app). */
private fun requestIgnoreBatteryOptimizations(context: Context) {
    val intents = listOf(
        Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}")),
    )
    for (intent in intents) {
        try {
            context.startActivity(intent)
            return
        } catch (e: android.content.ActivityNotFoundException) {
            // probar la siguiente
        }
    }
}
