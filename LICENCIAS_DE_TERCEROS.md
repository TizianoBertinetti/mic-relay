# Licencias de terceros

El código de Mic Relay es MIT (ver `LICENSE`). Usa estas bibliotecas, cada una con su licencia:

## PC (Python)

| Biblioteca | Licencia | Nota para quien distribuya un binario |
|---|---|---|
| PySide6 (Qt) | LGPL v3 | Se usa como biblioteca dinámica, sin modificar. Quien reparta un ejecutable tiene que permitir reemplazar Qt y PySide6 e incluir el texto de la LGPL. |
| pyvirtualcam | GPL v2 | Si un binario de Mic Relay incluye pyvirtualcam, ese binario en conjunto queda bajo la GPL v2: hay que ofrecer el código fuente (este repositorio) y el texto de la licencia. Instalado con `pip`, como hoy, no hay distribución. |
| PyAV (`av`) | BSD 3 | Las ruedas traen FFmpeg, bajo LGPL v2.1 o posterior. |
| PyAudioWPatch | MIT | Trae PortAudio (MIT). |
| sounddevice | MIT | |
| numpy | BSD 3 | |
| cryptography | Apache 2.0 o BSD 3 | |
| segno | BSD 3 | |

## Android

| Biblioteca | Licencia |
|---|---|
| AndroidX, Jetpack Compose, Kotlin | Apache 2.0 |
| Google Play Services Code Scanner | Términos de Google APIs / Play Services |

Opus y H.264 se codifican con los códecs del sistema (`MediaCodec`): la app no incluye codificadores propios.