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
| windows, windows-sys | MIT o Apache 2.0 | Media Foundation, DPAPI, registro, atajos |
| aes-gcm, hmac, sha2, subtle, rand | MIT o Apache 2.0 (subtle: BSD 3) | Emparejamiento y cifrado |
| image, qrcode, tray-icon, arboard, serde, serde_json, base64, winres | MIT o Apache 2.0 | Imágenes, QR, bandeja, portapapeles, configuración, ícono |

El `.exe` lleva adentro el modelo que separa a la persona del fondo: MediaPipe Selfie Segmentation, de The MediaPipe
Authors (Apache 2.0).

## H.264 y H.265

Mic Relay **no incluye ningún códec de video**. En la PC decodifica con los de Windows (Media Foundation) y el
teléfono codifica con los de Android (`MediaCodec`).

Hasta antes de la primera versión publicada, la PC traía OpenH264 como decodificador de respaldo, compilado desde su
código fuente. La licencia BSD de ese código no incluye las patentes de H.264, y la licencia de patentes que paga
Cisco cubre solo los binarios que distribuye Cisco, no uno compilado acá y metido en el `.exe`. Como el decodificador
principal ya era el de Windows, se sacó del programa. Lo que se pierde: en un Windows sin el decodificador H.264
(ediciones N sin el «Media Feature Pack») la cámara solo funciona en JPEG (no se probó en una edición N). Esto es una decisión técnica, no
asesoramiento legal.

## Textos completos

El paquete de cada versión trae `AVISOS_DE_TERCEROS.txt`, con las bibliotecas que van adentro del `.exe` y del APK
(también las indirectas) y los textos de sus licencias. Lo genera `scripts/avisos.py` al empaquetar.

## Android

| Biblioteca | Licencia |
|---|---|
| AndroidX, Jetpack Compose, Kotlin | Apache 2.0 |
| Google Play Services Code Scanner | Términos de Google APIs / Play Services |

Opus, H.264 y H.265 se codifican con los códecs del sistema (`MediaCodec`): la app no incluye codificadores propios.