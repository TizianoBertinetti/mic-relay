"""Efectos de voz para el micrófono (sin interfaz): ecualizador de 5 bandas, filtros, reducción de ruido,
puerta de ruido y compresor, con preajustes tipo "Sonar".

Todo preajuste usa las mismas 5 bandas (BAND_FREQS) y los mismos parámetros, así que cualquiera se puede
editar con los mismos controles. El procesamiento corre con libavfilter (PyAV) sobre el PCM mono que
llega del teléfono, antes del búfer de reproducción.
"""

from __future__ import annotations

import threading
from dataclasses import asdict, dataclass, field, replace
from fractions import Fraction

import av
import numpy as np

BAND_FREQS = (80, 250, 1000, 3500, 8000)   # Hz
BAND_Q = (0.8, 1.0, 1.0, 1.0, 0.8)
BAND_NAMES = ("Graves", "Cuerpo", "Medios", "Presencia", "Brillo")
GAIN_LIMIT = 12.0                          # ±dB por banda


@dataclass
class Voice:
    id: str
    name: str
    group: str = "builtin"                 # "builtin" | "user"
    gains: list[float] = field(default_factory=lambda: [0.0] * 5)   # dB en BAND_FREQS
    hp: float = 0.0                        # pasa-altos (Hz), 0 = apagado
    lp: float = 0.0                        # pasa-bajos (Hz), 0 = apagado
    nr: float = 0.0                        # reducción de ruido (dB), 0 = apagada
    gate_db: float = 0.0                   # puerta de ruido: umbral en dB (ej. -50), 0 = apagada
    comp: float = 0.0                      # compresor 0..10, 0 = apagado
    gain_db: float = 0.0                   # ganancia final

    @property
    def is_flat(self) -> bool:
        return (not any(abs(g) > 0.05 for g in self.gains) and not self.hp and not self.lp and not self.nr
                and not self.gate_db and not self.comp and abs(self.gain_db) < 0.05)

    def to_dict(self) -> dict:
        return asdict(self)

    @classmethod
    def from_dict(cls, d: dict) -> "Voice":
        known = {k: d[k] for k in cls.__dataclass_fields__ if k in d}
        v = cls(**known)
        v.gains = (list(v.gains) + [0.0] * 5)[:5]
        return v

    def copy(self, **changes) -> "Voice":
        return replace(self, gains=list(self.gains), **changes)


def _v(id, name, gains, hp=0, lp=0, nr=0, gate=0, comp=0, gain=0) -> Voice:
    return Voice(id, name, "builtin", list(map(float, gains)), hp, lp, nr, gate, comp, gain)


BUILTIN: list[Voice] = [
    _v("flat", "Flat", (0, 0, 0, 0, 0)),
    _v("balanced", "Balanced", (-2, -1, 0, 2, 1.5), hp=70, comp=2),
    _v("clarity_high", "Clarity High Pitch", (-6, -3, 0, 4, 3), hp=100, nr=6, comp=3),
    _v("clarity_low", "Clarity Low Pitch", (1, 1, 0, 3, 2), hp=70, nr=6, comp=3),
    _v("broadcast_high", "Broadcast High Pitch", (-4, 2, -2, 3, 2), hp=90, nr=8, gate=-50, comp=5),
    _v("broadcast_low", "Broadcast Low Pitch", (4, 1, -2, 3, 1), hp=60, nr=8, gate=-50, comp=5),
    _v("deep", "Deep Voice", (6, 4, 0, -2, -4), hp=40, comp=3),
    _v("less_nasal", "Less Nasal", (0, 0, -5, 1, 1), hp=80, comp=2),
    _v("walkie", "Walkie Talkie", (-12, -6, 4, 2, -12), hp=350, lp=3200, comp=6),
    _v("denoise", "Solo reducir ruido", (0, 0, 0, 0, 0), hp=80, nr=14, gate=-45),
]
CUSTOM_ID = "custom"


def custom_default() -> Voice:
    return Voice(CUSTOM_ID, "Custom", "builtin")


# ---------------------------------------------------------------------------
# Respuesta en frecuencia (para dibujar la curva)
# ---------------------------------------------------------------------------

def _peaking(f0: float, gain_db: float, q: float, f: np.ndarray, rate: float = 48000.0) -> np.ndarray:
    """Magnitud (dB) de un filtro peaking RBJ."""
    a = 10 ** (gain_db / 40)
    w0 = 2 * np.pi * f0 / rate
    alpha = np.sin(w0) / (2 * q)
    b = np.array([1 + alpha * a, -2 * np.cos(w0), 1 - alpha * a])
    d = np.array([1 + alpha / a, -2 * np.cos(w0), 1 - alpha / a])
    z = np.exp(-1j * 2 * np.pi * f / rate)
    h = (b[0] + b[1] * z + b[2] * z ** 2) / (d[0] + d[1] * z + d[2] * z ** 2)
    return 20 * np.log10(np.abs(h))


def response_db(voice: Voice, freqs: np.ndarray) -> np.ndarray:
    """Respuesta aproximada del ecualizador + filtros (dB) en `freqs`."""
    out = np.zeros_like(freqs, dtype=float)
    for f0, g, q in zip(BAND_FREQS, voice.gains, BAND_Q):
        if abs(g) > 0.01:
            out += _peaking(f0, g, q, freqs)
    if voice.hp:
        out += -10 * np.log10(1 + (voice.hp / freqs) ** 4)       # Butterworth de 2º orden
    if voice.lp:
        out += -10 * np.log10(1 + (freqs / voice.lp) ** 4)
    return out + voice.gain_db + voice.comp * 0.8   # el compresor suma ganancia de compensación


# ---------------------------------------------------------------------------
# Cadena de procesamiento
# ---------------------------------------------------------------------------

def filter_chain(voice: Voice, rate: int) -> list[tuple[str, str]]:
    chain: list[tuple[str, str]] = []
    if voice.hp:
        chain.append(("highpass", f"f={voice.hp:g}"))
    if voice.lp:
        chain.append(("lowpass", f"f={voice.lp:g}"))
    for f0, g, q in zip(BAND_FREQS, voice.gains, BAND_Q):
        if abs(g) > 0.05:
            chain.append(("equalizer", f"f={f0}:t=q:w={q}:g={g:g}"))
    if voice.nr:
        chain.append(("afftdn", f"nr={voice.nr:g}:nf=-45"))
    if voice.gate_db:
        chain.append(("agate", f"threshold={10 ** (voice.gate_db / 20):.5f}:ratio=2:attack=5:release=150"))
    if voice.comp:
        s = voice.comp
        threshold = 10 ** ((-12 - s * 1.5) / 20)
        chain.append(("acompressor",
                      f"threshold={threshold:.4f}:ratio={1.5 + s * 0.5:g}:attack=10:release=120:makeup={10 ** (s * 0.8 / 20):.3f}"))
    if abs(voice.gain_db) > 0.05:
        chain.append(("volume", f"volume={voice.gain_db:g}dB"))
    chain.append(("alimiter", "limit=0.95"))
    chain.append(("aformat", f"sample_fmts=s16:channel_layouts=mono:sample_rates={rate}"))
    return chain


class VoiceChain:
    """Aplica una `Voice` a bloques de PCM 16-bit mono. Seguro entre hilos."""

    def __init__(self) -> None:
        self.enabled = True
        self._voice = BUILTIN[0]
        self._lock = threading.Lock()
        self._graph = None
        self._src = None
        self._sink = None
        self._rate = 0
        self._pts = 0

    @property
    def voice(self) -> Voice:
        return self._voice

    def set_voice(self, voice: Voice) -> None:
        with self._lock:
            self._voice = voice.copy()
            self._graph = None  # se reconstruye en el próximo bloque

    def _build(self, rate: int) -> None:
        graph = av.filter.Graph()
        src = graph.add_abuffer(sample_rate=rate, format="s16", layout="mono", time_base=Fraction(1, rate))
        prev = src
        for name, args in filter_chain(self._voice, rate):
            node = graph.add(name, args)
            prev.link_to(node)
            prev = node
        sink = graph.add("abuffersink")
        prev.link_to(sink)
        graph.configure()
        self._graph, self._src, self._sink, self._rate, self._pts = graph, src, sink, rate, 0

    def process(self, pcm: bytes, rate: int) -> bytes:
        """Devuelve el PCM procesado (puede venir un poco más corto o largo que el de entrada)."""
        if not self.enabled or self._voice.is_flat or not pcm:
            return pcm
        with self._lock:
            if self._graph is None or self._rate != rate:
                try:
                    self._build(rate)
                except (av.error.FFmpegError, ValueError):
                    self._voice = BUILTIN[0]  # parámetros que el filtro no acepta: sin efectos
                    return pcm
            samples = np.frombuffer(pcm, dtype="<i2")
            frame = av.AudioFrame.from_ndarray(samples.reshape(1, -1), format="s16", layout="mono")
            frame.sample_rate = rate
            frame.pts = self._pts
            frame.time_base = Fraction(1, rate)
            self._pts += len(samples)
            out = []
            try:
                self._src.push(frame)
                while True:
                    try:
                        out.append(self._sink.pull().to_ndarray().reshape(-1))
                    except (av.error.BlockingIOError, BlockingIOError):
                        break
            except av.error.FFmpegError:
                self._graph = None
                return pcm
            return np.concatenate(out).astype("<i2").tobytes() if out else b""
