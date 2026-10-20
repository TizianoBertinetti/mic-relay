#!/usr/bin/env python
"""Mic Relay - receptor por línea de comandos (la interfaz gráfica es mic_hub.pyw)."""

from __future__ import annotations

import argparse
import sys
import time

import auth
from mic_core import DEFAULT_PORT, Engine, find_cable, list_outputs, local_ips
from settings import Settings

MARKS = {"ok": "○", "warn": "△", "error": "×", "idle": "-"}


def main() -> None:
    p = argparse.ArgumentParser(description="Receptor de micrófono Android -> PC")
    p.add_argument("--port", type=int, default=DEFAULT_PORT)
    p.add_argument("--device", help="índice o parte del nombre de la salida (por defecto: CABLE Input)")
    p.add_argument("--latency", type=int, default=60, help="búfer objetivo en ms (default 60)")
    p.add_argument("--gain", type=float, default=1.0, help="ganancia del micrófono (default 1.0)")
    p.add_argument("--list", action="store_true", help="listar dispositivos de salida y salir")
    args = p.parse_args()

    devices = list_outputs()
    if args.list:
        for d in devices:
            print(f"{d.index:3d}  {d.label}")
        return

    device = None
    if args.device:
        hint = args.device.lower()
        device = next((d for d in devices if str(d.index) == args.device or hint in d.name.lower()), None)
        if device is None:
            sys.exit(f"No encontré ninguna salida que contenga '{args.device}'. Usá --list.")
    else:
        device = find_cable(devices)
        if device is None:
            sys.exit("No encontré 'CABLE Input' (VB-Cable). Instalalo o elegí una salida con --device.")

    # La misma clave que la app de escritorio: el teléfono emparejado con su QR también entra acá
    settings = Settings.load()
    if not auth.decode_key(settings.pair_key):
        sys.exit("Falta emparejar: abrí Mic Relay (mic_hub.pyw) una vez y escaneá su QR con el teléfono.")
    auth.set_key(settings.pair_key)

    engine = Engine(lambda kind, **d: print(f"{MARKS.get(d.get('level'), ' ')} {d['text']}") if kind == "log" else None)
    engine.gain, engine.latency_ms = args.gain, args.latency
    try:
        engine.start(args.port, device)
    except OSError as exc:
        sys.exit(f"No se pudo abrir el puerto {args.port}: {exc}")
    print("IP(s) de esta PC para la app: " + ", ".join(local_ips()) + "\nCtrl+C para salir.\n")
    try:
        while True:
            time.sleep(1)
    except KeyboardInterrupt:
        print()
    finally:
        engine.stop()


if __name__ == "__main__":
    main()
