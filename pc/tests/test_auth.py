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
    with pytest.raises(ConnectionError):    # la PC no le contesta con su prueba: el intruso lo nota
        auth.client_handshake(intruder, "ctl", auth.decode_key(auth.new_key()))
    assert wait_for(lambda: any("no está emparejado" in e["text"] for e in events.of("log")))
    assert server.send({"cmd": "get_state"})           # el teléfono emparejado sigue conectado
    phone.close()
    intruder.close()


def test_silent_or_other_channel_answers_fail(server, monkeypatch):
    monkeypatch.setattr(auth, "HANDSHAKE_TIMEOUT_S", 0.3)
    silent = socket.create_connection(("127.0.0.1", server.port), timeout=2)
    assert _closed(silent)                              # no contesta el reto: se cierra
    other = socket.create_connection(("127.0.0.1", server.port), timeout=2)
    with pytest.raises(ConnectionError):
        auth.client_handshake(other, "mic", auth.decode_key(TEST_KEY))   # respuesta de otro canal
    assert server._conn is None                         # ninguna de las dos llegó a la sesión


def test_without_key_nothing_connects(server):
    auth.set_key("")
    sock = socket.create_connection(("127.0.0.1", server.port), timeout=2)
    assert _closed(sock)


def test_udp_is_encrypted_and_replay_proof():
    key = auth.udp_key(auth.decode_key(TEST_KEY), bytes(16), bytes(range(16)))
    packet = b"MU\x00\x01opus" + bytes(5)
    sealed = auth.udp_seal(packet, key, 3)
    assert b"opus" not in sealed and auth.udp_open(sealed, key) == (3, packet)
    assert auth.udp_open(sealed[:-1] + bytes([sealed[-1] ^ 1]), key) is None   # alterado
    assert auth.udp_open(sealed, auth.udp_key(auth.decode_key(TEST_KEY), bytes(16), bytes(16))) is None  # otra sesión
    assert auth.udp_open(b"x", key) is None
    assert auth.udp_open(sealed, b"") is None
    window = auth.ReplayWindow(size=8)
    assert [window.accept(n) for n in (0, 2, 1, 2, 0)] == [True, True, True, False, False]
    assert window.accept(100) and not window.accept(92) and window.accept(93) and not window.accept(93)
    assert window.accept(10**12) and not window.accept(100)


def test_known_vectors():
    """Los mismos valores que AuthTest.kt: si cambia un lado, fallan los dos."""
    key = auth.decode_key(TEST_KEY)
    nonce_pc, nonce_phone = bytes(range(16)), bytes(range(16, 32))
    assert auth.response(key, "phone", "mic", nonce_pc, nonce_phone).hex() == (
        "b120c09f791a8c91ce303470c76df61eccb22a4bfbc8a44026261c9802edec62")
    assert auth.response(key, "pc", "mic", nonce_pc, nonce_phone).hex() == (
        "6a587c069b06b4d658b8ca537db9574140dfd50fa61ef0d77e61da81b399d64a")
    assert auth.session_key(key, "cam", "phone", nonce_pc, nonce_phone).hex() == "558ea7a51473a42a8594c24f075ac10f9a6b27341d9bc3c6999cd0c4c005cc29"
    udp = auth.udp_key(key, nonce_pc, nonce_phone)
    assert udp.hex() == "ea6efbfa529a104c897f98442d7468f91e27aaf06651881b8c5e868d101bb94e"
    assert auth.udp_seal(b"MU\x00\x01opus", udp, 7).hex() == (
        "0000000000000000000000078576dcbaa0ec27a4d4d387ecb187d1c0d60b9d27a2fc1009")
    # segundo registro (contador 1) de "hola" con esa clave
    a, b = socket.socketpair()
    sender = auth.SecureSocket(a, auth.session_key(key, "cam", "phone", nonce_pc, nonce_phone), bytes(32))
    sender.sendall(b"")
    sender.sendall(b"hola")
    wire = b.recv(100)
    assert wire[20 + 4:].hex() == "4d5364fe45b207995f4aea9fd55b9edad5286b5f" and wire[20:24] == b"\0\0\0\x14"
    a.close()
    b.close()


def test_phone_refuses_a_pc_without_the_key():
    """Autenticación mutua: una PC falsa no consigue que el teléfono le hable."""
    pc, phone = socket.socketpair()
    pc.settimeout(2)
    phone.settimeout(2)

    def fake_pc():
        pc.sendall(auth.MAGIC + bytes(16))
        pc.recv(48)
        pc.sendall(bytes(32))     # no sabe la clave: manda cualquier cosa

    t = threading.Thread(target=fake_pc)
    t.start()
    with pytest.raises(ConnectionError):
        auth.client_handshake(phone, "mic", auth.decode_key(TEST_KEY))
    t.join()
    pc.close()
    phone.close()


def test_relayed_handshake_does_not_replace_the_session(server):
    """F1: quien reenvía los retos sin la clave no llega a reemplazar la sesión del teléfono."""
    phone = phone_connect(server.port, "ctl")
    phone.sendall(b'{"evt": "hello", "name": "Pixel"}\n')
    assert wait_for(lambda: server.state == "connected")
    session = server._conn
    relay = socket.create_connection(("127.0.0.1", server.port), timeout=2)
    head = relay.recv(20)
    key = auth.decode_key(TEST_KEY)              # el teléfono real le contesta el reto al atacante...
    nonce_phone = bytes(16)
    relay.sendall(auth.response(key, "phone", "ctl", head[4:], nonce_phone) + nonce_phone)
    relay.recv(32)
    relay.sendall(struct.pack(">I", 23) + bytes(23))   # ...pero el atacante no puede cifrar el primer registro
    assert _closed(relay)
    assert server._conn is session and server.send({"cmd": "get_state"})
    phone.close()
    relay.close()


def test_handshake_flood_is_capped(server, events, monkeypatch):
    """F3: muchas conexiones que no contestan no crean un hilo cada una ni llenan el registro."""
    monkeypatch.setattr(auth, "HANDSHAKE_TIMEOUT_S", 0.5)
    before = threading.active_count()
    socks = [socket.create_connection(("127.0.0.1", server.port), timeout=2) for _ in range(40)]
    assert threading.active_count() - before <= auth.MAX_PENDING_HANDSHAKES + 2
    for s in socks:
        s.close()
    assert wait_for(lambda: any("intentos" in e["text"] for e in events.of("log")) or
                    len([e for e in events.of("log") if "emparejado" in e["text"]]) <= 2)
    assert len([e for e in events.of("log") if "emparejado" in e["text"]]) <= 2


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


def test_new_key_drops_open_sessions(server):
    """F2: al cambiar la clave, el teléfono que estaba conectado queda afuera."""
    phone = phone_connect(server.port, "ctl")
    phone.sendall(b'{"evt": "hello", "name": "Pixel"}\n')
    assert wait_for(lambda: server.state == "connected")
    auth.set_key(auth.new_key())
    server.drop_sessions()
    assert _closed(phone)
    assert wait_for(lambda: server._conn is None)


def test_endless_control_line_is_cut(server):
    """F4: una línea sin fin no se acumula para siempre."""
    phone = phone_connect(server.port, "ctl")
    phone.sendall(b"x" * (70 * 1024))
    assert _closed(phone)
