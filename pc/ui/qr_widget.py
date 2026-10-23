"""Código QR de emparejamiento (siempre negro sobre blanco, sin importar el tema)."""

from __future__ import annotations

from urllib.parse import urlencode

import segno
from PySide6.QtCore import QRectF, Qt
from PySide6.QtGui import QColor, QPainter
from PySide6.QtWidgets import QSizePolicy, QWidget


def pairing_uri(host: str, name: str, mic: int, cam: int, spk: int, ctl: int, key: str) -> str:
    """micrelay://pair?host=...&key=...: lo entiende la app (escáner interno o la cámara del teléfono).

    Lleva la clave de emparejamiento: el QR es lo único que hay que mantener a la vista solo de uno.
    """
    return "micrelay://pair?" + urlencode({"host": host, "name": name, "mic": mic, "cam": cam, "spk": spk,
                                           "ctl": ctl, "key": key})


class QrWidget(QWidget):
    def __init__(self, size: int = 190, parent=None):
        super().__init__(parent)
        self.setFixedSize(size, size)
        self.setSizePolicy(QSizePolicy.Fixed, QSizePolicy.Fixed)
        self._matrix: tuple = ()

    def set_text(self, text: str):
        self._matrix = segno.make(text, error="m").matrix if text else ()
        self.update()

    def paintEvent(self, _event):
        p = QPainter(self)
        p.fillRect(self.rect(), QColor("white"))
        n = len(self._matrix)
        if not n:
            return
        quiet_modules = 4
        cell = min(self.width(), self.height()) / (n + 2 * quiet_modules)
        offset_x = (self.width() - n * cell) / 2
        offset_y = (self.height() - n * cell) / 2
        p.setPen(Qt.NoPen)
        p.setBrush(QColor("black"))
        for y, row in enumerate(self._matrix):
            for x, bit in enumerate(row):
                if bit:
                    p.drawRect(QRectF(offset_x + x * cell, offset_y + y * cell, cell + 0.6, cell + 0.6))
