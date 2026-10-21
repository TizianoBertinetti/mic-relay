"""Canal de control PC <-> teléfono: JSON por líneas sobre TCP."""

from __future__ import annotations

import json
import socket

import pytest
from conftest import phone_connect, wait_for

from control_core import ControlServer


@pytest.fixture
def server(events, free_port):
    srv = ControlServer(events)
    srv.start(free_port)
    srv.port = free_port
    yield srv
    srv.stop()


@pytest.fixture
def phone(server):
    sock = phone_connect(server.port, "ctl")
    yield sock
    sock.close()


def send(sock: socket.socket, msg: dict) -> None:
    sock.sendall((json.dumps(msg) + "\n").encode())


def test_send_without_phone_returns_false(server):
    assert server.send({"cmd": "get_state"}) is False


def test_hello_marks_connected(server, phone, events):
    send(phone, {"evt": "hello", "name": "Pixel", "caps": {}, "mics": []})
    assert wait_for(lambda: server.state == "connected")
    assert server.hello["name"] == "Pixel"
    assert server.peer == "127.0.0.1"
    assert events.of("hello")[0]["data"]["name"] == "Pixel"


def test_state_and_result_events(server, phone, events):
    send(phone, {"evt": "hello", "name": "Pixel"})
    # dos mensajes en un mismo paquete y uno partido en dos
    phone.sendall(b'{"evt": "state", "mic": {"phase": "STREAMING"}}\n{"evt": "res')
    phone.sendall(b'ult", "ok": false, "msg": "Abr\xc3\xad la app"}\n\n')
    assert wait_for(lambda: events.of("result"))
    assert server.phone_state["mic"]["phase"] == "STREAMING"
    assert events.of("result") == [{"ok": False, "msg": "Abrí la app"}]


def test_commands_reach_the_phone(server, phone):
    send(phone, {"evt": "hello"})
    assert wait_for(lambda: server.state == "connected")
    assert server.send({"cmd": "camera", "action": "set", "height": 1080, "front": True})
    line = b""
    while not line.endswith(b"\n"):               # la conexión es cifrada: se lee con recv
        line += phone.recv(1)
    assert json.loads(line) == {"cmd": "camera", "action": "set", "height": 1080, "front": True}


def test_disconnect_returns_to_listening(server, phone, events):
    send(phone, {"evt": "hello"})
    assert wait_for(lambda: server.state == "connected")
    phone.close()
    assert wait_for(lambda: server.state == "listening")
    assert server.hello == {} and server.peer == ""
    assert any("desconectado" in d["text"] for d in events.of("log"))


def test_invalid_json_drops_connection(server, phone):
    send(phone, {"evt": "hello"})
    assert wait_for(lambda: server.state == "connected")
    phone.sendall(b"esto no es json\n")
    assert wait_for(lambda: server.state == "listening")


def test_stop_is_idempotent(events, free_port):
    srv = ControlServer(events)
    srv.stop()
    srv.start(free_port)
    srv.start(free_port)  # no abre dos veces
    srv.stop()
    assert events.states() == ["listening", "stopped"]
