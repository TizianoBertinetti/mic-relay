"""Configuración persistente de Mic Relay (JSON en %APPDATA%) e inicio automático con Windows."""

from __future__ import annotations

import json
import os
import sys
from dataclasses import asdict, dataclass, field, fields
from pathlib import Path

try:
    import winreg
except ImportError:  # no es Windows
    winreg = None

APP_NAME = "MicRelay"
CONFIG_DIR = Path(os.environ.get("APPDATA", Path.home())) / APP_NAME
CONFIG_FILE = CONFIG_DIR / "config.json"
_RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"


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
        try:
            raw = json.loads(CONFIG_FILE.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return cls()
        known = {f.name: f.type for f in fields(cls)}
        return cls(**{k: v for k, v in raw.items() if k in known})

    def save(self) -> None:
        CONFIG_DIR.mkdir(parents=True, exist_ok=True)
        CONFIG_FILE.write_text(json.dumps(asdict(self), indent=2, ensure_ascii=False), encoding="utf-8")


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
