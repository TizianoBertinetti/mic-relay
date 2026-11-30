# Licencias de terceros

El código de Mic Relay es MIT (ver `LICENSE`). Usa estas bibliotecas, cada una con su licencia:

## PC (Rust)

Todas las dependencias tienen licencias permisivas (sin copyleft). Las directas:

| Biblioteca | Licencia | Para qué |
|---|---|---|
| [CreamUI](https://github.com/sammwyy/creamui) | Apache 2.0 | Interfaz |
| cpal | Apache 2.0 | Audio (salida a VB-Cable y loopback WASAPI) |
| audiopus (libopus) | ISC (libopus: BSD 3) | Opus |
| nnnoiseless (RNNoise) | BSD 3 | Reducción de ruido |
| openh264 | BSD 2 | Decodificación H.264 de respaldo (ver nota) |
| windows, windows-sys | MIT o Apache 2.0 | Media Foundation, DPAPI, registro, atajos |
| aes-gcm, hmac, sha2, subtle, rand | MIT o Apache 2.0 (subtle: BSD 3) | Emparejamiento y cifrado |
| image, qrcode, tray-icon, arboard, serde, serde_json, base64, winres | MIT o Apache 2.0 | Imágenes, QR, bandeja, portapapeles, configuración, ícono |

**Nota sobre H.264:** el decodificador principal es el de Windows (Media Foundation). El de respaldo, OpenH264, se
compila desde su código fuente; la licencia de patentes de H.264 que paga Cisco cubre solo sus binarios oficiales.
Quien distribuya un ejecutable debería tenerlo en cuenta.

## Android

| Biblioteca | Licencia |
|---|---|
| AndroidX, Jetpack Compose, Kotlin | Apache 2.0 |
| Google Play Services Code Scanner | Términos de Google APIs / Play Services |

Opus y H.264 se codifican con los códecs del sistema (`MediaCodec`): la app no incluye codificadores propios.