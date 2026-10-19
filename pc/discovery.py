"""Descubrimiento automático: la PC anuncia su presencia en la red local para que la app del teléfono
la encuentre sin escribir la IP.

Cada 2 segundos manda un datagrama UDP de difusión (broadcast) al puerto DISCOVERY_PORT con un JSON:

    {"app": "micrelay", "v": 1, "name": "<nombre de la PC>", "mic": 5005, "cam": 5006, "spk": 5008, "ctl": 5009}

La IP de la PC es la de origen del datagrama: no hace falta mandarla.
"""

from __future__ import annotations

import json
import socket
import threading
from typing import Callable

from mic_core import local_ips

DISCOVERY_PORT = 5010
INTERVAL_S = 2.0


def _broadcast_targets() -> list[str]:
    """255.255.255.255 y la difusión dirigida de cada interfaz (suponiendo /24, lo habitual en una casa)."""
    targets = ["255.255.255.255"]
    for ip in local_ips():
        parts = ip.split(".")
        if len(parts) == 4:
            targets.append(".".join(parts[:3] + ["255"]))
    return list(dict.fromkeys(targets))


class Beacon:
    """Hilo que anuncia la PC. `info()` devuelve los datos actuales (los puertos pueden cambiar en vivo)."""

    def __init__(self, info: Callable[[], dict]) -> None:
        self._info = info
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None

    def start(self) -> None:
        if self._thread is not None:
            return
        self._stop.clear()
        self._thread = threading.Thread(target=self._run, daemon=True)
        self._thread.start()

    def stop(self) -> None:
        self._stop.set()
        if self._thread is not None:
            self._thread.join(timeout=2)
        self._thread = None

    def _run(self) -> None:
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
        try:
            while not self._stop.is_set():
                payload = json.dumps({"app": "micrelay", "v": 1, **self._info()}).encode()
                for target in _broadcast_targets():
                    try:
                        sock.sendto(payload, (target, DISCOVERY_PORT))
                    except OSError:
                        pass  # sin red o interfaz caída: reintenta en el próximo ciclo
                self._stop.wait(INTERVAL_S)
        finally:
            sock.close()
