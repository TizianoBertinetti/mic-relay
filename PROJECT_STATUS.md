# PROJECT_STATUS: Mic Relay

*Actualizado: 3/12/2026.* App de PC en Rust (`pc-rust/`) y app Android en Kotlin/Compose (`android/`).
Funciones y protocolo en [README.md](README.md); reglas de trabajo en [AGENTS.md](AGENTS.md).

## Estado

Funcionan en código micrófono, cámara, parlante, control remoto y efectos de voz, con emparejamiento y cifrado
`MRA3`. Hay tests automáticos de protocolo y lógica en las dos apps.

Los arreglos de diciembre de 2026 se probaron a mano con un teléfono (3/12/2026) y funcionan.

## Para probar a mano ante cambios grandes

1. Cámara en H.264 y H.265, con un corte de WiFi en el medio.
2. Iniciar y detener varias veces cada canal: tiene que quedar una sola conexión.
3. Desconectar y reconectar la salida de audio de la PC con el micrófono transmitiendo.
4. PC cerrada más de 2 minutos con el teléfono bloqueado: cuánto tarda en reconectar.
5. Enlace de OBS (fuente Navegador) con `127.0.0.1`.
6. «Revocar teléfonos» y volver a emparejar.
7. App Android: las tres pestañas, en tema claro y oscuro.

## Pendiente

- Capturas del README (`docs/screenshots/`).
- Release de Android firmado con R8; instalador de PC.
- Android: los mensajes de estado y error de los servicios siguen en el código.
- Android: seguir a la PC cuando cambia de IP solo funciona con la app abierta. Falta probarlo con un teléfono,
  igual que los textos movidos a recursos.
- PC: callbacks de audio sin mutex ni reservas (medir cortes antes), revisar a fondo efectos de voz y atajos de
  teclado.
- Protocolo: no hay secreto hacia adelante (requeriría un `MRA4`) ni clave por dispositivo.
