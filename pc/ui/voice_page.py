"""Página "Voz": efectos del micrófono con preajustes, ecualizador, favoritos y prueba de grabación."""

from __future__ import annotations

import re
import threading

import numpy as np
import sounddevice as sd
from PySide6.QtCore import QObject, QPointF, QRectF, Qt, QTimer, Signal
from PySide6.QtGui import QFont, QPainter, QPainterPath, QPen
from PySide6.QtWidgets import (
    QAbstractButton,
    QCheckBox,
    QGridLayout,
    QInputDialog,
    QLineEdit,
    QMessageBox,
    QSizePolicy,
    QSlider,
    QSpinBox,
    QWidget,
)

import voice_fx as vfx
from voice_fx import BAND_FREQS, BAND_NAMES, CUSTOM_ID, Voice

from . import ui_kit as ui
from .ui_theme import theme

MAX_FAVORITES = 9


class EqCurve(QWidget):
    """Curva de respuesta del ecualizador (eje de frecuencia logarítmico, ±15 dB)."""

    F_MIN, F_MAX, DB = 30.0, 16000.0, 15.0

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setMinimumHeight(150)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Preferred)
        self._voice = vfx.BUILTIN[0]
        self._active = True
        theme.changed.connect(self.update)

    def set_voice(self, voice: Voice, active: bool = True):
        self._voice, self._active = voice, active
        self.update()

    def _x(self, f: float, r: QRectF) -> float:
        return r.left() + (np.log10(f) - np.log10(self.F_MIN)) / (np.log10(self.F_MAX) - np.log10(self.F_MIN)) * r.width()

    def _y(self, db: float, r: QRectF) -> float:
        return r.center().y() - max(-self.DB, min(self.DB, db)) / self.DB * (r.height() / 2)

    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        full = QRectF(self.rect())
        p.fillRect(full, theme.color("field"))
        p.setPen(theme.color("line_strong"))
        p.drawRect(full.adjusted(0.5, 0.5, -0.5, -0.5))
        r = full.adjusted(34, 10, -12, -22)
        # rejilla
        p.setFont(theme.font("ui", 10))
        for f, label in ((100, "100"), (1000, "1k"), (10000, "10k")):
            x = self._x(f, r)
            p.setPen(QPen(theme.color("line"), 1))
            p.drawLine(QPointF(x, r.top()), QPointF(x, r.bottom()))
            p.setPen(theme.color("ink_3"))
            p.drawText(QRectF(x - 20, r.bottom() + 3, 40, 14), Qt.AlignCenter, label)
        for db in (-12, 0, 12):
            y = self._y(db, r)
            p.setPen(QPen(theme.color("line_strong") if db == 0 else theme.color("line"), 1))
            p.drawLine(QPointF(r.left(), y), QPointF(r.right(), y))
            p.setPen(theme.color("ink_3"))
            p.drawText(QRectF(2, y - 7, 30, 14), Qt.AlignRight | Qt.AlignVCenter, f"{db:+d}" if db else "0")
        # curva
        freqs = np.geomspace(self.F_MIN, self.F_MAX, 160)
        resp = vfx.response_db(self._voice, freqs) if self._active else np.zeros_like(freqs)
        path = QPainterPath()
        for i, (f, db) in enumerate(zip(freqs, resp)):
            pt = QPointF(self._x(f, r), self._y(float(db), r))
            path.moveTo(pt) if i == 0 else path.lineTo(pt)
        color = theme.color("shu") if self._active else theme.color("ink_3")
        p.setPen(QPen(color, 2))
        p.drawPath(path)
        # puntos de las bandas
        p.setBrush(theme.color("panel"))
        for f0, g in zip(BAND_FREQS, self._voice.gains):
            p.setPen(QPen(color, 1.5))
            p.drawEllipse(QPointF(self._x(f0, r), self._y(g if self._active else 0, r)), 3.5, 3.5)


class PresetCard(QAbstractButton):
    """Tarjeta de preajuste: ícono, nombre, estrella de favorito y marca de activo."""

    favToggled = Signal(str)
    chosen = Signal(str)

    def __init__(self, voice: Voice, active: bool, fav: bool, parent=None):
        super().__init__(parent)
        self.voice, self._active, self._fav = voice, active, fav
        self.setCursor(Qt.PointingHandCursor)
        self.setFocusPolicy(Qt.StrongFocus)
        self.setAccessibleName(f"Preajuste {voice.name}")
        self.setFixedHeight(58)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        theme.changed.connect(self.update)

    def mousePressEvent(self, event):
        if event.position().x() > self.width() - 38:
            self.favToggled.emit(self.voice.id)
        else:
            self.chosen.emit(self.voice.id)

    def keyPressEvent(self, event):
        if event.key() in (Qt.Key_Return, Qt.Key_Enter, Qt.Key_Space):
            self.chosen.emit(self.voice.id)
            event.accept()
            return
        super().keyPressEvent(event)

    def enterEvent(self, event):
        self.update()
        super().enterEvent(event)

    def leaveEvent(self, event):
        self.update()
        super().leaveEvent(event)

    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        r = QRectF(self.rect()).adjusted(0.5, 0.5, -0.5, -0.5)
        has_focus = self.hasFocus()
        p.fillRect(r, theme.color("hover" if (self.underMouse() or has_focus) else "field"))
        border_color = theme.color("shu") if (self._active or has_focus) else theme.color("line_strong")
        border_width = 2 if (self._active or has_focus) else 1
        p.setPen(QPen(border_color, border_width))
        p.drawRect(r)
        # ícono: tres barras (onda de sonido)
        icon = QRectF(10, 9, 40, 40)
        p.fillRect(icon, theme.color("shu") if self._active else theme.color("line"))
        p.setPen(Qt.NoPen)
        p.setBrush(theme.color("on_shu") if self._active else theme.color("ink_3"))
        for i, h in enumerate((10, 22, 14)):
            p.drawRect(QRectF(icon.left() + 9 + i * 8, icon.center().y() - h / 2, 5, h))
        # nombre
        p.setFont(theme.font("ui", 13, QFont.DemiBold if self._active else QFont.Normal))
        p.setPen(theme.color("ink"))
        p.drawText(QRectF(60, 0, self.width() - 60 - 40, self.height()), Qt.AlignVCenter | Qt.AlignLeft | Qt.TextWordWrap,
                   self.voice.name)
        # estrella
        p.setFont(theme.font("symbol", 17))
        p.setPen(theme.color("shu_text") if self._fav else theme.color("ink_3"))
        p.drawText(QRectF(self.width() - 38, 0, 34, self.height()), Qt.AlignCenter, "★" if self._fav else "☆")


class VoicePage(QObject):
    """Construye la página y mantiene el estado de los efectos de voz."""

    def __init__(self, win) -> None:
        super().__init__()
        self.win = win
        self.settings = win.settings
        self.engine = win.engine
        s = self.settings
        self.custom = Voice.from_dict(s.voice_custom) if s.voice_custom else vfx.custom_default()
        self.custom.id, self.custom.name, self.custom.group = CUSTOM_ID, "Custom", "builtin"
        self.users = [Voice.from_dict(d) for d in s.voice_user]
        self.filter = "all"
        self.query = ""
        self._loading = False
        self.widget = self._build()
        self.apply()

    # ------------------------------------------------------------------ datos
    def voices(self) -> list[Voice]:
        return [*vfx.BUILTIN, self.custom, *self.users]

    def get(self, vid: str) -> Voice:
        return next((v for v in self.voices() if v.id == vid), vfx.BUILTIN[0])

    @property
    def active(self) -> Voice:
        return self.get(self.settings.voice_preset)

    def _save(self):
        s = self.settings
        s.voice_custom = self.custom.to_dict()
        s.voice_user = [v.to_dict() for v in self.users]
        s.save()

    # ------------------------------------------------------------------ interfaz
    def _build(self) -> QWidget:
        body, lay = ui.page_body()

        # --- Preajuste activo
        self.lbl_active = ui.label("", "trackTitle")
        self.chk_enabled = QCheckBox("Efectos activados")
        self.chk_enabled.setChecked(self.settings.voice_enabled)
        self.chk_enabled.toggled.connect(self._enabled_toggled)
        self.curve = EqCurve()
        active_panel = ui.Panel("Preajuste activo")
        active_panel.add(ui.inline(self.lbl_active, self.chk_enabled, spacing=18))
        active_panel.add(self.curve)

        # --- Probar
        self.btn_rec = ui.button("Grabar 5 s", on_click=self._record, tooltip="Graba lo que dice el teléfono")
        self.btn_fx = ui.button("Oír con efectos", variant="primary", on_click=lambda: self._play(True))
        self.btn_raw = ui.button("Oír sin efectos", on_click=lambda: self._play(False))
        self.btn_fx.setEnabled(False)
        self.btn_raw.setEnabled(False)
        self.lbl_test = ui.status_text("idle", "Hablá en el teléfono y tocá Grabar.")
        test_panel = ui.Panel("Probar")
        test_panel.add(ui.label("Graba 5 segundos de tu voz y los reproduce con y sin efectos, para comparar.", wrap=True))
        test_panel.add(self.btn_rec)
        test_panel.add(self.btn_fx)
        test_panel.add(self.btn_raw)
        test_panel.add(self.lbl_test)

        lay.addLayout(ui.columns([active_panel], [test_panel], stretches=[3, 2]))

        # --- Favoritos
        self.fav_panel = ui.Panel("Favoritos")
        self.fav_grid = QGridLayout()
        self.fav_grid.setSpacing(8)
        self.fav_panel.add(self.fav_grid)
        lay.addWidget(self.fav_panel)

        # --- Navegar
        self.seg_filter = ui.Segmented(
            [("all", "Todo"), ("builtin", "Mic Relay"), ("fav", "Favoritos"), ("user", "Mis preajustes")], "all")
        self.seg_filter.changed.connect(self._filter_changed)
        self.search = QLineEdit()
        self.search.setPlaceholderText("Búsqueda")
        self.search.setClearButtonEnabled(True)
        self.search.textChanged.connect(self._search_changed)
        self.grid = QGridLayout()
        self.grid.setSpacing(8)
        browse = ui.Panel("Navegar")
        browse.add(self.seg_filter)
        browse.add(self.search)
        browse.add(self.grid)
        lay.addWidget(browse)

        # --- Editar
        lay.addWidget(self._build_editor())
        lay.addStretch(1)
        return body

    def _slider(self, lo: int, hi: int, on_change) -> QSlider:
        s = QSlider(Qt.Horizontal)
        s.setRange(lo, hi)
        s.valueChanged.connect(on_change)
        return s

    def _build_editor(self):
        form = ui.FormGrid()
        self.band_sliders: list[QSlider] = []
        self.band_labels: list = []
        for i, (f0, name) in enumerate(zip(BAND_FREQS, BAND_NAMES)):
            slider = self._slider(-int(vfx.GAIN_LIMIT * 10), int(vfx.GAIN_LIMIT * 10), lambda v, i=i: self._edit_band(i, v / 10))
            lbl = ui.label("0.0 dB", "fieldLabel")
            lbl.setMinimumWidth(62)
            lbl.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
            self.band_sliders.append(slider)
            self.band_labels.append(lbl)
            label = f"{name} ({f0 / 1000:g} kHz)" if f0 >= 1000 else f"{name} ({f0} Hz)"
            form.add_row(label, ui.inline(slider, lbl, spacing=10, stretch_end=False))
        form.add_spacing(8)

        self.spin_hp = QSpinBox()
        self.spin_hp.setRange(0, 600)
        self.spin_hp.setSingleStep(10)
        self.spin_hp.setSuffix(" Hz")
        self.spin_hp.setSpecialValueText("Apagado")
        self.spin_hp.valueChanged.connect(lambda v: self._edit(lambda c: setattr(c, "hp", float(v))))
        form.add_row("Cortar graves", self.spin_hp, hint="Quita rumor y golpes de la mesa por debajo de esta frecuencia.")

        def labelled(slider, fmt):
            lbl = ui.label("", "fieldLabel")
            lbl.setMinimumWidth(62)
            lbl.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
            slider.valueChanged.connect(lambda v: lbl.setText(fmt(v)))
            lbl.setText(fmt(slider.value()))
            return ui.inline(slider, lbl, spacing=10, stretch_end=False)

        self.sl_nr = self._slider(0, 40, lambda v: self._edit(lambda c: setattr(c, "nr", float(v))))
        self.sl_gate = self._slider(0, 70, lambda v: self._edit(lambda c: setattr(c, "gate_db", -float(v) if v else 0.0)))
        self.sl_comp = self._slider(0, 10, lambda v: self._edit(lambda c: setattr(c, "comp", float(v))))
        self.sl_gain = self._slider(-120, 120, lambda v: self._edit(lambda c: setattr(c, "gain_db", v / 10)))
        form.add_row("Reducción de ruido", labelled(self.sl_nr, lambda v: "Apagada" if not v else f"{v} dB"),
                     hint="Baja el ruido de fondo constante (ventilador, aire).")
        form.add_row("Puerta de ruido", labelled(self.sl_gate, lambda v: "Apagada" if not v else f"-{v} dB"),
                     hint="Silencia el micrófono cuando no hablás. Más alto = más estricta.")
        form.add_row("Compresor", labelled(self.sl_comp, lambda v: "Apagado" if not v else str(v)),
                     hint="Parejo el volumen: sube lo suave y baja los gritos.")
        form.add_row("Ganancia", labelled(self.sl_gain, lambda v: f"{v / 10:+.1f} dB"))

        self.btn_save = ui.button("Guardar como preajuste…", on_click=self._save_preset)
        self.btn_delete = ui.button("Eliminar", variant="danger", on_click=self._delete_preset)
        self.btn_reset = ui.button("Restablecer Custom", variant="ghost", on_click=self._reset_custom)
        form.add_full(ui.button_row(self.btn_save, self.btn_delete, self.btn_reset))
        self.edit_panel = ui.Panel("Editar")
        self.edit_panel.add(form)
        self.edit_panel.add(ui.note("Al mover cualquier control, el preajuste activo se copia a «Custom» y se edita ahí. "
                                    "Con «Guardar como preajuste» lo conservás con tu nombre."))
        return self.edit_panel

    # ------------------------------------------------------------------ lógica
    def apply(self):
        """Aplica el preajuste activo al motor y refresca todo lo visible."""
        voice = self.active
        self.engine.chain.enabled = self.settings.voice_enabled
        self.engine.chain.set_voice(voice)
        self.lbl_active.setText(voice.name)
        self.curve.set_voice(voice, self.settings.voice_enabled)
        self._loading = True
        for slider, label, g in zip(self.band_sliders, self.band_labels, voice.gains):
            slider.setValue(int(round(g * 10)))
            label.setText(f"{g:+.1f} dB")
        self.spin_hp.setValue(int(voice.hp))
        self.sl_nr.setValue(int(voice.nr))
        self.sl_gate.setValue(int(round(-voice.gate_db)) if voice.gate_db else 0)
        self.sl_comp.setValue(int(round(voice.comp)))
        self.sl_gain.setValue(int(round(voice.gain_db * 10)))
        self._loading = False
        self.btn_delete.setEnabled(voice.group == "user")
        self.btn_save.setEnabled(not voice.is_flat or voice.id == CUSTOM_ID)
        self._rebuild_favorites()
        self._rebuild_grid()

    def select(self, vid: str):
        self.settings.voice_preset = vid
        self._save()
        self.apply()

    def toggle_fav(self, vid: str):
        favs = list(self.settings.voice_favorites)
        if vid in favs:
            favs.remove(vid)
        elif len(favs) < MAX_FAVORITES:
            favs.append(vid)
        else:
            self.win.message("warn", f"Ya tenés {MAX_FAVORITES} favoritos")
            return
        self.settings.voice_favorites = favs
        self._save()
        self._rebuild_favorites()
        self._rebuild_grid()

    def _edit(self, change):
        """Edita un valor: si el activo no es Custom, se copia a Custom antes de cambiarlo."""
        if self._loading:
            return
        active = self.active
        if active.id != CUSTOM_ID and active.group != "user":
            self.custom = active.copy(id=CUSTOM_ID, name="Custom", group="builtin")
            self.settings.voice_preset = CUSTOM_ID
        target = self.custom if self.settings.voice_preset == CUSTOM_ID else active
        change(target)
        self._save()
        self.engine.chain.set_voice(target)
        self.curve.set_voice(target, self.settings.voice_enabled)
        self.lbl_active.setText(target.name)
        if active.id != target.id or target.id == CUSTOM_ID:
            self._rebuild_grid()
        for label, g in zip(self.band_labels, target.gains):
            label.setText(f"{g:+.1f} dB")

    def _edit_band(self, i: int, gain: float):
        def change(v: Voice):
            v.gains[i] = gain
        if not self._loading:
            self._edit(change)

    def _enabled_toggled(self, enabled: bool):
        self.settings.voice_enabled = enabled
        self._save()
        self.apply()

    def _reset_custom(self):
        self.custom = vfx.custom_default()
        self.settings.voice_preset = CUSTOM_ID
        self._save()
        self.apply()

    def _save_preset(self):
        name, ok = QInputDialog.getText(self.win, "Guardar preajuste", "Nombre del preajuste:", text=self.active.name)
        name = re.sub(r"\s+", " ", name).strip()
        if not ok or not name:
            return
        vid = "user_" + re.sub(r"\W+", "_", name.lower()).strip("_")
        existing = next((v for v in self.users if v.id == vid), None)
        voice = self.active.copy(id=vid, name=name, group="user")
        if existing:
            self.users[self.users.index(existing)] = voice
        else:
            self.users.append(voice)
        self.settings.voice_preset = vid
        self._save()
        self.apply()
        self.win.message("ok", f"Preajuste «{name}» guardado")

    def _delete_preset(self):
        voice = self.active
        if voice.group != "user":
            return
        res = QMessageBox.question(
            self.win,
            "Eliminar preajuste",
            f"¿Querés eliminar el preajuste «{voice.name}»?",
            QMessageBox.Yes | QMessageBox.No,
            QMessageBox.No,
        )
        if res != QMessageBox.Yes:
            return
        self.users = [v for v in self.users if v.id != voice.id]
        self.settings.voice_favorites = [f for f in self.settings.voice_favorites if f != voice.id]
        self.settings.voice_preset = "flat"
        self._save()
        self.apply()

    # ------------------------------------------------------------------ listas
    def _clear(self, grid: QGridLayout):
        while grid.count():
            item = grid.takeAt(0)
            w = item.widget()
            if w:
                w.hide()
                w.setParent(None)
                w.deleteLater()

    def _card(self, voice: Voice) -> PresetCard:
        card = PresetCard(voice, voice.id == self.settings.voice_preset, voice.id in self.settings.voice_favorites)
        card.chosen.connect(self.select)
        card.favToggled.connect(self.toggle_fav)
        return card

    def _rebuild_favorites(self):
        self._clear(self.fav_grid)
        favs = [self.get(v) for v in self.settings.voice_favorites]
        self.fav_panel.title_label.setText(f"FAVORITOS ({len(favs)}/{MAX_FAVORITES})")
        if not favs:
            self.fav_grid.addWidget(ui.empty_state("Tocá la estrella ☆ de un preajuste para dejarlo acá."), 0, 0)
            return
        for i, voice in enumerate(favs):
            self.fav_grid.addWidget(self._card(voice), i // 3, i % 3)

    def _rebuild_grid(self):
        self._clear(self.grid)
        q = self.query.strip().lower()
        shown = []
        for v in self.voices():
            if q and q not in v.name.lower():
                continue
            if self.filter == "builtin" and v.group != "builtin":
                continue
            if self.filter == "user" and v.group != "user":
                continue
            if self.filter == "fav" and v.id not in self.settings.voice_favorites:
                continue
            shown.append(v)
        if not shown:
            self.grid.addWidget(ui.empty_state("No hay preajustes para mostrar."), 0, 0)
            return
        for i, voice in enumerate(shown):
            self.grid.addWidget(self._card(voice), i // 3, i % 3)

    def _filter_changed(self, key: str):
        self.filter = key
        self._rebuild_grid()

    def _search_changed(self, text: str):
        self.query = text
        self._rebuild_grid()

    # ------------------------------------------------------------------ probar
    def _record(self):
        if self.engine.state != "connected":
            self.lbl_test.setText("El teléfono no está enviando audio. Iniciá el micrófono en la app.")
            ui.set_status_text(self.lbl_test, "warn", "El teléfono no está enviando audio. Iniciá el micrófono en la app.")
            return
        sd.stop()
        self.engine.start_record(5.0)
        self.btn_rec.setEnabled(False)
        self.btn_fx.setEnabled(False)
        self.btn_raw.setEnabled(False)
        ui.set_status_text(self.lbl_test, "warn", "● Grabando 5 segundos… hablá ahora.")
        # Si el audio se corta en medio, la grabación no termina sola: se cierra a los 7 s igual
        QTimer.singleShot(7000, self._record_timeout)

    def _record_timeout(self):
        if self.engine.rec_active:
            self.engine.rec_active = False
            self.on_record_done()

    def on_record_done(self):
        self.btn_rec.setEnabled(True)
        has = self.engine.recording() is not None
        self.btn_fx.setEnabled(has)
        self.btn_raw.setEnabled(has)
        ui.set_status_text(self.lbl_test, "ok" if has else "warn",
                           "○ Listo: oí la grabación con y sin efectos." if has else "No se grabó audio.")

    def _play(self, with_effects: bool):
        rec = self.engine.recording()
        if rec is None:
            return
        raw, fx, rate = rec
        pcm = np.frombuffer(fx if with_effects else raw, dtype="<i2")
        if pcm.size == 0:
            return

        def worker():
            try:
                sd.play(pcm, rate)  # salida predeterminada de Windows
                sd.wait()
            except sd.PortAudioError:
                pass

        sd.stop()
        threading.Thread(target=worker, daemon=True).start()
        ui.set_status_text(self.lbl_test, "ok", "▶ Reproduciendo " + ("con efectos." if with_effects else "sin efectos."))
