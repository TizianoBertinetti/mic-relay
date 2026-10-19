"""Página "Control": maneja la cámara, el micrófono y el parlante del teléfono desde la PC."""

from __future__ import annotations

from PySide6.QtCore import QObject
from PySide6.QtWidgets import QComboBox, QSizePolicy

from . import ui_kit as ui

PHASE_LIGHT = {"IDLE": "idle", "CONNECTING": "warn", "STREAMING": "ok", "RETRYING": "error"}
PHASE_TEXT = {"IDLE": "Detenido", "CONNECTING": "Conectando", "STREAMING": "Transmitiendo", "RETRYING": "Sin conexión"}
MAX_JPEG_HEIGHT = 1440


def _combo() -> QComboBox:
    c = QComboBox()
    c.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
    c.setMinimumContentsLength(14)
    c.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Fixed)
    return c


class ControlPage(QObject):
    def __init__(self, win) -> None:
        super().__init__()
        self.win = win
        self.server = win.control
        self.caps: dict = {}
        self.cfg: dict = {}
        self.state: dict = {}
        self._loading = False
        self.widget = self._build()
        self._refresh()

    # ------------------------------------------------------------------ interfaz
    def _build(self):
        body, lay = ui.page_body()

        self.badge = ui.StatusBadge("Sin teléfono", "idle")
        self.lbl_phone = ui.label("Ningún teléfono conectado al control.", "fieldLabel")
        phone = ui.Panel("Teléfono", actions=[self.badge])
        phone.add(self.lbl_phone)
        phone.add(ui.note("En la app del celular tocá «Activar control desde la PC». Para iniciar la cámara o el micrófono "
                          "desde cero, la app tiene que estar abierta en el teléfono; cambiar o detener lo que ya corre "
                          "funciona aunque la pantalla esté apagada."))
        self.lbl_result = ui.status_text("idle", "")
        phone.add(self.lbl_result)

        # cámara
        self.seg_lens = ui.Segmented([("back", "Trasera"), ("front", "Frontal")], "back")
        self.seg_lens.changed.connect(self._lens_changed)
        self.cmb_res = _combo()
        self.cmb_res.activated.connect(lambda _i: self._cam_send_if_running())
        self.cmb_fps = _combo()
        self.cmb_fps.activated.connect(lambda _i: self._cam_send_if_running())
        self.seg_codec = ui.Segmented([("h264", "H.264"), ("jpeg", "JPEG")], "h264")
        self.seg_codec.changed.connect(self._codec_changed)
        self.btn_cam = ui.button("Iniciar cámara", variant="primary", on_click=self._cam_toggle)
        self.badge_cam = ui.StatusBadge("Detenida", "idle")
        self.lbl_cam = ui.label("", "fieldLabel")
        form = ui.FormGrid()
        form.add_row("Lente", self.seg_lens)
        form.add_row("Resolución", self.cmb_res)
        form.add_row("Cuadros/s", self.cmb_fps)
        form.add_row("Códec", self.seg_codec)
        form.add_row("Estado", self.lbl_cam)
        form.add_full(self.btn_cam)
        cam = ui.Panel("Cámara", actions=[self.badge_cam])
        cam.add(form)

        # micrófono
        self.seg_mode = ui.Segmented([("pcm", "PCM · TCP"), ("opus", "Opus · TCP"), ("udp", "Opus · UDP")], "pcm")
        self.seg_mode.changed.connect(lambda _k: self._mic_send_if_running())
        self.cmb_mic = _combo()
        self.cmb_mic.activated.connect(lambda _i: self._mic_send_if_running())
        self.btn_mic = ui.button("Iniciar micrófono", variant="primary", on_click=self._mic_toggle)
        self.badge_mic = ui.StatusBadge("Detenido", "idle")
        self.lbl_mic = ui.label("", "fieldLabel")
        form2 = ui.FormGrid()
        form2.add_row("Modo", self.seg_mode)
        form2.add_row("Entrada", self.cmb_mic)
        form2.add_row("Estado", self.lbl_mic)
        form2.add_full(self.btn_mic)
        mic = ui.Panel("Micrófono", actions=[self.badge_mic])
        mic.add(form2)

        # parlante
        self.btn_spk = ui.button("Iniciar parlante", variant="primary", on_click=self._spk_toggle)
        self.badge_spk = ui.StatusBadge("Detenido", "idle")
        self.lbl_spk = ui.label("", "fieldLabel")
        spk = ui.Panel("Parlante", actions=[self.badge_spk])
        spk.add(self.lbl_spk)
        spk.add(self.btn_spk)

        lay.addLayout(ui.columns([phone, spk], [cam, mic], stretches=[2, 3]))
        lay.addStretch(1)
        return body

    # ------------------------------------------------------------------ datos del teléfono
    def on_hello(self, data: dict):
        self.caps = data.get("caps", {})
        self.cmb_mic.clear()
        self.cmb_mic.addItem("Automático", "")
        for m in data.get("mics", []):
            self.cmb_mic.addItem(m.get("label", "?"), m.get("key", ""))
        self._fill_sizes()
        self._refresh()

    def on_phone_state(self, data: dict):
        self.state = data
        cfg = data.get("cfg", {})
        if cfg != self.cfg:  # lo que se cambió en el teléfono se refleja acá
            self.cfg = cfg
            self._loading = True
            self.seg_lens.set_current("front" if cfg.get("front") else "back")
            self.seg_codec.set_current(cfg.get("codec", "h264"))
            self.seg_mode.set_current(cfg.get("audio_mode", "pcm"))
            self._fill_sizes(select_height=cfg.get("height"), select_fps=cfg.get("fps"))
            idx = self.cmb_mic.findData(cfg.get("mic_key", ""))
            self.cmb_mic.setCurrentIndex(max(idx, 0))
            self._loading = False
        self._refresh()

    def on_result(self, ok: bool, msg: str):
        ui.set_status_text(self.lbl_result, "ok" if ok else "error", ("○ " if ok else "× ") + msg)
        self.win.message("ok" if ok else "error", msg)

    def on_connection(self, state: str):
        if state != "connected":
            self.caps, self.cfg, self.state = {}, {}, {}
        self._refresh()

    # ------------------------------------------------------------------ resolución y fps según el lente
    def _lens(self) -> str:
        return self.seg_lens.current() or "back"

    def _fill_sizes(self, select_height: int | None = None, select_fps: int | None = None):
        lens_caps = self.caps.get(self._lens(), {})
        sizes = lens_caps.get("sizes", [])
        if self.seg_codec.current() == "jpeg":
            sizes = [s for s in sizes if s[1] <= MAX_JPEG_HEIGHT]
        keep_h = select_height if select_height is not None else self.cmb_res.currentData()
        keep_f = select_fps if select_fps is not None else self.cmb_fps.currentData()
        self._loading = True
        self.cmb_res.clear()
        for w, h, _fps in sizes:
            self.cmb_res.addItem(f"{h}p  ({w}×{h})", h)
        idx = self.cmb_res.findData(keep_h)
        self.cmb_res.setCurrentIndex(idx if idx >= 0 else max(self.cmb_res.count() - 1, 0))
        height = self.cmb_res.currentData()
        max_fps = next((s[2] for s in sizes if s[1] == height), 30)
        self.cmb_fps.clear()
        for f in lens_caps.get("fps", [30]):
            if f <= max_fps:
                self.cmb_fps.addItem(f"{f} fps", f)
        idx = self.cmb_fps.findData(keep_f)
        self.cmb_fps.setCurrentIndex(idx if idx >= 0 else max(self.cmb_fps.count() - 1, 0))
        self._loading = False

    def _lens_changed(self, _key: str):
        if self._loading:
            return
        self._fill_sizes()
        self._cam_send_if_running()

    def _codec_changed(self, _key: str):
        if self._loading:
            return
        self._fill_sizes()
        self._cam_send_if_running()

    # ------------------------------------------------------------------ órdenes
    def _cam_params(self) -> dict:
        return {"cmd": "camera", "front": self._lens() == "front", "height": self.cmb_res.currentData() or 720,
                "fps": self.cmb_fps.currentData() or 30, "codec": self.seg_codec.current() or "h264"}

    def _cam_running(self) -> bool:
        return self.state.get("cam", {}).get("phase", "IDLE") != "IDLE"

    def _mic_running(self) -> bool:
        return self.state.get("mic", {}).get("phase", "IDLE") != "IDLE"

    def _spk_running(self) -> bool:
        return self.state.get("spk", {}).get("phase", "IDLE") != "IDLE"

    def _send(self, msg: dict):
        if not self.server.send(msg):
            self.on_result(False, "No hay un teléfono conectado al control.")

    def _cam_toggle(self):
        self._send({"cmd": "camera", "action": "stop"} if self._cam_running() else {**self._cam_params(), "action": "start"})

    def _cam_send_if_running(self):
        if self._loading:
            return
        self._send({**self._cam_params(), "action": "set"})

    def _mic_params(self) -> dict:
        return {"cmd": "mic", "mode": self.seg_mode.current() or "pcm", "mic": self.cmb_mic.currentData() or ""}

    def _mic_toggle(self):
        self._send({"cmd": "mic", "action": "stop"} if self._mic_running() else {**self._mic_params(), "action": "start"})

    def _mic_send_if_running(self):
        if self._loading:
            return
        self._send({**self._mic_params(), "action": "set"})

    def _spk_toggle(self):
        self._send({"cmd": "speaker", "action": "stop" if self._spk_running() else "start"})

    # ------------------------------------------------------------------ estado visible
    def _refresh(self):
        connected = self.server.state == "connected"
        name = self.server.hello.get("name", "")
        self.badge.set_state("ok" if connected else "idle", f"Conectado: {name}" if connected else "Sin teléfono")
        if connected:
            visible = self.state.get("visible")
            self.lbl_phone.setText(f"{name} · {self.server.peer} · app " + ("abierta" if visible else "en segundo plano"))
        else:
            self.lbl_phone.setText("Ningún teléfono conectado al control.")
        for widget in (self.btn_cam, self.btn_mic, self.btn_spk, self.seg_lens, self.cmb_res, self.cmb_fps,
                       self.seg_codec, self.seg_mode, self.cmb_mic):
            widget.setEnabled(connected)

        def update(key, badge, label, button, run_text, stop_text):
            s = self.state.get(key, {})
            phase = s.get("phase", "IDLE")
            badge.set_state(PHASE_LIGHT.get(phase, "idle"), PHASE_TEXT.get(phase, phase))
            label.setText(s.get("detail", "") or "-")
            running = phase != "IDLE"
            button.setText(stop_text if running else run_text)
            button.setProperty("variant", "danger" if running else "primary")
            ui.repolish(button)

        update("cam", self.badge_cam, self.lbl_cam, self.btn_cam, "Iniciar cámara", "Detener cámara")
        update("mic", self.badge_mic, self.lbl_mic, self.btn_mic, "Iniciar micrófono", "Detener micrófono")
        update("spk", self.badge_spk, self.lbl_spk, self.btn_spk, "Iniciar parlante", "Detener parlante")
