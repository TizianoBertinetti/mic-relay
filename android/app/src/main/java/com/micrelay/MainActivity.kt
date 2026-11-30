package com.micrelay

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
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
import androidx.compose.runtime.mutableIntStateOf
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.micrelay.ui.BottomTabBar
import com.micrelay.ui.ChoiceList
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
import com.micrelay.ui.PillButton
import com.micrelay.ui.Seal
import com.micrelay.ui.Segmented
import com.micrelay.ui.StatusBadge

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Pairing.parse(intent?.data)?.let { Pairing.requests.value = it }
        setContent {
            val prefs = remember { getSharedPreferences("mic", Context.MODE_PRIVATE) }
            val sysDark = isSystemInDarkTheme()
            var darkTheme by rememberSaveable {
                mutableStateOf(
                    when (prefs.getString("ui_theme", "auto")) {
                        "dark" -> true
                        "light" -> false
                        else -> sysDark
                    },
                )
            }
            MicTheme(darkTheme = darkTheme) {
                val blackScreen by AppState.blackScreen.collectAsState()
                BackHandler(enabled = blackScreen) {
                    AppState.blackScreen.value = false
                }
                LaunchedEffect(blackScreen) {
                    val lp = window.attributes
                    lp.screenBrightness = if (blackScreen) 0.005f else -1f
                    window.attributes = lp
                    if (blackScreen) {
                        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    } else {
                        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    }
                    val ctrl = WindowCompat.getInsetsController(window, window.decorView)
                    ctrl.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                    if (blackScreen) {
                        ctrl.hide(WindowInsetsCompat.Type.systemBars())
                    } else {
                        ctrl.show(WindowInsetsCompat.Type.systemBars())
                    }
                }
                Box(Modifier.fillMaxSize()) {
                    MainScreen(
                        darkTheme = darkTheme,
                        onToggleTheme = {
                            darkTheme = !darkTheme
                            prefs.edit().putString("ui_theme", if (darkTheme) "dark" else "light").apply()
                        },
                    )
                    if (blackScreen) {
                        Box(
                            Modifier
                                .fillMaxSize()
                                .background(Color.Black)
                                .pointerInput(Unit) {
                                    detectTapGestures(
                                        onTap = { /* absorber toques accidentales */ },
                                        onDoubleTap = { AppState.blackScreen.value = false },
                                    )
                                },
                            contentAlignment = Alignment.BottomCenter,
                        ) {
                            Text(
                                "Ahorro OLED activo · doble toque o Atrás para salir",
                                color = Color(0xFF2A2A2A),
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
private fun MainScreen(darkTheme: Boolean, onToggleTheme: () -> Unit) {
    val context = LocalContext.current
    val c = Mic.colors
    val prefs = remember { context.getSharedPreferences("mic", Context.MODE_PRIVATE) }

    var activeTab by rememberSaveable { mutableIntStateOf(0) }
    var host by rememberSaveable { mutableStateOf(prefs.getString("host", "") ?: "") }
    var micPort by rememberSaveable { mutableStateOf(prefs.getString("port", "5005") ?: "5005") }
    var camPort by rememberSaveable { mutableStateOf(prefs.getString("cam_port", "5006") ?: "5006") }
    var front by rememberSaveable { mutableStateOf(prefs.getBoolean("front", false)) }
    var aspect by rememberSaveable { mutableStateOf(prefs.getString("aspect", "16:9") ?: "16:9") }
    val cameras = remember { CameraCaps.listCameras(context) }
    var cameraId by rememberSaveable {
        mutableStateOf(
            prefs.getString("camera_id", "")?.takeIf { id -> id.isNotBlank() && cameras.any { it.id == id } }
                ?: cameras.firstOrNull { it.front == front }?.id
                ?: "",
        )
    }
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
    val micState by StreamService.state.collectAsState()
    val camState by VideoService.state.collectAsState()
    val spkState by SpeakerService.state.collectAsState()
    val micActive = micState.phase != Phase.IDLE
    val camActive = camState.phase != Phase.IDLE
    val spkActive = spkState.phase != Phase.IDLE

    val activeCam = cameras.firstOrNull { it.id == cameraId }
    val caps = remember(cameraId, front) {
        activeCam?.toLensCaps() ?: CameraCaps.queryById(context, cameraId, front)
    }
    val rawSizes = caps.sizesFor(aspect)
    val sizes = if (codec == "jpeg") rawSizes.filter { it.height <= CameraCaps.MAX_JPEG_HEIGHT } else rawSizes
    val shownHeight = sizes.minByOrNull { kotlin.math.abs(it.height - height) }?.height ?: height
    val fpsOptions = caps.fpsOptionsFor(shownHeight, aspect)
    val shownFps = fpsOptions.lastOrNull { it <= fps } ?: fpsOptions.first()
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
            .putString("camera_id", cameraId).putString("aspect", aspect).putBoolean("front", front)
            .putInt("height", shownHeight).putInt("fps", shownFps).putString("codec", codec)
            .putString("spk_port", spkPort).putString("ctl_port", ctlPort).putBoolean("remote", remoteEnabled)
            .putString("audio_mode", audioMode).putString("mic_key", shownMic).apply()
    }

    var pairMessage by remember { mutableStateOf<String?>(null) }

    fun applyPc(pc: FoundPc) {
        host = pc.host
        micPort = pc.mic.toString()
        camPort = pc.cam.toString()
        spkPort = pc.spk.toString()
        ctlPort = pc.ctl.toString()
        save()
    }

    val prefsListener = remember {
        android.content.SharedPreferences.OnSharedPreferenceChangeListener { p, key ->
            when (key) {
                "camera_id" -> cameraId = p.getString("camera_id", "") ?: ""
                "aspect" -> aspect = p.getString("aspect", "16:9") ?: "16:9"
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

    LaunchedEffect(remoteEnabled, host, ctlPort) {
        val port = ctlPort.toIntOrNull()
        if (remoteEnabled && host.isNotBlank() && port != null && port in 1..65535) {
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
            title = { Text("¿Usar esta PC?", color = c.ink, fontWeight = FontWeight.Bold) },
            text = {
                val replacing = Auth.pairedId(context).let { it.isNotEmpty() && it != Auth.fingerprint(pc.key) }
                Text(
                    (if (replacing) "Atención: ya estás emparejado con otra PC y esta clave la reemplaza. " else "") +
                        "${pc.name} (${pc.host}). El micrófono, la cámara y el parlante se van a conectar a esta PC. " +
                        "Comprobá la huella ${Auth.fingerprint(pc.key).take(8)}.",
                    color = if (replacing) c.shu else c.ink2,
                )
            },
            confirmButton = {
                PillButton("Emparejar", accent = true, onClick = {
                    Auth.save(context, pc.key)
                    applyPc(pc)
                    pairMessage = "Emparejado con ${pc.name}"
                    pendingPair = null
                })
            },
            dismissButton = {
                PillButton("Cancelar", onClick = { cancel() })
            },
        )
    }

    LaunchedEffect(found) {
        if (host.isBlank() && found.size == 1) applyPc(found[0])
    }

    fun pairedOrAsk(): Boolean {
        val paired = runCatching { Auth.key(context) }.isSuccess
        if (!paired) pairMessage = "Primero escaneá el QR de la PC para vincular."
        return paired
    }

    fun launch(intent: Intent) {
        try {
            ContextCompat.startForegroundService(context, intent)
        } catch (e: RuntimeException) {
            pairMessage = "Android no dejó iniciar: ${e.message ?: e.javaClass.simpleName}"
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
                .putExtra(VideoService.EXTRA_CAMERA_ID, cameraId)
                .putExtra(VideoService.EXTRA_ASPECT, aspect)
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
        else pairMessage = "Falta permiso de micrófono en Ajustes › Apps › Mic Relay."
    }
    val camPermissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { granted ->
        if (granted[Manifest.permission.CAMERA] == true) startCam()
        else pairMessage = "Falta permiso de cámara en Ajustes › Apps › Mic Relay."
    }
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

    Column(
        Modifier
            .fillMaxSize()
            .background(c.paper)
            .statusBarsPadding()
            .imePadding(),
    ) {
        // ---- Cabecera fija moderna
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Seal()
            Column(Modifier.weight(1f)) {
                Text(
                    "Mic Relay",
                    color = c.ink,
                    style = TextStyle(fontSize = 19.sp, fontWeight = FontWeight.Bold),
                    maxLines = 1,
                )
                Text(
                    if (hostOk) (pcNow?.name ?: host.trim()) else "Sin PC vinculada",
                    color = c.ink2,
                    style = TextStyle(fontSize = 12.5.sp),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (busy) {
                PillButton("OLED", accent = false, onClick = { AppState.blackScreen.value = true })
            } else {
                PillButton(if (darkTheme) "Claro" else "Oscuro", onClick = onToggleTheme)
            }
            StatusBadge(overall.phase, if (overall.phase == Phase.IDLE) "Listo" else phaseLabel(overall.phase))
        }

        // ---- Contenido desplazable por pestaña
        Column(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 6.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            pairMessage?.let { msg ->
                Panel("Aviso", trailing = { PillButton("OK", onClick = { pairMessage = null }) }) {
                    Text(msg, color = c.ink, style = TextStyle(fontSize = 13.5.sp))
                }
            }

            when (activeTab) {
                // ==================== TAB 0: INICIO ====================
                0 -> {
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
                                    onClick = { Pairing.scan(context) { pairMessage = it } },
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
                        onStart = { requestThen(Manifest.permission.RECORD_AUDIO, micPermissions, ::startMic) },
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
                        onStart = { requestThen(Manifest.permission.CAMERA, camPermissions, ::startCam) },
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
                        onStart = {
                            val notify = Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(
                                context, Manifest.permission.POST_NOTIFICATIONS,
                            ) != PackageManager.PERMISSION_GRANTED
                            if (notify) spkPermissions.launch(arrayOf(Manifest.permission.POST_NOTIFICATIONS)) else startSpk()
                        },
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

                // ==================== TAB 1: CÁMARA Y AUDIO ====================
                1 -> {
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

                // ==================== TAB 2: AJUSTES ====================
                else -> {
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
                                onClick = { Pairing.scan(context) { pairMessage = it } },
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
                        Note("Para sesiones largas, permití la excepción de batería así Android no corta el audio ni la cámara en segundo plano.")
                        KeyButton(
                            text = "Evitar cortes de batería en Android",
                            style = KeyStyle.Ghost,
                            onClick = { requestIgnoreBatteryOptimizations(context) },
                        )
                    }
                }
            }
            Spacer(Modifier.padding(bottom = 8.dp))
        }

        // ---- Barra de navegación inferior fija
        BottomTabBar(
            tabs = listOf("Inicio", "Cámara y Audio", "Ajustes"),
            selected = activeTab,
            onSelect = { activeTab = it },
        )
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
            style = TextStyle(fontSize = 13.sp),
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

private fun phaseLabel(phase: Phase): String = when (phase) {
    Phase.IDLE -> "Detenido"
    Phase.CONNECTING -> "Conectando"
    Phase.STREAMING -> "En vivo"
    Phase.RETRYING -> "Sin conexión"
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
