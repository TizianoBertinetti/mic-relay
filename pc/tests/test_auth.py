"""Emparejamiento autenticado: sin la clave del QR no se conecta ningún canal."""

from __future__ import annotations

import socket
import struct
import threading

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


def test_udp_is_encrypted():
    key = auth.decode_key(TEST_KEY)
    packet = b"MU\x00\x01opus" + bytes(5)
    sealed = auth.udp_seal(packet, key)
    assert b"opus" not in sealed and auth.udp_open(sealed, key) == packet
    assert auth.udp_open(sealed[:-1] + bytes([sealed[-1] ^ 1]), key) is None   # alterado
    assert auth.udp_open(sealed, auth.decode_key(auth.new_key())) is None     # otra clave
    assert auth.udp_open(b"x", key) is None
    assert auth.udp_open(sealed, b"") is None


def test_known_vectors():
    """Los mismos valores que AuthTest.kt: si cambia un lado, fallan los dos."""
    key = auth.decode_key(TEST_KEY)
    nonce_pc, nonce_phone = bytes(range(16)), bytes(range(16, 32))
    assert auth.session_key(key, "cam", "phone", nonce_pc, nonce_phone).hex() == "558ea7a51473a42a8594c24f075ac10f9a6b27341d9bc3c6999cd0c4c005cc29"
    assert auth.udp_seal(b"MU\x00\x01opus", key, bytes(12)).hex() == (
        "00000000000000000000000046b1ee4c8d8e2b3e8547e6f25b0ed71642a1ccf928ab4fdd")
    # segundo registro (contador 1) de "hola" con esa clave
    a, b = socket.socketpair()
    sender = auth.SecureSocket(a, auth.session_key(key, "cam", "phone", nonce_pc, nonce_phone), bytes(32))
    sender.sendall(b"")
    sender.sendall(b"hola")
    wire = b.recv(100)
    assert wire[20 + 4:].hex() == "4d5364fe45b207995f4aea9fd55b9edad5286b5f" and wire[20:24] == b"\0\0\0\x14"
    a.close()
    b.close()


def test_stream_is_encrypted_both_ways():
    """Registros que cruzan en pedazos, envíos grandes partidos y nada en claro en el cable."""
    a, b = socket.socketpair()
    k1, k2 = bytes(32), bytes([1]) * 32
    pc, phone = auth.SecureSocket(a, k1, k2), auth.SecureSocket(b, k2, k1)
    big = bytes(range(256)) * 9000                 # > MAX_RECORD: va en varios registros
    a.settimeout(5)
    b.settimeout(5)
    phone.sendall(b"hola PC")
    writer = threading.Thread(target=phone.sendall, args=(big,))   # no entra entero en el búfer
    writer.start()
    assert pc.recv(4) == b"hola" and pc.recv(100) == b" PC"
    got = b""
    while len(got) < len(big):
        got += pc.recv(70000)
    writer.join()
    assert got == big
    pc.sendall(b"hola tel")
    assert phone.recv(64) == b"hola tel"
    # lo que viaja por el cable no contiene el texto
    spy_a, spy_b = socket.socketpair()
    auth.SecureSocket(spy_a, k1, k2).sendall(b"secreto")
    assert b"secreto" not in spy_b.recv(100)
    # un registro alterado corta la conexión
    raw = bytearray(struct.pack(">I", 23) + bytes(23))
    b.sendall(bytes(raw))
    with pytest.raises(ConnectionError):
        pc.recv(10)
    for s in (a, b, spy_a, spy_b):
        s.close()
