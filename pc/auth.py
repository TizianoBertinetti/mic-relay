"""Emparejamiento autenticado y cifrado: solo el teléfono que escaneó el QR de esta PC puede
conectarse, y nadie más en la red puede oír ni ver lo que viaja.

La PC tiene una clave secreta de 32 bytes (`Settings.pair_key`) que viaja solo en el QR. El anuncio
de descubrimiento lleva su huella (`fingerprint`), nunca la clave.

TCP (micrófono, cámara, parlante y control), antes de cualquier otro byte (versión "MRA3"):

    PC -> teléfono:  "MRA3" + reto PC (16 bytes al azar)
    teléfono -> PC:  HMAC-SHA256(clave, "micrelay3|phone|<canal>|" + reto PC + reto teléfono)  (32 bytes)
                     + reto del teléfono (16 bytes al azar)
    PC -> teléfono:  HMAC-SHA256(clave, "micrelay3|pc|<canal>|" + reto PC + reto teléfono)     (32 bytes)
    teléfono -> PC:  el primer registro cifrado (ver abajo), con el texto "MRA3 ok"

Las dos puntas prueban que tienen la clave (una PC falsa no puede usar al teléfono de oráculo), y la
PC recién toma la conexión como sesión, y reemplaza a la anterior, cuando llega ese primer registro:
quien solo reenvía retos sin la clave no puede cortar la transmisión del teléfono. Si algo no
coincide, o no llega en HANDSHAKE_TIMEOUT_S, se cierra la conexión.

Después, todo va cifrado con AES-256-GCM en registros:

    largo (4 bytes, big endian, del cifrado + etiqueta) + cifrado + etiqueta (16 bytes)

con una clave por sentido, HMAC-SHA256(clave, "micrelay|enc|<canal>|<emisor>|" + reto PC + reto
teléfono), donde <emisor> es "pc" o "phone", y como nonce 4 bytes en cero + un contador de 8 bytes
que empieza en 0 en cada sentido. Un registro alterado, repetido o fuera de orden no descifra y
corta la conexión. Como el teléfono también deriva la clave, una PC falsa no puede leer nada.

UDP (micrófono Opus): el teléfono abre antes una sesión TCP del canal "mic" y pide el modo UDP en la
cabecera; esa sesión queda abierta mientras dure el audio y, al cerrarse, la PC deja de aceptar UDP.
La clave UDP es de esa sesión, HMAC-SHA256(clave, "micrelay3|enc|mic-udp|" + reto PC + reto teléfono),
y cada datagrama es nonce (4 bytes en cero + contador de 8 bytes) + AES-256-GCM del datagrama. La PC
acepta solo la IP del teléfono de la sesión y descarta los contadores repetidos o muy viejos
(`ReplayWindow`): un datagrama capturado no sirve en otra sesión ni dos veces en la misma.
"""

from __future__ import annotations

import base64
import hashlib
import hmac
import secrets
import socket
import struct
import threading
import time
from typing import Callable

from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers.aead import AESGCM

MAGIC = b"MRA3"
CONFIRM = b"MRA3 ok"          # primer registro del teléfono: prueba que deriva las claves de sesión
NONCE_SIZE = 16
MAC_SIZE = 32
HANDSHAKE_TIMEOUT_S = 5.0
GCM_TAG_SIZE = 16
UDP_NONCE_SIZE = 12
MAX_RECORD = 1 << 20          # texto plano por registro; los envíos más grandes se parten
MAX_PENDING_HANDSHAKES = 8    # conexiones autenticándose a la vez; las demás se cierran en el acto
FAIL_LOG_EVERY_S = 10.0       # un renglón por IP cada tanto, aunque intente mil veces

_key: bytes = b""
_lock = threading.Lock()
_pending = threading.BoundedSemaphore(MAX_PENDING_HANDSHAKES)
_fails: dict[str, list[float]] = {}   # ip -> [último renglón, intentos sin anotar]
_fails_lock = threading.Lock()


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


def response(key: bytes, who: str, channel: str, nonce_pc: bytes, nonce_phone: bytes) -> bytes:
    """La prueba de que `who` ("phone" o "pc") tiene la clave, atada al canal y a los dos retos."""
    label = f"micrelay3|{who}|{channel}|".encode()
    return hmac.new(key, label + nonce_pc + nonce_phone, hashlib.sha256).digest()


def session_key(key: bytes, channel: str, sender: str, nonce_pc: bytes, nonce_phone: bytes) -> bytes:
    label = f"micrelay|enc|{channel}|{sender}|".encode()
    return hmac.new(key, label + nonce_pc + nonce_phone, hashlib.sha256).digest()


def udp_key(key: bytes, nonce_pc: bytes, nonce_phone: bytes) -> bytes:
    """Clave del UDP del micrófono, propia de la sesión TCP que lo abrió."""
    return hmac.new(key, b"micrelay3|enc|mic-udp|" + nonce_pc + nonce_phone, hashlib.sha256).digest()


def udp_seal(packet: bytes, key: bytes, counter: int) -> bytes:
    """Lo que hace el teléfono con cada datagrama (sirve para los tests). `key` es la de `udp_key`."""
    nonce = b"\0\0\0\0" + counter.to_bytes(8, "big")
    return nonce + AESGCM(key).encrypt(nonce, packet, None)


def udp_open(packet: bytes, key: bytes) -> tuple[int, bytes] | None:
    """(contador, datagrama) si viene de la sesión de `key`; None si no."""
    if not key or len(packet) <= UDP_NONCE_SIZE + GCM_TAG_SIZE or packet[:4] != b"\0\0\0\0":
        return None
    try:
        plain = AESGCM(key).decrypt(packet[:UDP_NONCE_SIZE], packet[UDP_NONCE_SIZE:], None)
    except InvalidTag:
        return None
    return int.from_bytes(packet[4:UDP_NONCE_SIZE], "big"), plain


class ReplayWindow:
    """Ventana deslizante de contadores (como IPsec): acepta cada contador una sola vez y descarta los
    que quedaron más de `size` atrás del más alto visto."""

    def __init__(self, size: int = 256) -> None:
        self.size = size
        self.top = -1
        self._seen = 0           # bit i = se vio top - i

    def accept(self, counter: int) -> bool:
        if counter > self.top:
            shift = counter - self.top
            self._seen = ((self._seen << shift) | 1) & ((1 << self.size) - 1) if shift < self.size else 1
            self.top = counter
            return True
        back = self.top - counter
        if back >= self.size or self._seen >> back & 1:
            return False
        self._seen |= 1 << back
        return True


class SecureSocket:
    """Un socket TCP con registros AES-GCM: `recv` y `sendall` como los de siempre.

    Lo demás (timeouts, opciones, shutdown, close) pasa directo al socket. Un timeout en medio
    de un registro no pierde nada: lo leído queda guardado para la próxima llamada.
    """

    def __init__(self, sock: socket.socket, send_key: bytes, recv_key: bytes, udp_key: bytes = b"") -> None:
        self.udp_key = udp_key       # clave del UDP de esta sesión (solo la del canal "mic" la usa)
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
        phone_nonce = answer[MAC_SIZE:]
        if not hmac.compare_digest(answer[:MAC_SIZE], response(key, "phone", channel, nonce, phone_nonce)):
            return None
        conn.sendall(response(key, "pc", channel, nonce, phone_nonce))
        secure = SecureSocket(conn, session_key(key, channel, "pc", nonce, phone_nonce),
                              session_key(key, channel, "phone", nonce, phone_nonce),
                              udp_key(key, nonce, phone_nonce))
        got = b""
        while len(got) < len(CONFIRM):
            chunk = secure.recv(len(CONFIRM) - len(got))
            if not chunk:
                return None
            got += chunk
        return secure if hmac.compare_digest(got, CONFIRM) else None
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
    conn.sendall(response(key, "phone", channel, nonce, phone_nonce) + phone_nonce)
    if not hmac.compare_digest(_read_exact(conn, MAC_SIZE), response(key, "pc", channel, nonce, phone_nonce)):
        raise ConnectionError("la PC no tiene la clave de este emparejamiento")
    secure = SecureSocket(conn, session_key(key, channel, "phone", nonce, phone_nonce),
                          session_key(key, channel, "pc", nonce, phone_nonce), udp_key(key, nonce, phone_nonce))
    secure.sendall(CONFIRM)
    return secure


def _close(conn: socket.socket) -> None:
    try:
        conn.shutdown(socket.SHUT_RDWR)
    except OSError:
        pass
    conn.close()


def accept_async(conn: socket.socket, addr, channel: str, on_ok: Callable[[SecureSocket, tuple], None],
                 on_fail: Callable[[str], None]) -> None:
    """Autentica en un hilo aparte (el bucle de accept no se traba) y entrega la conexión cifrada si pasó.

    Hay un tope de handshakes en curso: si alguien abre conexiones sin parar, las de más se cierran sin
    crear hilos. Los rechazos se anotan con `on_fail` como mucho una vez cada FAIL_LOG_EVERY_S por IP,
    con la cantidad de intentos (texto como "3 intentos") para no tapar el registro.
    """
    if not _pending.acquire(blocking=False):
        _close(conn)
        _note_fail(addr[0], on_fail)
        return

    def run() -> None:
        try:
            secure = server_handshake(conn, channel)
        finally:
            _pending.release()
        if secure is not None:
            on_ok(secure, addr)
        else:
            _close(conn)
            _note_fail(addr[0], on_fail)

    threading.Thread(target=run, daemon=True, name=f"auth-{channel}").start()


def _note_fail(peer: str, on_fail: Callable[[str], None]) -> None:
    now = time.monotonic()
    with _fails_lock:
        last, count = _fails.get(peer, (-1e9, 0))
        count += 1
        if now - last < FAIL_LOG_EVERY_S:
            _fails[peer] = [last, count]
            return
        _fails[peer] = [now, 0]
        if len(_fails) > 256:     # que no crezca para siempre con IPs que no vuelven
            for ip in [ip for ip, (t, _) in _fails.items() if now - t > FAIL_LOG_EVERY_S]:
                _fails.pop(ip, None)
    on_fail(peer if count == 1 else f"{peer} ({count} intentos)")
