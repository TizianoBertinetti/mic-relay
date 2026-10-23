"""Ventana principal de Mic Relay: índice lateral + páginas, con el estilo de Streamer Hub."""

from __future__ import annotations

import math
import socket
import threading
import time

from PySide6.QtCore import QObject, QPointF, QRectF, QSize, Qt, QTimer, QUrl, Signal
from PySide6.QtGui import QAction, QColor, QDesktopServices, QIcon, QPainter, QPixmap
from PySide6.QtWidgets import (
    QApplication,
    QButtonGroup,
    QCheckBox,
    QComboBox,
    QFrame,
    QHBoxLayout,
    QLabel,
    QMainWindow,
    QMenu,
    QMessageBox,
    QSizePolicy,
    QSlider,
    QSpinBox,
    QStackedWidget,
    QStatusBar,
    QSystemTrayIcon,
    QVBoxLayout,
    QWidget,
)

import auth
import control_core
import discovery
import mic_core
import spk_core
import video_core
from mic_core import Engine, OutputDevice
from settings import Settings, set_windows_startup
from spk_core import SpeakerEngine
from video_core import VideoEngine

from . import ui_kit as ui
from .control_page import ControlPage
from .qr_widget import QrWidget, pairing_uri
from .ui_theme import PALETTES, app_icon, paint_seal, theme
from .voice_page import VoicePage

VBCABLE_URL = "https://vb-audio.com/Cable/"
OBS_URL = "https://obsproject.com/download"

LIGHT = {"stopped": "idle", "listening": "warn", "connected": "ok"}
LOG_MARK = {"ok": ui.MARK_OK, "warn": ui.MARK_WARN, "error": ui.MARK_ERROR, "idle": "-"}


class StatusItem(ui.StatusBadge):
    """Elemento de la barra de estado: luz + prefijo y estado en texto."""

    def __init__(self, prefix: str, status: str = "", state: str = "idle", parent=None):
        self._prefix = prefix
        self._status = status
        super().__init__(text=status, state=state, plain=True,
                         label=f"{prefix}: {status}" if status else prefix, parent=parent)

    def _sync_tooltip(self):
        self.setToolTip(self._text or self._label)

    def set_status(self, state: str, status: str, tooltip: str | None = None):
        self._status = status
        self._label = f"{self._prefix}: {status}" if status else self._prefix
        self.set_state(state, tooltip if tooltip is not None else status)


class Bridge(QObject):
    """Pasa los eventos de los motores (otros hilos) al hilo de la interfaz."""

    event = Signal(str, dict)


class MeterBar(QWidget):
    """Vúmetro de segmentos, como el de un equipo de audio. Colores desde el tema."""

    SEGMENTS = 32

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setFixedHeight(28)
        self.setMinimumWidth(240)
        self._level = 0.0
        theme.changed.connect(self.update)

    def set_level(self, level: float):
        self._level = max(0.0, min(1.0, level))
        self.update()

    def paintEvent(self, _event):
        p = QPainter(self)
        r = QRectF(self.rect())
        p.fillRect(r, theme.color("field"))
        p.setPen(theme.color("line_strong"))
        p.drawRect(r.adjusted(0.5, 0.5, -0.5, -0.5))
        inner = r.adjusted(4, 4, -4, -4)
        gap = 2.0
        w = (inner.width() - gap * (self.SEGMENTS - 1)) / self.SEGMENTS
        lit = int(round(self._level * self.SEGMENTS))
        for i in range(self.SEGMENTS):
            x = inner.x() + i * (w + gap)
            frac = i / (self.SEGMENTS - 1)
            if i < lit:
                color = theme.state_color("error" if frac > 0.92 else "warn" if frac > 0.78 else "ok", "dot")
            else:
                color = theme.color("line")
            p.fillRect(QRectF(x, inner.y(), w, inner.height()), color)


class PreviewLabel(QLabel):
    """Vista previa 16:9 de la cámara."""

    NO_SIGNAL = "Sin señal del teléfono"

    def __init__(self, parent=None):
        super().__init__(self.NO_SIGNAL, parent)
        self.setObjectName("previewFrame")
        self.setAlignment(Qt.AlignCenter)
        self.setMinimumWidth(320)
        self.setFixedHeight(270)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        self._pixmap: QPixmap | None = None

    def sizeHint(self) -> QSize:
        return QSize(640, 360)

    def set_pixmap(self, pix: QPixmap | None):
        self._pixmap = pix
        if pix is None:
            self.clear()
            self.setText(self.NO_SIGNAL)
        else:
            self._rescale()

    def resizeEvent(self, event):
        self.setFixedHeight(max(180, self.width() * 9 // 16))
        self._rescale()
        super().resizeEvent(event)

    def _rescale(self):
        if self._pixmap is not None:
            self.setPixmap(self._pixmap.scaled(self.size(), Qt.KeepAspectRatio, Qt.FastTransformation))


def _nav_separator() -> QWidget:
    holder = QWidget()
    hl = QHBoxLayout(holder)
    hl.setContentsMargins(18, 0, 18, 0)
    line = QFrame()
    line.setObjectName("navSeparator")
    hl.addWidget(line)
    return holder


class MainWindow(QMainWindow):
    def __init__(self, settings: Settings, start_hidden: bool = False):
        super().__init__()
        self.settings = settings
        if not auth.decode_key(settings.pair_key):   # primera vez: clave nueva para el QR
            settings.pair_key = auth.new_key()
            settings.save()
        auth.set_key(settings.pair_key)
        self.setWindowTitle("Mic Relay")
        self.setMinimumSize(920, 600)
        self.resize(1080, 680)
        self._quitting = False
        self._save_timer = QTimer(self)
        self._save_timer.setSingleShot(True)
        self._save_timer.setInterval(500)
        self._save_timer.timeout.connect(self.settings.save)
        self._level = 0.0
        self._devices: list[OutputDevice] = []
        self._mic_peer = ""
        self._cam_peer = ""
        self._mic_error = ""
        self._cam_error = ""
        self._preview_id = -1
        self._spk_peer = ""
        self._spk_error = ""
        self._spk_level = 0.0

        self.bridge = Bridge()
        self.bridge.event.connect(self._on_event)
        self.engine = Engine(lambda kind, **data: self.bridge.event.emit(kind, data))
        self.engine.gain = settings.gain_pct / 100
        self.engine.muted = settings.muted
        self.engine.latency_ms = settings.latency_ms
        self.engine.adaptive = settings.jitter_adaptive
        self.video = VideoEngine(lambda kind, **data: self.bridge.event.emit("v" + kind, data))
        self._apply_video_settings()
        self.speaker = SpeakerEngine(lambda kind, **data: self.bridge.event.emit("s" + kind, data))
        self.speaker.source = settings.speaker_source
        self.control = control_core.ControlServer(lambda kind, **data: self.bridge.event.emit("c" + kind, data))

        self.nav_items: dict[str, ui.NavItem] = {}
        self.pages: dict[str, ui.ToolPage] = {}
        self._sections = [
            ("link", "00", "Conexión", "Recibí el micrófono y la cámara del celular en la PC.",
             [("Receptor", self._build_link()), ("Cómo conectar", self._build_howto())], None),
            ("audio", "01", "Audio", "Salida de audio, latencia y prueba del cable virtual.",
             None, self._build_audio()),
            ("voice", "02", "Voz", "Efectos del micrófono: ecualizador, reducción de ruido, compresor y preajustes.",
             None, self._build_voice()),
            ("camera", "03", "Cámara", "Vista previa y salidas de la cámara del celular: webcam virtual y OBS.",
             None, self._build_camera()),
            ("speaker", "04", "Parlante", "Usá el teléfono como parlante de la PC: el audio de la PC suena también en el celular.",
             None, self._build_speaker()),
            ("control", "05", "Control", "Manejá la cámara, el micrófono y el parlante del teléfono desde la PC.",
             None, self._build_control()),
            ("log", "06", "Registro", "Lo que va pasando con las conexiones.", None, self._build_log()),
            ("settings", "07", "Ajustes", "Apariencia, puertos e inicio de la aplicación.",
             None, self._build_settings()),
        ]
        self.stack = QStackedWidget()
        self.stack.setObjectName("mainArea")
        for key, number, title, desc, tabs, single in self._sections:
            page = (ui.ToolPage(number, title, desc, tabs=tabs) if tabs
                    else ui.ToolPage(number, title, desc, page=single))
            self.pages[key] = page
            self.stack.addWidget(page)

        self.header_badge = ui.StatusBadge("Detenido", "idle")
        self.pages["link"].header.add_right(self.header_badge)

        central = QWidget()
        root = QHBoxLayout(central)
        root.setContentsMargins(0, 0, 0, 0)
        root.setSpacing(0)
        root.addWidget(self._build_sidebar())
        root.addWidget(self.stack, 1)
        self.setCentralWidget(central)
        self._build_status_bar()
        self._build_tray()

        self._meter_timer = QTimer(self)
        self._meter_timer.timeout.connect(self._tick)
        self._meter_timer.start(33)

        self.refresh_devices()
        self.refresh_ips()
        self._refresh_vcam_badge()
        self.video.set_http(settings.obs_link_enabled, settings.obs_link_port)
        if settings.vcam_enabled:
            self.video.set_vcam(True)
        self.beacon = discovery.Beacon(self._beacon_info)
        if settings.discovery_enabled:
            self.beacon.start()
        try:
            self.control.start(settings.control_port)
        except OSError as exc:
            self.add_log("error", f"Control: no se pudo abrir el puerto {settings.control_port} ({exc})")
        self.go("link")
        if settings.auto_listen:
            QTimer.singleShot(0, self.start_receiver)

    # ------------------------------------------------------------------ estructura
    def _build_sidebar(self) -> QFrame:
        side = QFrame()
        side.setObjectName("sidebar")
        side.setFixedWidth(232)
        lay = QVBoxLayout(side)
        lay.setContentsMargins(0, 20, 0, 14)
        lay.setSpacing(0)

        brand = QHBoxLayout()
        brand.setContentsMargins(18, 0, 14, 0)
        brand.setSpacing(11)
        brand.addWidget(ui.SealMark(38), 0, Qt.AlignVCenter)
        names = QVBoxLayout()
        names.setSpacing(1)
        title = QLabel("Mic Relay")
        title.setObjectName("brandTitle")
        sub = QLabel("Micrófono y cámara")
        sub.setObjectName("brandSub")
        names.addWidget(title)
        names.addWidget(sub)
        brand.addLayout(names, 1)
        lay.addLayout(brand)
        lay.addSpacing(24)

        group = QButtonGroup(self)
        group.setExclusive(True)
        for key, number, title, *_ in self._sections:
            if key == "settings":
                lay.addSpacing(10)
                lay.addWidget(_nav_separator())
                lay.addSpacing(10)
            item = ui.NavItem(number, title)
            item.clicked.connect(lambda _=False, k=key: self.go(k))
            group.addButton(item)
            self.nav_items[key] = item
            lay.addWidget(item)
        lay.addStretch(1)

        lay.addWidget(_nav_separator())
        info = QVBoxLayout()
        info.setContentsMargins(18, 12, 14, 4)
        info.setSpacing(0)
        self.lbl_side_phone = QLabel("Sin teléfono")
        self.lbl_side_phone.setObjectName("profileName")
        self.lbl_side_addr = QLabel("")
        self.lbl_side_addr.setObjectName("profileHandle")
        self.lbl_side_addr.setWordWrap(True)
        info.addWidget(self.lbl_side_phone)
        info.addWidget(self.lbl_side_addr)
        lay.addLayout(info)
        return side

    def _build_status_bar(self):
        bar = QStatusBar()
        bar.setSizeGripEnabled(False)
        holder = QWidget()
        hl = QHBoxLayout(holder)
        hl.setContentsMargins(12, 0, 0, 0)
        hl.setSpacing(18)
        self.sb_receiver = StatusItem("Receptor", "detenido", "idle")
        self.sb_cable = StatusItem("Cable virtual", "no detectado", "idle")
        self.sb_vcam = StatusItem("Cámara virtual", "desactivada", "idle")
        hl.addWidget(self.sb_receiver)
        hl.addWidget(self.sb_cable)
        hl.addWidget(self.sb_vcam)
        bar.addWidget(holder)
        self.sb_message = QLabel("")
        self.sb_message.setContentsMargins(0, 0, 14, 0)
        bar.addPermanentWidget(self.sb_message)
        self.setStatusBar(bar)
        self._msg_timer = QTimer(self)
        self._msg_timer.setSingleShot(True)
        self._msg_timer.timeout.connect(lambda: self.sb_message.setText(""))

    @staticmethod
    def _make_tray_icon(connected: bool) -> QIcon:
        icon = QIcon()
        t = PALETTES["light"]
        for size in (16, 20, 24, 32, 40, 48, 64):
            pix = QPixmap(size, size)
            pix.fill(Qt.transparent)
            p = QPainter(pix)
            p.setRenderHint(QPainter.Antialiasing, True)
            paint_seal(p, QRectF(0, 0, size, size), QColor(t["shu"]), QColor(t["on_shu"]))
            if connected:
                dot_radius = max(2.5, size * 0.22)
                cx = size - dot_radius - max(1.0, size * 0.05)
                cy = size - dot_radius - max(1.0, size * 0.05)
                p.setPen(Qt.NoPen)
                p.setBrush(QColor(t["paper"]))   # borde claro para que el punto se vea sobre el sello
                p.drawEllipse(QPointF(cx, cy), dot_radius + 1.2, dot_radius + 1.2)
                p.setBrush(theme.state_color("ok", "dot"))
                p.drawEllipse(QPointF(cx, cy), dot_radius, dot_radius)
            p.end()
            icon.addPixmap(pix)
        return icon

    def _build_tray(self):
        self.tray: QSystemTrayIcon | None = None
        if not QSystemTrayIcon.isSystemTrayAvailable():
            return
        self._tray_icon_idle = app_icon()
        self._tray_icon_connected = self._make_tray_icon(connected=True)
        self.tray = QSystemTrayIcon(self._tray_icon_idle, self)
        self.tray.setToolTip("Mic Relay")
        menu = QMenu()
        show = QAction("Mostrar ventana", menu)
        show.triggered.connect(self.show_window)
        self.tray_toggle = QAction("Iniciar receptor", menu)
        self.tray_toggle.triggered.connect(self.toggle_receiver)
        quit_ = QAction("Salir", menu)
        quit_.triggered.connect(self.quit_app)
        menu.addAction(show)
        menu.addAction(self.tray_toggle)
        menu.addSeparator()
        menu.addAction(quit_)
        self._tray_menu = menu
        self.tray.setContextMenu(menu)
        self.tray.activated.connect(
            lambda reason: self.show_window() if reason == QSystemTrayIcon.Trigger else None)
        self.tray.show()

    # ------------------------------------------------------------------ páginas
    def _build_link(self) -> QWidget:
        body, lay = ui.page_body()

        self.btn_toggle = ui.button("Iniciar receptor", variant="primary", on_click=self.toggle_receiver)
        self.btn_toggle.setMinimumWidth(170)
        self.lbl_paired = ui.label("", "fieldLabel")
        self.lbl_paired.hide()
        self.lbl_phone = ui.status_text("idle", "El receptor está detenido.")
        receiver = ui.Panel("Receptor")
        receiver.add(ui.inline(self.btn_toggle, stretch_end=True))
        receiver.add(self.lbl_paired)
        receiver.add(self.lbl_phone)

        self.ip_box = QVBoxLayout()
        self.ip_box.setSpacing(6)
        self.lbl_port = ui.label("", "fieldLabel", wrap=True)
        refresh = ui.button("Actualizar", variant="ghost", size="small", on_click=self.refresh_ips)
        new_key = ui.button("Clave nueva", variant="ghost", size="small", on_click=self._new_pair_key)
        new_key.setToolTip("Desempareja todos los teléfonos: hay que volver a escanear el QR")
        address = ui.Panel("Dirección para la app", actions=[new_key, refresh])
        address.add(self.ip_box)
        address.add(self.lbl_port)
        self.qr = QrWidget()
        self.qr.hide()   # lleva la clave: no queda a la vista (ni en una captura del stream)
        self.btn_qr = ui.button("Mostrar QR para emparejar", on_click=self._toggle_qr)
        self._qr_timer = QTimer(self)
        self._qr_timer.setSingleShot(True)
        self._qr_timer.setInterval(60_000)
        self._qr_timer.timeout.connect(lambda: self._show_qr(False))
        address.add(ui.inline(self.btn_qr, stretch_end=True))
        address.add(ui.inline(self.qr))
        address.add(ui.note("Escaneá el QR una vez desde la app («Escanear QR de la PC») o con la cámara del teléfono. "
                            "Lleva la clave de emparejamiento: se oculta solo al minuto o cuando el teléfono se "
                            "conecta. Si alguien lo vio (por ejemplo en el stream), tocá «Clave nueva»."))
        address.add(ui.note("Las dos tienen que estar en la misma red WiFi. El audio y el video viajan cifrados."))

        self.meter = MeterBar()
        self.chk_mute = QCheckBox("Silenciar el micrófono")
        self.chk_mute.setChecked(self.settings.muted)
        self.chk_mute.toggled.connect(self._mute_changed)
        self.slider_gain = QSlider(Qt.Horizontal)
        self.slider_gain.setRange(0, 300)
        self.slider_gain.setValue(self.settings.gain_pct)
        self.slider_gain.valueChanged.connect(self._gain_changed)
        self.lbl_gain = ui.label(f"{self.settings.gain_pct} %", "fieldLabel")
        self.lbl_gain.setMinimumWidth(46)
        form = ui.FormGrid()
        self.lbl_audio_info = ui.label("Sin audio", "fieldLabel")
        form.add_row("Entrada", self.meter)
        form.add_row("Enlace", self.lbl_audio_info)
        form.add_row("Volumen", ui.inline(self.slider_gain, self.lbl_gain, spacing=10, stretch_end=False))
        form.add_full(self.chk_mute)
        level = ui.Panel("Nivel del micrófono")
        level.add(form)
        level.add(ui.note("Hablá cerca del celular: las barras tienen que moverse sin llegar al rojo."))

        lay.addLayout(ui.columns([receiver, address], [level], stretches=[1, 1]))
        lay.addStretch(1)
        return body

    def _build_howto(self) -> QWidget:
        body, lay = ui.page_body()
        sheet = ui.DocSheet()
        sheet.heading("En la PC")
        sheet.steps([
            "Para el micrófono, instalá **VB-Cable** (gratis, una sola vez) y reiniciá la PC. Crea la salida `CABLE Input` y el micrófono `CABLE Output`.",
            "Para la cámara como webcam, instalá **OBS Studio**: trae la «OBS Virtual Camera». Activala en la sección **Cámara**.",
            "Dejá Mic Relay abierto con el receptor **iniciado**. Si Windows pregunta por el Firewall, permití **redes privadas**.",
            "En Discord, juegos, etc. elegí **CABLE Output** como micrófono y **OBS Virtual Camera** como cámara. En OBS podés usar el enlace de la sección Cámara.",
        ])
        sheet.heading("En el celular")
        sheet.steps([
            "Abrí la app Mic Relay y escaneá el QR de la pestaña **Receptor**.",
            "Tocá **Iniciar micrófono** y/o **Iniciar cámara**: cada uno funciona por separado. Aparece una notificación fija mientras transmite.",
            "Para sesiones largas, tocá «Evitar que Android corte la transmisión» y permití la excepción de batería.",
        ])
        sheet.note("Si se corta el WiFi, la app reconecta sola apenas vuelve la señal. No hay límite de tiempo.")
        lay.addWidget(sheet)
        lay.addStretch(1)
        return body

    def _build_audio(self) -> QWidget:
        body, lay = ui.page_body()

        self.combo_device = QComboBox()
        # Crece con la ventana pero no impone su texto entero como ancho mínimo (el nombre completo va en el tooltip)
        self.combo_device.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.combo_device.setMinimumContentsLength(20)
        self.combo_device.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        self.combo_device.activated.connect(self._device_changed)
        self.combo_device.currentIndexChanged.connect(
            lambda _i: self.combo_device.setToolTip(self.combo_device.currentText()))
        refresh = ui.button("Actualizar lista", variant="ghost", size="small", on_click=self.refresh_devices)
        self.cable_badge = ui.StatusBadge("", "idle")
        self.btn_tone = ui.button("Probar tono", on_click=self.play_tone,
                                  tooltip="Reproduce un tono suave por la salida elegida")
        form = ui.FormGrid()
        form.add_row("Salida", self.combo_device)
        form.add_row("Cable virtual", ui.inline(self.cable_badge, self.btn_tone))
        output = ui.Panel("Salida de audio", actions=[refresh])
        output.add(form)
        output.add(ui.note("Elegí «CABLE Input»: lo que llegue ahí sale como micrófono en «CABLE Output». "
                           "«Automático» lo busca solo."))

        self.spin_latency = QSpinBox()
        self.spin_latency.setRange(20, 500)
        self.spin_latency.setSingleStep(10)
        self.spin_latency.setSuffix(" ms")
        self.spin_latency.setValue(self.settings.latency_ms)
        self.spin_latency.valueChanged.connect(self._latency_changed)
        form2 = ui.FormGrid()
        self.chk_adaptive = QCheckBox("Búfer adaptativo")
        self.chk_adaptive.setChecked(self.settings.jitter_adaptive)
        self.chk_adaptive.toggled.connect(self._adaptive_toggled)
        form2.add_row("Búfer mínimo", self.spin_latency,
                      hint="Menos ms = menos demora, pero puede entrecortarse si el WiFi es inestable. "
                           "Se aplica en la próxima conexión.")
        form2.add_full(self.chk_adaptive)
        form2.add_row("", ui.note("Adaptativo: el búfer sube solo cuando la red falla y vuelve a bajar cuando se estabiliza."))
        latency = ui.Panel("Latencia")
        latency.add(form2)

        install = ui.button("Abrir página de VB-Cable", on_click=lambda: QDesktopServices.openUrl(QUrl(VBCABLE_URL)))
        self.panel_no_cable = ui.Panel("¿No tenés cable virtual?")
        self.panel_no_cable.add(ui.label("Windows necesita un driver de audio virtual para mostrar un micrófono nuevo. "
                                         "VB-Cable es gratuito y se instala una sola vez.", wrap=True))
        self.panel_no_cable.add(ui.inline(install))

        # Una sola columna: la ayuda de VB-Cable solo aparece (arriba) si no se lo detectó
        lay.addLayout(ui.columns([self.panel_no_cable, output, latency]))
        lay.addStretch(1)
        return body

    def _build_camera(self) -> QWidget:
        body, lay = ui.page_body()

        self.preview = PreviewLabel()
        self.lbl_cam_info = ui.label("Sin señal", "fieldLabel")
        preview = ui.Panel("Vista previa")
        preview.add(self.preview)
        preview.add(self.lbl_cam_info)

        self.seg_rotation = ui.Segmented(
            [("0", "0°"), ("90", "90°"), ("180", "180°"), ("270", "270°")], str(self.settings.cam_rotation))
        self.seg_rotation.changed.connect(self._cam_rotation_changed)
        self.chk_mirror = QCheckBox("Espejar la imagen")
        self.chk_mirror.setChecked(self.settings.cam_mirror)
        self.chk_mirror.toggled.connect(self._cam_mirror_changed)
        self.seg_out = ui.Segmented([("720", "720p"), ("1080", "1080p")], str(self.settings.cam_out_height))
        self.seg_out.changed.connect(self._cam_out_changed)
        self.seg_fps = ui.Segmented([("30", "30 fps"), ("60", "60 fps")], str(self.settings.cam_out_fps))
        self.seg_fps.changed.connect(self._cam_fps_changed)
        form = ui.FormGrid()
        form.add_row("Girar", self.seg_rotation, hint="Se suma al giro automático según cómo sostengas el celular.")
        form.add_row("Salida", self.seg_out, hint="Tamaño de la webcam virtual. Se aplica la próxima vez que el teléfono inicie la cámara.")
        form.add_row("Cuadros/s", self.seg_fps, hint="Poné 60 si el celular manda 60 fps; con 30 se descarta la mitad.")
        form.add_full(self.chk_mirror)
        image = ui.Panel("Imagen")
        image.add(form)

        self.chk_vcam = QCheckBox("Enviar a la cámara virtual (OBS Virtual Camera)")
        self.chk_vcam.setChecked(self.settings.vcam_enabled)
        self.chk_vcam.toggled.connect(self._vcam_toggled)
        self.vcam_badge = ui.StatusBadge("", "idle")
        self.link_field = ui.CopyField(f"http://127.0.0.1:{self.settings.obs_link_port}/")
        self.chk_link = QCheckBox("Habilitar enlace para OBS")
        self.chk_link.setChecked(self.settings.obs_link_enabled)
        self.chk_link.toggled.connect(self._link_toggled)
        get_obs = ui.button("Descargar OBS Studio", variant="ghost", size="small",
                            on_click=lambda: QDesktopServices.openUrl(QUrl(OBS_URL)))
        outputs = ui.Panel("Salidas", actions=[get_obs])
        outputs.add(self.chk_vcam)
        outputs.add(ui.inline(self.vcam_badge))
        outputs.add(ui.note("Discord, Meet, Zoom y juegos la ven como «OBS Virtual Camera». "
                            "Si OBS está abierto con su propia cámara virtual, cerrala antes."))
        outputs.add(ui.hrule())
        outputs.add(self.chk_link)
        outputs.add(self.link_field)
        outputs.add(ui.note("En OBS: Fuentes → + → Navegador → pegá el enlace (ancho 1280, alto 720)."))

        lay.addLayout(ui.columns([preview], [image, outputs], stretches=[3, 2]))
        lay.addStretch(1)
        return body

    def _beacon_info(self) -> dict:
        s = self.settings
        return {"name": socket.gethostname(), "mic": s.port, "cam": s.cam_port,
                "spk": s.speaker_port, "ctl": s.control_port, "id": auth.fingerprint(s.pair_key)}

    def _toggle_qr(self):
        self._show_qr(not self.qr.isVisible())

    def _show_qr(self, visible: bool):
        self.qr.setVisible(visible)
        self.btn_qr.setText("Ocultar QR" if visible else "Mostrar QR para emparejar")
        if visible:
            self._qr_timer.start()
        else:
            self._qr_timer.stop()

    def _new_pair_key(self):
        answer = QMessageBox.question(
            self, "Clave nueva",
            "Los teléfonos emparejados dejan de poder conectarse hasta que vuelvan a escanear el QR. ¿Seguir?")
        if answer != QMessageBox.Yes:
            return
        self.settings.pair_key = auth.new_key()
        self.settings.save()
        auth.set_key(self.settings.pair_key)
        for engine in (self.engine, self.video, self.speaker, self.control):
            engine.drop_sessions()      # quien estaba conectado con la clave vieja queda afuera
        self._update_port_label()
        self.add_log("warn", "Clave de emparejamiento nueva: escaneá el QR otra vez en el teléfono")

    def _discovery_toggled(self, enabled: bool):
        self._set("discovery_enabled", enabled)
        self.beacon.start() if enabled else self.beacon.stop()

    def _build_control(self) -> QWidget:
        self.control_page = ControlPage(self)
        return self.control_page.widget

    def _build_voice(self) -> QWidget:
        self.voice_page = VoicePage(self)
        return self.voice_page.widget

    def _build_speaker(self) -> QWidget:
        body, lay = ui.page_body()
        ok, reason = spk_core.available()

        self.chk_spk = QCheckBox("Enviar el audio de la PC al teléfono")
        self.chk_spk.setChecked(self.settings.speaker_enabled and ok)
        self.chk_spk.setEnabled(ok)
        self.chk_spk.toggled.connect(self._spk_toggled)
        self.combo_spk = QComboBox()
        # Crece con la ventana pero no impone su texto entero como ancho mínimo (el nombre completo va en el tooltip)
        self.combo_spk.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.combo_spk.setMinimumContentsLength(20)
        self.combo_spk.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        self.combo_spk.activated.connect(self._spk_source_changed)
        self.combo_spk.currentIndexChanged.connect(
            lambda _i: self.combo_spk.setToolTip(self.combo_spk.currentText()))
        refresh = ui.button("Actualizar lista", variant="ghost", size="small", on_click=self.refresh_spk_sources)
        self.spk_badge = ui.StatusBadge("Detenido", "idle")
        self.spk_meter = MeterBar()
        self.lbl_spk_info = ui.label("Sin conexión", "fieldLabel")

        form = ui.FormGrid()
        form.add_full(self.chk_spk)
        form.add_row("Origen", self.combo_spk)
        form.add_row("Estado", self.spk_badge)
        form.add_row("Nivel", self.spk_meter)
        form.add_row("Enlace", self.lbl_spk_info)
        panel = ui.Panel("Teléfono como parlante", actions=[refresh])
        panel.add(form)
        if not ok:
            panel.add(ui.status_text("warn", f"△ {reason}"))
        how = ui.Panel("Cómo funciona")
        how.add(ui.label("En la app del celular tocá «Iniciar parlante»: lo que suene en la PC se escucha también en el teléfono.", wrap=True))
        how.add(ui.note("La PC sigue sonando; para escuchar solo en el celular, bajá el volumen de la PC."))
        how.add(ui.note("Hay una demora de ~100 ms: para ver video conviene tener el celular cerca."))
        lay.addLayout(ui.columns([panel], [how], stretches=[3, 2]))
        lay.addStretch(1)
        self.refresh_spk_sources()
        return body

    def refresh_spk_sources(self):
        names, default = spk_core.list_sources()
        self.combo_spk.clear()
        self.combo_spk.addItem(f"Salida predeterminada de Windows ({default})" if default
                               else "Salida predeterminada de Windows", "")
        for name in names:
            self.combo_spk.addItem(name, name)
        idx = self.combo_spk.findData(self.settings.speaker_source)
        self.combo_spk.setCurrentIndex(max(idx, 0))
        for i in range(self.combo_spk.count()):
            self.combo_spk.setItemData(i, self.combo_spk.itemText(i), Qt.ToolTipRole)
        self.combo_spk.setToolTip(self.combo_spk.currentText())

    def _build_log(self) -> QWidget:
        body, lay = ui.page_body(scroll=False)
        self.log = ui.log_list()
        copy_btn = ui.button("Copiar", variant="ghost", size="small", on_click=self._copy_log)
        clear = ui.button("Limpiar", variant="ghost", size="small", on_click=lambda: self.log.clear())
        panel = ui.Panel("Eventos", actions=[copy_btn, clear], grow=True)
        panel.add(self.log, 1)
        lay.addWidget(panel, 1)
        return body

    def _copy_log(self):
        lines = [self.log.item(i).text() for i in range(self.log.count())]
        QApplication.clipboard().setText("\n".join(lines))
        self.message("ok", "Registro copiado al portapapeles")

    def _build_settings(self) -> QWidget:
        body, lay = ui.page_body()

        self.seg_theme = ui.Segmented([("light", "Claro"), ("dark", "Oscuro")], self.settings.theme)
        self.seg_theme.changed.connect(self._theme_changed)
        form = ui.FormGrid()
        form.add_row("Tema", self.seg_theme)
        appearance = ui.Panel("Apariencia")
        appearance.add(form)

        self.spin_port = QSpinBox()
        self.spin_port.setRange(1024, 65535)
        self.spin_port.setValue(self.settings.port)
        self.spin_port.editingFinished.connect(self._port_changed)
        self.spin_cam_port = QSpinBox()
        self.spin_cam_port.setRange(1024, 65535)
        self.spin_cam_port.setValue(self.settings.cam_port)
        self.spin_cam_port.editingFinished.connect(self._port_changed)
        self.spin_spk_port = QSpinBox()
        self.spin_spk_port.setRange(1024, 65535)
        self.spin_spk_port.setValue(self.settings.speaker_port)
        self.spin_spk_port.editingFinished.connect(self._port_changed)
        self.spin_ctl_port = QSpinBox()
        self.spin_ctl_port.setRange(1024, 65535)
        self.spin_ctl_port.setValue(self.settings.control_port)
        self.spin_ctl_port.editingFinished.connect(self._port_changed)
        self.spin_obs_port = QSpinBox()
        self.spin_obs_port.setRange(1024, 65535)
        self.spin_obs_port.setValue(self.settings.obs_link_port)
        self.spin_obs_port.editingFinished.connect(self._port_changed)
        self.chk_auto = QCheckBox("Empezar a escuchar al abrir la aplicación")
        self.chk_auto.setChecked(self.settings.auto_listen)
        self.chk_auto.toggled.connect(lambda v: self._set("auto_listen", v))
        self.chk_tray = QCheckBox("Al cerrar la ventana, seguir funcionando en la bandeja")
        self.chk_tray.setChecked(self.settings.close_to_tray)
        self.chk_tray.toggled.connect(lambda v: self._set("close_to_tray", v))
        self.chk_startup = QCheckBox("Iniciar con Windows (minimizada en la bandeja)")
        self.chk_startup.setChecked(self.settings.windows_startup)
        self.chk_startup.toggled.connect(self._startup_changed)
        form2 = ui.FormGrid()
        form2.add_row("Puerto del micrófono", self.spin_port, hint="El mismo que en la app del celular. Por defecto 5005.")
        form2.add_row("Puerto de la cámara", self.spin_cam_port, hint="Por defecto 5006.")
        form2.add_row("Puerto del parlante", self.spin_spk_port, hint="Por defecto 5008.")
        form2.add_row("Puerto de control", self.spin_ctl_port, hint="Por defecto 5009.")
        form2.add_row("Puerto enlace OBS", self.spin_obs_port, hint="Por defecto 5007.")
        self.chk_discovery = QCheckBox("Permitir que el celular encuentre esta PC en la red")
        self.chk_discovery.setChecked(self.settings.discovery_enabled)
        self.chk_discovery.toggled.connect(self._discovery_toggled)
        form2.add_full(self.chk_auto)
        form2.add_full(self.chk_discovery)
        form2.add_full(self.chk_tray)
        form2.add_full(self.chk_startup)
        startup = ui.Panel("Receptor e inicio")
        startup.add(form2)

        lay.addLayout(ui.columns([appearance], [startup], stretches=[1, 2]))
        lay.addStretch(1)
        return body

    # ------------------------------------------------------------------ navegación y mensajes
    def go(self, key: str):
        self.stack.setCurrentWidget(self.pages[key])
        self.nav_items[key].setChecked(True)

    def message(self, level: str, text: str):
        self.sb_message.setText(ui.log_text(("○ " if level == "ok" else "× " if level == "error" else "") + text))
        self._msg_timer.start(4000)

    def add_log(self, level: str, text: str):
        ui.append_log(self.log, f"{time.strftime('%H:%M:%S')}  {LOG_MARK.get(level, "-")} {text}")

    # ------------------------------------------------------------------ receptor
    @property
    def running(self) -> bool:
        return (self.engine.state != "stopped" or self.video.state != "stopped"
                or self.speaker.state != "stopped")

    def toggle_receiver(self):
        if self.running:
            self.engine.stop()
            self.video.stop()
            self.speaker.stop()
        else:
            self.start_receiver()

    def start_receiver(self):
        self._mic_error = self._cam_error = self._spk_error = ""
        device = mic_core.resolve_device(self.settings.device, self._devices)
        if device is None:
            self._mic_error = ("La salida de audio elegida no está disponible." if self.settings.device
                               else "No encontré CABLE Input (VB-Cable).")
            self.add_log("error", self._mic_error)
        else:
            try:
                self.engine.start(self.settings.port, device)
            except OSError as exc:
                self._mic_error = self._port_error("micrófono", self.settings.port, exc)
                self.add_log("error", f"Micrófono: no se pudo abrir el puerto {self.settings.port} ({exc})")
        try:
            self.video.start(self.settings.cam_port)
        except OSError as exc:
            self._cam_error = self._port_error("cámara", self.settings.cam_port, exc)
            self.add_log("error", f"Cámara: no se pudo abrir el puerto {self.settings.cam_port} ({exc})")
        if self.settings.speaker_enabled:
            self._start_speaker()
        if self._mic_error and self._cam_error:
            self.message("error", "No se pudo iniciar el receptor")
        elif self._mic_error:
            self.message("warn", "El micrófono no se pudo iniciar; la cámara sí")
        self._refresh_state()

    def _start_speaker(self):
        try:
            self.speaker.start(self.settings.speaker_port)
        except OSError as exc:
            self._spk_error = self._port_error("parlante", self.settings.speaker_port, exc)
            self.add_log("error", f"Parlante: no se pudo abrir el puerto {self.settings.speaker_port} ({exc})")

    def _spk_toggled(self, enabled: bool):
        self._set("speaker_enabled", enabled)
        if enabled:
            if self.running and self.speaker.state == "stopped":
                self._spk_error = ""
                self._start_speaker()
        else:
            self.speaker.stop()
        self._refresh_state()

    def _spk_source_changed(self, _index: int):
        source = self.combo_spk.currentData() or ""
        self._set("speaker_source", source)
        self.speaker.source = source
        if self.speaker.state != "stopped":  # tomar el nuevo origen: reiniciar el parlante
            self.speaker.stop()
            self._spk_error = ""
            self._start_speaker()

    @staticmethod
    def _port_error(what: str, port: int, exc: OSError) -> str:
        busy = getattr(exc, "winerror", None) in (10013, 10048) or getattr(exc, "errno", None) == 98
        return (f"El puerto {port} ({what}) está ocupado por otro programa. Cambialo en Ajustes."
                if busy else f"El puerto {port} ({what}) no se pudo abrir. Cambialo en Ajustes.")

    def restart_if_running(self):
        if self.running:
            self.engine.stop()
            self.video.stop()
            self.speaker.stop()
            self.start_receiver()

    def _on_event(self, kind: str, data: dict):
        if kind in ("log", "vlog", "slog"):
            self.add_log(data["level"], data["text"])
        elif kind == "state":
            self._mic_peer = data.get("detail", "") if data["state"] == "connected" else ""
            if data["state"] == "connected":
                self._show_qr(False)   # ya se emparejó: el QR no tiene que seguir a la vista
            self._refresh_state()
        elif kind == "vstate":
            self._cam_peer = data.get("detail", "") if data["state"] == "connected" else ""
            if data["state"] == "connected":
                self._show_qr(False)
            self._refresh_state()
        elif kind == "clog":
            self.add_log(data["level"], data["text"])
        elif kind == "cstate":
            self.control_page.on_connection(data["state"])
            self._refresh_state()
        elif kind == "chello":
            self.control_page.on_hello(data["data"])
            self._refresh_state()
        elif kind == "cphone_state":
            self.control_page.on_phone_state(data["data"])
        elif kind == "cresult":
            self.control_page.on_result(data["ok"], data["msg"])
        elif kind == "rec":
            self.voice_page.on_record_done()
        elif kind == "sstate":
            self._spk_peer = data.get("detail", "") if data["state"] == "connected" else ""
            self._refresh_state()
        elif kind == "vcam":
            self._refresh_vcam_badge(data.get("error", ""))
        elif kind == "tone_done":
            self.btn_tone.setEnabled(True)
            if data.get("error"):
                self.add_log("error", f"Prueba de audio: no se pudo reproducir el tono ({data['error']})")
                self.message("error", "No se pudo reproducir el tono de prueba. Verificá la salida elegida.")

    def _refresh_state(self):
        mic, cam, spk = self.engine.state, self.video.state, self.speaker.state
        states = (mic, cam, spk)
        state = "connected" if "connected" in states else "listening" if "listening" in states else "stopped"
        names = {"stopped": "Detenido", "listening": "Esperando al teléfono", "connected": "Teléfono conectado"}
        text = names[state]
        light = LIGHT[state]
        self.header_badge.set_state(light, text)
        sb_texts = {"stopped": "detenido", "listening": "escuchando", "connected": "conectado"}
        self.sb_receiver.set_status(light, sb_texts[state], text)
        self.spk_badge.set_state(LIGHT[spk], names[spk])

        running = state != "stopped"
        self.btn_toggle.setText("Detener receptor" if running else "Iniciar receptor")
        self.btn_toggle.setProperty("variant", "danger" if running else "primary")
        ui.repolish(self.btn_toggle)

        def line(name: str, st: str, peer: str, error: str, verb: str = "recibiendo de") -> str:
            if st == "connected":
                return f"○ {name}: {verb} {peer}."
            if st == "listening":
                return f"△ {name}: esperando al teléfono…"
            return f"× {name}: {error}" if error else f"{name}: detenido."

        if running or self._mic_error or self._cam_error or self._spk_error:
            lines = [line("Micrófono", mic, self._mic_peer, self._mic_error),
                     line("Cámara", cam, self._cam_peer, self._cam_error)]
            if self.settings.speaker_enabled or spk != "stopped" or self._spk_error:
                lines.append(line("Parlante", spk, self._spk_peer, self._spk_error, "enviando a"))
            sev = "ok" if state == "connected" else "warn" if running else "error"
            ui.set_status_text(self.lbl_phone, sev, "\n".join(lines))
        else:
            ui.set_status_text(self.lbl_phone, "idle", "El receptor está detenido.")

        peers = [p for p in (self._mic_peer, self._cam_peer, self._spk_peer, self.control.peer) if p]
        phone_name = self.control.hello.get("name", "").strip() if getattr(self, "control", None) else ""
        if phone_name:
            paired_ident = phone_name
        elif peers:
            paired_ident = peers[0].split(":")[0]
        else:
            paired_ident = ""

        if hasattr(self, "lbl_paired"):
            if paired_ident:
                self.lbl_paired.setText(f"Emparejado con {paired_ident}")
                self.lbl_paired.show()
            else:
                self.lbl_paired.setText("")
                self.lbl_paired.hide()

        self.lbl_side_phone.setText(paired_ident if paired_ident else ("Teléfono conectado" if peers else "Sin teléfono"))
        self.lbl_side_addr.setText(peers[0] if peers else
                                   (f"Escuchando · puertos {self.settings.port}, {self.settings.cam_port} y {self.settings.speaker_port}"
                                    if running else ""))
        if self.tray is not None:
            self.tray_toggle.setText("Detener receptor" if running else "Iniciar receptor")
            self.tray.setToolTip(f"Mic Relay — {text}")
            self.tray.setIcon(self._tray_icon_connected if state == "connected" else self._tray_icon_idle)

    def _tick(self):
        peak = self.engine.take_level()
        db = 20 * math.log10(peak) if peak > 1e-5 else -90.0
        target = max(0.0, min(1.0, (db + 60) / 60))
        self._level = max(target, self._level - 0.05)
        self.meter.set_level(self._level)

        sp = self.speaker.take_level()
        sdb = 20 * math.log10(sp) if sp > 1e-5 else -90.0
        self._spk_level = max(max(0.0, min(1.0, (sdb + 60) / 60)), self._spk_level - 0.05)
        self.spk_meter.set_level(self._spk_level)

        self._tick_count = getattr(self, '_tick_count', 0) + 1
        if self._tick_count % 15 == 0:
            eng = self.engine
            if eng.state == 'connected' and eng.mode_name:
                text = (f"{eng.mode_name} · {eng.kbps:.0f} kbps · búfer {eng.buffer_ms} ms"
                        + (f" · perdidos {eng.lost}" if eng.lost else ''))
            else:
                text = 'Sin audio'
            if self.lbl_audio_info.text() != text:
                self.lbl_audio_info.setText(text)
            spk = self.speaker
            stext = f"{spk.format_text} · {spk.kbps:.0f} kbps" if spk.state == 'connected' else 'Sin conexión'
            if self.lbl_spk_info.text() != stext:
                self.lbl_spk_info.setText(stext)

        # vista previa de la cámara: solo si se está mirando y hay fotograma nuevo
        if self.stack.currentWidget() is self.pages["camera"] and self.video.frame_id != self._preview_id:
            self._preview_id = self.video.frame_id
            frame = self.video.latest()
            self.preview.set_pixmap(QPixmap.fromImage(frame) if frame is not None else None)
            if frame is None:
                self.lbl_cam_info.setText("Sin señal")
            else:
                sw, sh = self.video.source_size
                self.lbl_cam_info.setText(
                    f"Entrada {sw}×{sh} · {self.video.fps:.0f} fps · {self.video.mbps:.1f} Mbps · {self.video.codec_name}")

    # ------------------------------------------------------------------ audio
    def refresh_devices(self):
        if self.engine.state == "stopped":
            try:  # recargar la lista de PortAudio (por si se instaló VB-Cable con la app abierta)
                import sounddevice as sd
                sd._terminate()
                sd._initialize()
            except Exception:  # noqa: BLE001
                pass
        self._devices = mic_core.list_outputs()
        cable = mic_core.find_cable(self._devices)
        self.combo_device.clear()
        self.combo_device.addItem(f"Automático ({cable.name})" if cable else "Automático (sin CABLE Input)", "")
        for d in self._devices:
            self.combo_device.addItem(d.label, d.key)
        idx = self.combo_device.findData(self.settings.device)
        if idx < 0 and self.settings.device:
            self.combo_device.addItem(f"{self.settings.device.split('|')[0]} (no disponible)", self.settings.device)
            idx = self.combo_device.count() - 1
        self.combo_device.setCurrentIndex(max(idx, 0))
        for i in range(self.combo_device.count()):
            self.combo_device.setItemData(i, self.combo_device.itemText(i), Qt.ToolTipRole)
        self.combo_device.setToolTip(self.combo_device.currentText())
        if hasattr(self, "panel_no_cable"):
            self.panel_no_cable.setVisible(cable is None)
        if cable:
            self.cable_badge.set_state("ok", "VB-Cable detectado")
            self.sb_cable.set_status("ok", "detectado", "VB-Cable detectado")
        else:
            self.cable_badge.set_state("warn", "VB-Cable no detectado")
            self.sb_cable.set_status("warn", "no detectado", "VB-Cable no detectado")

    def _device_changed(self, _index: int):
        self._set("device", self.combo_device.currentData() or "")
        self.restart_if_running()

    def _adaptive_toggled(self, enabled: bool):
        self.engine.adaptive = enabled
        self._set('jitter_adaptive', enabled)

    def _latency_changed(self, value: int):
        self.engine.latency_ms = value
        self._set("latency_ms", value)

    def play_tone(self):
        device = mic_core.resolve_device(self.settings.device, self._devices)
        if device is None:
            self.message("error", "No hay salida elegida")
            return
        self.btn_tone.setEnabled(False)

        def worker():
            try:
                mic_core.play_test_tone(device)
                self.bridge.event.emit("tone_done", {})
            except Exception as exc:  # noqa: BLE001
                self.bridge.event.emit("tone_done", {"error": str(exc)})

        threading.Thread(target=worker, daemon=True).start()
        self.message("ok", f"Tono enviado a {device.name}")

    # ------------------------------------------------------------------ cámara
    def _apply_video_settings(self):
        s = self.settings
        self.video.rotation = s.cam_rotation
        self.video.mirror = s.cam_mirror
        self.video.set_out_height(s.cam_out_height)
        self.video.out_fps = s.cam_out_fps

    def _cam_rotation_changed(self, key: str):
        self._set("cam_rotation", int(key))
        self.video.rotation = int(key)

    def _cam_mirror_changed(self, value: bool):
        self._set("cam_mirror", value)
        self.video.mirror = value

    def _cam_out_changed(self, key: str):
        self._set("cam_out_height", int(key))
        reopen = self.chk_vcam.isChecked()
        if reopen:  # la cámara virtual toma el tamaño al abrirse
            self.video.set_vcam(False)
        self._apply_video_settings()
        if reopen:
            self.video.set_vcam(True)

    def _cam_fps_changed(self, key: str):
        self._set("cam_out_fps", int(key))
        reopen = self.chk_vcam.isChecked()
        if reopen:  # la cámara virtual toma los fps al abrirse
            self.video.set_vcam(False)
        self._apply_video_settings()
        if reopen:
            self.video.set_vcam(True)

    def _vcam_toggled(self, enabled: bool):
        self._set("vcam_enabled", enabled)
        self.video.set_vcam(enabled)
        if not enabled:
            self._refresh_vcam_badge()

    def _link_toggled(self, enabled: bool):
        self._set("obs_link_enabled", enabled)
        self.video.set_http(enabled, self.settings.obs_link_port)

    def _refresh_vcam_badge(self, error: str = ""):
        available, reason = video_core.vcam_available()
        if self.video.vcam_running:
            self.vcam_badge.set_state("ok", "Cámara virtual activa")
            self.sb_vcam.set_status("ok", "activa", "Cámara virtual activa")
        elif error:
            self.vcam_badge.set_state("error", error[:70])
            self.sb_vcam.set_status("error", "error", error)
        elif available:
            self.vcam_badge.set_state("idle", "Disponible, desactivada")
            self.sb_vcam.set_status("idle", "desactivada", "Disponible, desactivada")
        else:
            self.vcam_badge.set_state("warn", reason[:70])
            self.sb_vcam.set_status("warn", "no disponible", reason)

    # ------------------------------------------------------------------ red
    def refresh_ips(self):
        while self.ip_box.count():
            item = self.ip_box.takeAt(0)
            if item.widget():
                item.widget().deleteLater()
        ips = mic_core.local_ips()
        if not ips:
            self.ip_box.addWidget(ui.status_text("warn", "△ No encontré una IP de red. ¿Estás conectado al WiFi?"))
        for ip in ips:
            self.ip_box.addWidget(ui.CopyField(ip))
        self._update_port_label()

    def _update_port_label(self):
        s = self.settings
        self.qr.set_text(pairing_uri(mic_core.primary_ip(), socket.gethostname(), s.port, s.cam_port, s.speaker_port,
                                     s.control_port, s.pair_key))
        # La huella deja comparar en el teléfono que el QR escaneado es el de esta PC
        self.lbl_port.setText(f"Puertos: micrófono {s.port} · cámara {s.cam_port} · parlante {s.speaker_port} · "
                              f"control {s.control_port} · huella {auth.fingerprint(s.pair_key)[:8]}")

    # ------------------------------------------------------------------ ajustes
    def _set(self, name: str, value):
        """Cambia un ajuste y lo guarda medio segundo después (un slider no escribe el disco en cada paso)."""
        setattr(self.settings, name, value)
        self._save_timer.start()

    def _mute_changed(self, muted: bool):
        self.engine.muted = muted
        self._set("muted", muted)

    def _gain_changed(self, value: int):
        self.engine.gain = value / 100
        self.lbl_gain.setText(f"{value} %")
        self._set("gain_pct", value)

    def _theme_changed(self, mode: str):
        theme.apply(mode)
        self._set("theme", mode)

    def _port_changed(self):
        changed = False
        ctl_changed = False
        obs_changed = False
        port_spins = (
            ("port", self.spin_port),
            ("cam_port", self.spin_cam_port),
            ("speaker_port", self.spin_spk_port),
            ("control_port", self.spin_ctl_port),
            ("obs_link_port", self.spin_obs_port),
        )
        for name, spin in port_spins:
            if spin.value() != getattr(self.settings, name):
                self._set(name, spin.value())
                changed = True
                if name == "control_port":
                    ctl_changed = True
                elif name == "obs_link_port":
                    obs_changed = True
        if changed:
            self._update_port_label()
            self.restart_if_running()
            if ctl_changed:
                self.control.stop()
                try:
                    self.control.start(self.settings.control_port)
                except OSError as exc:
                    self.add_log("error", f"Control: no se pudo abrir el puerto {self.settings.control_port} ({exc})")
            if obs_changed:
                if hasattr(self, "link_field"):
                    self.link_field.setText(f"http://127.0.0.1:{self.settings.obs_link_port}/")
                self.video.set_http(self.settings.obs_link_enabled, self.settings.obs_link_port)

    def _startup_changed(self, enabled: bool):
        try:
            set_windows_startup(enabled)
        except OSError as exc:
            self.add_log("error", f"Inicio con Windows: no se pudo actualizar el registro ({exc})")
            self.message("error", "No se pudo cambiar el inicio con Windows. Revisá los permisos de usuario.")
            self.chk_startup.blockSignals(True)
            self.chk_startup.setChecked(not enabled)
            self.chk_startup.blockSignals(False)
            return
        self._set("windows_startup", enabled)

    # ------------------------------------------------------------------ ventana
    def show_window(self):
        self.showNormal()
        self.raise_()
        self.activateWindow()

    def quit_app(self):
        self._quitting = True
        self.close()

    def _save_now(self):
        self._save_timer.stop()
        self.settings.save()

    def closeEvent(self, event):
        if self.settings.close_to_tray and self.tray is not None and not self._quitting:
            event.ignore()
            self.hide()
            self.tray.showMessage("Mic Relay", "Sigue funcionando en la bandeja del sistema.",
                                  QSystemTrayIcon.Information, 2500)
            return
        if self._save_timer.isActive():
            self._save_now()            # un ajuste recién cambiado no se pierde al cerrar
        self.engine.stop()
        self.video.stop()
        self.speaker.stop()
        self.control.stop()
        self.beacon.stop()
        self.video.set_vcam(False)
        self.video.set_http(False)
        if self.tray is not None:
            self.tray.hide()
        super().closeEvent(event)
        QApplication.quit()
