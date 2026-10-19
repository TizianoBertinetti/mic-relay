"""Motor de video de Mic Relay (sin interfaz): recibe la cámara del teléfono y la reparte.

Protocolo (TCP): "CAM1" y luego, por fotograma: ">IHB" = longitud del JPEG, grados de rotación
(horario, para verla derecha), flags (bit0 = cámara frontal) y los bytes del JPEG.

Salidas:
- Vista previa: la interfaz pide `latest()`.
- Cámara virtual: pyvirtualcam sobre "OBS Virtual Camera" (si está instalada).
- Enlace MJPEG local (http://127.0.0.1:PUERTO/) para una fuente Navegador de OBS.
"""

from __future__ import annotations

import socket
import struct
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import numpy as np
from PySide6.QtCore import QBuffer, QByteArray, QIODevice, Qt
from PySide6.QtGui import QColor, QFont, QImage, QPainter, QTransform

from mic_core import DEAD_PEER_TIMEOUT_S, Emit, _read_exact

CAM_MAGIC = b"CAM1"
FRAME_HEADER = struct.Struct(">IHB")
MAX_FRAME_BYTES = 8 * 1024 * 1024
DEFAULT_CAM_PORT = 5006
DEFAULT_HTTP_PORT = 5007
OUT_FPS = 30


def vcam_available() -> tuple[bool, str]:
    """¿Se puede usar la cámara virtual? (pyvirtualcam + OBS Virtual Camera)."""
    try:
        import pyvirtualcam  # noqa: F401
    except ImportError:
        return False, "Falta pyvirtualcam (pip install pyvirtualcam)"
    if sys.platform == "win32":
        import winreg
        try:  # filtro DirectShow de OBS Virtual Camera
            winreg.CloseKey(winreg.OpenKey(winreg.HKEY_CLASSES_ROOT, r"CLSID\{A3FCE0F5-3493-419F-958A-ABA1250EC20B}"))
        except OSError:
            return False, "OBS Virtual Camera no está instalada (instalá OBS Studio)"
    return True, "Disponible"


class VideoEngine:
    """Servidor TCP de video + salidas. Los ajustes se pueden cambiar en vivo."""

    def __init__(self, emit: Emit) -> None:
        self._emit = emit
        self.rotation = 0          # giro extra, en grados (0/90/180/270)
        self.mirror = False
        self.out_size = (1280, 720)
        self.out_fps = OUT_FPS
        self.state = "stopped"     # stopped | listening | connected
        self.source_size = (0, 0)
        self.fps = 0.0
        self.frame_id = 0
        self._frame: QImage | None = None
        self._frame_lock = threading.Lock()
        self._idle = self._make_idle_frame()
        self._server: socket.socket | None = None
        self._accept_thread: threading.Thread | None = None
        self._session: _VideoSession | None = None
        self._stop = threading.Event()
        self._times: list[float] = []
        # salidas
        self._vcam_thread: threading.Thread | None = None
        self._vcam_stop = threading.Event()
        self.vcam_running = False
        self._http: ThreadingHTTPServer | None = None
        self._http_stop = threading.Event()
        self.http_port = DEFAULT_HTTP_PORT

    # --- Control ---
    def start(self, port: int) -> None:
        if self._server is not None:
            return
        server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            if sys.platform != "win32":
                server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            server.bind(("0.0.0.0", port))
            server.listen(1)
            server.settimeout(0.5)
        except OSError:
            server.close()
            raise
        self._server = server
        self._stop.clear()
        self._accept_thread = threading.Thread(target=self._accept_loop, args=(server,), daemon=True)
        self._accept_thread.start()
        self._set_state("listening", f"puerto {port}")
        self._log("ok", f"Escuchando la cámara en el puerto {port}")

    def stop(self) -> None:
        if self._server is None:
            return
        self._stop.set()
        session, self._session = self._session, None
        if session is not None:
            session.close()
        server, self._server = self._server, None
        server.close()
        if self._accept_thread is not None:
            self._accept_thread.join(timeout=2)
        self._accept_thread = None
        self._clear_frame()
        self._set_state("stopped", "")
        self._log("idle", "Receptor de cámara detenido")

    def latest(self) -> QImage | None:
        """Último fotograma ya enderezado y encajado en `out_size` (None si no hay señal)."""
        with self._frame_lock:
            return self._frame

    # --- Cámara virtual ---
    def set_vcam(self, enabled: bool) -> None:
        if enabled and self._vcam_thread is None:
            ok, reason = vcam_available()
            if not ok:
                self._emit("vcam", running=False, error=reason)
                return
            self._vcam_stop.clear()
            self._vcam_thread = threading.Thread(target=self._vcam_loop, daemon=True)
            self._vcam_thread.start()
        elif not enabled and self._vcam_thread is not None:
            self._vcam_stop.set()
            self._vcam_thread.join(timeout=3)
            self._vcam_thread = None

    def _vcam_loop(self) -> None:
        import pyvirtualcam
        w, h = self.out_size
        try:
            with pyvirtualcam.Camera(width=w, height=h, fps=self.out_fps, fmt=pyvirtualcam.PixelFormat.RGB) as cam:
                self.vcam_running = True
                self._emit("vcam", running=True, error="")
                self._log("ok", f"Cámara virtual activa: {cam.device}")
                while not self._vcam_stop.is_set():
                    cam.send(self._rgb_array(self.latest() or self._idle))
                    cam.sleep_until_next_frame()
        except Exception as exc:  # noqa: BLE001 - pyvirtualcam lanza RuntimeError y otros
            self._emit("vcam", running=False, error=str(exc))
            self._log("error", f"Cámara virtual: {exc}")
        finally:
            self.vcam_running = False
            self._vcam_thread = None
            self._emit("vcam", running=False, error="")

    def _rgb_array(self, img: QImage) -> np.ndarray:
        if img.format() != QImage.Format_RGB888 or img.width() != self.out_size[0] or img.height() != self.out_size[1]:
            img = self._fit(img)
        ptr = img.constBits()
        raw = np.frombuffer(ptr, dtype=np.uint8, count=img.bytesPerLine() * img.height())
        return raw.reshape(img.height(), img.bytesPerLine())[:, : img.width() * 3].reshape(img.height(), img.width(), 3)

    # --- Enlace MJPEG para OBS ---
    def set_http(self, enabled: bool, port: int | None = None) -> None:
        if port is not None:
            self.http_port = port
        if self._http is not None:
            self._http_stop.set()  # corta los streams abiertos
            self._http.shutdown()
            self._http.server_close()
            self._http = None
        if not enabled:
            return
        self._http_stop.clear()
        engine = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_args):  # sin ruido en consola
                pass

            def do_GET(self):  # noqa: N802
                if self.path.startswith("/video"):
                    self._stream()
                else:
                    page = (b"<!doctype html><meta charset=utf-8><style>html,body{margin:0;height:100%;background:#000}"
                            b"img{width:100%;height:100%;object-fit:contain}</style><img src=/video>")
                    self.send_response(200)
                    self.send_header("Content-Type", "text/html; charset=utf-8")
                    self.send_header("Content-Length", str(len(page)))
                    self.end_headers()
                    self.wfile.write(page)

            def _stream(self):
                self.send_response(200)
                self.send_header("Content-Type", "multipart/x-mixed-replace; boundary=frame")
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                last = -1
                try:
                    while not engine._http_stop.is_set():
                        if engine.frame_id == last and engine.latest() is not None:
                            time.sleep(0.01)
                            continue
                        last = engine.frame_id
                        jpeg = engine._encode_jpeg(engine.latest() or engine._idle)
                        self.wfile.write(b"--frame\r\nContent-Type: image/jpeg\r\nContent-Length: %d\r\n\r\n" % len(jpeg))
                        self.wfile.write(jpeg + b"\r\n")
                        time.sleep(1 / engine.out_fps)
                except (BrokenPipeError, ConnectionError, OSError):
                    pass

        try:
            self._http = ThreadingHTTPServer(("127.0.0.1", self.http_port), Handler)
        except OSError as exc:
            self._log("error", f"Enlace para OBS: no se pudo usar el puerto {self.http_port} ({exc})")
            self._http = None
            return
        self._http.daemon_threads = True
        self._http.block_on_close = False
        threading.Thread(target=self._http.serve_forever, daemon=True).start()
        self._log("ok", f"Enlace para OBS: http://127.0.0.1:{self.http_port}/")

    @staticmethod
    def _encode_jpeg(img: QImage) -> bytes:
        data = QByteArray()
        buf = QBuffer(data)
        buf.open(QIODevice.WriteOnly)
        img.save(buf, "JPEG", 82)
        return bytes(data)

    # --- Imagen ---
    def set_out_height(self, height: int) -> None:
        """Tamaño de salida 16:9 (cámara virtual, vista previa y enlace). Se aplica a los próximos fotogramas."""
        self.out_size = (height * 16 // 9, height)
        self._idle = self._make_idle_frame()

    def _make_idle_frame(self) -> QImage:
        w, h = self.out_size
        img = QImage(w, h, QImage.Format_RGB888)
        img.fill(QColor("#14130F"))
        p = QPainter(img)
        p.setPen(QColor("#8F8779"))
        font = QFont()
        font.setPixelSize(max(18, h // 18))
        p.setFont(font)
        p.drawText(img.rect(), Qt.AlignCenter, "Sin señal del teléfono")
        p.end()
        return img

    def _clear_frame(self) -> None:
        with self._frame_lock:
            self._frame = None
            self.frame_id += 1
        self.fps = 0.0
        self.source_size = (0, 0)

    def _fit(self, img: QImage) -> QImage:
        """Encaja la imagen en out_size con barras negras (sin deformar)."""
        w, h = self.out_size
        out = QImage(w, h, QImage.Format_RGB888)
        out.fill(QColor("black"))
        scaled = img.scaled(w, h, Qt.KeepAspectRatio, Qt.SmoothTransformation)
        p = QPainter(out)
        p.drawImage((w - scaled.width()) // 2, (h - scaled.height()) // 2, scaled)
        p.end()
        return out

    def process(self, jpeg: bytes, rotation: int) -> bool:
        img = QImage.fromData(jpeg, "JPEG")
        if img.isNull():
            return False
        self.source_size = (img.width(), img.height())
        angle = (rotation + self.rotation) % 360
        if angle:
            img = img.transformed(QTransform().rotate(angle), Qt.SmoothTransformation)
        if self.mirror:
            img = img.flipped(Qt.Horizontal) if hasattr(img, "flipped") else img.mirrored(True, False)
        frame = self._fit(img.convertToFormat(QImage.Format_RGB888))
        with self._frame_lock:
            self._frame = frame
            self.frame_id += 1
        now = time.monotonic()
        self._times = [t for t in self._times if now - t < 1.0] + [now]
        self.fps = float(len(self._times))
        return True

    # --- Internos ---
    def _log(self, level: str, text: str) -> None:
        self._emit("log", level=level, text=text)

    def _set_state(self, state: str, detail: str) -> None:
        self.state = state
        self._emit("state", state=state, detail=detail)

    def _accept_loop(self, server: socket.socket) -> None:
        while not self._stop.is_set():
            try:
                conn, addr = server.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            previous = self._session
            if previous is not None:
                previous.close()
                previous.join(timeout=2)
            self._session = _VideoSession(self, conn, addr)
            self._session.start()


class _VideoSession(threading.Thread):
    def __init__(self, engine: VideoEngine, conn: socket.socket, addr) -> None:
        super().__init__(daemon=True)
        self.engine, self.conn, self.addr = engine, conn, addr

    def close(self) -> None:
        try:
            self.conn.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.conn.close()

    def run(self) -> None:
        eng, peer = self.engine, self.addr[0]
        connected = False
        try:
            self.conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.conn.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
            self.conn.settimeout(DEAD_PEER_TIMEOUT_S)
            if _read_exact(self.conn, 4) != CAM_MAGIC:
                eng._log("warn", f"{peer}: cabecera de cámara no válida, descartado")
                return
            connected = True
            eng._set_state("connected", peer)
            eng._log("ok", f"{peer} conectado (cámara)")
            while True:
                length, rotation, _flags = FRAME_HEADER.unpack(_read_exact(self.conn, FRAME_HEADER.size))
                if not 0 < length <= MAX_FRAME_BYTES:
                    raise ConnectionError("fotograma inválido")
                eng.process(_read_exact(self.conn, length), rotation)
        except (ConnectionError, OSError, socket.timeout) as exc:
            if not eng._stop.is_set():
                eng._log("warn", f"{peer} desconectado de la cámara ({exc.__class__.__name__})")
        finally:
            self.close()
            if connected and eng._session is self and not eng._stop.is_set():
                eng._clear_frame()
                eng._set_state("listening", "")
