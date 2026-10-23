"""Motor del "teléfono como parlante" de Mic Relay (sin interfaz).

Captura el audio que suena en una salida de la PC (loopback de WASAPI) y se lo manda al teléfono por
TCP. El teléfono se conecta (igual que con el micrófono y la cámara) y recibe:

    "SPK1" + rate(u32 BE) + canales(u8) + bits(u8 = 16)   y luego PCM 16-bit LE entrelazado, sin fin.

Si la PC no está reproduciendo nada, WASAPI no entrega muestras: se mandan bloques de silencio para
que el teléfono no se quede sin datos y para detectar cuando se corta la conexión.
"""

from __future__ import annotations

import queue
import socket
import struct
import sys
import threading
import time

import numpy as np

import auth
from mic_core import AUTH_FAIL, Emit

try:
    import pyaudiowpatch as pyaudio
except ImportError:  # sin la librería no hay parlante, pero el resto de la app anda
    pyaudio = None

MAGIC = b"SPK1"
DEFAULT_SPK_PORT = 5008
CHUNK_MS = 20


def available() -> tuple[bool, str]:
    if sys.platform != "win32":
        return False, "Solo disponible en Windows"
    if pyaudio is None:
        return False, "Falta PyAudioWPatch (pip install PyAudioWPatch)"
    return True, "Disponible"


def list_sources() -> tuple[list[str], str]:
    """Nombres de las salidas capturables (loopback) y el nombre de la salida por defecto de Windows."""
    if pyaudio is None:
        return [], ""
    p = pyaudio.PyAudio()
    try:
        names = [d["name"].removesuffix(" [Loopback]") for d in p.get_loopback_device_info_generator()]
        try:
            api = p.get_host_api_info_by_type(pyaudio.paWASAPI)
            default = p.get_device_info_by_index(api["defaultOutputDevice"])["name"]
        except (OSError, KeyError):
            default = ""
        return names, default
    finally:
        p.terminate()


class SpeakerEngine:
    def __init__(self, emit: Emit) -> None:
        self._emit = emit
        self.state = "stopped"      # stopped | listening | connected
        self.source = ""            # nombre de la salida a capturar; "" = la de Windows por defecto
        self.kbps = 0.0
        self.format_text = ""
        self._server: socket.socket | None = None
        self._accept_thread: threading.Thread | None = None
        self._session: _Session | None = None
        self._stop = threading.Event()
        self._session_lock = threading.Lock()
        self._peak = 0.0
        self._peak_lock = threading.Lock()
        self._bytes = 0
        self._bytes_t0 = time.monotonic()

    def start(self, port: int) -> None:
        if self._server is not None:
            return
        ok, reason = available()
        if not ok:
            raise OSError(reason)
        server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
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
        self._log("ok", f"Parlante: esperando al teléfono en el puerto {port}")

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
        self.kbps = 0.0
        self._set_state("stopped", "")
        self._log("idle", "Parlante detenido")

    def take_level(self) -> float:
        """Pico (0..1) del audio enviado desde la última llamada. También actualiza los kbps."""
        now = time.monotonic()
        if now - self._bytes_t0 >= 1.0:
            self.kbps = self._bytes * 8 / 1000 / (now - self._bytes_t0)
            self._bytes, self._bytes_t0 = 0, now
        with self._peak_lock:
            peak, self._peak = self._peak, 0.0
        return peak

    # --- Internos ---
    def _log(self, level: str, text: str) -> None:
        self._emit("log", level=level, text=text)

    def _set_state(self, state: str, detail: str) -> None:
        self.state = state
        self._emit("state", state=state, detail=detail)

    def _note(self, peak: float, nbytes: int) -> None:
        self._bytes += nbytes
        with self._peak_lock:
            if peak > self._peak:
                self._peak = peak

    def _accept_loop(self, server: socket.socket) -> None:
        while not self._stop.is_set():
            try:
                conn, addr = server.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            auth.accept_async(conn, addr, "spk", self._start_session, self._auth_failed)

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
            self._session = _Session(self, conn, addr)
            self._session.start()

    def _auth_failed(self, peer: str) -> None:
        self._log("warn", f"{peer}: {AUTH_FAIL}")


class _Session(threading.Thread):
    def __init__(self, engine: SpeakerEngine, conn: socket.socket, addr) -> None:
        super().__init__(daemon=True)
        self.engine, self.conn, self.addr = engine, conn, addr
        self._done = threading.Event()

    def close(self) -> None:
        self._done.set()
        try:
            self.conn.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.conn.close()

    def _find_loopback(self, p):
        """El dispositivo loopback de la salida elegida (o el de la salida por defecto de Windows)."""
        wanted = self.engine.source
        if not wanted:
            api = p.get_host_api_info_by_type(pyaudio.paWASAPI)
            wanted = p.get_device_info_by_index(api["defaultOutputDevice"])["name"]
        for dev in p.get_loopback_device_info_generator():
            if dev["name"].removesuffix(" [Loopback]") == wanted:
                return dev
        raise OSError(f"No encontré la salida «{wanted}» para capturar su audio.")

    def run(self) -> None:
        eng, peer = self.engine, self.addr[0]
        p = None
        stream = None
        connected = False
        try:
            self.conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.conn.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
            self.conn.settimeout(5.0)
            p = pyaudio.PyAudio()
            dev = self._find_loopback(p)
            rate = int(dev["defaultSampleRate"])
            in_ch = int(dev["maxInputChannels"])
            out_ch = min(in_ch, 2)
            frames = rate * CHUNK_MS // 1000
            chunks: queue.Queue[bytes] = queue.Queue(maxsize=25)

            def callback(data, _frames, _time, _status):
                try:
                    chunks.put_nowait(data)
                except queue.Full:  # el envío se atrasó: descartar lo más viejo
                    try:
                        chunks.get_nowait()
                        chunks.put_nowait(data)
                    except (queue.Empty, queue.Full):
                        pass
                return (None, pyaudio.paContinue)

            stream = p.open(format=pyaudio.paInt16, channels=in_ch, rate=rate, input=True,
                            input_device_index=dev["index"], frames_per_buffer=frames, stream_callback=callback)
            self.conn.sendall(MAGIC + struct.pack(">IBB", rate, out_ch, 16))
            connected = True
            eng.format_text = f"{rate // 1000} kHz · {'estéreo' if out_ch == 2 else 'mono'}"
            eng._set_state("connected", peer)
            eng._log("ok", f"{peer} conectado como parlante · {dev['name'].removesuffix(' [Loopback]')} · {eng.format_text}")
            silence = bytes(frames * out_ch * 2)
            while not self._done.is_set():
                try:
                    data = chunks.get(timeout=CHUNK_MS / 1000 * 2)
                except queue.Empty:
                    data = None
                if data is None:
                    out, peak = silence, 0.0
                else:
                    samples = np.frombuffer(data, dtype="<i2")
                    if in_ch > out_ch:  # más de 2 canales: quedarse con adelante izquierda/derecha
                        samples = samples.reshape(-1, in_ch)[:, :out_ch].reshape(-1)
                    out = samples.tobytes()
                    peak = float(np.abs(samples).max()) / 32768.0 if samples.size else 0.0
                self.conn.sendall(out)
                eng._note(peak, len(out))
        except (ConnectionError, OSError, socket.timeout) as exc:
            if not eng._stop.is_set():
                level = "warn" if connected else "error"
                eng._log(level, f"Parlante: {peer} {'desconectado' if connected else 'no se pudo iniciar'} ({exc})")
        finally:
            self.close()
            if stream is not None:
                try:
                    stream.stop_stream()
                    stream.close()
                except OSError:
                    pass
            if p is not None:
                p.terminate()
            if connected and eng._session is self and not eng._stop.is_set():
                eng._set_state("listening", "")
