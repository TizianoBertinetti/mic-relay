"""Configuración persistente de Mic Relay (JSON en %APPDATA%) e inicio automático con Windows."""

from __future__ import annotations

import base64
import json
import os
import sys
from dataclasses import MISSING, asdict, dataclass, field, fields
from pathlib import Path

try:
    import winreg
except ImportError:  # no es Windows
    winreg = None

APP_NAME = "MicRelay"
CONFIG_DIR = Path(os.environ.get("APPDATA", Path.home())) / APP_NAME
CONFIG_FILE = CONFIG_DIR / "config.json"
_RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
_DPAPI_PREFIX = "dpapi:"
PORT_FIELDS = ("port", "cam_port", "obs_link_port", "speaker_port", "control_port")


def _dpapi(data: bytes, protect: bool) -> bytes | None:
    """Cifra o descifra con DPAPI (solo este usuario de Windows puede leerlo). None si falla."""
    if sys.platform != "win32":
        return None
    import ctypes
    from ctypes import wintypes

    class Blob(ctypes.Structure):
        _fields_ = [("cbData", wintypes.DWORD), ("pbData", ctypes.POINTER(ctypes.c_char))]

    buf = ctypes.create_string_buffer(data, len(data))
    src, out = Blob(len(data), ctypes.cast(buf, ctypes.POINTER(ctypes.c_char))), Blob()
    crypt32, kernel32 = ctypes.windll.crypt32, ctypes.windll.kernel32
    fn = crypt32.CryptProtectData if protect else crypt32.CryptUnprotectData
    if not fn(ctypes.byref(src), None, None, None, None, 0x1, ctypes.byref(out)):   # 0x1: sin interfaz
        return None
    try:
        return ctypes.string_at(out.pbData, out.cbData)
    finally:
        kernel32.LocalFree(out.pbData)


def protect_secret(text: str) -> str:
    """La clave de emparejamiento como se guarda en el JSON: cifrada con DPAPI si se puede."""
    sealed = _dpapi(text.encode("utf-8"), True) if text else None
    return _DPAPI_PREFIX + base64.b64encode(sealed).decode("ascii") if sealed else text


def unprotect_secret(text: str) -> str:
    if not text.startswith(_DPAPI_PREFIX):
        return text                      # vieja (en claro): se cifra al guardar
    plain = _dpapi(base64.b64decode(text[len(_DPAPI_PREFIX):]), False)
    return plain.decode("utf-8") if plain else ""


@dataclass
class Settings:
    port: int = 5005
    device: str = ""            # clave "nombre|API"; vacío = automático (CABLE Input)
    latency_ms: int = 40         # piso del búfer de audio
    jitter_adaptive: bool = True  # el búfer sube y baja solo según la red
    gain_pct: int = 100
    muted: bool = False
    theme: str = "light"
    auto_listen: bool = True    # empezar a escuchar al abrir la app
    close_to_tray: bool = True  # al cerrar la ventana, seguir en la bandeja
    windows_startup: bool = False
    # cámara
    cam_port: int = 5006
    cam_rotation: int = 0       # giro extra en grados (0/90/180/270)
    cam_mirror: bool = False
    cam_out_height: int = 720   # 720 o 1080 (la salida es 16:9)
    cam_out_fps: int = 30       # 30 o 60
    vcam_enabled: bool = False  # enviar a la cámara virtual (OBS Virtual Camera)
    obs_link_enabled: bool = True
    obs_link_port: int = 5007
    # teléfono como parlante
    speaker_enabled: bool = True
    speaker_source: str = ""   # nombre de la salida a capturar; vacío = la predeterminada de Windows
    speaker_port: int = 5008
    # descubrimiento: la PC se anuncia en la red para que el celular la encuentre
    discovery_enabled: bool = True
    control_port: int = 5009
    # emparejamiento: clave secreta que viaja solo en el QR (ver auth.py)
    pair_key: str = ""
    # efectos de voz del micrófono
    voice_enabled: bool = True
    voice_preset: str = "flat"
    voice_favorites: list = field(default_factory=list)
    voice_user: list = field(default_factory=list)      # preajustes propios (dicts)
    voice_custom: dict = field(default_factory=dict)    # el preajuste Custom

    @classmethod
    def load(cls) -> "Settings":
        """Lee la config. Un valor de otro tipo (o un puerto fuera de rango) vuelve a su valor por defecto;
        un JSON roto se guarda aparte como config.json.corrupto en vez de perderse."""
        try:
            raw = json.loads(CONFIG_FILE.read_text(encoding="utf-8"))
        except FileNotFoundError:
            return cls()
        except (OSError, ValueError):
            try:
                CONFIG_FILE.replace(CONFIG_FILE.with_suffix(".json.corrupto"))
            except OSError:
                pass
            return cls()
        if not isinstance(raw, dict):
            return cls()
        values = {}
        for f in fields(cls):
            if f.name not in raw:
                continue
            default = f.default if f.default is not MISSING else f.default_factory()
            value = raw[f.name]
            if type(value) is not type(default) and not (isinstance(default, float) and isinstance(value, int)):
                continue
            if f.name in PORT_FIELDS and not 1024 <= value <= 65535:
                continue
            values[f.name] = value
        settings = cls(**values)
        settings.pair_key = unprotect_secret(settings.pair_key)
        return settings

    def save(self) -> None:
        """Escritura atómica: si se corta a la mitad, queda la config anterior entera."""
        CONFIG_DIR.mkdir(parents=True, exist_ok=True)
        data = asdict(self)
        data["pair_key"] = protect_secret(self.pair_key)
        tmp = CONFIG_FILE.with_suffix(".json.tmp")
        tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False), encoding="utf-8")
        os.replace(tmp, CONFIG_FILE)


def _startup_command() -> str:
    exe = Path(sys.executable)
    pythonw = exe.with_name("pythonw.exe")
    script = Path(__file__).resolve().with_name("mic_hub.pyw")
    return f'"{pythonw if pythonw.exists() else exe}" "{script}" --minimized'


def set_windows_startup(enabled: bool) -> None:
    if winreg is None:
        return
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, _RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
        if enabled:
            winreg.SetValueEx(key, APP_NAME, 0, winreg.REG_SZ, _startup_command())
        else:
            try:
                winreg.DeleteValue(key, APP_NAME)
            except FileNotFoundError:
                pass
