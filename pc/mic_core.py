"""Motor del receptor de Mic Relay (sin interfaz): lo usan mic_hub.pyw y mic_receiver.py.

Escucha en un puerto TCP, recibe audio PCM 16-bit mono desde la app Android y lo reproduce
en un dispositivo de salida (idealmente un cable virtual como VB-Cable).

Protocolo: cabecera de 10 bytes (">4sIBB": b"MIC1", sample_rate, canales, bits) y PCM LE.
"""

from __future__ import annotations

import socket
import struct
import sys
import threading
from dataclasses import dataclass
from typing import Callable

import numpy as np
import sounddevice as sd

MAGIC = b"MIC1"
HEADER = struct.Struct(">4sIBB")
DEFAULT_PORT = 5005
DEAD_PEER_TIMEOUT_S = 10.0

# emit(kind, **datos): "log" (level, text) | "state" (state, detail)
#   state: "stopped" | "listening" | "connected"
Emit = Callable[..., None]


# ---------------------------------------------------------------------------
# Dispositivos
# ---------------------------------------------------------------------------

@dataclass(frozen=True)
class OutputDevice:
    index: int
    name: str
    api: str

    @property
    def key(self) -> str:
        return f"{self.name}|{self.api}"

    @property
    def label(self) -> str:
        return f"{self.name}  [{self.api.replace('Windows ', '')}]"

    @property
    def is_cable(self) -> bool:
        return "cable input" in self.name.lower()


def list_outputs() -> list[OutputDevice]:
    """Salidas de audio utilizables (se descarta WDM-KS, que es el modo exclusivo y problemático)."""
    apis = sd.query_hostapis()
    out = []
    for i, d in enumerate(sd.query_devices()):
        if d["max_output_channels"] <= 0:
            continue
        api = apis[d["hostapi"]]["name"]
        if "WDM-KS" in api:
            continue
        out.append(OutputDevice(i, d["name"], api))
    return out


def find_cable(devices: list[OutputDevice]) -> OutputDevice | None:
    """El 'CABLE Input' de VB-Cable; MME primero porque es la API que más tolera cambios de frecuencia."""
    cables = [d for d in devices if d.is_cable]
    cables.sort(key=lambda d: 0 if d.api == "MME" else 1)
    return cables[0] if cables else None


def resolve_device(key: str, devices: list[OutputDevice] | None = None) -> OutputDevice | None:
    """Dispositivo guardado en la configuración; '' = automático (CABLE Input, o ninguno)."""
    devices = devices if devices is not None else list_outputs()
    if key:
        for d in devices:
            if d.key == key:
                return d
        name = key.split("|")[0]
        for d in devices:
            if d.name == name:
                return d
        return None
    return find_cable(devices)


def local_ips() -> list[str]:
    ips: set[str] = set()
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.connect(("10.255.255.255", 1))  # no envía nada, solo elige la interfaz
            ips.add(s.getsockname()[0])
    except OSError:
        pass
    try:
        for info in socket.getaddrinfo(socket.gethostname(), None, socket.AF_INET):
            ips.add(info[4][0])
    except OSError:
        pass
    return sorted(ip for ip in ips if not ip.startswith(("127.", "169.254.")))


def play_test_tone(device: OutputDevice, seconds: float = 1.5) -> None:
    """Tono de 440 Hz suave por la salida elegida (bloquea; llamar desde un hilo)."""
    info = sd.query_devices(device.index)
    rate = int(info["default_samplerate"])
    t = np.arange(int(rate * seconds)) / rate
    tone = (0.25 * np.sin(2 * np.pi * 440 * t) * np.minimum(1, np.minimum(t, seconds - t) * 20)).astype("float32")
    channels = min(2, int(info["max_output_channels"]))
    sd.play(np.repeat(tone[:, None], channels, axis=1), rate, device=device.index,
            extra_settings=_extra_settings(device))
    sd.wait()


def _extra_settings(device: OutputDevice):
    return sd.WasapiSettings(auto_convert=True) if "WASAPI" in device.api else None


# ---------------------------------------------------------------------------
# Búfer de jitter
# ---------------------------------------------------------------------------

class JitterBuffer:
    """Cola de bytes PCM con latencia acotada: descarta lo viejo si se acumula."""

    def __init__(self, rate: int, target_ms: int, max_ms: int) -> None:
        self._target = self._align(rate * 2 * target_ms // 1000)
        self._max = self._align(rate * 2 * max_ms // 1000)
        self._buf = bytearray()
        self._primed = False
        self._lock = threading.Lock()

    @staticmethod
    def _align(n: int) -> int:
        return n - (n % 2)

    def push(self, data: bytes) -> None:
        with self._lock:
            self._buf += data
            if len(self._buf) > self._max:
                del self._buf[: len(self._buf) - self._target]

    def pull(self, nbytes: int) -> bytes:
        with self._lock:
            if not self._primed:
                if len(self._buf) < self._target:
                    return bytes(nbytes)
                self._primed = True
            if len(self._buf) < nbytes:
                out = bytes(self._buf) + bytes(nbytes - len(self._buf))
                self._buf.clear()
                self._primed = False  # reacumular antes de volver a sonar
                return out
            out = bytes(self._buf[:nbytes])
            del self._buf[:nbytes]
            return out


# ---------------------------------------------------------------------------
# Motor
# ---------------------------------------------------------------------------

def _read_exact(conn: socket.socket, n: int) -> bytes:
    data = bytearray()
    while len(data) < n:
        chunk = conn.recv(n - len(data))
        if not chunk:
            raise ConnectionError("conexión cerrada")
        data += chunk
    return bytes(data)


class Engine:
    """Servidor TCP + reproducción. Los ajustes `gain`, `muted` y `latency_ms` se pueden cambiar en vivo
    (latency_ms rige desde la próxima conexión)."""

    def __init__(self, emit: Emit) -> None:
        self._emit = emit
        self.gain = 1.0
        self.muted = False
        self.latency_ms = 60
        self._server: socket.socket | None = None
        self._accept_thread: threading.Thread | None = None
        self._session: _Session | None = None
        self._stop = threading.Event()
        self._peak = 0.0
        self._peak_lock = threading.Lock()
        self.device: OutputDevice | None = None
        self.state = "stopped"

    # --- Control ---
    def start(self, port: int, device: OutputDevice | None) -> None:
        """Abre el puerto. Lanza OSError si está ocupado."""
        if self._server is not None:
            return
        if device is None:
            raise OSError("No hay salida de audio elegida (instalá VB-Cable o elegí una en Audio).")
        server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            if sys.platform != "win32":  # en Windows SO_REUSEADDR deja compartir el puerto sin avisar
                server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            server.bind(("0.0.0.0", port))
            server.listen(1)
            server.settimeout(0.5)
        except OSError:
            server.close()
            raise
        self.device = device
        self._server = server
        self._stop.clear()
        self._accept_thread = threading.Thread(target=self._accept_loop, args=(server, device), daemon=True)
        self._accept_thread.start()
        self._set_state("listening", f"puerto {port}")
        self._log("ok", f"Escuchando en el puerto {port} · salida: {device.name}")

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
        self._set_state("stopped", "")
        self._log("idle", "Receptor detenido")

    def take_level(self) -> float:
        """Pico (0..1) del audio reproducido desde la última llamada."""
        with self._peak_lock:
            peak, self._peak = self._peak, 0.0
        return peak

    # --- Internos ---
    def _log(self, level: str, text: str) -> None:
        self._emit("log", level=level, text=text)

    def _set_state(self, state: str, detail: str) -> None:
        self.state = state
        self._emit("state", state=state, detail=detail)

    def _note_peak(self, peak: float) -> None:
        with self._peak_lock:
            if peak > self._peak:
                self._peak = peak

    def _accept_loop(self, server: socket.socket, device: OutputDevice) -> None:
        while not self._stop.is_set():
            try:
                conn, addr = server.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            previous = self._session
            if previous is not None:  # el teléfono reconectó: reemplaza a la sesión anterior
                previous.close()
                previous.join(timeout=2)
            self._session = _Session(self, conn, addr, device)
            self._session.start()


class _Session(threading.Thread):
    def __init__(self, engine: Engine, conn: socket.socket, addr, device: OutputDevice) -> None:
        super().__init__(daemon=True)
        self.engine, self.conn, self.addr, self.device = engine, conn, addr, device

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
            magic, rate, channels, bits = HEADER.unpack(_read_exact(self.conn, HEADER.size))
            if magic != MAGIC or channels != 1 or bits != 16:
                eng._log("warn", f"{peer}: cabecera no válida, descartado")
                return
            connected = True
            eng._set_state("connected", peer)
            eng._log("ok", f"{peer} conectado ({rate} Hz)")
            self._stream(rate)
        except (ConnectionError, OSError, socket.timeout) as exc:
            if not eng._stop.is_set():
                eng._log("warn", f"{peer} desconectado ({exc.__class__.__name__})")
        except sd.PortAudioError as exc:
            eng._log("error", f"Error de audio: {exc}")
        finally:
            self.close()
            if connected and eng._session is self and not eng._stop.is_set():
                eng._set_state("listening", "")

    def _stream(self, rate: int) -> None:
        eng = self.engine
        buf = JitterBuffer(rate, eng.latency_ms, eng.latency_ms * 4)
        out_channels = min(2, int(sd.query_devices(self.device.index)["max_output_channels"]))

        def callback(outdata, frames, _time, _status):
            mono = np.frombuffer(buf.pull(frames * 2), dtype="<i2")
            if eng.muted:
                mono = np.zeros_like(mono)
            elif eng.gain != 1.0:
                mono = np.clip(mono.astype(np.int32) * eng.gain, -32768, 32767).astype("<i2")
            if mono.size:
                eng._note_peak(float(np.abs(mono).max()) / 32768.0)
            outdata[:] = mono[:, None]

        with sd.OutputStream(
            samplerate=rate, device=self.device.index, channels=out_channels, dtype="int16",
            callback=callback, latency="low", extra_settings=_extra_settings(self.device),
        ):
            carry = b""
            while True:
                chunk = self.conn.recv(4096)
                if not chunk:
                    raise ConnectionError("el teléfono cerró la conexión")
                chunk = carry + chunk
                even = len(chunk) - (len(chunk) % 2)
                carry = chunk[even:]
                if even:
                    buf.push(chunk[:even])
