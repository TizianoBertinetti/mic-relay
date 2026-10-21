import json
import socket

import discovery
from discovery import Beacon


def test_broadcast_targets(monkeypatch):
    monkeypatch.setattr(discovery, "local_ips", lambda: ["192.168.0.10", "10.0.0.5", "192.168.0.20"])
    assert discovery._broadcast_targets() == ["255.255.255.255", "192.168.0.255", "10.0.0.255"]


def test_beacon_announces_ports(monkeypatch):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as rx:
        rx.bind(("127.0.0.1", 0))
        rx.settimeout(3)
        port = rx.getsockname()[1]
        monkeypatch.setattr(discovery, "DISCOVERY_PORT", port)
        monkeypatch.setattr(discovery, "_broadcast_targets", lambda: ["127.0.0.1"])
        beacon = Beacon(lambda: {"name": "PC-prueba", "mic": 5005, "cam": 5006, "spk": 5008, "ctl": 5009})
        beacon.start()
        try:
            payload = json.loads(rx.recv(1024))
        finally:
            beacon.stop()
    assert payload == {"app": "micrelay", "v": 1, "name": "PC-prueba",
                       "mic": 5005, "cam": 5006, "spk": 5008, "ctl": 5009}
