package com.micrelay

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import com.micrelay.R
import androidx.compose.ui.res.stringResource
import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.micrelay.ui.BottomTabBar
import com.micrelay.ui.Mic
import com.micrelay.ui.MicTheme
import com.micrelay.ui.MicType
import com.micrelay.ui.Panel
import com.micrelay.ui.PillButton
import com.micrelay.ui.Seal
import com.micrelay.ui.StatusBadge

private const val FOLLOW_DELAY_MS = 5_000L

private fun hasPermission(context: Context, permission: String) =
    ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Al rotar se vuelve a entrar acá con el mismo enlace, que ya se atendió
        if (savedInstanceState == null) Pairing.parse(intent?.data)?.let { Pairing.requests.value = it }
        setContent {
            val prefs = remember { Prefs.of(this) }
            val sysDark = isSystemInDarkTheme()
            var darkTheme by rememberSaveable {
                mutableStateOf(
                    when (prefs.getString(Prefs.UI_THEME, "auto")) {
                        "dark" -> true
                        "light" -> false
                        else -> sysDark
                    },
                )
            }
            MicTheme(darkTheme = darkTheme) {
                val blackScreen by AppState.blackScreen.collectAsStateWithLifecycle()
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
                            prefs.edit().putString(Prefs.UI_THEME, if (darkTheme) "dark" else "light").apply()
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
                                stringResource(R.string.black_screen_hint),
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
    val prefs = remember { Prefs.of(context) }

    var activeTab by rememberSaveable { mutableIntStateOf(0) }
    val form = remember {
        MainForm(prefs, CameraCaps.listCameras(context), MicDevices.list(context)) { id, front ->
            CameraCaps.queryById(context, id, front)
        }
    }
    DisposableEffect(Unit) {
        val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val callback = object : AudioDeviceCallback() {
            override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>?) { form.mics = MicDevices.list(context) }
            override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>?) { form.mics = MicDevices.list(context) }
        }
        audio.registerAudioDeviceCallback(callback, null)
        onDispose { audio.unregisterAudioDeviceCallback(callback) }
    }

    val found by Discovery.found.collectAsStateWithLifecycle()
    val ctlState by ControlService.state.collectAsStateWithLifecycle()
    val micState by StreamService.state.collectAsStateWithLifecycle()
    val camState by VideoService.state.collectAsStateWithLifecycle()
    val spkState by SpeakerService.state.collectAsStateWithLifecycle()
    val micActive = micState.phase != Phase.IDLE
    val camActive = camState.phase != Phase.IDLE
    val spkActive = spkState.phase != Phase.IDLE

    val hostOk = form.host.isNotBlank()

    var pairMessage by remember { mutableStateOf<String?>(null) }

    val prefsListener = remember {
        android.content.SharedPreferences.OnSharedPreferenceChangeListener { _, key -> form.reload(key) }
    }
    DisposableEffect(Unit) {
        prefs.registerOnSharedPreferenceChangeListener(prefsListener)
        onDispose { prefs.unregisterOnSharedPreferenceChangeListener(prefsListener) }
    }

    LaunchedEffect(form.remoteEnabled, form.host, form.ctlPort) {
        val port = form.ctlPort.toIntOrNull()
        if (form.remoteEnabled && form.host.isNotBlank() && port != null && port in 1..65535) {
            kotlinx.coroutines.delay(800)
            if (runCatching { Auth.key(context) }.isFailure) return@LaunchedEffect
            runCatching {
                ContextCompat.startForegroundService(
                    context,
                    Intent(context, ControlService::class.java)
                        .setAction(ControlService.ACTION_START)
                        .putExtra(ControlService.EXTRA_HOST, form.host.trim())
                        .putExtra(ControlService.EXTRA_PORT, port),
                )
            }
        } else if (ControlService.state.value.phase != Phase.IDLE) {
            context.startService(Intent(context, ControlService::class.java).setAction(ControlService.ACTION_STOP))
        }
    }

    val pairing by Pairing.requests.collectAsStateWithLifecycle()
    var pendingPair by remember { mutableStateOf<FoundPc?>(null) }
    LaunchedEffect(pairing) {
        pairing?.let {
            Pairing.requests.value = null
            if (micActive || camActive || spkActive) {
                pairMessage = context.getString(R.string.stop_before_pairing)
            } else {
                pendingPair = it
            }
        }
    }
    pendingPair?.let { pc ->
        fun cancel() {
            pendingPair = null
            pairMessage = context.getString(R.string.pairing_cancelled)
        }
        AlertDialog(
            onDismissRequest = { cancel() },
            containerColor = c.panel,
            title = { Text(stringResource(R.string.pair_title), color = c.ink, fontWeight = FontWeight.Bold) },
            text = {
                val replacing = Auth.pairedId(context).let { it.isNotEmpty() && it != Auth.fingerprint(pc.key) }
                Text(
                    (if (replacing) stringResource(R.string.pair_replacing) + " " else "") +
                        stringResource(R.string.pair_body, pc.name, pc.host, Auth.fingerprint(pc.key).take(8)),
                    color = if (replacing) c.shuText else c.ink2,
                )
            },
            confirmButton = {
                PillButton(stringResource(R.string.pair), accent = true, onClick = {
                    Auth.save(context, pc.key)
                    form.applyPc(pc)
                    pairMessage = context.getString(R.string.paired_with, pc.name)
                    pendingPair = null
                })
            },
            dismissButton = {
                PillButton(stringResource(R.string.cancel), onClick = { cancel() })
            },
        )
    }

    LaunchedEffect(found) {
        if (form.host.isBlank() && found.size == 1) form.applyPc(found[0])
    }

    fun pairedOrAsk(): Boolean {
        val paired = runCatching { Auth.key(context) }.isSuccess
        if (!paired) pairMessage = context.getString(R.string.scan_first)
        return paired
    }

    fun launch(intent: Intent) {
        try {
            ContextCompat.startForegroundService(context, intent)
        } catch (e: RuntimeException) {
            pairMessage = context.getString(R.string.start_denied, e.message ?: e.javaClass.simpleName)
        }
    }

    fun startMic() {
        if (!pairedOrAsk()) return
        form.save()
        launch(
            Intent(context, StreamService::class.java)
                .setAction(StreamService.ACTION_START)
                .putExtra(StreamService.EXTRA_HOST, form.host.trim())
                .putExtra(StreamService.EXTRA_PORT, form.micPort.toIntOrNull())
                .putExtra(StreamService.EXTRA_MIC, form.shownMic)
                .putExtra(
                    StreamService.EXTRA_MODE,
                    when (form.audioMode) {
                        "opus" -> StreamService.MODE_OPUS_TCP
                        "udp" -> StreamService.MODE_OPUS_UDP
                        else -> StreamService.MODE_PCM_TCP
                    },
                ),
        )
    }

    fun startSpk() {
        if (!pairedOrAsk()) return
        form.save()
        launch(
            Intent(context, SpeakerService::class.java)
                .setAction(SpeakerService.ACTION_START)
                .putExtra(SpeakerService.EXTRA_HOST, form.host.trim())
                .putExtra(SpeakerService.EXTRA_PORT, form.spkPort.toIntOrNull()),
        )
    }

    fun startCam() {
        if (!pairedOrAsk()) return
        form.save()
        launch(
            Intent(context, VideoService::class.java)
                .setAction(VideoService.ACTION_START)
                .putExtra(VideoService.EXTRA_HOST, form.host.trim())
                .putExtra(VideoService.EXTRA_PORT, form.camPort.toIntOrNull())
                .putExtra(VideoService.EXTRA_CAMERA_ID, form.cameraId)
                .putExtra(VideoService.EXTRA_ASPECT, form.aspect)
                .putExtra(VideoService.EXTRA_FRONT, form.front)
                .putExtra(VideoService.EXTRA_QUALITY, form.quality)
                .putExtra(VideoService.EXTRA_HEIGHT, form.shownHeight)
                .putExtra(VideoService.EXTRA_FPS, form.shownFps)
                .putExtra(
                    VideoService.EXTRA_CODEC,
                    when (form.codec) {
                        "jpeg" -> VideoService.CODEC_JPEG
                        "hevc" -> VideoService.CODEC_HEVC
                        else -> VideoService.CODEC_H264
                    },
                )
                .putExtra(VideoService.EXTRA_BITRATE_PROFILE, prefs.getString(Prefs.CAM_BITRATE_PROFILE, "balanced") ?: "balanced"),
        )
    }

    // La PC emparejada cambió de IP (router reiniciado, otra red): seguirla. Se espera un poco porque los
    // anuncios llegan de a uno y la IP actual puede tardar en aparecer; si algo transmite, la IP sirve.
    // Mientras reintenta, la fase va y viene: por eso se mira solo si hay algo en marcha sin conectar.
    val phases = listOf(micState.phase, camState.phase, spkState.phase, ctlState.phase)
    val streaming = Phase.STREAMING in phases
    val trying = !streaming && phases.any { it != Phase.IDLE }
    LaunchedEffect(found, streaming, trying) {
        if (streaming) return@LaunchedEffect
        var moved: FoundPc?
        do {
            kotlinx.coroutines.delay(FOLLOW_DELAY_MS)
            val cableGone = trying && Pairing.isUsb(form.host) &&
                !withContext(Dispatchers.IO) { Pairing.answers(form.host, form.camPort.toIntOrNull()?.takeIf { it in 1..65535 } ?: 5006) }
            moved = Pairing.movedTo(form.host, Auth.pairedId(context), found, cableGone)
        } while (moved == null && trying)
        val pc = moved ?: return@LaunchedEffect
        pairMessage = context.getString(if (Pairing.isUsb(form.host)) R.string.usb_to_wifi else R.string.pc_moved, pc.host)
        form.applyPc(pc)
        if (micActive) startMic()
        if (camActive) startCam()
        if (spkActive) startSpk()
    }

    val micPermissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        if (hasPermission(context, Manifest.permission.RECORD_AUDIO)) startMic()
        else pairMessage = context.getString(R.string.mic_permission)
    }
    val camPermissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        if (hasPermission(context, Manifest.permission.CAMERA)) startCam()
        else pairMessage = context.getString(R.string.camera_permission)
    }
    val spkPermissions = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) { startSpk() }

    fun requestThen(permission: String, launcher: ActivityResultLauncher<Array<String>>, start: () -> Unit) {
        val needed = buildList {
            add(permission)
            if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
        }
        val missing = needed.filterNot { hasPermission(context, it) }
        if (missing.isEmpty()) start() else launcher.launch(missing.toTypedArray())
    }

    val overall = listOf(micState, camState, spkState).let { states ->
        states.firstOrNull { it.phase == Phase.STREAMING }
            ?: states.firstOrNull { it.phase == Phase.RETRYING }
            ?: states.firstOrNull { it.phase == Phase.CONNECTING }
            ?: StreamState(Phase.IDLE)
    }
    val busy = micActive || camActive || spkActive
    val pcNow = found.firstOrNull { it.host == form.host.trim() }
    val scrolls = listOf(rememberScrollState(), rememberScrollState(), rememberScrollState())
    val onScan = { Pairing.scan(context) { pairMessage = it } }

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
                    style = TextStyle(fontSize = MicType.title, fontWeight = FontWeight.Bold),
                    maxLines = 1,
                )
                Text(
                    if (hostOk) (pcNow?.name ?: form.host.trim()) else stringResource(R.string.no_pc),
                    color = c.ink2,
                    style = TextStyle(fontSize = MicType.caption),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (busy) {
                PillButton("OLED", accent = false, onClick = { AppState.blackScreen.value = true })
            } else {
                PillButton(if (darkTheme) stringResource(R.string.theme_light) else stringResource(R.string.theme_dark), onClick = onToggleTheme)
            }
            StatusBadge(overall.phase, if (overall.phase == Phase.IDLE) stringResource(R.string.ready) else phaseLabel(overall.phase))
        }

        // ---- Contenido desplazable por pestaña
        Column(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(scrolls[activeTab])
                .padding(horizontal = 16.dp, vertical = 6.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            pairMessage?.let { msg ->
                Panel(stringResource(R.string.notice), trailing = { PillButton("OK", onClick = { pairMessage = null }) }) {
                    Text(msg, color = c.ink, style = TextStyle(fontSize = MicType.body))
                }
            }

            when (activeTab) {
                0 -> HomeTab(
                    form, found, micState, camState, spkState, ctlState,
                    onScan = onScan,
                    onStartMic = { requestThen(Manifest.permission.RECORD_AUDIO, micPermissions, ::startMic) },
                    onStartCam = { requestThen(Manifest.permission.CAMERA, camPermissions, ::startCam) },
                    onStartSpk = {
                        val notify = Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(
                            context, Manifest.permission.POST_NOTIFICATIONS,
                        ) != PackageManager.PERMISSION_GRANTED
                        if (notify) spkPermissions.launch(arrayOf(Manifest.permission.POST_NOTIFICATIONS)) else startSpk()
                    },
                )
                1 -> CaptureTab(form, micState, camState)
                else -> SettingsTab(form, found, busy, darkTheme, onToggleTheme, onScan)
            }
            Spacer(Modifier.padding(bottom = 8.dp))
        }

        // ---- Barra de navegación inferior fija
        BottomTabBar(
            tabs = listOf(stringResource(R.string.tab_home), stringResource(R.string.tab_capture), stringResource(R.string.tab_settings)),
            selected = activeTab,
            onSelect = { activeTab = it },
        )
    }
}
