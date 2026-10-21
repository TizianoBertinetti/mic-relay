"""Emparejamiento autenticado y cifrado: solo el teléfono que escaneó el QR de esta PC puede
conectarse, y nadie más en la red puede oír ni ver lo que viaja.

La PC tiene una clave secreta de 32 bytes (`Settings.pair_key`) que viaja solo en el QR. El anuncio
de descubrimiento lleva su huella (`fingerprint`), nunca la clave.

TCP (micrófono, cámara, parlante y control), antes de cualquier otro byte:

    PC -> teléfono:  "MRA2" + reto (16 bytes al azar)
    teléfono -> PC:  HMAC-SHA256(clave, "micrelay|<canal>|" + reto)   (32 bytes)
                     + reto del teléfono (16 bytes al azar)

Si la respuesta no coincide, o no llega en HANDSHAKE_TIMEOUT_S, la PC cierra la conexión. Una
conexión que no se autenticó nunca reemplaza a la sesión que ya estaba andando.

Después, todo va cifrado con AES-256-GCM en registros:

    largo (4 bytes, big endian, del cifrado + etiqueta) + cifrado + etiqueta (16 bytes)

con una clave por sentido, HMAC-SHA256(clave, "micrelay|enc|<canal>|<emisor>|" + reto PC + reto
teléfono), donde <emisor> es "pc" o "phone", y como nonce 4 bytes en cero + un contador de 8 bytes
que empieza en 0 en cada sentido. Un registro alterado, repetido o fuera de orden no descifra y
corta la conexión. Como el teléfono también deriva la clave, una PC falsa no puede leer nada.

UDP (micrófono Opus): cada datagrama es nonce (12 bytes al azar) + AES-256-GCM del datagrama con
la clave HMAC-SHA256(clave, "micrelay|enc|mic-udp").
"""

from __future__ import annotations

import base64
import hashlib
import hmac
import secrets
import socket
import struct
import threading
from typing import Callable

from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers.aead import AESGCM

MAGIC = b"MRA2"
NONCE_SIZE = 16
MAC_SIZE = 32
HANDSHAKE_TIMEOUT_S = 5.0
GCM_TAG_SIZE = 16
UDP_NONCE_SIZE = 12
MAX_RECORD = 1 << 20          # texto plano por registro; los envíos más grandes se parten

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


def session_key(key: bytes, channel: str, sender: str, nonce_pc: bytes, nonce_phone: bytes) -> bytes:
    label = f"micrelay|enc|{channel}|{sender}|".encode()
    return hmac.new(key, label + nonce_pc + nonce_phone, hashlib.sha256).digest()


def udp_key(key: bytes) -> bytes:
    return hmac.new(key, b"micrelay|enc|mic-udp", hashlib.sha256).digest()


def udp_seal(packet: bytes, key: bytes | None = None, nonce: bytes | None = None) -> bytes:
    """Lo que hace el teléfono con cada datagrama (sirve para los tests)."""
    key = current_key() if key is None else key
    nonce = secrets.token_bytes(UDP_NONCE_SIZE) if nonce is None else nonce
    return nonce + AESGCM(udp_key(key)).encrypt(nonce, packet, None)


def udp_open(packet: bytes, key: bytes | None = None) -> bytes | None:
    """El datagrama descifrado si viene del teléfono emparejado; None si no."""
    key = current_key() if key is None else key
    if not key or len(packet) <= UDP_NONCE_SIZE + GCM_TAG_SIZE:
        return None
    try:
        return AESGCM(udp_key(key)).decrypt(packet[:UDP_NONCE_SIZE], packet[UDP_NONCE_SIZE:], None)
    except InvalidTag:
        return None


class SecureSocket:
    """Un socket TCP con registros AES-GCM: `recv` y `sendall` como los de siempre.

    Lo demás (timeouts, opciones, shutdown, close) pasa directo al socket. Un timeout en medio
    de un registro no pierde nada: lo leído queda guardado para la próxima llamada.
    """

    def __init__(self, sock: socket.socket, send_key: bytes, recv_key: bytes) -> None:
        self._sock = sock
        self._send, self._recv = AESGCM(send_key), AESGCM(recv_key)
        self._send_n = self._recv_n = 0
        self._send_lock, self._recv_lock = threading.Lock(), threading.Lock()
        self._raw = bytearray()      # bytes cifrados de un registro a medio llegar
        self._plain = bytearray()    # texto descifrado que todavía no se entregó

    def __getattr__(self, name):
        return getattr(self._sock, name)

    def __enter__(self) -> SecureSocket:
        return self

    def __exit__(self, *exc) -> None:
        self._sock.close()

    @staticmethod
    def _nonce(n: int) -> bytes:
        return b"\0\0\0\0" + n.to_bytes(8, "big")

    def sendall(self, data) -> None:
        data = bytes(data)
        with self._send_lock:
            out = bytearray()
            for i in range(0, max(len(data), 1), MAX_RECORD):
                sealed = self._send.encrypt(self._nonce(self._send_n), data[i:i + MAX_RECORD], None)
                self._send_n += 1
                out += struct.pack(">I", len(sealed)) + sealed
            self._sock.sendall(out)

    def recv(self, n: int) -> bytes:
        with self._recv_lock:
            while not self._plain:
                if not self._read_record():
                    return b""
            chunk = bytes(self._plain[:n])
            del self._plain[:n]
            return chunk

    def _read_record(self) -> bool:
        """Lee y descifra un registro; False si el otro lado cerró justo entre registros."""
        while True:
            if len(self._raw) >= 4:
                (length,) = struct.unpack(">I", self._raw[:4])
                if length < GCM_TAG_SIZE or length > MAX_RECORD + GCM_TAG_SIZE:
                    raise ConnectionError("registro cifrado inválido")
                if len(self._raw) >= 4 + length:
                    sealed = bytes(self._raw[4:4 + length])
                    del self._raw[:4 + length]
                    try:
                        self._plain += self._recv.decrypt(self._nonce(self._recv_n), sealed, None)
                    except InvalidTag:
                        raise ConnectionError("registro cifrado alterado") from None
                    self._recv_n += 1
                    return True
            chunk = self._sock.recv(65536)
            if not chunk:
                if self._raw:
                    raise ConnectionError("cerró en medio de un registro cifrado")
                return False
            self._raw += chunk


def _read_exact(conn: socket.socket, n: int) -> bytes:
    data = b""
    while len(data) < n:
        chunk = conn.recv(n - len(data))
        if not chunk:
            raise ConnectionError("cerró durante la autenticación")
        data += chunk
    return data


def server_handshake(conn: socket.socket, channel: str, key: bytes | None = None) -> SecureSocket | None:
    """Reta al teléfono y devuelve la conexión cifrada, o None si no pasó.

    Deja el socket con el timeout que tenía.
    """
    key = current_key() if key is None else key
    if not key:
        return None
    previous = conn.gettimeout()
    try:
        conn.settimeout(HANDSHAKE_TIMEOUT_S)
        nonce = secrets.token_bytes(NONCE_SIZE)
        conn.sendall(MAGIC + nonce)
        answer = _read_exact(conn, MAC_SIZE + NONCE_SIZE)
        if not hmac.compare_digest(answer[:MAC_SIZE], response(key, channel, nonce)):
            return None
        phone_nonce = answer[MAC_SIZE:]
        return SecureSocket(conn, session_key(key, channel, "pc", nonce, phone_nonce),
                            session_key(key, channel, "phone", nonce, phone_nonce))
    except (OSError, ConnectionError):
        return None
    finally:
        try:
            conn.settimeout(previous)
        except OSError:
            pass


def client_handshake(conn: socket.socket, channel: str, key: bytes) -> SecureSocket:
    """Lo que hace el teléfono (sirve para los tests y para clientes de escritorio)."""
    head = _read_exact(conn, len(MAGIC) + NONCE_SIZE)
    if head[:len(MAGIC)] != MAGIC:
        raise ConnectionError("la PC no pidió autenticación")
    nonce, phone_nonce = head[len(MAGIC):], secrets.token_bytes(NONCE_SIZE)
    conn.sendall(response(key, channel, nonce) + phone_nonce)
    return SecureSocket(conn, session_key(key, channel, "phone", nonce, phone_nonce),
                        session_key(key, channel, "pc", nonce, phone_nonce))


def _close(conn: socket.socket) -> None:
    try:
        conn.shutdown(socket.SHUT_RDWR)
    except OSError:
        pass
    conn.close()


def accept_async(conn: socket.socket, addr, channel: str, on_ok: Callable[[SecureSocket, tuple], None],
                 on_fail: Callable[[str], None]) -> None:
    """Autentica en un hilo aparte (el bucle de accept no se traba) y entrega la conexión cifrada si pasó."""
    def run() -> None:
        secure = server_handshake(conn, channel)
        if secure is not None:
            on_ok(secure, addr)
        else:
            _close(conn)
            on_fail(addr[0])

    threading.Thread(target=run, daemon=True, name=f"auth-{channel}").start()
