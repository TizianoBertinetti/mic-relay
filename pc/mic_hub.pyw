"""Mic Relay: recibe el micrófono del celular y lo manda a la PC. Doble clic para abrir.

    mic_hub.pyw               abre la ventana (si ya está abierta, la trae al frente)
    mic_hub.pyw --minimized   arranca en la bandeja del sistema (lo usa "Iniciar con Windows")
"""

from __future__ import annotations

import ctypes
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from PySide6.QtNetwork import QLocalServer, QLocalSocket  # noqa: E402
from PySide6.QtWidgets import QApplication  # noqa: E402

SERVER_NAME = "micrelay.hub"


def already_running() -> bool:
    """Si hay otra ventana abierta, le pide que se muestre."""
    sock = QLocalSocket()
    sock.connectToServer(SERVER_NAME)
    if not sock.waitForConnected(300):
        return False
    sock.write(b"show")
    sock.waitForBytesWritten(300)
    sock.disconnectFromServer()
    return True


def main() -> int:
    try:
        # Ícono propio en la barra de tareas (si no, Windows muestra el de Python)
        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("micrelay.hub")
    except (AttributeError, OSError):
        pass

    app = QApplication(sys.argv)
    app.setApplicationName("Mic Relay")
    app.setQuitOnLastWindowClosed(False)  # la bandeja mantiene viva la app
    if already_running():
        return 0

    from settings import Settings
    from ui.main_window import MainWindow
    from ui.ui_theme import theme

    settings = Settings.load()
    theme.apply(settings.theme)
    win = MainWindow(settings)

    server = QLocalServer()
    QLocalServer.removeServer(SERVER_NAME)
    server.listen(SERVER_NAME)

    def bring_to_front():
        conn = server.nextPendingConnection()
        if conn is not None:
            conn.disconnectFromServer()
        win.show_window()

    server.newConnection.connect(bring_to_front)

    if not ("--minimized" in sys.argv and win.tray is not None):
        win.show()
    return app.exec()


if __name__ == "__main__":
    sys.exit(main())
