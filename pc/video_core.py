"""Motor de video de Mic Relay (sin interfaz): recibe la cámara del teléfono y la reparte.

Protocolo "CAM2" (TCP): "CAM2" + codec(u8: 0 = JPEG, 1 = H.264) y luego, por paquete, ">IHB" =
longitud, grados de rotación (horarios, para verla derecha) y flags (bit0 = frontal,
bit1 = cuadro clave, bit2 = configuración SPS/PPS) seguidos de los datos.
También acepta "CAM1" (versión vieja: solo JPEG).

Tubería: un hilo lee y decodifica (H.264 hay que decodificar todos los cuadros), y otro hilo
convierte/gira/encaja SOLO el último cuadro disponible: si la PC se atrasa, los viejos se descartan.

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

import av
import numpy as np
from PySide6.QtCore import QBuffer, QByteArray, QIODevice, Qt
from PySide6.QtGui import QColor, QFont, QImage, QPainter

import auth
from mic_core import AUTH_FAIL, DEAD_PEER_TIMEOUT_S, Emit, _read_exact

MAGIC_V1 = b"CAM1"
MAGIC_V2 = b"CAM2"
CODEC_JPEG, CODEC_H264 = 0, 1
FLAG_FRONT, FLAG_KEY, FLAG_CONFIG = 1, 2, 4
FRAME_HEADER = struct.Struct(">IHB")
MAX_FRAME_BYTES = 16 * 1024 * 1024
DEFAULT_CAM_PORT = 5006
DEFAULT_HTTP_PORT = 5007
OUT_FPS = 30
CODEC_NAMES = {CODEC_JPEG: "JPEG", CODEC_H264: "H.264"}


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


class _Slot:
    """Casilla de "último cuadro": poner reemplaza lo que hubiera sin procesar."""

    def __init__(self) -> None:
        self._cond = threading.Condition()
        self._item = None

    def put(self, item) -> None:
        with self._cond:
            self._item = item
            self._cond.notify()

    def take(self, timeout: float):
        with self._cond:
            if self._item is None:
                self._cond.wait(timeout)
            item, self._item = self._item, None
            return item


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
        self.mbps = 0.0
        self.codec_name = ""
        self.frame_id = 0
        self._arr: np.ndarray | None = None     # último cuadro listo, (alto, ancho, 3) RGB
        self._qimg: QImage | None = None
        self._qimg_id = -1
        self._qimg_lock = threading.Lock()
        self._frame_lock = threading.Lock()
        self._idle = self._make_idle_frame()
        self._idle_arr = self._to_array(self._idle)
        self._server: socket.socket | None = None
        self._accept_thread: threading.Thread | None = None
        self._session: _VideoSession | None = None
        self._stop = threading.Event()
        self._session_lock = threading.Lock()
        self._times: list[float] = []
        self._bytes = 0
        self._bytes_t0 = time.monotonic()
        self._jpeg_ctx = None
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
            arr, fid = self._arr, self.frame_id
        if arr is None:
            return None
        # La vista previa y el enlace MJPEG lo piden desde hilos distintos: imagen e id se cambian juntos
        with self._qimg_lock:
            if self._qimg_id != fid or self._qimg is None:
                h, w = arr.shape[:2]
                self._qimg = QImage(arr.data, w, h, w * 3, QImage.Format_RGB888).copy()
                self._qimg_id = fid
            return self._qimg

    def latest_array(self) -> np.ndarray | None:
        with self._frame_lock:
            return self._arr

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
                    arr = self.latest_array()
                    if arr is None or arr.shape[:2] != (h, w):
                        arr = self._idle_arr if self._idle_arr.shape[:2] == (h, w) else np.zeros((h, w, 3), np.uint8)
                    cam.send(arr)
                    cam.sleep_until_next_frame()
        except Exception as exc:  # noqa: BLE001 - pyvirtualcam lanza RuntimeError y otros
            self._emit("vcam", running=False, error=str(exc))
            self._log("error", f"Cámara virtual: {exc}")
        finally:
            self.vcam_running = False
            self._vcam_thread = None
            self._emit("vcam", running=False, error="")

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
                            time.sleep(0.005)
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
        self._idle_arr = self._to_array(self._idle)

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

    @staticmethod
    def _to_array(img: QImage) -> np.ndarray:
        img = img.convertToFormat(QImage.Format_RGB888)
        w, h, bpl = img.width(), img.height(), img.bytesPerLine()
        raw = np.frombuffer(img.constBits(), dtype=np.uint8, count=bpl * h)
        return np.ascontiguousarray(raw.reshape(h, bpl)[:, : w * 3].reshape(h, w, 3))

    def _clear_frame(self) -> None:
        with self._frame_lock:
            self._arr = None
            self.frame_id += 1
        self.fps = 0.0
        self.mbps = 0.0
        self.source_size = (0, 0)

    def _render(self, frame: "av.VideoFrame", rotation: int) -> None:
        """Convierte un cuadro decodificado a RGB del tamaño de salida: escala (swscale), gira y encaja."""
        w, h = frame.width, frame.height
        self.source_size = (w, h)
        angle = (rotation + self.rotation) % 360
        turned = angle in (90, 270)
        dw, dh = (h, w) if turned else (w, h)
        ow, oh = self.out_size
        scale = min(ow / dw, oh / dh)
        tw, th = max(2, int(dw * scale) // 2 * 2), max(2, int(dh * scale) // 2 * 2)
        rw, rh = (th, tw) if turned else (tw, th)  # tamaño antes de girar
        rgb = frame.reformat(width=rw, height=rh, format="rgb24", interpolation="FAST_BILINEAR").to_ndarray()
        if angle:
            rgb = np.rot90(rgb, k=(4 - angle // 90) % 4)
        if self.mirror:
            rgb = rgb[:, ::-1]
        if (tw, th) == (ow, oh):
            canvas = np.ascontiguousarray(rgb)
        else:
            canvas = np.zeros((oh, ow, 3), dtype=np.uint8)
            y0, x0 = (oh - th) // 2, (ow - tw) // 2
            canvas[y0:y0 + th, x0:x0 + tw] = rgb
        with self._frame_lock:
            self._arr = canvas
            self.frame_id += 1
        now = time.monotonic()
        self._times = [t for t in self._times if now - t < 1.0] + [now]
        self.fps = float(len(self._times))
        if now - self._bytes_t0 >= 1.0:
            self.mbps = self._bytes * 8 / 1e6 / (now - self._bytes_t0)
            self._bytes, self._bytes_t0 = 0, now

    def _decode_jpeg(self, jpeg: bytes):
        if self._jpeg_ctx is None:
            self._jpeg_ctx = av.CodecContext.create("mjpeg", "r")
        frames = self._jpeg_ctx.decode(av.Packet(jpeg))
        return frames[-1] if frames else None

    def process(self, jpeg: bytes, rotation: int) -> bool:
        """Procesa un JPEG de forma síncrona (pruebas y compatibilidad)."""
        try:
            frame = self._decode_jpeg(jpeg)
        except av.error.FFmpegError:
            return False
        if frame is None:
            return False
        self._render(frame, rotation)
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
            auth.accept_async(conn, addr, "cam", self._start_session, self._auth_failed)

    def drop_sessions(self) -> None:
        """Corta la sesión del teléfono (al cambiar la clave): tiene que volver a emparejarse."""
        with self._session_lock:
            session, self._session = self._session, None
        if session is not None:
            session.close()

    def _start_session(self, conn: socket.socket, addr) -> None:
        with self._session_lock:
            if self._stop.is_set():
                conn.close()
                return
            previous = self._session
            if previous is not None:
                previous.close()
                previous.join(timeout=2)
            self._session = _VideoSession(self, conn, addr)
            self._session.start()

    def _auth_failed(self, peer: str) -> None:
        self._log("warn", f"{peer}: {AUTH_FAIL}")


class _VideoSession(threading.Thread):
    def __init__(self, engine: VideoEngine, conn: socket.socket, addr) -> None:
        super().__init__(daemon=True)
        self.engine, self.conn, self.addr = engine, conn, addr
        self._done = threading.Event()
        self._slot = _Slot()

    def close(self) -> None:
        self._done.set()
        try:
            self.conn.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.conn.close()

    def _worker(self) -> None:
        """Procesa solo el último cuadro disponible."""
        eng = self.engine
        while not self._done.is_set():
            item = self._slot.take(0.2)
            if item is None:
                continue
            kind, data, rotation = item
            try:
                frame = data if kind == "frame" else eng._decode_jpeg(data)
                if frame is not None:
                    eng._render(frame, rotation)
            except (av.error.FFmpegError, ValueError):
                continue

    def run(self) -> None:
        eng, peer = self.engine, self.addr[0]
        connected = False
        try:
            self.conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.conn.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
            self.conn.settimeout(DEAD_PEER_TIMEOUT_S)
            magic = _read_exact(self.conn, 4)
            if magic == MAGIC_V1:
                codec = CODEC_JPEG
            elif magic == MAGIC_V2:
                codec = _read_exact(self.conn, 1)[0]
            else:
                eng._log("warn", f"{peer}: cabecera de cámara no válida, descartado")
                return
            if codec not in CODEC_NAMES:
                eng._log("warn", f"{peer}: códec de video desconocido ({codec})")
                return
            connected = True
            eng.codec_name = CODEC_NAMES[codec]
            eng._set_state("connected", peer)
            eng._log("ok", f"{peer} conectado (cámara, {eng.codec_name})")
            threading.Thread(target=self._worker, daemon=True).start()
            self._read_loop(codec)
        except (ConnectionError, OSError, socket.timeout) as exc:
            if not eng._stop.is_set():
                eng._log("warn", f"{peer} desconectado de la cámara ({exc.__class__.__name__})")
        finally:
            self.close()
            if connected and eng._session is self and not eng._stop.is_set():
                eng._clear_frame()
                eng._set_state("listening", "")

    def _read_loop(self, codec: int) -> None:
        eng = self.engine
        decoder = av.CodecContext.create("h264", "r") if codec == CODEC_H264 else None
        config = b""
        have_key = False
        while True:
            length, rotation, flags = FRAME_HEADER.unpack(_read_exact(self.conn, FRAME_HEADER.size))
            if not 0 < length <= MAX_FRAME_BYTES:
                raise ConnectionError("paquete inválido")
            payload = _read_exact(self.conn, length)
            eng._bytes += length + FRAME_HEADER.size
            if decoder is None:
                self._slot.put(("jpeg", payload, rotation))
                continue
            if flags & FLAG_CONFIG:
                config = payload
                continue
            if flags & FLAG_KEY:
                have_key = True
                payload = config + payload
            elif not have_key:
                continue  # sin cuadro clave previo no se puede decodificar
            try:
                frames = decoder.decode(av.Packet(payload))
            except av.error.FFmpegError:
                have_key = False  # esperar al próximo cuadro clave
                continue
            if frames:
                self._slot.put(("frame", frames[-1], rotation))
