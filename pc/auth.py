"""Emparejamiento autenticado: solo el teléfono que escaneó el QR de esta PC puede conectarse.

La PC tiene una clave secreta de 32 bytes (`Settings.pair_key`) que viaja solo en el QR. El anuncio
de descubrimiento lleva su huella (`fingerprint`), nunca la clave.

TCP (micrófono, cámara, parlante y control), antes de cualquier otro byte:

    PC -> teléfono:  "MRA1" + reto (16 bytes al azar)
    teléfono -> PC:  HMAC-SHA256(clave, "micrelay|<canal>|" + reto)   (32 bytes)

Si la respuesta no coincide, o no llega en HANDSHAKE_TIMEOUT_S, la PC cierra la conexión. Una
conexión que no se autenticó nunca reemplaza a la sesión que ya estaba andando.

UDP (micrófono Opus): cada datagrama termina con los primeros 16 bytes de
HMAC-SHA256(clave, "micrelay|mic-udp|" + datagrama sin la etiqueta).

Esto autentica pero no cifra: el audio y el video viajan en claro por la red local.
"""

from __future__ import annotations

import base64
import hashlib
import hmac
import secrets
import socket
import threading
from typing import Callable

MAGIC = b"MRA1"
NONCE_SIZE = 16
MAC_SIZE = 32
UDP_TAG_SIZE = 16
HANDSHAKE_TIMEOUT_S = 5.0

_key: bytes = b""
_lock = threading.Lock()


def new_key() -> str:
    """Clave nueva en base64 url-safe sin relleno (así va en el QR y en la config)."""
    return base64.urlsafe_b64encode(secrets.token_bytes(32)).rstrip(b"=").decode("ascii")


def decode_key(text: str) -> bytes:
    try:
        raw = base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))
    except (ValueError, TypeError):
        return b""
    return raw if len(raw) == 32 else b""


def set_key(text: str) -> None:
    """La clave que usan todos los canales (la carga la ventana al abrir y al regenerarla)."""
    global _key
    with _lock:
        _key = decode_key(text)


def current_key() -> bytes:
    with _lock:
        return _key


def fingerprint(text: str) -> str:
    """Huella pública de la clave: el teléfono sabe si la PC que encontró es la que emparejó."""
    key = decode_key(text)
    return hashlib.sha256(b"micrelay-id|" + key).hexdigest()[:16] if key else ""


def response(key: bytes, channel: str, nonce: bytes) -> bytes:
    return hmac.new(key, b"micrelay|" + channel.encode() + b"|" + nonce, hashlib.sha256).digest()


def udp_tag(key: bytes, packet: bytes) -> bytes:
    return hmac.new(key, b"micrelay|mic-udp|" + packet, hashlib.sha256).digest()[:UDP_TAG_SIZE]


def udp_open(packet: bytes, key: bytes | None = None) -> bytes | None:
    """El datagrama sin la etiqueta si es auténtico; None si no."""
    key = current_key() if key is None else key
    if not key or len(packet) <= UDP_TAG_SIZE:
        return None
    body, tag = packet[:-UDP_TAG_SIZE], packet[-UDP_TAG_SIZE:]
    return body if hmac.compare_digest(udp_tag(key, body), tag) else None


def _read_exact(conn: socket.socket, n: int) -> bytes:
    data = b""
    while len(data) < n:
        chunk = conn.recv(n - len(data))
        if not chunk:
            raise ConnectionError("cerró durante la autenticación")
        data += chunk
    return data


def server_handshake(conn: socket.socket, channel: str, key: bytes | None = None) -> bool:
    """Reta al teléfono. Deja el socket con el timeout que tenía."""
    key = current_key() if key is None else key
    if not key:
        return False
    previous = conn.gettimeout()
    try:
        conn.settimeout(HANDSHAKE_TIMEOUT_S)
        nonce = secrets.token_bytes(NONCE_SIZE)
        conn.sendall(MAGIC + nonce)
        answer = _read_exact(conn, MAC_SIZE)
        return hmac.compare_digest(answer, response(key, channel, nonce))
    except (OSError, ConnectionError):
        return False
    finally:
        try:
            conn.settimeout(previous)
        except OSError:
            pass


def client_handshake(conn: socket.socket, channel: str, key: bytes) -> None:
    """Lo que hace el teléfono (sirve para los tests y para clientes de escritorio)."""
    head = _read_exact(conn, len(MAGIC) + NONCE_SIZE)
    if head[:len(MAGIC)] != MAGIC:
        raise ConnectionError("la PC no pidió autenticación")
    conn.sendall(response(key, channel, head[len(MAGIC):]))


def _close(conn: socket.socket) -> None:
    try:
        conn.shutdown(socket.SHUT_RDWR)
    except OSError:
        pass
    conn.close()


def accept_async(conn: socket.socket, addr, channel: str, on_ok: Callable[[socket.socket, tuple], None],
                 on_fail: Callable[[str], None]) -> None:
    """Autentica en un hilo aparte (el bucle de accept no se traba) y entrega la conexión si pasó."""
    def run() -> None:
        if server_handshake(conn, channel):
            on_ok(conn, addr)
        else:
            _close(conn)
            on_fail(addr[0])

    threading.Thread(target=run, daemon=True, name=f"auth-{channel}").start()
