"""Sistema de diseño de Mic Relay (el mismo de Streamer Hub): estilo japonés de los 90,
sobrio y profesional.

Referencias: manuales, formularios y equipos japoneses de los 90 (papel washi, tinta
sumi, sello bermellón, pestañas de índice, rótulos bilingües, ○/× para OK/error).
Nada de cyberpunk, neón, cromados, brillos, degradés ni estética Y2K.

Todo color, fuente y medida de la interfaz sale de este módulo:
- PALETTES: tokens de color de los dos temas ("light" = washi, "dark" = urushi/laca).
- FONT_STACKS / theme.font(): familias tipográficas por rol.
- build_stylesheet(): la hoja de estilos (QSS) de toda la app.
- theme: tema activo. theme.apply(modo) aplica estilo, paleta y fuentes a la QApplication;
  los widgets pintados a mano escuchan theme.changed para repintarse.

Los componentes listos para usar están en ui_kit.py.
"""

from __future__ import annotations

import os
import tempfile
from string import Template

from PySide6.QtCore import QObject, QRectF, Qt, Signal
from PySide6.QtGui import QColor, QFont, QFontDatabase, QIcon, QPainter, QPalette, QPen, QPixmap
from PySide6.QtWidgets import QApplication

# ---------------------------------------------------------------------------
# Paletas
# ---------------------------------------------------------------------------
# Colores tradicionales japoneses: kinari (papel sin blanquear), sumi (tinta),
# shu (bermellón de los sellos), ai (índigo), tokiwa (verde), yamabuki (ámbar).

PALETTES: dict[str, dict[str, str]] = {
    # 和紙 — papel, tinta y sello
    "light": {
        "paper": "#F2EEE6",        # fondo de las páginas
        "sidebar": "#E8E2D6",      # barra lateral, barra de estado, pestañas inactivas
        "panel": "#FCFAF6",        # fondo de los paneles
        "panel_head": "#F5F1E9",   # franja de título de los paneles
        "field": "#FFFEFB",        # campos de texto, listas
        "field_ro": "#F3EFE7",     # campos de solo lectura / deshabilitados
        "hover": "#ECE6DB",
        "line": "#DED7CA",         # filetes finos (bordes de paneles)
        "line_strong": "#C3BAA9",  # bordes de campos y botones
        "ruled": "#EDE8DF",        # renglones de listas y tablas
        "rule": "#2B2925",         # filete fuerte (tinta)
        "ink": "#23211D",          # texto principal
        "ink_2": "#5F594F",        # texto secundario
        "ink_3": "#8F8779",        # texto terciario, rótulos japoneses
        "shu": "#C8402B",          # bermellón: acción principal y acentos
        "shu_hover": "#B53924",
        "shu_press": "#9E311E",
        "shu_edge": "#842819",
        "shu_text": "#B23A26",     # bermellón usado como texto
        "on_shu": "#FFF9F2",
        "ai": "#2D4C74",           # índigo: foco y vínculos
        "select_bg": "#DCE3EC",
        "key_face": "#FCFAF6",     # teclas del Control Deck
        "key_edge": "#B4AA98",
        "key_press": "#EAE4D9",
        "ok_ink": "#2E6B45", "ok_bg": "#E1EDE2", "ok_dot": "#3E8C58",
        "warn_ink": "#86590D", "warn_bg": "#F6EACB", "warn_dot": "#D29A20",
        "err_ink": "#A1291E", "err_bg": "#F7E0DB", "err_dot": "#CC3B2C",
        "idle_ink": "#6A6358", "idle_bg": "#ECE7DE", "idle_dot": "#A9A091",
        "console_bg": "#23211D",
        "console_ink": "#E6DFD2",
        "code_bg": "#EDE7DC",
        "preview_bg": "#1D1C1A",   # fondo de las vistas previas de OBS
        "preview_ink": "#E6DFD2",
    },
    # 漆 — laca negra con bermellón
    "dark": {
        "paper": "#1B1A18",
        "sidebar": "#151413",
        "panel": "#232220",
        "panel_head": "#1F1E1C",
        "field": "#181715",
        "field_ro": "#1E1D1B",
        "hover": "#2B2926",
        "line": "#35322D",
        "line_strong": "#4A463F",
        "ruled": "#292724",
        "rule": "#E7E0D3",
        "ink": "#ECE6DA",
        "ink_2": "#ABA395",
        "ink_3": "#7E776C",
        "shu": "#C9452E",
        "shu_hover": "#D65239",
        "shu_press": "#A93A26",
        "shu_edge": "#7E2A1B",
        "shu_text": "#E06A50",
        "on_shu": "#FFF6EE",
        "ai": "#8EA8CB",
        "select_bg": "#2B3646",
        "key_face": "#2A2926",
        "key_edge": "#0D0C0B",
        "key_press": "#34322E",
        "ok_ink": "#8DC29C", "ok_bg": "#1E2B22", "ok_dot": "#5DAA74",
        "warn_ink": "#DDB35F", "warn_bg": "#30281A", "warn_dot": "#D7A030",
        "err_ink": "#EC8D7C", "err_bg": "#3A211C", "err_dot": "#DD5840",
        "idle_ink": "#ABA395", "idle_bg": "#2A2825", "idle_dot": "#6E675D",
        "console_bg": "#121110",
        "console_ink": "#DDD6C8",
        "code_bg": "#2E2C28",
        "preview_bg": "#0F0E0D",
        "preview_ink": "#DDD6C8",
    },
}

# ---------------------------------------------------------------------------
# Tipografía
# ---------------------------------------------------------------------------
# - ui: texto general. Segoe UI para el latín; Yu Gothic UI cubre el japonés.
# - display: títulos. Century es la letra latina de los documentos japoneses de los 90
#   (la que acompañaba al MS Mincho en Word); Georgia como respaldo.
# - jp: rótulos en japonés (Yu Gothic viene con todo Windows 10/11).
# - mono: links, consola y registros.

FONT_STACKS: dict[str, list[str]] = {
    "ui": ["Segoe UI", "Yu Gothic UI", "Meiryo UI", "MS UI Gothic", "Arial"],
    "display": ["Century", "Century Schoolbook", "Georgia", "Times New Roman"],
    "jp": ["Yu Gothic UI", "Yu Gothic", "Meiryo UI", "Meiryo", "MS UI Gothic", "MS Gothic"],
    "mono": ["Consolas", "Cascadia Mono", "Courier New"],
    # Registros y consola: MS Gothic, la monoespaciada de las PC japonesas de los 90
    # (dibuja ○ △ × ＋ a ancho completo y parejos)
    "terminal": ["MS Gothic", "Consolas", "Courier New"],
    # Símbolos monocromos (⚙, ▶...): sin esto Windows los dibuja como emoji a color
    "symbol": ["Segoe UI Symbol", "Segoe UI"],
}

BASE_FONT_PX = 13

# Rótulo japonés de cada sección (se muestran chicos, al lado del título en español)
JP = {
    "link": "",
    "audio": "",
    "camera": "",
    "voice": "",
    "control": "",
    "speaker": "",
    "log": "",
    "settings": "",
}

STATES = ("ok", "warn", "error", "idle")


def _state_key(state: str, part: str) -> str:
    prefix = {"ok": "ok", "warn": "warn", "error": "err", "idle": "idle"}.get(state, "idle")
    return f"{prefix}_{part}"


class Theme(QObject):
    """Tema activo de la app. Un único objeto global: `theme`."""

    changed = Signal(str)

    def __init__(self):
        super().__init__()
        self.mode = "light"
        self.tokens: dict[str, str] = dict(PALETTES["light"])
        self._families: dict[str, list[str]] | None = None
        self._has_jp: bool | None = None
        self._app_ready = False

    # --- Fuentes ---
    def families(self, role: str) -> list[str]:
        """Familias instaladas de cada rol, en orden de preferencia."""
        if self._families is None:
            installed = set(QFontDatabase.families())
            self._families = {}
            for key, stack in FONT_STACKS.items():
                found = [f for f in stack if f in installed]
                self._families[key] = found or stack[-1:]
        return self._families[role]

    def family(self, role: str) -> str:
        return self.families(role)[0]

    def font(self, role: str = "ui", px: int = BASE_FONT_PX, weight: QFont.Weight | None = None,
             letter_spacing: float = 0.0) -> QFont:
        f = QFont()
        families = list(self.families(role))
        if role != "jp":
            families += [fam for fam in self.families("jp") if fam not in families]
        f.setFamilies(families)
        f.setPixelSize(px)
        if weight is not None:
            f.setWeight(weight)
        if letter_spacing:
            f.setLetterSpacing(QFont.AbsoluteSpacing, letter_spacing)
        return f

    @property
    def has_jp(self) -> bool:
        """Hay una fuente con japonés: si no, los rótulos japoneses se ocultan."""
        if self._has_jp is None:
            self._has_jp = any(
                QFontDatabase.Japanese in QFontDatabase.writingSystems(fam)
                for fam in self.families("jp")
            )
        return self._has_jp

    # --- Colores ---
    def color(self, name: str) -> QColor:
        return QColor(self.tokens[name])

    def state_color(self, state: str, part: str) -> QColor:
        """part: "ink" (texto), "bg" (fondo) o "dot" (luz)."""
        return QColor(self.tokens[_state_key(state, part)])

    # --- Aplicación ---
    def apply(self, mode: str = "light"):
        app = QApplication.instance()
        if mode not in PALETTES:
            mode = "light"
        self.mode = mode
        self.tokens = dict(PALETTES[mode])
        if app is not None:
            if not self._app_ready:
                # Fusion es el estilo base que mejor respeta las hojas de estilo
                app.setStyle("Fusion")
                app.setFont(self.font("ui", BASE_FONT_PX))
                app.setWindowIcon(app_icon())
                self._app_ready = True
            app.setPalette(build_palette(self.tokens))
            app.setStyleSheet(build_stylesheet(self))
        self.changed.emit(mode)


theme = Theme()


# ---------------------------------------------------------------------------
# Paleta de Qt (lo que no cubre la hoja de estilos: menús nativos, placeholders...)
# ---------------------------------------------------------------------------

def build_palette(t: dict[str, str]) -> QPalette:
    pal = QPalette()
    c = lambda name: QColor(t[name])  # noqa: E731
    for group in (QPalette.Active, QPalette.Inactive):
        pal.setColor(group, QPalette.Window, c("paper"))
        pal.setColor(group, QPalette.WindowText, c("ink"))
        pal.setColor(group, QPalette.Base, c("field"))
        pal.setColor(group, QPalette.AlternateBase, c("panel"))
        pal.setColor(group, QPalette.Text, c("ink"))
        pal.setColor(group, QPalette.Button, c("field"))
        pal.setColor(group, QPalette.ButtonText, c("ink"))
        pal.setColor(group, QPalette.Highlight, c("select_bg"))
        pal.setColor(group, QPalette.HighlightedText, c("ink"))
        pal.setColor(group, QPalette.ToolTipBase, c("ink"))
        pal.setColor(group, QPalette.ToolTipText, c("paper"))
        pal.setColor(group, QPalette.PlaceholderText, c("ink_3"))
        pal.setColor(group, QPalette.Link, c("ai"))
        pal.setColor(group, QPalette.BrightText, c("on_shu"))
    pal.setColor(QPalette.Disabled, QPalette.WindowText, c("ink_3"))
    pal.setColor(QPalette.Disabled, QPalette.Text, c("ink_3"))
    pal.setColor(QPalette.Disabled, QPalette.ButtonText, c("ink_3"))
    pal.setColor(QPalette.Disabled, QPalette.Base, c("field_ro"))
    pal.setColor(QPalette.Disabled, QPalette.Window, c("paper"))
    return pal


# ---------------------------------------------------------------------------
# Íconos de la hoja de estilos (SVG generados con los colores del tema)
# ---------------------------------------------------------------------------

_ICON_DIR = os.path.join(tempfile.gettempdir(), "micrelay_ui")

_SVG = {
    "check": '<svg xmlns="http://www.w3.org/2000/svg" width="14" height="14" viewBox="0 0 14 14">'
             '<path d="M3 7.3l2.6 2.6L11 4.5" fill="none" stroke="{c}" stroke-width="2" '
             'stroke-linecap="square"/></svg>',
    "down": '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10">'
            '<path d="M1.5 3.2h7L5 7.6z" fill="{c}"/></svg>',
    "up": '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10">'
          '<path d="M1.5 6.8h7L5 2.4z" fill="{c}"/></svg>',
}


def icon_path(name: str, color: str) -> str:
    """Ruta (con barras /) a un ícono SVG del color pedido; se genera una sola vez."""
    os.makedirs(_ICON_DIR, exist_ok=True)
    path = os.path.join(_ICON_DIR, f"{name}-{color.lstrip('#').lower()}.svg")
    if not os.path.exists(path):
        with open(path, "w", encoding="utf-8") as f:
            f.write(_SVG[name].format(c=color))
    return path.replace("\\", "/")


# ---------------------------------------------------------------------------
# Sello (hanko): marca de la app
# ---------------------------------------------------------------------------
# M en blanco sobre bermellón, como un sello de tinta.

SEAL_CHAR = "M"


def paint_seal(p: QPainter, rect: QRectF, fill: QColor, ink: QColor, char: str = SEAL_CHAR):
    side = min(rect.width(), rect.height())
    r = QRectF(rect.x() + (rect.width() - side) / 2, rect.y() + (rect.height() - side) / 2, side, side)
    p.save()
    p.setRenderHint(QPainter.Antialiasing, True)
    p.setRenderHint(QPainter.TextAntialiasing, True)
    p.fillRect(r, fill)
    if side >= 26:
        inset = max(2.0, side * 0.09)
        pen = QPen(ink)
        pen.setWidthF(max(1.0, side * 0.035))
        pen.setJoinStyle(Qt.MiterJoin)
        p.setPen(pen)
        p.drawRect(r.adjusted(inset, inset, -inset, -inset))
    f = QFont()
    f.setFamilies(theme.families("jp") + theme.families("ui"))
    f.setPixelSize(max(8, int(side * (0.56 if side >= 26 else 0.72))))
    f.setWeight(QFont.Bold)
    p.setFont(f)
    p.setPen(ink)
    p.drawText(r, Qt.AlignCenter, char)
    p.restore()


def app_icon() -> QIcon:
    icon = QIcon()
    t = PALETTES["light"]
    for size in (16, 20, 24, 32, 40, 48, 64, 128, 256):
        pix = QPixmap(size, size)
        pix.fill(Qt.transparent)
        p = QPainter(pix)
        paint_seal(p, QRectF(0, 0, size, size), QColor(t["shu"]), QColor(t["on_shu"]))
        p.end()
        icon.addPixmap(pix)
    return icon


# ---------------------------------------------------------------------------
# Hoja de estilos
# ---------------------------------------------------------------------------
# Convenciones para los widgets:
# - objectName para piezas únicas de la estructura (#sidebar, #panel, #panelTitle...).
# - propiedad "variant" en botones: primary | ghost | danger | segment;  "buttonSize": small.
#   (no usar nombres de propiedades que ya existen en QWidget, como "size": setProperty falla callado)
# - propiedad "role" en etiquetas y campos: fieldLabel | muted | note | status | url | log | empty.
# - propiedad "state" (ok | warn | error | idle) en etiquetas de estado.
# Si cambiás una propiedad en caliente, llamá a ui_kit.repolish(widget).

_QSS = Template(r"""
QMainWindow, QDialog { background: ${paper}; }
QWidget { color: ${ink}; }
QToolTip { background: ${ink}; color: ${paper}; border: none; padding: 4px 7px; }

/* ---------- Estructura ---------- */
#sidebar { background: ${sidebar}; border-right: 1px solid ${line}; }
#brandTitle { font-family: "${f_display}"; font-size: 16px; color: ${ink}; }
#brandSub { color: ${ink_3}; font-size: 11px; }
#navSeparator { background: ${line}; max-height: 1px; min-height: 1px; border: none; }
#profileName { font-weight: 600; }
#profileHandle { color: ${ink_3}; font-size: 12px; }
#mainArea { background: ${paper}; }

QStatusBar { background: ${sidebar}; border-top: 3px double ${line_strong}; color: ${ink_2}; min-height: 26px; }
QStatusBar::item { border: none; }
QStatusBar QLabel { color: ${ink_3}; font-size: 12px; }

/* ---------- Encabezado de herramienta ---------- */
#toolHeader { background: transparent; }
/* Número de sección en recuadro negro con letra blanca, como en los manuales impresos */
#toolNumber { font-family: "${f_display}"; font-size: 12px; color: ${paper}; background: ${ink}; padding: 1px 6px 2px 6px; }
#toolJp { font-family: "${f_jp}"; font-size: 12px; color: ${ink_3}; }
#toolTitle { font-family: "${f_display}"; font-size: 28px; color: ${ink}; }
#toolDesc { color: ${ink_2}; }
#toolBaseline { background: ${line_strong}; border: none; min-height: 1px; max-height: 1px; }
#hrule { background: ${line}; border: none; min-height: 1px; max-height: 1px; }

/* ---------- Pestañas (índice) ---------- */
QTabWidget::pane { border: none; border-top: 1px solid ${line_strong}; top: -1px; background: transparent; }
QTabWidget::tab-bar { left: 28px; }
QTabBar { qproperty-drawBase: 0; }
QTabBar::tab {
    background: ${sidebar}; color: ${ink_2};
    border: 1px solid ${line}; border-bottom: 1px solid ${line_strong};
    padding: 6px 18px 7px 18px; margin-right: 3px; margin-top: 3px; min-width: 64px;
}
QTabBar::tab:hover { color: ${ink}; background: ${hover}; }
QTabBar::tab:selected {
    background: ${paper}; color: ${ink};
    border: 1px solid ${line_strong}; border-top: 2px solid ${shu}; border-bottom: 1px solid ${paper};
    margin-top: 0px; padding-bottom: 9px;
}

/* ---------- Paneles ---------- */
#panel { background: ${panel}; border: 1px solid ${line}; }
#panelHeader { background: ${panel_head}; border: none; border-bottom: 1px solid ${line}; }
#panelMark { background: ${shu}; border: none; }
#panelTitle { font-size: 11px; font-weight: 700; color: ${ink}; }
#panelJp { font-family: "${f_jp}"; font-size: 11px; color: ${ink_3}; }
#panelBody { background: transparent; }
#subPanel { background: ${field_ro}; border: 1px solid ${line}; }

/* Hoja de documento (pestañas "Información") */
#docSheet { background: ${panel}; border: 1px solid ${line}; }
#docHeading { font-size: 14px; font-weight: 700; color: ${ink}; }
#docHeadingJp { font-family: "${f_jp}"; font-size: 11px; color: ${ink_3}; }
#docStepNum { font-family: "${f_jp}"; font-size: 15px; color: ${shu_text}; }
#docBullet { color: ${shu_text}; }

/* Tarjetas de la página de inicio */
#toolCard { background: ${panel}; border: 1px solid ${line}; }
#toolCard:hover { border-color: ${ink_3}; background: ${field}; }
#cardNumber { font-family: "${f_display}"; font-size: 12px; color: ${paper}; background: ${ink}; padding: 1px 6px 2px 6px; }
#cardTitle { font-family: "${f_display}"; font-size: 19px; color: ${ink}; }
#cardJp { font-family: "${f_jp}"; font-size: 11px; color: ${ink_3}; }
#cardDesc { color: ${ink_2}; }
#cardLink { color: ${shu_text}; font-weight: 600; font-size: 12px; }

/* Portada */
#heroTitle { font-family: "${f_display}"; font-size: 34px; color: ${ink}; }
#heroSub { color: ${ink_2}; font-size: 14px; }
#heroVertical { font-family: "${f_jp}"; font-size: 13px; color: ${ink_3}; }

/* Diálogos */
#dialogTitle { font-family: "${f_display}"; font-size: 20px; color: ${ink}; }
#dialogJp { font-family: "${f_jp}"; font-size: 11px; color: ${ink_3}; }
#keyCap {
    font-family: "${f_mono}"; font-size: 22px; font-weight: 700; color: ${ink};
    background: ${key_face}; border: 1px solid ${line_strong}; border-bottom: 3px solid ${key_edge};
    padding: 10px 22px; min-width: 120px;
}

/* ---------- Texto ---------- */
QLabel[role="fieldLabel"] { color: ${ink_2}; }
QLabel[role="muted"] { color: ${ink_2}; }
QLabel[role="note"] { color: ${ink_2}; font-size: 12px; }
QLabel[role="caption"] { color: ${ink_3}; font-size: 11px; font-weight: 700; }
QLabel[role="empty"] { color: ${ink_3}; padding: 18px; }
QLabel[role="url"] { font-family: "${f_mono}"; font-size: 12px; color: ${ink_2}; }
QLabel[role="status"] { font-size: 12px; }
QLabel[role="status"][state="ok"] { color: ${ok_ink}; }
QLabel[role="status"][state="warn"] { color: ${warn_ink}; }
QLabel[role="status"][state="error"] { color: ${err_ink}; }
QLabel[role="status"][state="idle"] { color: ${ink_2}; }
QLabel[role="trackTitle"] { font-family: "${f_display}"; font-size: 18px; color: ${ink}; }
#coverArt { background: ${field_ro}; border: 1px solid ${line_strong}; color: ${shu};
            font-family: "${f_jp}"; font-size: 30px; font-weight: 700; }

#nowPlaying { background: ${field_ro}; border: 1px solid ${line}; border-left: 3px solid ${idle_dot}; }
#nowPlaying[active="true"] { border-left: 3px solid ${shu}; }
#nowPlayingCaption { color: ${ink_3}; font-size: 11px; font-weight: 700; }
#nowPlaying[active="true"] #nowPlayingCaption { color: ${shu_text}; }
#nowPlayingText { font-weight: 600; }
#nowPlaying[active="false"] #nowPlayingText { color: ${ink_3}; font-weight: 400; }

/* ---------- Botones ---------- */
QPushButton, QToolButton {
    background: ${field}; color: ${ink};
    border: 1px solid ${line_strong}; border-bottom: 2px solid ${key_edge}; border-radius: 2px;
    padding: 5px 14px; min-height: 18px;
}
QPushButton:hover, QToolButton:hover { background: ${hover}; border-color: ${ink_3}; border-bottom-color: ${key_edge}; }
QPushButton:pressed, QToolButton:pressed {
    background: ${key_press}; border-top: 2px solid ${key_edge}; border-bottom: 1px solid ${line_strong};
}
QPushButton:checked { background: ${select_bg}; border-color: ${ai}; }
QPushButton:focus, QToolButton:focus { border-top-color: ${ai}; border-left-color: ${ai}; border-right-color: ${ai}; }
QPushButton:disabled, QToolButton:disabled { color: ${ink_3}; background: ${field_ro}; border-color: ${line}; }

QPushButton[variant="primary"] {
    background: ${shu}; color: ${on_shu}; font-weight: 600;
    border: 1px solid ${shu_press}; border-bottom: 2px solid ${shu_edge};
}
QPushButton[variant="primary"]:hover { background: ${shu_hover}; }
QPushButton[variant="primary"]:pressed {
    background: ${shu_press}; border-top: 2px solid ${shu_edge}; border-bottom: 1px solid ${shu_press};
}
QPushButton[variant="primary"]:disabled { background: ${line}; color: ${ink_3}; border-color: ${line}; }

QPushButton[variant="ghost"], QToolButton[variant="ghost"] {
    background: transparent; color: ${ink_2}; border: 1px solid transparent; padding: 3px 8px;
}
QPushButton[variant="ghost"]:hover, QToolButton[variant="ghost"]:hover {
    background: ${hover}; color: ${ink}; border: 1px solid ${line};
}
QPushButton[variant="ghost"]:pressed, QToolButton[variant="ghost"]:pressed { background: ${key_press}; }

QPushButton[variant="danger"] { color: ${err_ink}; }
QPushButton[variant="danger"]:hover { background: ${err_bg}; border-color: ${err_dot}; border-bottom-color: ${key_edge}; }

QPushButton[buttonSize="small"], QToolButton[buttonSize="small"] { padding: 2px 9px; font-size: 12px; min-height: 16px; }

#segmented { background: ${field}; border: 1px solid ${line_strong}; border-radius: 2px; }
QPushButton[variant="segment"] {
    background: transparent; color: ${ink_2}; border: none; border-radius: 1px;
    padding: 3px 10px; min-height: 16px; font-size: 12px;
}
QPushButton[variant="segment"]:hover { background: ${hover}; color: ${ink}; }
QPushButton[variant="segment"]:checked { background: ${ink}; color: ${paper}; }

#keyGear { background: transparent; border: none; color: ${ink_3}; padding: 0px; font-size: 16px; }
#keyGear:hover { color: ${ink}; background: ${hover}; }
#keyGear[onShu="true"] { color: ${on_shu}; }
#keyGear[onShu="true"]:hover { background: ${shu_hover}; }

/* ---------- Campos ---------- */
QLineEdit, QPlainTextEdit, QTextEdit, QSpinBox, QDoubleSpinBox, QComboBox {
    background: ${field}; color: ${ink};
    border: 1px solid ${line_strong}; border-radius: 2px; padding: 4px 7px;
    selection-background-color: ${select_bg}; selection-color: ${ink};
}
QLineEdit, QSpinBox, QDoubleSpinBox, QComboBox { min-height: 20px; }
QPlainTextEdit, QTextEdit { padding: 6px 8px; }
QLineEdit:focus, QPlainTextEdit:focus, QTextEdit:focus,
QSpinBox:focus, QDoubleSpinBox:focus, QComboBox:focus { border-color: ${ai}; }
QLineEdit:disabled, QPlainTextEdit:disabled, QSpinBox:disabled,
QDoubleSpinBox:disabled, QComboBox:disabled { background: ${field_ro}; color: ${ink_3}; border-color: ${line}; }
QLineEdit[readOnly="true"] { background: ${field_ro}; color: ${ink_2}; }
QLineEdit[role="url"] { font-family: "${f_mono}"; font-size: 12px; }

QSpinBox, QDoubleSpinBox { padding-right: 22px; }
QSpinBox::up-button, QDoubleSpinBox::up-button {
    subcontrol-origin: padding; subcontrol-position: top right; width: 18px;
    border: none; border-left: 1px solid ${line}; border-bottom: 1px solid ${line};
    background: ${field_ro}; border-top-right-radius: 2px;
}
QSpinBox::down-button, QDoubleSpinBox::down-button {
    subcontrol-origin: padding; subcontrol-position: bottom right; width: 18px;
    border: none; border-left: 1px solid ${line};
    background: ${field_ro}; border-bottom-right-radius: 2px;
}
QSpinBox::up-button:hover, QSpinBox::down-button:hover,
QDoubleSpinBox::up-button:hover, QDoubleSpinBox::down-button:hover { background: ${hover}; }
QSpinBox::up-arrow, QDoubleSpinBox::up-arrow { image: url("${ico_up}"); width: 8px; height: 8px; }
QSpinBox::down-arrow, QDoubleSpinBox::down-arrow { image: url("${ico_down}"); width: 8px; height: 8px; }
QSpinBox::up-arrow:disabled, QSpinBox::down-arrow:disabled,
QDoubleSpinBox::up-arrow:disabled, QDoubleSpinBox::down-arrow:disabled { image: none; }
QSpinBox::up-button:disabled, QSpinBox::down-button:disabled,
QDoubleSpinBox::up-button:disabled, QDoubleSpinBox::down-button:disabled { background: transparent; }

QComboBox { padding-right: 26px; }
QComboBox::drop-down {
    subcontrol-origin: border; subcontrol-position: top right; width: 22px;
    border: none; border-left: 1px solid ${line}; background: ${field_ro};
}
QComboBox::drop-down:hover { background: ${hover}; }
QComboBox::down-arrow { image: url("${ico_down}"); width: 9px; height: 9px; }
QComboBox:on { border-color: ${ai}; }
QComboBox QAbstractItemView {
    background: ${field}; color: ${ink}; border: 1px solid ${line_strong}; outline: none; padding: 2px;
    selection-background-color: ${select_bg}; selection-color: ${ink};
}
QComboBox QAbstractItemView::item { min-height: 24px; padding: 0px 8px; }

QCheckBox { spacing: 8px; background: transparent; }
QCheckBox:disabled { color: ${ink_3}; }
QCheckBox::indicator, QListView::indicator, QTableView::indicator {
    width: 14px; height: 14px; border: 1px solid ${line_strong}; border-radius: 2px; background: ${field};
}
QCheckBox::indicator:hover, QListView::indicator:hover { border-color: ${ai}; }
QCheckBox::indicator:checked, QListView::indicator:checked, QTableView::indicator:checked {
    background: ${shu}; border-color: ${shu_press}; image: url("${ico_check}");
}
QCheckBox::indicator:disabled { background: ${field_ro}; border-color: ${line}; }

QSlider { min-height: 22px; background: transparent; }
QSlider::groove:horizontal { height: 4px; background: ${line}; border: none; }
QSlider::sub-page:horizontal { background: ${shu}; }
QSlider::add-page:horizontal { background: ${line}; }
QSlider::handle:horizontal {
    width: 9px; margin: -8px 0px; background: ${field};
    border: 1px solid ${ink_2}; border-bottom: 2px solid ${ink_2}; border-radius: 1px;
}
QSlider::handle:horizontal:hover { border-color: ${shu}; }
QSlider::sub-page:horizontal:disabled { background: ${line_strong}; }

/* ---------- Listas y tablas ---------- */
QListWidget, QListView, QTableWidget, QTableView, QTreeView {
    background: ${field}; color: ${ink}; border: 1px solid ${line_strong}; border-radius: 2px; outline: none;
    selection-background-color: ${select_bg}; selection-color: ${ink};
}
QListWidget::item, QListView::item { padding: 5px 8px; border: none; border-bottom: 1px solid ${ruled}; color: ${ink}; }
QListWidget::item:hover, QListView::item:hover { background: ${hover}; }
QListWidget::item:selected, QListView::item:selected { background: ${select_bg}; color: ${ink}; }
QListWidget[role="log"] { font-family: "${f_terminal}"; font-size: 12px; }
QListWidget[role="log"]::item { padding: 3px 8px; }

QTableWidget, QTableView { gridline-color: ${ruled}; }
QTableWidget::item, QTableView::item { padding: 4px 6px; border: none; }
QTableWidget::item:selected, QTableView::item:selected { background: ${select_bg}; color: ${ink}; }
QHeaderView { background: ${panel_head}; border: none; }
QHeaderView::section {
    background: ${panel_head}; color: ${ink_2}; font-size: 12px; font-weight: 600;
    border: none; border-right: 1px solid ${line}; border-bottom: 3px double ${line_strong};
    padding: 6px 8px;
}
QTableCornerButton::section { background: ${panel_head}; border: none; }

QProgressBar {
    background: ${field_ro}; border: 1px solid ${line}; border-radius: 0px;
    min-height: 8px; max-height: 8px; text-align: center; color: transparent;
}
QProgressBar::chunk { background: ${shu}; }
QProgressBar[role="time"]::chunk { background: ${ink}; }

#bigTime { font-family: "${f_display}"; font-size: 40px; color: ${ink}; }
#voteNum { font-family: "${f_display}"; font-size: 12px; color: ${paper}; background: ${ink}; padding: 1px 6px 2px 6px; }
#voteName { font-weight: 600; }
#voteCount { font-family: "${f_terminal}"; font-size: 13px; color: ${ink_2}; }

#console {
    background: ${console_bg}; color: ${console_ink}; border: 1px solid ${line_strong};
    font-family: "${f_terminal}"; font-size: 12px; padding: 8px 10px;
    selection-background-color: ${shu}; selection-color: ${on_shu};
}

#previewFrame { background: ${preview_bg}; color: ${preview_ink}; border: 1px solid ${line_strong}; }

/* ---------- Barras de desplazamiento ---------- */
QScrollArea { background: transparent; border: none; }
QScrollBar:vertical { background: transparent; width: 11px; margin: 0px; }
QScrollBar::handle:vertical { background: ${line_strong}; min-height: 32px; margin: 2px 2px 2px 3px; }
QScrollBar::handle:vertical:hover { background: ${ink_3}; }
QScrollBar:horizontal { background: transparent; height: 11px; margin: 0px; }
QScrollBar::handle:horizontal { background: ${line_strong}; min-width: 32px; margin: 3px 2px 2px 2px; }
QScrollBar::handle:horizontal:hover { background: ${ink_3}; }
QScrollBar::add-line, QScrollBar::sub-line { width: 0px; height: 0px; border: none; background: none; }
QScrollBar::add-page, QScrollBar::sub-page { background: none; }

/* ---------- Menús ---------- */
QMenu { background: ${field}; border: 1px solid ${line_strong}; padding: 4px; }
QMenu::item { padding: 5px 22px 5px 12px; background: transparent; }
QMenu::item:selected { background: ${select_bg}; color: ${ink}; }
QMenu::item:disabled { color: ${ink_3}; }
QMenu::separator { height: 1px; background: ${line}; margin: 4px 6px; }

QMessageBox QLabel { color: ${ink}; }

/* ---------- Postulaciones: ficha de detalle, etiquetas, separadores ---------- */
#detailTitle { font-family: "${f_display}"; font-size: 20px; color: ${ink}; }
#detailMeta { color: ${ink_2}; }
#tagChip { background: ${field_ro}; color: ${ink_2}; border: 1px solid ${line}; padding: 1px 7px; font-size: 12px; }
#tagChip[state="ok"] { background: ${ok_bg}; color: ${ok_ink}; border-color: ${ok_dot}; }
#tagChip[state="warn"] { background: ${warn_bg}; color: ${warn_ink}; border-color: ${warn_dot}; }
#tagChip[state="error"] { background: ${err_bg}; color: ${err_ink}; border-color: ${err_dot}; }
#statNumber { font-family: "${f_display}"; font-size: 30px; color: ${ink}; }
#statNumber[accent="true"] { color: ${shu_text}; }
#statLabel { color: ${ink_2}; font-size: 12px; }
QTextBrowser#description {
    background: ${field}; color: ${ink}; border: 1px solid ${line_strong}; border-radius: 2px; padding: 6px 8px;
    selection-background-color: ${select_bg}; selection-color: ${ink};
}
QSplitter::handle { background: transparent; }
QSplitter::handle:horizontal { width: ${gap}px; }
QSplitter::handle:vertical { height: ${gap}px; }
QDateEdit {
    background: ${field}; color: ${ink}; border: 1px solid ${line_strong}; border-radius: 2px;
    padding: 4px 7px; min-height: 20px;
}
QDateEdit:focus { border-color: ${ai}; }
QDateEdit:disabled { background: ${field_ro}; color: ${ink_3}; border-color: ${line}; }
QDateEdit::drop-down { subcontrol-origin: border; subcontrol-position: top right; width: 22px;
                       border: none; border-left: 1px solid ${line}; background: ${field_ro}; }
QDateEdit::down-arrow { image: url("${ico_down}"); width: 9px; height: 9px; }
QCalendarWidget QWidget { alternate-background-color: ${panel}; }
QCalendarWidget QToolButton { background: transparent; border: none; color: ${ink}; padding: 4px 8px; }
QCalendarWidget QToolButton:hover { background: ${hover}; }
#qt_calendar_navigationbar { background: ${panel_head}; border-bottom: 1px solid ${line}; }
QCalendarWidget QAbstractItemView:enabled { background: ${field}; color: ${ink};
    selection-background-color: ${shu}; selection-color: ${on_shu}; }
QCalendarWidget QAbstractItemView:disabled { color: ${ink_3}; }
""")


def build_stylesheet(th: Theme) -> str:
    t = th.tokens
    values = dict(t)
    values.update(
        f_display=th.family("display"),
        f_jp=th.family("jp"),
        f_mono=th.family("mono"),
        f_terminal=th.family("terminal"),
        ico_check=icon_path("check", t["on_shu"]),
        ico_down=icon_path("down", t["ink_2"]),
        ico_up=icon_path("up", t["ink_2"]),
        gap="10",
    )
    return _QSS.substitute(values)
