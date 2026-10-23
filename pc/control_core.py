"""Canal de control de Mic Relay (sin interfaz): la PC maneja la app del teléfono.

El teléfono se conecta al puerto de control (TCP) y la conversación es JSON, un mensaje por línea.

Teléfono -> PC:
    {"evt": "hello", "name": "SM-G996B", "caps": {"back": {"sizes": [[1920,1080,30],...], "fps": [15,24,30]},
     "front": {...}}, "mics": [{"key": "15|", "label": "Micrófono del teléfono"}]}
    {"evt": "state", "mic": {"phase": "STREAMING", "detail": "..."}, "cam": {...}, "spk": {...},
     "cfg": {"front": false, "height": 1080, "fps": 30, "codec": "h264", "audio_mode": "pcm", "mic_key": ""}}
    {"evt": "result", "ok": false, "msg": "Abrí la app en el teléfono para iniciar la cámara"}

PC -> teléfono:
    {"cmd": "camera", "action": "start" | "stop" | "set", "front": bool, "height": int, "fps": int, "codec": "h264"|"jpeg"}
    {"cmd": "mic", "action": "start" | "stop" | "set", "mode": "pcm"|"opus"|"udp", "mic": "<key>"}
    {"cmd": "speaker", "action": "start" | "stop"}
    {"cmd": "get_state"}
"""

from __future__ import annotations

import json
import socket
import threading

import auth
from mic_core import AUTH_FAIL, Emit

DEFAULT_CONTROL_PORT = 5009
MAX_LINE = 64 * 1024   # una orden JSON nunca llega a esto; más es un abuso


class ControlServer:
    def __init__(self, emit: Emit) -> None:
        self._emit = emit
        self.state = "stopped"          # stopped | listening | connected
        self.peer = ""
        self.hello: dict = {}
        self.phone_state: dict = {}
        self._server: socket.socket | None = None
        self._accept_thread: threading.Thread | None = None
        self._conn: socket.socket | None = None
        self._send_lock = threading.Lock()
        self._stop = threading.Event()
        self._session_lock = threading.Lock()

    # --- Control ---
    def start(self, port: int) -> None:
        if self._server is not None:
            return
        server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            server.bind(("0.0.0.0", port))
            server.listen(1)
            server.settimeout(0.5)
        except OSError:
            server.close()
            raise
        self._server = server
        self._stop.clear()
        self._accept_thread = threading.Thread(target=self._accept_loop, args=(server,), daemon=True)
        self._accept_thread.start()
        self._set_state("listening", "")

    def stop(self) -> None:
        if self._server is None:
            return
        self._stop.set()
        self._drop(self._conn)
        server, self._server = self._server, None
        server.close()
        if self._accept_thread is not None:
            self._accept_thread.join(timeout=2)
        self._accept_thread = None
        self._set_state("stopped", "")

    def send(self, message: dict) -> bool:
        """Manda una orden al teléfono. False si no hay conexión."""
        conn = self._conn
        if conn is None:
            return False
        data = (json.dumps(message, ensure_ascii=False) + "\n").encode("utf-8")
        try:
            with self._send_lock:
                conn.sendall(data)
            return True
        except OSError:
            self._drop(conn)
            return False

    # --- Internos ---
    def _set_state(self, state: str, detail: str) -> None:
        self.state = state
        self._emit("state", state=state, detail=detail)

    def _drop(self, conn: socket.socket | None) -> None:
        if conn is None:
            return
        try:
            conn.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        conn.close()

    def _accept_loop(self, server: socket.socket) -> None:
        while not self._stop.is_set():
            try:
                conn, addr = server.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            auth.accept_async(conn, addr, "ctl", self._start_session, self._auth_failed)

    def drop_sessions(self) -> None:
        """Corta la conexión del teléfono (al cambiar la clave): tiene que volver a emparejarse."""
        with self._session_lock:
            self._drop(self._conn)

    def _start_session(self, conn: socket.socket, addr) -> None:
        with self._session_lock:
            if self._stop.is_set():
                conn.close()
                return
            self._drop(self._conn)  # un teléfono nuevo reemplaza al anterior
            self._conn = conn
        threading.Thread(target=self._read_loop, args=(conn, addr[0]), daemon=True).start()

    def _auth_failed(self, peer: str) -> None:
        self._emit("log", level="warn", text=f"Control: {peer}: {AUTH_FAIL}")

    def _read_loop(self, conn: socket.socket, peer: str) -> None:
        conn.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
        conn.settimeout(20.0)  # el teléfono manda su estado al menos cada pocos segundos
        buffer = b""
        try:
            while not self._stop.is_set():
                chunk = conn.recv(4096)
                if not chunk:
                    break
                buffer += chunk
                if len(buffer) > MAX_LINE and b"\n" not in buffer:
                    break  # una orden no puede ser tan larga: se corta la conexión
                while b"\n" in buffer:
                    line, buffer = buffer.split(b"\n", 1)
                    if line.strip():
                        self._handle(json.loads(line.decode("utf-8")), peer, conn)
        except (OSError, ValueError):
            pass
        finally:
            self._drop(conn)
            if self._conn is conn:
                self._conn = None
                self.peer, self.hello, self.phone_state = "", {}, {}
                if not self._stop.is_set():
                    self._set_state("listening", "")
                    self._emit("log", level="warn", text=f"Control: {peer} desconectado")

    def _handle(self, msg: dict, peer: str, conn: socket.socket) -> None:
        evt = msg.get("evt")
        if evt == "hello":
            self.peer, self.hello = peer, msg
            self._set_state("connected", peer)
            self._emit("log", level="ok", text=f"Control: {peer} conectado ({msg.get('name', 'teléfono')})")
            self._emit("hello", data=msg)
        elif evt == "state":
            self.phone_state = msg
            self._emit("phone_state", data=msg)
        elif evt == "result":
            self._emit("result", ok=bool(msg.get("ok")), msg=str(msg.get("msg", "")))
