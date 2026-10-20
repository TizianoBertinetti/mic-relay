"""Pruebas de punta a punta del receptor de audio: sockets reales, salida de audio simulada."""

from __future__ import annotations

import socket
import struct

import av
import numpy as np
import pytest
from conftest import phone_connect, udp_packet, wait_for

import mic_core
from mic_core import HEADER, Engine, OutputDevice

DEVICE = OutputDevice(0, "CABLE Input (prueba)", "MME")


class FakePlayback:
    """Ocupa el lugar de la salida de sounddevice y guarda lo que se iba a reproducir."""

    instances: list["FakePlayback"] = []

    def __init__(self, engine, device, rate) -> None:
        self.engine, self.device, self.rate = engine, device, rate
        self.data = bytearray()
        self.closed = False
        engine._playback = self
        FakePlayback.instances.append(self)

    def push(self, pcm: bytes) -> None:
        self.data += pcm

    def close(self) -> None:
        self.closed = True


@pytest.fixture
def engine(monkeypatch, events, free_port):
    FakePlayback.instances = []
    monkeypatch.setattr(mic_core, "_Playback", FakePlayback)
    eng = Engine(events)
    eng.start(free_port, DEVICE)
    eng.port = free_port
    yield eng
    eng.stop()


def connect(port: int) -> socket.socket:
    return phone_connect(port, "mic")


def playback() -> FakePlayback | None:
    return FakePlayback.instances[-1] if FakePlayback.instances else None


def test_start_requires_device(events, free_port):
    with pytest.raises(OSError):
        Engine(events).start(free_port, None)


def test_start_and_stop_emit_states(engine, events):
    assert engine.state == "listening"
    engine.stop()
    assert events.states() == ["listening", "stopped"]


def test_port_in_use_raises(engine, events):
    with pytest.raises(OSError):
        Engine(events).start(engine.port, DEVICE)


def test_receives_pcm_over_tcp_v1(engine, events):
    pcm = np.arange(-2000, 2000, dtype="<i2").tobytes()
    with connect(engine.port) as sock:
        sock.sendall(HEADER.pack(b"MIC1", 48_000, 1, 16))
        sock.sendall(pcm[:1001])  # corte en medio de una muestra: el motor junta el byte que falta
        sock.sendall(pcm[1001:])
        assert wait_for(lambda: playback() is not None and len(playback().data) == len(pcm))
        assert engine.state == "connected"
        assert engine.mode_name == "PCM · TCP"
    assert bytes(playback().data) == pcm
    assert playback().rate == 48_000
    assert wait_for(lambda: engine.state == "listening")
    assert playback().closed


def test_receives_pcm_over_tcp_v2(engine):
    pcm = b"\x10\x00" * 480
    with connect(engine.port) as sock:
        sock.sendall(HEADER.pack(b"MIC2", 44_100, 1, 16) + bytes([mic_core.CODEC_PCM]) + pcm)
        assert wait_for(lambda: playback() is not None and bytes(playback().data) == pcm)
    assert playback().rate == 44_100


@pytest.mark.parametrize("header", [
    HEADER.pack(b"NOPE", 48_000, 1, 16),
    HEADER.pack(b"MIC1", 48_000, 2, 16),           # estéreo
    HEADER.pack(b"MIC1", 48_000, 1, 8),            # 8 bits
    HEADER.pack(b"MIC2", 48_000, 1, 16) + b"\x09",  # códec desconocido
])
def test_rejects_invalid_headers(engine, events, header):
    with connect(engine.port) as sock:
        sock.sendall(header)
        assert wait_for(lambda: any("descartado" in d["text"] for d in events.of("log")))
    assert not FakePlayback.instances
    assert engine.state == "listening"


def opus_packets(count: int) -> list[bytes]:
    """Paquetes Opus de 20 ms (un tono de 440 Hz) codificados con PyAV."""
    enc = av.CodecContext.create("libopus", "w")
    enc.sample_rate, enc.layout, enc.format = 48_000, "mono", "s16"
    enc.bit_rate = 32_000
    packets: list[bytes] = []
    t = np.arange(960 * (count + 4)) / 48_000
    pcm = (8000 * np.sin(2 * np.pi * 440 * t)).astype("<i2")
    for i in range(count + 4):
        frame = av.AudioFrame.from_ndarray(pcm[i * 960:(i + 1) * 960].reshape(1, -1), format="s16", layout="mono")
        frame.sample_rate, frame.pts = 48_000, i * 960
        packets += [bytes(p) for p in enc.encode(frame)]
    return packets[:count]


def test_receives_opus_over_tcp(engine):
    packets = opus_packets(5)
    with connect(engine.port) as sock:
        sock.sendall(HEADER.pack(b"MIC2", 48_000, 1, 16) + bytes([mic_core.CODEC_OPUS]))
        for p in packets:
            sock.sendall(struct.pack(">H", len(p)) + p)
        assert wait_for(lambda: playback() is not None and len(playback().data) >= 960 * 2 * 4)
        assert engine.mode_name == "Opus · TCP"


def test_receives_opus_over_udp_and_counts_losses(engine):
    packets = opus_packets(6)
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
        for seq in (0, 1, 4, 5):  # faltan el 2 y el 3
            udp.sendto(udp_packet(b"MU" + struct.pack(">H", seq) + packets[seq]), ("127.0.0.1", engine.port))
        udp.sendto(udp_packet(b"MU" + struct.pack(">H", 1) + packets[1]), ("127.0.0.1", engine.port))  # repetido
        udp.sendto(b"basura", ("127.0.0.1", engine.port))
        udp.sendto(b"MU" + struct.pack(">H", 9) + packets[0], ("127.0.0.1", engine.port))  # sin etiqueta
        assert wait_for(lambda: engine.lost == 2)
    assert engine.state == "connected"
    assert engine.mode_name == "Opus · UDP"


def test_new_connection_replaces_previous(engine):
    with connect(engine.port) as first:
        first.sendall(HEADER.pack(b"MIC1", 48_000, 1, 16))
        assert wait_for(lambda: len(FakePlayback.instances) == 1)
        with connect(engine.port) as second:
            second.sendall(HEADER.pack(b"MIC1", 16_000, 1, 16) + b"\x01\x00")
            assert wait_for(lambda: len(FakePlayback.instances) == 2 and playback().data == b"\x01\x00")
            assert FakePlayback.instances[0].closed


def test_recording_keeps_raw_and_processed(events):
    eng = Engine(events)
    eng.start_record(seconds=0)
    eng._record(b"raw", b"fx", 48_000)
    assert eng.recording() == (b"raw", b"fx", 48_000)
    assert events.of("rec") == [{"done": True}]
