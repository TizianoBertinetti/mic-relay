"""Componentes de interfaz de las apps de Uplifto. Colores, fuentes y QSS: uplifto_ui.theme.

Para pantallas nuevas usá estos bloques en vez de armar estilos a mano
(nada de setStyleSheet con colores fijos, ni emojis en títulos o botones):

- ToolPage ......... página de herramienta: encabezado (número, título,
                     descripción) + pestañas de índice.
- page_body() ...... contenido de una pestaña, con márgenes y scroll.
- columns() ........ columnas de paneles.
- Panel ............ recuadro con título en versalitas y acciones a la derecha.
- FormGrid ......... formulario etiqueta / campo.
- button() ......... botones: variant "primary" (una por panel), "ghost", "danger"; size="small".
- StatusBadge ...... estado con luz: "ok" | "warn" | "error" | "idle".
- CopyField ........ texto o link de solo lectura + botón Copiar.
- NowPlaying ....... franja "reproduciendo / en silencio".
- DocSheet ......... hoja de manual (ayuda o pestaña «Información»).
- note() ........... aclaración con ※.  status_text() / set_status_text(): mensajes de resultado.
- log_list() ....... lista de registro (monoespaciada). Marcas: ○ ok, △ aviso, × error.
"""

from __future__ import annotations

import html
import re
from typing import Iterable, Sequence

from PySide6.QtCore import QRect, QRectF, QSize, Qt, QTimer, Signal
from PySide6.QtGui import QFont, QFontMetrics, QIcon, QPainter, QPen, QPixmap
from PySide6.QtWidgets import (
    QAbstractButton,
    QApplication,
    QBoxLayout,
    QButtonGroup,
    QDialog,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QLabel,
    QLayout,
    QLineEdit,
    QListWidget,
    QPlainTextEdit,
    QPushButton,
    QScrollArea,
    QSizePolicy,
    QSplitter,
    QTabWidget,
    QVBoxLayout,
    QWidget,
)

from .theme import paint_seal, theme

PAGE_MARGIN = 28   # margen lateral del contenido
GAP = 16           # separación entre paneles

# Marcas de registro, a la japonesa: ○ bien, △ con reparos, × mal
MARK_OK, MARK_WARN, MARK_ERROR = "○", "△", "×"

CIRCLED = "①②③④⑤⑥⑦⑧⑨⑩"


# ---------------------------------------------------------------------------
# Utilidades
# ---------------------------------------------------------------------------

def repolish(widget: QWidget, recursive: bool = False):
    """Reaplica la hoja de estilos (necesario tras cambiar una propiedad usada en el QSS)."""
    targets = [widget] + (widget.findChildren(QWidget) if recursive else [])
    for w in targets:
        w.style().unpolish(w)
        w.style().polish(w)
    widget.update()


def _add(layout: QLayout, item, stretch: int = 0):
    if item is None:
        return
    if isinstance(item, QWidget):
        layout.addWidget(item, stretch)
    elif isinstance(item, QLayout):
        layout.addLayout(item, stretch)
    else:
        raise TypeError(f"No se puede agregar {item!r} a un layout")


# ---------------------------------------------------------------------------
# Texto
# ---------------------------------------------------------------------------

def label(text: str = "", role: str | None = None, wrap: bool = False, selectable: bool = False) -> QLabel:
    lbl = QLabel(text)
    if role:
        lbl.setProperty("role", role)
    if wrap:
        lbl.setWordWrap(True)
    if selectable:
        lbl.setTextInteractionFlags(Qt.TextSelectableByMouse)
    return lbl


def field_label(text: str) -> QLabel:
    return label(text, "fieldLabel")


def note(text: str) -> QLabel:
    """Aclaración al pie, con la marca ※ de los manuales japoneses."""
    return label(f"※ {text}", "note", wrap=True)


def caption(text: str) -> QLabel:
    lbl = label(text.upper(), "caption")
    lbl.setFont(theme.font("ui", 11, QFont.Bold, letter_spacing=0.8))
    return lbl


def status_text(state: str = "idle", text: str = "") -> QLabel:
    """Mensaje de resultado coloreado según estado (ok / warn / error / idle)."""
    lbl = label(text, "status", wrap=True)
    lbl.setProperty("state", state)
    return lbl


def set_status_text(lbl: QLabel, state: str, text: str):
    lbl.setText(text)
    if lbl.property("state") != state:
        lbl.setProperty("state", state)
        repolish(lbl)


def hrule() -> QFrame:
    line = QFrame()
    line.setObjectName("hrule")
    return line


# ---------------------------------------------------------------------------
# Botones y campos
# ---------------------------------------------------------------------------

def button(text: str, variant: str | None = None, size: str | None = None, on_click=None,
           tooltip: str | None = None, checkable: bool = False) -> QPushButton:
    """Botón del sistema. variant: None | "primary" | "ghost" | "danger" | "segment"."""
    btn = QPushButton(text)
    if variant:
        btn.setProperty("variant", variant)
    if size:
        btn.setProperty("buttonSize", size)
    if tooltip:
        btn.setToolTip(tooltip)
        btn.setAccessibleDescription(tooltip)   # el lector de pantalla también la lee
    if checkable:
        btn.setCheckable(True)
    if on_click is not None:
        btn.clicked.connect(on_click)
    btn.setCursor(Qt.PointingHandCursor)
    # Foco solo con Tab: el borde índigo de foco no queda pegado después de un clic
    btn.setFocusPolicy(Qt.TabFocus)
    return btn


def button_row(*buttons: QWidget, align: str = "left") -> QHBoxLayout:
    row = QHBoxLayout()
    row.setContentsMargins(0, 0, 0, 0)
    row.setSpacing(8)
    if align in ("right", "center"):
        row.addStretch(1)
    for b in buttons:
        row.addWidget(b)
    if align in ("left", "center"):
        row.addStretch(1)
    return row


class CopyField(QWidget):
    """Texto de solo lectura con botón Copiar (por ejemplo, un link para OBS)."""

    def __init__(self, text: str = "", parent=None):
        super().__init__(parent)
        layout = QHBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(6)
        self.field = QLineEdit(text)
        self.field.setReadOnly(True)
        self.field.setProperty("role", "url")
        self.field.setCursorPosition(0)
        self.button = button("Copiar", on_click=self.copy)
        self.button.setMinimumWidth(QFontMetrics(self.button.font()).horizontalAdvance("Copiado") + 34)
        layout.addWidget(self.field, 1)
        layout.addWidget(self.button)

    def copy(self):
        QApplication.clipboard().setText(self.field.text())
        self.button.setText("Copiado")
        QTimer.singleShot(1500, self.button, lambda: self.button.setText("Copiar"))

    def setText(self, text: str):
        self.field.setText(text)
        self.field.setCursorPosition(0)

    def text(self) -> str:
        return self.field.text()


# Los módulos de lógica marcan sus mensajes con emojis; en pantalla se muestran como ○ △ ×
_LOG_EMOJI = {
    "×": ("🚫", "❌", "📛"),
    "△": ("⚠️", "⚠", "⏱️", "⏱", "❓", "🔁"),
    "＋": ("➕",),
    "○": ("✅", "🔊", "🔇", "▶️", "▶", "⏭️", "⏭", "⏸️", "⏸", "🧹", "🗑️", "🗑", "🔄", "🎤", "🗣️", "🗣"),
}
_LOG_EMOJI_MAP = {emoji: mark for mark, emojis in _LOG_EMOJI.items() for emoji in emojis}
_LOG_EMOJI_RE = re.compile("|".join(re.escape(e) for e in sorted(_LOG_EMOJI_MAP, key=len, reverse=True)))


def log_text(line: str) -> str:
    """Cambia los emojis de los registros por las marcas ○ △ × ＋."""
    return _LOG_EMOJI_RE.sub(lambda m: _LOG_EMOJI_MAP[m.group(0)], line)


def append_log(lst: QListWidget, line: str, limit: int = 500, newest_first: bool = False):
    """Agrega una línea a una lista de registro, recortando las más viejas."""
    line = log_text(line)
    if newest_first:
        lst.insertItem(0, line)
        while lst.count() > limit:
            lst.takeItem(lst.count() - 1)
    else:
        lst.addItem(line)
        while lst.count() > limit:
            lst.takeItem(0)
        lst.scrollToBottom()


def log_list(height: int | None = None) -> QListWidget:
    lst = QListWidget()
    lst.setProperty("role", "log")
    lst.setUniformItemSizes(True)
    if height:
        lst.setFixedHeight(height)
    return lst


def console(height: int | None = None, max_lines: int = 500) -> QPlainTextEdit:
    con = QPlainTextEdit()
    con.setObjectName("console")
    con.setReadOnly(True)
    con.setMaximumBlockCount(max_lines)
    if height:
        con.setFixedHeight(height)
    return con


class Segmented(QFrame):
    """Selector de opciones excluyentes (como el de un equipo de audio)."""

    changed = Signal(str)

    def __init__(self, options: Sequence[tuple[str, str]], current: str | None = None, parent=None):
        super().__init__(parent)
        self.setObjectName("segmented")
        layout = QHBoxLayout(self)
        layout.setContentsMargins(2, 2, 2, 2)
        layout.setSpacing(2)
        self._group = QButtonGroup(self)
        self._group.setExclusive(True)
        self._buttons: dict[str, QPushButton] = {}
        for key, text in options:
            btn = button(text, variant="segment", checkable=True)
            btn.clicked.connect(lambda _=False, k=key: self.changed.emit(k))
            self._group.addButton(btn)
            self._buttons[key] = btn
            layout.addWidget(btn, 1)
        if current:
            self.set_current(current)

    def set_current(self, key: str):
        btn = self._buttons.get(key)
        if btn:
            btn.setChecked(True)

    def current(self) -> str:
        return next((k for k, b in self._buttons.items() if b.isChecked()), "")


# ---------------------------------------------------------------------------
# Estructura de página
# ---------------------------------------------------------------------------

class ToolHeader(QWidget):
    """Encabezado de herramienta: número, título y descripción."""

    def __init__(self, number: str, title: str, description: str = "", parent=None):
        super().__init__(parent)
        self.setObjectName("toolHeader")
        layout = QVBoxLayout(self)
        layout.setContentsMargins(PAGE_MARGIN, 22, PAGE_MARGIN, 16)
        layout.setSpacing(0)

        top = QHBoxLayout()
        top.setSpacing(10)
        num = QLabel(number)
        num.setObjectName("toolNumber")
        top.addWidget(num, 0, Qt.AlignVCenter)
        top.addStretch(1)
        layout.addLayout(top)
        layout.addSpacing(2)

        title_row = QHBoxLayout()
        title_row.setSpacing(12)
        self.title = QLabel(title)
        self.title.setObjectName("toolTitle")
        title_row.addWidget(self.title, 0, Qt.AlignVCenter)
        title_row.addStretch(1)
        self.right = QHBoxLayout()
        self.right.setSpacing(8)
        title_row.addLayout(self.right)
        layout.addLayout(title_row)

        if description:
            desc = QLabel(description)
            desc.setObjectName("toolDesc")
            desc.setWordWrap(True)
            layout.addSpacing(4)
            layout.addWidget(desc)

    def add_right(self, widget: QWidget):
        """Widget a la derecha del título (por ejemplo, un StatusBadge)."""
        self.right.addWidget(widget, 0, Qt.AlignVCenter)


class ToolPage(QWidget):
    """Página de una herramienta: ToolHeader + pestañas (o una sola página sin pestañas).

    `help`: hoja de ayuda (una DocSheet en un page_body); se abre con el botón «Ayuda» del encabezado.
    `side`: vista previa del overlay; se muestra a la derecha de las pestañas con el botón «Vista previa»,
    así se ve el cambio mientras se edita. Arranca cerrada (las vistas web cargan recién al abrirla)."""

    SIDE_SHARE = 0.32                 # parte del ancho que ocupa la vista previa al abrirla
    SIDE_MIN, SIDE_MAX = 240, 420

    def __init__(self, number: str, title: str, description: str = "",
                 tabs: Sequence[tuple[str, QWidget]] | None = None, page: QWidget | None = None,
                 help: QWidget | None = None, side: QWidget | None = None, parent=None):
        super().__init__(parent)
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(0)
        self.header = ToolHeader(number, title, description)
        layout.addWidget(self.header)
        self.tabs: QTabWidget | None = None
        if tabs:
            self.tabs = QTabWidget()
            self.tabs.setObjectName("toolTabs")
            self.tabs.tabBar().setCursor(Qt.PointingHandCursor)
            for text, widget in tabs:
                self.tabs.addTab(widget, text)
            main = self.tabs
        else:
            main = QWidget()
            col = QVBoxLayout(main)
            col.setContentsMargins(0, 0, 0, 0)
            col.setSpacing(0)
            base = QFrame()
            base.setObjectName("toolBaseline")
            col.addWidget(base)
            col.addWidget(page, 1)

        self._main = main
        self._page = page
        self.side: QWidget | None = None
        self.btn_side: QPushButton | None = None
        if side is not None:
            self.side = QFrame()
            self.side.setObjectName("toolSide")
            side_lay = QVBoxLayout(self.side)
            side_lay.setContentsMargins(0, 0, 0, 0)
            side_lay.addWidget(side)
            self.side.hide()
            self._splitter = QSplitter(Qt.Horizontal)
            self._splitter.setObjectName("toolSplitter")
            self._splitter.setChildrenCollapsible(False)
            self._splitter.setHandleWidth(1)
            self._splitter.addWidget(main)
            self._splitter.addWidget(self.side)
            self._splitter.setStretchFactor(0, 1)
            self._splitter.setStretchFactor(1, 0)
            layout.addWidget(self._splitter, 1)
            self.btn_side = button("Vista previa", "ghost", "small", checkable=True, on_click=self.set_side_visible,
                                   tooltip="Muestra el overlay al lado, para ver los cambios mientras editás")
            self.header.add_right(self.btn_side)
        else:
            layout.addWidget(main, 1)

        self._help = help
        self._help_dialog: QDialog | None = None
        self._title = title
        if help is not None:
            self.header.add_right(button("Ayuda", "ghost", "small", on_click=self.show_help,
                                         tooltip="Cómo se usa esta herramienta"))

    def _content_min_width(self) -> int:
        """Ancho que necesitan las pestañas para no cortarse (sus page_body no tienen scroll horizontal)."""
        pages = [self.tabs.widget(i) for i in range(self.tabs.count())] if self.tabs else [self._page]
        need = 0
        for page in pages:
            inner = page.widget() if isinstance(page, QScrollArea) and page.widget() else page
            need = max(need, inner.minimumSizeHint().width())
        return need + 40   # + barra de scroll vertical y aire para los textos que hacen salto de línea

    def set_side_visible(self, visible: bool):
        if self.side is None:
            return
        self.btn_side.setChecked(visible)
        if not visible:
            self.side.hide()
            self._main.setMinimumWidth(0)
            return
        # Con la vista previa abierta, las pestañas conservan su ancho mínimo: si no entra, la ventana se ensancha
        need = self._content_min_width()
        self._main.setMinimumWidth(need)
        self.side.setMinimumWidth(self.SIDE_MIN)
        self.side.show()
        win = self.window()
        extra = need + self.SIDE_MIN - self._splitter.width()
        if extra > 0 and not win.isMaximized():
            avail = win.screen().availableGeometry()
            frame = win.frameGeometry()
            win.resize(min(win.width() + extra, avail.width() - (frame.width() - win.width())), win.height())
            frame = win.frameGeometry()
            if frame.right() > avail.right():
                win.move(max(avail.left(), avail.right() - frame.width()), frame.top())
        total = max(self._splitter.width(), need + self.SIDE_MIN)
        side = int(min(max(total * self.SIDE_SHARE, self.SIDE_MIN), self.SIDE_MAX, total - need))
        self._splitter.setSizes([total - side, side])

    def show_help(self):
        if self._help is None:
            return
        if self._help_dialog is None:
            dlg = QDialog(self.window())
            dlg.setWindowTitle(f"Ayuda · {self._title}")
            dlg.resize(680, 620)
            lay = QVBoxLayout(dlg)
            lay.setContentsMargins(0, 0, 0, 0)
            lay.addWidget(self._help)
            self._help_dialog = dlg
        self._help_dialog.show()
        self._help_dialog.raise_()
        self._help_dialog.activateWindow()


def page_body(scroll: bool = True, spacing: int = GAP, top: int = 18):
    """Contenido de una pestaña. Devuelve (widget para la pestaña, layout vertical)."""
    content = QWidget()
    content.setObjectName("pageContent")
    layout = QVBoxLayout(content)
    layout.setContentsMargins(PAGE_MARGIN, top, PAGE_MARGIN, 22)
    layout.setSpacing(spacing)
    if not scroll:
        return content, layout
    area = QScrollArea()
    area.setWidgetResizable(True)
    area.setFrameShape(QFrame.NoFrame)
    area.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
    area.setWidget(content)
    area.viewport().setAutoFillBackground(False)
    content.setAutoFillBackground(False)
    return area, layout


def column(*items, stretch_end: bool = True, spacing: int = GAP) -> QVBoxLayout:
    col = QVBoxLayout()
    col.setContentsMargins(0, 0, 0, 0)
    col.setSpacing(spacing)
    for it in items:
        _add(col, it)
    if stretch_end:
        col.addStretch(1)
    return col


class ColumnsLayout(QBoxLayout):
    """Columnas lado a lado que pasan a ir una debajo de la otra si no entran en el ancho.

    Sin esto, con la ventana chica (1080×680) la columna de la derecha quedaba cortada: la página
    no tiene scroll horizontal y el contenido se salía por el costado."""

    def __init__(self):
        super().__init__(QBoxLayout.LeftToRight)

    def _items(self):
        return [self.itemAt(i) for i in range(self.count()) if not self.itemAt(i).isEmpty()]

    def side_by_side_width(self) -> int:
        """Ancho mínimo para que entren todas las columnas una al lado de la otra."""
        items = self._items()
        m = self.contentsMargins()
        return (sum(it.minimumSize().width() for it in items) + self.spacing() * max(0, len(items) - 1)
                + m.left() + m.right())

    def setGeometry(self, rect):
        wanted = (QBoxLayout.LeftToRight if rect.width() >= self.side_by_side_width()
                  else QBoxLayout.TopToBottom)
        if wanted != self.direction():
            self.setDirection(wanted)
        super().setGeometry(rect)

    def minimumSize(self):
        size = super().minimumSize()
        if self.direction() == QBoxLayout.LeftToRight:
            # Puede achicarse hasta la columna más ancha: ahí pasa a una debajo de la otra
            m = self.contentsMargins()
            widest = max((it.minimumSize().width() for it in self._items()), default=0)
            size.setWidth(widest + m.left() + m.right())
        return size


def columns(*cols, stretches: Sequence[int] | None = None, spacing: int = GAP) -> ColumnsLayout:
    """Fila de columnas. Cada columna puede ser un layout, un widget o una lista de ellos.
    Si la ventana es angosta y no entran, van una debajo de la otra."""
    row = ColumnsLayout()
    row.setContentsMargins(0, 0, 0, 0)
    row.setSpacing(spacing)
    for i, col in enumerate(cols):
        stretch = stretches[i] if stretches else 1
        if isinstance(col, (list, tuple)):
            col = column(*col)
        _add(row, col, stretch)
    return row


class Panel(QFrame):
    """Recuadro con título en versalitas y acciones opcionales a la derecha."""

    def __init__(self, title: str, body=None, actions: Iterable[QWidget] = (),
                 grow: bool = False, parent=None):
        super().__init__(parent)
        self.setObjectName("panel")
        self.setSizePolicy(QSizePolicy.Preferred, QSizePolicy.Expanding if grow else QSizePolicy.Maximum)
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.setSpacing(0)

        header = QFrame()
        header.setObjectName("panelHeader")
        header.setFixedHeight(34)
        self._header_layout = QHBoxLayout(header)
        self._header_layout.setContentsMargins(12, 0, 6, 0)
        self._header_layout.setSpacing(8)
        mark = QFrame()
        mark.setObjectName("panelMark")
        mark.setFixedSize(6, 6)
        self._header_layout.addWidget(mark, 0, Qt.AlignVCenter)
        self.setAccessibleName(title)
        self.title_label = QLabel(title.upper())
        self.title_label.setObjectName("panelTitle")
        self.title_label.setFont(theme.font("ui", 11, QFont.Bold, letter_spacing=0.9))
        self._header_layout.addWidget(self.title_label, 0, Qt.AlignVCenter)
        self._header_layout.addStretch(1)
        for action in actions:
            self.add_action(action)
        outer.addWidget(header)

        self.body = QWidget()
        self.body.setObjectName("panelBody")
        self.body_layout = QVBoxLayout(self.body)
        self.body_layout.setContentsMargins(14, 12, 14, 14)
        self.body_layout.setSpacing(10)
        _add(self.body_layout, body)
        outer.addWidget(self.body, 1)

    def add(self, item, stretch: int = 0):
        _add(self.body_layout, item, stretch)
        return item

    def add_action(self, widget: QWidget):
        """Botón o indicador en la franja del título (usar button(..., variant="ghost", size="small"))."""
        self._header_layout.addWidget(widget, 0, Qt.AlignVCenter)
        return widget

    # Los textos con salto de línea (aclaraciones de FormGrid, notas) necesitan más alto cuanto más angosto
    # es el panel. Qt calcula el sizeHint para el ancho preferido y, con la política Maximum, el panel no
    # pasaba de ahí: al achicar la ventana los textos se cortaban y quedaba un hueco debajo. El sizeHint
    # usa el ancho real y se recalcula cuando cambia.
    def sizeHint(self) -> QSize:
        hint = super().sizeHint()
        if self.width() > 0 and self.hasHeightForWidth():
            needed = self.heightForWidth(self.width())
            if needed > 0:
                hint.setHeight(needed)
        return hint

    def resizeEvent(self, event):
        super().resizeEvent(event)
        if event.oldSize().width() != event.size().width():
            self.updateGeometry()


class FormGrid(QGridLayout):
    """Formulario de dos columnas: etiqueta / campo."""

    def __init__(self):
        super().__init__()
        self.setContentsMargins(0, 0, 0, 0)
        self.setHorizontalSpacing(14)
        self.setVerticalSpacing(8)
        self.setColumnStretch(1, 1)
        self._row = 0

    def add_row(self, text_or_widget, field, hint: str | None = None, align_top: bool = False):
        lbl = text_or_widget if isinstance(text_or_widget, QWidget) else field_label(text_or_widget)
        align = (Qt.AlignTop if align_top else Qt.AlignVCenter) | Qt.AlignLeft
        if align_top:
            lbl.setContentsMargins(0, 5, 0, 0)
        self.addWidget(lbl, self._row, 0, align)
        if isinstance(field, QLayout):
            self.addLayout(field, self._row, 1)
        else:
            self.addWidget(field, self._row, 1)
            # La etiqueta nombra al campo para el lector de pantalla
            if isinstance(lbl, QLabel):
                lbl.setBuddy(field)
                if not field.accessibleName():
                    field.setAccessibleName(lbl.text())
        self._row += 1
        if hint:
            self.addWidget(label(hint, "note", wrap=True), self._row, 1)
            self._row += 1
        return field

    def add_full(self, item):
        if isinstance(item, QLayout):
            self.addLayout(item, self._row, 0, 1, 2)
        else:
            self.addWidget(item, self._row, 0, 1, 2)
        self._row += 1
        return item

    def add_spacing(self, height: int = 6):
        self.setRowMinimumHeight(self._row, height)
        self._row += 1


def inline(*items, spacing: int = 12, stretch_end: bool = True) -> QHBoxLayout:
    """Fila de widgets (por ejemplo, varias casillas)."""
    row = QHBoxLayout()
    row.setContentsMargins(0, 0, 0, 0)
    row.setSpacing(spacing)
    for it in items:
        _add(row, it)
    if stretch_end:
        row.addStretch(1)
    return row


def icon_label(text: str, icon_file: str | None, role: str = "fieldLabel") -> QWidget:
    """Etiqueta con ícono de 16 px (por ejemplo, el logo de cada plataforma).

    Sin ícono deja el hueco, para que quede alineada con las demás.
    """
    w = QWidget()
    lay = QHBoxLayout(w)
    lay.setContentsMargins(0, 0, 0, 0)
    lay.setSpacing(7)
    ico = QLabel()
    if icon_file:
        ico.setPixmap(QIcon(icon_file).pixmap(16, 16))
    ico.setFixedSize(16, 16)
    lay.addWidget(ico)
    lay.addWidget(label(text, role))
    lay.addStretch(1)
    return w


def empty_state(text: str) -> QLabel:
    lbl = label(text, "empty", wrap=True)
    lbl.setAlignment(Qt.AlignCenter)
    return lbl


# ---------------------------------------------------------------------------
# Indicadores
# ---------------------------------------------------------------------------

class StatusBadge(QWidget):
    """Luz de estado con texto. state: "ok" | "warn" | "error" | "idle".

    plain=True: sin recuadro y mostrando `label` (barra de estado); el detalle va en el tooltip.
    """

    def __init__(self, text: str = "", state: str = "idle", plain: bool = False, label: str = "", parent=None):
        super().__init__(parent)
        self._state = state
        self._text = text
        self._plain = plain
        self._label = label
        self.setSizePolicy(QSizePolicy.Fixed, QSizePolicy.Fixed)
        theme.changed.connect(self.update)
        self._sync_tooltip()

    def state(self) -> str:
        return self._state

    def set_state(self, state: str, text: str | None = None):
        self._state = state
        if text is not None:
            self._text = text
        self._sync_tooltip()
        self.updateGeometry()
        self.update()

    def _sync_tooltip(self):
        if self._plain:
            self.setToolTip(f"{self._label}: {self._text}" if self._text else self._label)

    def _shown_text(self) -> str:
        return self._label if self._plain else self._text

    def _font(self) -> QFont:
        return theme.font("ui", 12, QFont.Normal if self._plain else QFont.DemiBold)

    def sizeHint(self) -> QSize:
        width = QFontMetrics(self._font()).horizontalAdvance(self._shown_text())
        if self._plain:
            return QSize(width + 17, 20)
        return QSize(width + 32, 22)

    def minimumSizeHint(self) -> QSize:
        return self.sizeHint()

    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, True)
        rect = QRectF(self.rect()).adjusted(0.5, 0.5, -0.5, -0.5)
        if not self._plain:
            p.setPen(QPen(theme.color("line"), 1))
            p.setBrush(theme.state_color(self._state, "bg"))
            p.drawRoundedRect(rect, 2, 2)
        dot = 7.0
        x = 2.0 if self._plain else 10.0
        cy = self.height() / 2
        p.setPen(Qt.NoPen)
        p.setBrush(theme.state_color(self._state, "dot"))
        p.drawEllipse(QRectF(x, cy - dot / 2, dot, dot))
        p.setFont(self._font())
        p.setPen(theme.color("ink_2") if self._plain else theme.state_color(self._state, "ink"))
        p.drawText(QRectF(x + dot + 6, 0, self.width(), self.height()), Qt.AlignVCenter | Qt.AlignLeft,
                   self._shown_text())


class NowPlaying(QFrame):
    """Franja de "en curso": muestra qué se está reproduciendo o leyendo."""

    def __init__(self, idle_caption: str, active_caption: str, idle_text: str, parent=None):
        super().__init__(parent)
        self.setObjectName("nowPlaying")
        self._idle_caption = idle_caption
        self._active_caption = active_caption
        self._idle_text = idle_text
        layout = QVBoxLayout(self)
        layout.setContentsMargins(12, 7, 12, 8)
        layout.setSpacing(1)
        self.caption = QLabel()
        self.caption.setObjectName("nowPlayingCaption")
        self.caption.setFont(theme.font("ui", 11, QFont.Bold, letter_spacing=0.8))
        self.text = QLabel()
        self.text.setObjectName("nowPlayingText")
        self.text.setWordWrap(True)
        layout.addWidget(self.caption)
        layout.addWidget(self.text)
        self.setProperty("active", False)
        self.set_text("")

    def set_text(self, text: str):
        active = bool(text)
        self.caption.setText((self._active_caption if active else self._idle_caption).upper())
        self.text.setText(text or self._idle_text)
        if self.property("active") != active:
            self.setProperty("active", active)
            repolish(self, recursive=True)


# ---------------------------------------------------------------------------
# Navegación y marca
# ---------------------------------------------------------------------------

class SealMark(QWidget):
    """Sello bermellón con la inicial de la app (configure(seal_char=...))."""

    def __init__(self, size: int = 34, parent=None):
        super().__init__(parent)
        self.setFixedSize(size, size)
        theme.changed.connect(self.update)

    def paintEvent(self, _event):
        p = QPainter(self)
        paint_seal(p, QRectF(self.rect()), theme.color("shu"), theme.color("on_shu"))


class NavItem(QAbstractButton):
    """Entrada del índice lateral: número y nombre.

    HEIGHT: alto de cada entrada; una app con pocas secciones puede subirlo (NavItem.HEIGHT = 38)."""

    HEIGHT = 30

    def __init__(self, number: str, text: str, parent=None):
        super().__init__(parent)
        self._number = number
        self.setText(text)
        self.setCheckable(True)
        self.setCursor(Qt.PointingHandCursor)
        self.setFixedHeight(self.HEIGHT)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        theme.changed.connect(self.update)

    def sizeHint(self) -> QSize:
        return QSize(200, self.HEIGHT)

    def keyPressEvent(self, event):
        # Flechas para recorrer el índice, Enter o Espacio para abrir
        if event.key() in (Qt.Key_Down, Qt.Key_Up):
            self.focusNextPrevChild(event.key() == Qt.Key_Down)
        elif event.key() in (Qt.Key_Return, Qt.Key_Enter):
            self.click()
        else:
            super().keyPressEvent(event)

    def focusInEvent(self, event):
        self.update()
        super().focusInEvent(event)

    def focusOutEvent(self, event):
        self.update()
        super().focusOutEvent(event)

    def enterEvent(self, event):
        self.update()
        super().enterEvent(event)

    def leaveEvent(self, event):
        self.update()
        super().leaveEvent(event)

    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.TextAntialiasing, True)
        r = self.rect()
        checked = self.isChecked()
        hover = self.underMouse()
        if checked:
            p.fillRect(r, theme.color("panel"))
            p.fillRect(QRect(0, 0, 3, r.height()), theme.color("shu"))
            p.fillRect(QRect(0, 0, r.width(), 1), theme.color("line"))
            p.fillRect(QRect(0, r.height() - 1, r.width(), 1), theme.color("line"))
        elif hover:
            p.fillRect(r, theme.color("hover"))

        x = 18
        p.setFont(theme.font("display", 12))
        p.setPen(theme.color("shu_text" if checked else "ink_3"))
        p.drawText(QRect(x, 0, 26, r.height()), Qt.AlignVCenter | Qt.AlignLeft, self._number)
        x += 28

        p.setFont(theme.font("ui", 13, QFont.DemiBold if checked else QFont.Normal))
        p.setPen(theme.color("ink" if (checked or hover) else "ink_2"))
        p.drawText(QRect(x, 0, r.width() - x - 8, r.height()), Qt.AlignVCenter | Qt.AlignLeft, self.text())

        # Foco con el teclado: el mismo índigo que el resto de los controles
        if self.hasFocus():
            p.setPen(theme.color("ai"))
            p.drawRect(r.adjusted(4, 1, -2, -2))


class Avatar(QWidget):
    """Foto de perfil cuadrada, como la de una ficha; sin foto muestra la inicial."""

    def __init__(self, size: int = 36, parent=None):
        super().__init__(parent)
        self.setFixedSize(size, size)
        self._pixmap: QPixmap | None = None
        self._initial = "?"
        theme.changed.connect(self.update)

    def set_image(self, pixmap: QPixmap | None):
        self._pixmap = pixmap if pixmap is not None and not pixmap.isNull() else None
        self.update()

    def set_initial(self, text: str):
        self._initial = (text or "?")[:1].upper()
        self.update()

    def paintEvent(self, _event):
        p = QPainter(self)
        p.setRenderHint(QPainter.SmoothPixmapTransform, True)
        inner = self.rect().adjusted(1, 1, -1, -1)
        if self._pixmap is not None:
            dpr = self.devicePixelRatioF()
            target = QSize(int(inner.width() * dpr), int(inner.height() * dpr))
            scaled = self._pixmap.scaled(target, Qt.KeepAspectRatioByExpanding, Qt.SmoothTransformation)
            sx = (scaled.width() - target.width()) // 2
            sy = (scaled.height() - target.height()) // 2
            p.drawPixmap(inner, scaled, QRect(sx, sy, target.width(), target.height()))
        else:
            p.fillRect(inner, theme.color("hover"))
            p.setFont(theme.font("display", int(self.height() * 0.48)))
            p.setPen(theme.color("ink_2"))
            p.drawText(inner, Qt.AlignCenter, self._initial)
        p.setPen(QPen(theme.color("line_strong"), 1))
        p.setBrush(Qt.NoBrush)
        p.drawRect(self.rect().adjusted(0, 0, -1, -1))


class ToolCard(QFrame):
    """Tarjeta de acceso a una herramienta (página de inicio)."""

    clicked = Signal()

    def __init__(self, number: str, title: str, description: str,
                 badge: QWidget | None = None, parent=None):
        super().__init__(parent)
        self.setObjectName("toolCard")
        self.setAttribute(Qt.WA_Hover, True)
        self.setCursor(Qt.PointingHandCursor)
        # Con teclado también: Tab llega a la tarjeta y Enter o Espacio la abren (antes solo el mouse)
        self.setFocusPolicy(Qt.TabFocus)
        self.setAccessibleName(title)
        self.setAccessibleDescription(description)
        self.setSizePolicy(QSizePolicy.Preferred, QSizePolicy.Preferred)
        layout = QVBoxLayout(self)
        layout.setContentsMargins(16, 13, 16, 14)
        layout.setSpacing(0)
        top = QHBoxLayout()
        num = QLabel(number)
        num.setObjectName("cardNumber")
        top.addWidget(num, 0, Qt.AlignVCenter)
        top.addStretch(1)
        if badge is not None:
            top.addWidget(badge, 0, Qt.AlignVCenter)
        layout.addLayout(top)
        layout.addSpacing(6)
        t = QLabel(title)
        t.setObjectName("cardTitle")
        layout.addWidget(t)
        layout.addSpacing(8)
        d = QLabel(description)
        d.setObjectName("cardDesc")
        d.setWordWrap(True)
        layout.addWidget(d)
        layout.addStretch(1)
        layout.addSpacing(10)
        link = QLabel("Abrir  →")
        link.setObjectName("cardLink")
        layout.addWidget(link)

    def mouseReleaseEvent(self, event):
        if event.button() == Qt.LeftButton and self.rect().contains(event.position().toPoint()):
            self.clicked.emit()
        super().mouseReleaseEvent(event)

    def keyPressEvent(self, event):
        if event.key() in (Qt.Key_Return, Qt.Key_Enter, Qt.Key_Space):
            self.clicked.emit()
            return
        super().keyPressEvent(event)


# ---------------------------------------------------------------------------
# Documentación (ayuda e información)
# ---------------------------------------------------------------------------

_CODE_RE = re.compile(r"`([^`]+)`")
_BOLD_RE = re.compile(r"\*\*(.+?)\*\*")
_ITALIC_RE = re.compile(r"(?<![*\w])\*(?!\*)(.+?)(?<!\*)\*(?![*\w])")


def render_markup(text: str) -> str:
    """Mini-markdown a HTML de Qt: `código`, **negrita**, *cursiva* y saltos de línea."""
    t = theme.tokens
    codes: list[str] = []

    def keep_code(m):
        codes.append(m.group(1))
        return f"\x00{len(codes) - 1}\x00"

    out = _CODE_RE.sub(keep_code, html.escape(text, quote=False))
    out = _BOLD_RE.sub(r"<b>\1</b>", out)
    out = _ITALIC_RE.sub(r"<i>\1</i>", out)
    mono = theme.family("mono")
    out = re.sub(
        "\x00(\\d+)\x00",
        lambda m: (f'<span style="font-family:\'{mono}\'; background-color:{t["code_bg"]};">'
                   f'&nbsp;{codes[int(m.group(1))]}&nbsp;</span>'),
        out,
    )
    return '<p style="line-height:140%; margin:0;">' + out.replace("\n", "<br>") + "</p>"


class DocText(QLabel):
    """Párrafo con mini-markdown que se re-renderiza al cambiar el tema."""

    def __init__(self, markup: str, role: str | None = None, parent=None):
        super().__init__(parent)
        self._markup = markup
        self.setTextFormat(Qt.RichText)
        self.setWordWrap(True)
        self.setTextInteractionFlags(Qt.TextSelectableByMouse)
        if role:
            self.setProperty("role", role)
        self._render()
        theme.changed.connect(self._render)

    def _render(self, *_):
        self.setText(render_markup(self._markup))


class DocSheet(QFrame):
    """Hoja de manual: títulos con marca, pasos numerados ①②③, viñetas y notas ※."""

    def __init__(self, max_width: int = 860, parent=None):
        super().__init__(parent)
        self.setObjectName("docSheet")
        self.setMaximumWidth(max_width)
        self.setSizePolicy(QSizePolicy.Preferred, QSizePolicy.Maximum)
        self._layout = QVBoxLayout(self)
        self._layout.setContentsMargins(30, 24, 30, 28)
        self._layout.setSpacing(8)

    def heading(self, text: str):
        if self._layout.count():
            self._layout.addSpacing(14)
        row = QHBoxLayout()
        row.setSpacing(9)
        mark = QFrame()
        mark.setObjectName("panelMark")
        mark.setFixedSize(7, 7)
        row.addWidget(mark, 0, Qt.AlignVCenter)
        h = QLabel(text)
        h.setObjectName("docHeading")
        row.addWidget(h, 0, Qt.AlignVCenter)
        row.addStretch(1)
        self._layout.addLayout(row)
        self._layout.addSpacing(2)

    def paragraph(self, markup: str):
        self._layout.addWidget(DocText(markup))

    def steps(self, items: Sequence[str]):
        grid = QGridLayout()
        grid.setHorizontalSpacing(10)
        grid.setVerticalSpacing(7)
        grid.setColumnStretch(1, 1)
        for i, item in enumerate(items):
            num = QLabel(CIRCLED[i] if i < len(CIRCLED) else f"{i + 1}.")
            num.setObjectName("docStepNum")
            grid.addWidget(num, i, 0, Qt.AlignTop)
            grid.addWidget(DocText(item), i, 1)
        self._layout.addLayout(grid)

    def bullets(self, items: Sequence[str]):
        grid = QGridLayout()
        grid.setHorizontalSpacing(10)
        grid.setVerticalSpacing(6)
        grid.setColumnStretch(1, 1)
        for i, item in enumerate(items):
            dot = QLabel("■")
            dot.setObjectName("docBullet")
            dot.setFont(theme.font("ui", 7))
            dot.setContentsMargins(0, 6, 0, 0)
            grid.addWidget(dot, i, 0, Qt.AlignTop)
            grid.addWidget(DocText(item), i, 1)
        self._layout.addLayout(grid)

    def note(self, markup: str):
        self._layout.addSpacing(4)
        self._layout.addWidget(DocText(f"※ {markup}", role="note"))


def dialog_header(title: str) -> QWidget:
    """Título de diálogo con filete."""
    w = QWidget()
    lay = QVBoxLayout(w)
    lay.setContentsMargins(0, 0, 0, 4)
    lay.setSpacing(1)
    t = QLabel(title)
    t.setObjectName("dialogTitle")
    lay.addWidget(t)
    lay.addSpacing(8)
    lay.addWidget(hrule())
    return w
