"""Motor del receptor de audio de Mic Relay (sin interfaz): lo usan mic_hub.pyw y mic_receiver.py.

Escucha en un puerto TCP y en el mismo puerto UDP, recibe el micrófono del teléfono y lo reproduce
en un dispositivo de salida (idealmente un cable virtual como VB-Cable).

Entradas aceptadas:
- TCP "MIC1": cabecera de 10 bytes (">4sIBB": magic, rate, canales, bits) y PCM 16-bit LE sin fin.
- TCP "MIC2": igual + 1 byte de códec (0 = PCM, 1 = Opus). Con Opus cada paquete va precedido de su
  largo (u16 BE).
- UDP: datagramas b"MU" + seq(u16 BE) + paquete Opus (48 kHz mono). Sin conexión: el "teléfono
  conectado" es el que mande datagramas; si faltan paquetes se rellenan con el último sonido atenuado.
"""

from __future__ import annotations

import socket
import struct
import sys
import threading
import time
from dataclasses import dataclass
from typing import Callable

import av
import numpy as np
import sounddevice as sd

import auth
from voice_fx import VoiceChain

MAGIC_V1 = b"MIC1"
AUTH_FAIL = "no está emparejado (escaneá el QR de esta PC en el teléfono), descartado"
MAGIC_V2 = b"MIC2"
HEADER = struct.Struct(">4sIBB")
CODEC_PCM, CODEC_OPUS, CODEC_OPUS_UDP = 0, 1, 2   # 2: Opus por UDP, con la clave de esta sesión TCP
UDP_MAGIC = b"MU"
DEFAULT_PORT = 5005
DEAD_PEER_TIMEOUT_S = 10.0
UDP_IDLE_TIMEOUT_S = 3.0
OPUS_RATE = 48_000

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


def primary_ip() -> str:
    """La IP por la que sale el tráfico a la red local (la que conviene darle al teléfono)."""
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.connect(("10.255.255.255", 1))
            return s.getsockname()[0]
    except OSError:
        ips = local_ips()
        return ips[0] if ips else ""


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
# Búfer de jitter adaptativo
# ---------------------------------------------------------------------------

class JitterBuffer:
    """Cola de bytes PCM con latencia acotada.

    Con `adaptive`, el objetivo (target_ms) sube cuando se vacía (el sonido se cortaría) y baja de a
    poco mientras no pase: queda lo más chico posible para la red del momento. `min_ms` es el piso.
    """

    def __init__(self, rate: int, min_ms: int, max_ms: int = 300, adaptive: bool = True) -> None:
        self.rate = rate
        self.min_ms = min_ms
        self.max_ms = max(max_ms, min_ms)
        self.adaptive = adaptive
        self.target_ms = min_ms
        self.underruns = 0
        self._buf = bytearray()
        self._primed = False
        self._lock = threading.Lock()
        now = time.monotonic()
        self._last_event = now

    def _bytes(self, ms: float) -> int:
        n = int(self.rate * 2 * ms / 1000)
        return n - (n % 2)

    def push(self, data: bytes) -> None:
        with self._lock:
            self._buf += data
            target = self._bytes(self.target_ms)
            if len(self._buf) > max(target * 3, self._bytes(80)):
                del self._buf[: len(self._buf) - target]  # se acumuló demasiado: descartar lo viejo

    def pull(self, nbytes: int) -> bytes:
        with self._lock:
            now = time.monotonic()
            if not self._primed:
                if len(self._buf) < self._bytes(self.target_ms):
                    return bytes(nbytes)
                self._primed = True
            if len(self._buf) < nbytes:
                out = bytes(self._buf) + bytes(nbytes - len(self._buf))
                self._buf.clear()
                self._primed = False  # reacumular antes de volver a sonar
                self.underruns += 1
                if self.adaptive:
                    self.target_ms = min(self.max_ms, int(self.target_ms * 1.4) + 10)
                self._last_event = now
                return out
            if self.adaptive and self.target_ms > self.min_ms and now - self._last_event > 4.0:
                self.target_ms = max(self.min_ms, self.target_ms - 5)  # todo viene bien: achicar
                self._last_event = now
            out = bytes(self._buf[:nbytes])
            del self._buf[:nbytes]
            return out


# ---------------------------------------------------------------------------
# Opus y reproducción
# ---------------------------------------------------------------------------

class _OpusDecoder:
    def __init__(self) -> None:
        self._ctx = av.CodecContext.create("opus", "r")
        self._ctx.sample_rate = OPUS_RATE
        self._ctx.layout = "mono"
        self.last = b""

    def decode(self, payload: bytes) -> bytes:
        out = b""
        for frame in self._ctx.decode(av.Packet(payload)):
            samples = np.clip(frame.to_ndarray().reshape(-1) * 32767.0, -32768, 32767)
            out += samples.astype("<i2").tobytes()
        if out:
            self.last = out
        return out

    def conceal(self, lost: int) -> bytes:
        """Paquetes perdidos: repite el último sonido cada vez más suave (evita el 'clic' de un hueco)."""
        out = b""
        for i in range(min(lost, 3)):
            pcm = np.frombuffer(self.last, dtype="<i2").astype(np.float32) * (0.6 ** (i + 1))
            out += pcm.astype("<i2").tobytes()
        return out


class _Playback:
    """Salida de audio alimentada por un JitterBuffer."""

    def __init__(self, engine: "Engine", device: OutputDevice, rate: int) -> None:
        self.engine = engine
        self.rate = rate
        self.buf = JitterBuffer(rate, engine.latency_ms, adaptive=engine.adaptive)
        channels = min(2, int(sd.query_devices(device.index)["max_output_channels"]))

        def callback(outdata, frames, _time, _status):
            mono = np.frombuffer(self.buf.pull(frames * 2), dtype="<i2")
            if engine.muted:
                mono = np.zeros_like(mono)
            elif engine.gain != 1.0:
                mono = np.clip(mono.astype(np.int32) * engine.gain, -32768, 32767).astype("<i2")
            if mono.size:
                engine._note_peak(float(np.abs(mono).max()) / 32768.0)
            outdata[:] = mono[:, None]

        self.stream = sd.OutputStream(
            samplerate=rate, device=device.index, channels=channels, dtype="int16",
            callback=callback, latency="low", extra_settings=_extra_settings(device),
        )
        self.stream.start()
        engine._playback = self

    def push(self, pcm: bytes) -> None:
        if not pcm:
            return
        eng = self.engine
        fx = eng.chain.process(pcm, self.rate)  # efectos de voz (ecualizador, ruido, compresor...)
        if eng.rec_active:
            eng._record(pcm, fx, self.rate)
        if fx:
            self.buf.push(fx)

    def close(self) -> None:
        if self.engine._playback is self:
            self.engine._playback = None
        try:
            self.stream.stop()
            self.stream.close()
        except sd.PortAudioError:
            pass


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
    """Servidor TCP + UDP y reproducción. `gain`, `muted`, `adaptive` y `latency_ms` (el piso del búfer)
    se pueden cambiar en vivo; `latency_ms` y `adaptive` rigen desde la próxima conexión."""

    def __init__(self, emit: Emit) -> None:
        self._emit = emit
        self.gain = 1.0
        self.muted = False
        self.latency_ms = 40
        self.adaptive = True
        self._server: socket.socket | None = None
        self._udp: socket.socket | None = None
        self._accept_thread: threading.Thread | None = None
        self._udp_thread: threading.Thread | None = None
        self._session: _Session | None = None
        self._udp_bind: _UdpBinding | None = None   # la sesión TCP que habilitó el UDP (y su clave)
        self._stop = threading.Event()
        self._session_lock = threading.Lock()
        self._peak = 0.0
        self._peak_lock = threading.Lock()
        self._playback: _Playback | None = None
        self.device: OutputDevice | None = None
        self.chain = VoiceChain()
        self.rec_active = False
        self._rec_raw: list[bytes] = []
        self._rec_fx: list[bytes] = []
        self._rec_until = 0.0
        self.rec_rate = OPUS_RATE
        self.state = "stopped"
        # diagnóstico
        self.mode_name = ""
        self.kbps = 0.0
        self.lost = 0
        self._bytes = 0
        self._bytes_t0 = time.monotonic()

    @property
    def buffer_ms(self) -> int:
        pb = self._playback
        return pb.buf.target_ms if pb else 0

    @property
    def underruns(self) -> int:
        pb = self._playback
        return pb.buf.underruns if pb else 0

    # --- Grabación de prueba (para oír el micrófono con y sin efectos) ---
    def start_record(self, seconds: float = 5.0) -> None:
        self._rec_raw, self._rec_fx = [], []
        self._rec_until = time.monotonic() + seconds
        self.rec_active = True

    def _record(self, raw: bytes, fx: bytes, rate: int) -> None:
        self.rec_rate = rate
        self._rec_raw.append(raw)
        self._rec_fx.append(fx)
        if time.monotonic() >= self._rec_until:
            self.rec_active = False
            self._emit('rec', done=True)

    def recording(self) -> tuple[bytes, bytes, int] | None:
        """(sin efectos, con efectos, frecuencia) de la última grabación, o None si no hay."""
        if self.rec_active or not self._rec_raw:
            return None
        return b''.join(self._rec_raw), b''.join(self._rec_fx), self.rec_rate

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
        udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            udp.bind(("0.0.0.0", port))
            udp.settimeout(0.5)
        except OSError as exc:  # el audio por TCP sigue andando
            udp.close()
            udp = None
            self._log("warn", f"UDP no disponible en el puerto {port} ({exc})")
        self.device = device
        self._server, self._udp = server, udp
        self._stop.clear()
        self._accept_thread = threading.Thread(target=self._accept_loop, args=(server, device), daemon=True)
        self._accept_thread.start()
        if udp is not None:
            self._udp_thread = threading.Thread(target=self._udp_loop, args=(udp, device), daemon=True)
            self._udp_thread.start()
        self._set_state("listening", f"puerto {port}")
        self._log("ok", f"Escuchando en el puerto {port} (TCP y UDP) · salida: {device.name}")

    def stop(self) -> None:
        if self._server is None:
            return
        self._stop.set()
        session, self._session = self._session, None
        if session is not None:
            session.close()
        server, self._server = self._server, None
        server.close()
        udp, self._udp = self._udp, None
        if udp is not None:
            udp.close()
        for t in (self._accept_thread, self._udp_thread):
            if t is not None:
                t.join(timeout=2)
        self._accept_thread = self._udp_thread = None
        self.mode_name, self.kbps = "", 0.0
        self._set_state("stopped", "")
        self._log("idle", "Receptor detenido")

    def take_level(self) -> float:
        """Pico (0..1) del audio reproducido desde la última llamada. También actualiza los kbps."""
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
            auth.accept_async(conn, addr, "mic", lambda c, a: self._start_session(c, a, device), self._auth_failed)

    def drop_sessions(self) -> None:
        """Corta la sesión del teléfono (al cambiar la clave): tiene que volver a emparejarse."""
        with self._session_lock:
            session, self._session = self._session, None
            self._udp_bind = None
        if session is not None:
            session.close()

    def _start_session(self, conn: socket.socket, addr, device: OutputDevice) -> None:
        with self._session_lock:
            if self._stop.is_set():
                conn.close()
                return
            previous = self._session
            if previous is not None:  # el teléfono reconectó: reemplaza a la sesión anterior
                previous.close()
                previous.join(timeout=2)
            self._session = _Session(self, conn, addr, device)
            self._session.start()

    def _auth_failed(self, peer: str) -> None:
        self._log("warn", f"{peer}: {AUTH_FAIL}")

    def _udp_loop(self, sock: socket.socket, device: OutputDevice) -> None:
        """Solo acepta datagramas de la sesión TCP que pidió el UDP: su clave, su IP y contadores nuevos."""
        playback: _Playback | None = None
        decoder: _OpusDecoder | None = None
        owner: _UdpBinding | None = None
        last_seq: int | None = None

        def close_stream():
            nonlocal playback, decoder, last_seq, owner
            if playback is not None:
                playback.close()
            playback, decoder, last_seq, owner = None, None, None, None

        try:
            while not self._stop.is_set():
                try:
                    data, addr = sock.recvfrom(4096)
                except socket.timeout:
                    bind = self._udp_bind
                    if playback is not None and (bind is not owner or
                                                 time.monotonic() - owner.last_rx > UDP_IDLE_TIMEOUT_S):
                        close_stream()
                    continue
                except OSError:
                    break
                bind = self._udp_bind
                if bind is None or addr[0] != bind.ip:
                    continue  # sin sesión que lo habilite, o de otra compu
                opened = auth.udp_open(data, bind.key)
                if opened is None or not bind.window.accept(opened[0]):
                    continue  # ajeno, de otra sesión, repetido o muy viejo
                data = opened[1]
                if len(data) < 5 or data[:2] != UDP_MAGIC:
                    continue
                if owner is not bind:
                    close_stream()
                    try:
                        playback = _Playback(self, device, OPUS_RATE)
                        decoder = _OpusDecoder()
                    except (sd.PortAudioError, av.error.FFmpegError) as exc:
                        self._log("error", f"Error de audio: {exc}")
                        time.sleep(1.0)
                        continue
                    owner = bind
                bind.last_rx = time.monotonic()
                self._bytes += len(data)
                seq = struct.unpack(">H", data[2:4])[0]
                pcm = b""
                if last_seq is not None:
                    gap = (seq - last_seq - 1) & 0xFFFF
                    if gap >= 0x8000:
                        continue  # paquete repetido o fuera de orden: descartar
                    if gap:
                        self.lost += gap
                        pcm += decoder.conceal(gap)
                last_seq = seq
                try:
                    pcm += decoder.decode(data[4:])
                except av.error.FFmpegError:
                    continue
                playback.push(pcm)
        finally:
            close_stream()


class _UdpBinding:
    """Lo que habilita una sesión TCP para el UDP: su clave, la IP del teléfono y la ventana anti-replay."""

    def __init__(self, session: _Session, key: bytes, ip: str) -> None:
        self.session, self.key, self.ip = session, key, ip
        self.window = auth.ReplayWindow()
        self.last_rx = time.monotonic()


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
        playback: _Playback | None = None
        try:
            self.conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.conn.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
            self.conn.settimeout(DEAD_PEER_TIMEOUT_S)
            magic, rate, channels, bits = HEADER.unpack(_read_exact(self.conn, HEADER.size))
            codec = CODEC_PCM
            if magic == MAGIC_V2:
                codec = _read_exact(self.conn, 1)[0]
            elif magic != MAGIC_V1:
                eng._log("warn", f"{peer}: cabecera no válida, descartado")
                return
            if channels != 1 or bits != 16 or codec not in (CODEC_PCM, CODEC_OPUS, CODEC_OPUS_UDP):
                eng._log("warn", f"{peer}: formato de audio no soportado, descartado")
                return
            if codec == CODEC_OPUS_UDP:
                connected = True
                self._hold_udp(peer)
                return
            playback = _Playback(eng, self.device, rate)
            connected = True
            eng.mode_name = "Opus · TCP" if codec == CODEC_OPUS else "PCM · TCP"
            eng._set_state("connected", peer)
            eng._log("ok", f"{peer} conectado ({rate} Hz, {eng.mode_name})")
            if codec == CODEC_OPUS:
                self._stream_opus(playback)
            else:
                self._stream_pcm(playback)
        except (ConnectionError, OSError, socket.timeout) as exc:
            if not eng._stop.is_set():
                eng._log("warn", f"{peer} desconectado ({exc.__class__.__name__})")
        except (sd.PortAudioError, av.error.FFmpegError) as exc:
            eng._log("error", f"Error de audio: {exc}")
        finally:
            self.close()
            if playback is not None:
                playback.close()
            if connected and eng._session is self and not eng._stop.is_set():
                eng._set_state("listening", "")

    def _hold_udp(self, peer: str) -> None:
        """El audio llega por UDP con la clave de esta sesión; la conexión TCP queda abierta como señal de
        vida (al cerrarse, o si el UDP se corta, se deja de aceptar)."""
        eng = self.engine
        key = getattr(self.conn, "udp_key", b"")
        if not key:
            raise ConnectionError("sesión sin clave UDP")
        bind = _UdpBinding(self, key, peer)
        eng.mode_name = "Opus · UDP"
        eng._udp_bind = bind
        eng._set_state("connected", peer)
        eng._log("ok", f"{peer} conectado (Opus por UDP)")
        try:
            self.conn.settimeout(1.0)
            while not eng._stop.is_set():
                try:
                    if not self.conn.recv(64):
                        raise ConnectionError("el teléfono cerró la conexión")
                except socket.timeout:
                    if time.monotonic() - bind.last_rx > DEAD_PEER_TIMEOUT_S:
                        raise ConnectionError("dejó de enviar audio por UDP") from None
        finally:
            if eng._udp_bind is bind:
                eng._udp_bind = None

    def _stream_pcm(self, playback: _Playback) -> None:
        eng = self.engine
        carry = b""
        while True:
            chunk = self.conn.recv(4096)
            if not chunk:
                raise ConnectionError("el teléfono cerró la conexión")
            eng._bytes += len(chunk)
            chunk = carry + chunk
            even = len(chunk) - (len(chunk) % 2)
            carry = chunk[even:]
            if even:
                playback.push(chunk[:even])

    def _stream_opus(self, playback: _Playback) -> None:
        eng = self.engine
        decoder = _OpusDecoder()
        while True:
            (length,) = struct.unpack(">H", _read_exact(self.conn, 2))
            payload = _read_exact(self.conn, length)
            eng._bytes += length + 2
            playback.push(decoder.decode(payload))
