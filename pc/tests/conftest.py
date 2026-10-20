"""Configuración común de pytest: los módulos de pc/ se importan como en la app (sin paquete)."""

from __future__ import annotations

import socket
import sys
import time
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))


def wait_for(predicate, timeout: float = 3.0, interval: float = 0.01) -> bool:
    """Espera a que `predicate()` sea verdadero (los motores trabajan en hilos)."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return True
        time.sleep(interval)
    return predicate()


TEST_KEY = "q" * 43   # 32 bytes en base64 url-safe


@pytest.fixture(autouse=True)
def paired():
    """Todos los canales piden la clave de emparejamiento: los tests usan una fija."""
    import auth

    auth.set_key(TEST_KEY)
    yield auth.decode_key(TEST_KEY)
    auth.set_key("")


def phone_connect(port: int, channel: str) -> socket.socket:
    """Conecta como el teléfono emparejado: responde el reto y deja el socket listo."""
    import auth

    sock = socket.create_connection(("127.0.0.1", port), timeout=2)
    auth.client_handshake(sock, channel, auth.decode_key(TEST_KEY))
    return sock


def udp_packet(body: bytes) -> bytes:
    import auth

    return body + auth.udp_tag(auth.decode_key(TEST_KEY), body)


@pytest.fixture
def free_port() -> int:
    """Un puerto libre a la vez en TCP y UDP (el motor de audio abre los dos)."""
    for _ in range(20):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as tcp:
            tcp.bind(("127.0.0.1", 0))
            port = tcp.getsockname()[1]
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
            try:
                udp.bind(("127.0.0.1", port))
            except OSError:
                continue
        return port
    pytest.skip("no hay puertos libres")


class Events:
    """Reemplazo de `emit`: guarda los eventos que manda el motor."""

    def __init__(self) -> None:
        self.items: list[tuple[str, dict]] = []

    def __call__(self, kind: str, **data) -> None:
        self.items.append((kind, data))

    def of(self, kind: str) -> list[dict]:
        return [d for k, d in self.items if k == kind]

    def states(self) -> list[str]:
        return [d["state"] for d in self.of("state")]


@pytest.fixture
def events() -> Events:
    return Events()
