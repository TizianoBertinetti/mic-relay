"""Emparejamiento autenticado: sin la clave del QR no se conecta ningún canal."""

from __future__ import annotations

import socket

import pytest
from conftest import TEST_KEY, phone_connect, wait_for

import auth
from control_core import ControlServer


@pytest.fixture
def server(events, free_port):
    srv = ControlServer(events)
    srv.start(free_port)
    srv.port = free_port
    yield srv
    srv.stop()


def _closed(sock: socket.socket) -> bool:
    """Lee hasta el final (el reto incluido): True si la PC cerró."""
    try:
        while sock.recv(64):
            pass
        return True
    except ConnectionError:
        return True
    except socket.timeout:
        return False


def test_keys_and_fingerprint():
    key = auth.new_key()
    assert len(auth.decode_key(key)) == 32 and key != auth.new_key()
    assert auth.decode_key("corta") == b"" and auth.fingerprint("corta") == ""
    assert len(auth.fingerprint(key)) == 16 and auth.fingerprint(key) != auth.fingerprint(auth.new_key())
    assert TEST_KEY not in auth.fingerprint(TEST_KEY)


def test_wrong_key_is_dropped_and_does_not_replace_the_phone(server, events):
    phone = phone_connect(server.port, "ctl")
    phone.sendall(b'{"evt": "hello", "name": "Pixel"}\n')
    assert wait_for(lambda: server.state == "connected")
    intruder = socket.create_connection(("127.0.0.1", server.port), timeout=2)
    auth.client_handshake(intruder, "ctl", auth.decode_key(auth.new_key()))
    assert _closed(intruder)
    assert wait_for(lambda: any("no está emparejado" in e["text"] for e in events.of("log")))
    assert server.send({"cmd": "get_state"})           # el teléfono emparejado sigue conectado
    phone.close()
    intruder.close()


def test_silent_or_other_channel_answers_fail(server, monkeypatch):
    monkeypatch.setattr(auth, "HANDSHAKE_TIMEOUT_S", 0.3)
    silent = socket.create_connection(("127.0.0.1", server.port), timeout=2)
    assert _closed(silent)                              # no contesta el reto: se cierra
    other = socket.create_connection(("127.0.0.1", server.port), timeout=2)
    auth.client_handshake(other, "mic", auth.decode_key(TEST_KEY))   # respuesta de otro canal
    assert _closed(other)
    assert server._conn is None                         # ninguna de las dos llegó a la sesión


def test_without_key_nothing_connects(server):
    auth.set_key("")
    sock = socket.create_connection(("127.0.0.1", server.port), timeout=2)
    assert _closed(sock)


def test_udp_tag():
    key = auth.decode_key(TEST_KEY)
    packet = b"MU\x00\x01opus"
    assert auth.udp_open(packet + auth.udp_tag(key, packet), key) == packet
    assert auth.udp_open(packet + b"\x00" * 16, key) is None
    assert auth.udp_open(b"x", key) is None
    assert auth.udp_open(packet + auth.udp_tag(key, packet), b"") is None
