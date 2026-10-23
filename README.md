# Mic Relay

[![CI](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml)
![Android](https://img.shields.io/badge/Android-8.0%2B-3DDC84?logo=android&logoColor=white)
![Kotlin](https://img.shields.io/badge/Kotlin-Jetpack%20Compose-7F52FF?logo=kotlin&logoColor=white)
![Python](https://img.shields.io/badge/Python-3.12%2B-3776AB?logo=python&logoColor=white)
![PySide6](https://img.shields.io/badge/UI-PySide6%20(Qt)-41CD52?logo=qt&logoColor=white)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

**Usá el micrófono, la cámara y el parlante del celular desde la PC, por WiFi y sin límite de tiempo.**

Mic Relay convierte un teléfono Android en el micrófono y la webcam de una PC con Windows. El celular transmite
audio y video por la red local; la app de escritorio los recibe, les aplica efectos y los entrega como un
micrófono y una cámara más, que Discord, OBS, Zoom, Meet o cualquier juego pueden usar sin configuración extra.

> *English:* Mic Relay turns an Android phone into a low-latency wireless microphone, webcam and speaker for a
> Windows PC. Kotlin/Compose app on the phone, Python/Qt desktop app on the PC, custom TCP/UDP protocols in between.

<!-- Capturas: ver docs/screenshots/README.md -->
| Escritorio | Celular |
|---|---|
| ![Sección Conexión de la app de PC](docs/screenshots/pc-conexion.png) | ![Pantalla principal de la app Android](docs/screenshots/android-inicio.png) |

---

## Índice

- [Características](#características)
- [Arquitectura](#arquitectura)
- [Instalación](#instalación)
- [Uso](#uso)
- [Protocolos](#protocolos)
- [Pruebas](#pruebas)
- [Estructura del proyecto](#estructura-del-proyecto)
- [Decisiones técnicas](#decisiones-técnicas)

## Características

**Audio**
- Micrófono del teléfono como micrófono de la PC a través de un cable de audio virtual (VB-Cable).
- Tres modos de transmisión: **PCM por TCP** (máxima calidad), **Opus por TCP** (~10 veces menos datos) y
  **Opus por UDP** (la menor demora, con ocultamiento de paquetes perdidos).
- **Búfer de jitter adaptativo:** la latencia sube sola cuando la red se pone inestable y vuelve a bajar
  cuando se normaliza.
- **Efectos de voz** estilo "Sonar": ecualizador de 5 bandas con curva de respuesta, pasa-altos/pasa-bajos,
  reducción de ruido, puerta de ruido, compresor y limitador. Diez preajustes, favoritos, preajustes propios y
  grabación de prueba para comparar con y sin efectos.

**Video**
- Cámara trasera o frontal hasta **4K** con codificación **H.264 por hardware** (o JPEG).
- Salida a **OBS Virtual Camera** (sirve como webcam en cualquier app) y enlace MJPEG local para una fuente
  *Navegador* de OBS.
- Rotación, espejo y resolución/fps de salida configurables en vivo.

**Parlante**
- El audio de la PC suena también en el teléfono (captura *loopback* de WASAPI).

**Comodidad**
- **Descubrimiento automático:** la PC se anuncia en la red y el teléfono la encuentra sin escribir la IP.
- **Emparejamiento por QR** (`micrelay://pair?...`), leído desde la app o con la cámara del sistema. El QR lleva una
  clave secreta: los cinco canales piden un reto HMAC con esa clave y la PC rechaza a cualquier otro teléfono
  (ver `pc/auth.py`); la PC también prueba que tiene la clave. Después todo viaja cifrado con AES-256-GCM (claves por sesión y por sentido). El UDP del micrófono usa la clave de una sesión TCP que queda abierta mientras dura el audio, con un contador que la PC no acepta dos veces.
- **Control remoto:** desde la PC se inicia/detiene la cámara, el micrófono y el parlante del teléfono y se
  cambia lente, resolución, fps, códec y modo de audio.
- Reconexión automática, servicio en primer plano para sesiones largas, bandeja del sistema e inicio con Windows.

**Interfaz**
- App de escritorio con estilo propio inspirado en el papel washi (tonos de papel y tinta, acentos bermellón y
  pestañas de índice), con tema claro y oscuro. Comparte el lenguaje visual con Streamer Hub.

## Arquitectura

```mermaid
flowchart LR
    subgraph Phone["Celular · Android (Kotlin + Compose)"]
        MIC[StreamService<br/>AudioRecord → PCM / Opus]
        CAM[VideoService<br/>CameraX → H.264 / JPEG]
        SPKA[SpeakerService<br/>AudioTrack]
        CTLA[ControlService<br/>JSON por líneas]
        DISC[Discovery<br/>escucha UDP 5010]
    end

    subgraph PC["PC · Windows (Python + PySide6)"]
        ENG[mic_core.Engine<br/>jitter buffer + voice_fx]
        VID[video_core.VideoEngine<br/>PyAV decode]
        SPK[spk_core.SpeakerEngine<br/>loopback WASAPI]
        CTL[control_core.ControlServer]
        BEA[discovery.Beacon]
        UI[mic_hub.pyw<br/>interfaz Qt]
    end

    MIC -- "TCP/UDP 5005" --> ENG
    CAM -- "TCP 5006" --> VID
    SPK -- "TCP 5008" --> SPKA
    CTLA <-- "TCP 5009" --> CTL
    BEA -- "UDP broadcast 5010" --> DISC

    ENG --> VBC[(VB-Cable<br/>micrófono virtual)]
    VID --> VCAM[(OBS Virtual Camera)]
    VID --> HTTP[(MJPEG http://127.0.0.1:5007)]
    UI --- ENG & VID & SPK & CTL & BEA
```

La app de PC separa los **motores sin interfaz** (`mic_core`, `video_core`, `spk_core`, `control_core`,
`discovery`, `voice_fx`) de la **interfaz Qt** (`pc/ui/`). Los motores se comunican con la UI mediante una
única función `emit(kind, **datos)`, lo que permite reutilizarlos en el receptor de consola y probarlos sin
abrir ventanas.

## Instalación

### Requisitos

| | |
|---|---|
| PC | Windows 10/11, Python 3.12+, [VB-Cable](https://vb-audio.com/Cable/) (gratis) |
| Cámara virtual (opcional) | [OBS Studio](https://obsproject.com/download) (incluye *OBS Virtual Camera*) |
| Celular | Android 8.0+ (Opus requiere Android 10+) |
| Red | PC y celular en la misma red WiFi, o USB con `adb reverse` |

### PC

1. Instalá VB-Cable. Crea la salida `CABLE Input` y el micrófono `CABLE Output`.
2. Abrí `pc\Abrir Mic Relay.bat`: instala las dependencias la primera vez y abre la interfaz.
   La primera vez, permití Python en el Firewall de Windows para **redes privadas**.
3. En Discord/OBS/etc. elegí **CABLE Output** como micrófono.
4. Para la cámara, activá «Enviar a la cámara virtual» y elegí **OBS Virtual Camera** como webcam.

Instalación manual:

```bash
cd pc
python -m pip install -r requirements.txt
pythonw mic_hub.pyw            # interfaz
python mic_receiver.py --list  # receptor de consola, sin interfaz
```

### Celular

Con Android Studio abrí la carpeta `android/`, o desde la terminal:

```bash
cd android
./gradlew assembleDebug        # APK en app/build/outputs/apk/debug/
```

Cada ejecución de la [CI](.github/workflows/ci.yml) también publica el APK de depuración como artefacto.

## Uso

1. Abrí la app de PC: empieza a escuchar sola y se anuncia en la red.
2. Abrí la app en el celular y escaneá el QR de la sección Conexión (una sola vez: después la PC aparece sola
   en «PCs encontradas»).
3. Tocá **Iniciar micrófono** y/o **Iniciar cámara**.
4. Para sesiones largas, tocá «Evitar que Android corte la transmisión» y permití la excepción de batería.

### Secciones de la app de PC

| Sección | Qué hay |
|---|---|
| Conexión | Iniciar/detener el receptor, IP, QR, vúmetro, volumen y silencio |
| Audio | Salida (por defecto `CABLE Input`), tono de prueba, latencia |
| Voz | Efectos del micrófono: preajustes, ecualizador de 5 bandas, ruido, puerta, compresor |
| Cámara | Vista previa, girar/espejar, cámara virtual y enlace para OBS |
| Parlante | El audio de la PC suena en el teléfono |
| Control | Manejo remoto del teléfono |
| Registro | Conexiones y desconexiones |
| Ajustes | Tema claro/oscuro, puertos, descubrimiento, bandeja, inicio con Windows |

La configuración se guarda en `%APPDATA%\MicRelay\config.json`.

### Receptor de consola

```bash
python pc/mic_receiver.py --port 5005 --device "CABLE" --latency 60 --gain 1.0
```

### Por USB (menor latencia)

```bash
adb reverse tcp:5005 tcp:5005
adb reverse tcp:5006 tcp:5006
```

y en la app usá la IP `127.0.0.1`.

## Protocolos

Todos los enteros van en *big endian*; el audio es PCM 16-bit *little endian* mono.

Cada conexión TCP empieza con el emparejamiento `MRA3` (detalle en `pc/auth.py`): la PC manda `MRA3` + su reto
(16 bytes), el teléfono contesta HMAC-SHA256 de la clave sobre el canal y los dos retos (32 bytes) + su reto, la PC
contesta su propia prueba (32 bytes) y el teléfono abre con un registro cifrado `MRA3 ok`. Desde ahí, lo que
dice la tabla viaja dentro de registros AES-256-GCM: largo (u32) + cifrado + etiqueta (16 bytes).

| Canal | Puerto | Transporte | Formato |
|---|---|---|---|
| Micrófono | 5005 | TCP | `MIC1` + rate (u32) + canales (u8) + bits (u8), luego PCM sin fin |
| | | TCP | `MIC2` + lo mismo + códec (u8: 0 = PCM, 1 = Opus, 2 = Opus por UDP); con Opus, cada paquete va precedido de su largo (u16) |
| | | UDP | con el códec 2: nonce (4 bytes en cero + contador u64) + AES-256-GCM de `MU` + seq (u16) + paquete Opus de 20 ms a 48 kHz, con la clave UDP de esa sesión TCP |
| Cámara | 5006 | TCP | `CAM2` + códec (u8: 0 = JPEG, 1 = H.264); por paquete `>IHB` (largo, rotación, flags) + datos |
| Enlace OBS | 5007 | HTTP | MJPEG en `http://127.0.0.1:5007/` |
| Parlante | 5008 | TCP | `SPK1` + rate (u32) + canales (u8) + bits (u8), luego PCM entrelazado |
| Control | 5009 | TCP | JSON, un mensaje por línea (`hello`, `state`, `result` / `camera`, `mic`, `speaker`, `get_state`) |
| Descubrimiento | 5010 | UDP broadcast | `{"app": "micrelay", "v": 1, "name": ..., "mic": ..., "cam": ..., "spk": ..., "ctl": ..., "id": huella}` cada 2 s |

Los detalles están documentados al principio de cada módulo de `pc/`.

## Pruebas

```bash
# PC (en Linux hace falta libportaudio2: sudo apt install libportaudio2)
pip install -r pc/requirements-dev.txt
pytest            # pruebas
ruff check pc     # lint

# Android
cd android && ./gradlew testDebugUnitTest
```

Las pruebas de PC levantan los servidores reales sobre `127.0.0.1` y hablan los protocolos como lo haría el
teléfono, reemplazando solo la salida de audio:

| Archivo | Qué cubre |
|---|---|
| `test_audio_engine.py` | Receptor de micrófono de punta a punta: PCM `MIC1`/`MIC2`, Opus por TCP y UDP, pérdida y orden de paquetes, cabeceras inválidas, reconexión |
| `test_jitter_buffer.py` | Arranque, *underruns*, crecimiento/tope del objetivo adaptativo y descarte de audio atrasado |
| `test_control.py` | Canal de control: `hello`/`state`/`result`, mensajes partidos o juntos, órdenes al teléfono, desconexión |
| `test_voice_fx.py` | Preajustes, cadena de filtros, curva de respuesta y procesamiento real con libavfilter |
| `test_devices.py` | Elección de la salida de audio (VB-Cable, MME primero, claves guardadas) |
| `test_settings.py` | Configuración persistente: valores por defecto, ida y vuelta, archivos viejos o dañados |
| `test_discovery.py` | Anuncio UDP y direcciones de difusión |

En Android se prueban el parseo del enlace de emparejamiento, la autenticación y la elección de
resolución/fps de la cámara. La [CI](.github/workflows/ci.yml) corre todo en cada *push* y *pull request*.

## Estructura del proyecto

```
mic-relay/
├── android/                    App Android (Kotlin, Jetpack Compose, CameraX)
│   └── app/src/
│       ├── main/java/com/micrelay/
│       │   ├── MainActivity.kt     UI
│       │   ├── StreamService.kt    micrófono (PCM / Opus, TCP / UDP)
│       │   ├── VideoService.kt     cámara (H.264 / JPEG)
│       │   ├── SpeakerService.kt   parlante
│       │   ├── ControlService.kt   control remoto desde la PC
│       │   ├── Discovery.kt        PCs encontradas en la red
│       │   ├── Pairing.kt          QR / enlace micrelay://pair
│       │   └── Auth.kt, CameraCaps.kt, MicDevices.kt
│       └── test/                   pruebas unitarias (JUnit)
├── pc/                         App de escritorio (Python, PySide6)
│   ├── mic_hub.pyw                 punto de entrada con interfaz
│   ├── mic_receiver.py             receptor de consola
│   ├── mic_core.py                 motor de audio + jitter buffer
│   ├── voice_fx.py                 efectos de voz (libavfilter)
│   ├── video_core.py               motor de video y salidas
│   ├── spk_core.py                 parlante (loopback WASAPI)
│   ├── control_core.py             canal de control
│   ├── discovery.py                anuncio en la red
│   ├── settings.py                 configuración persistente
│   ├── ui/                         interfaz Qt
│   └── tests/                      pruebas (pytest)
├── docs/screenshots/           capturas del README
└── .github/workflows/ci.yml    CI: lint + pruebas + APK
```

## Decisiones técnicas

- **Protocolos propios y simples** en lugar de WebRTC: una cabecera fija y datos crudos alcanzan en una red
  local, mantienen la latencia mínima y son fáciles de depurar con un `nc`.
- **"Último cuadro gana"** en el video: un hilo decodifica todo (H.264 lo exige) y otro procesa solo el cuadro
  más reciente, así la PC nunca acumula atraso.
- **Opus por UDP con números de secuencia:** los paquetes repetidos o fuera de orden se descartan y los
  perdidos se ocultan repitiendo el último sonido atenuado, para evitar clics.
- **Motores sin interfaz** con un callback `emit`, compartidos por la app gráfica y la de consola, y
  testeables sin Qt.
- **Servicios en primer plano** en Android, para que el sistema no corte transmisiones largas con la
  pantalla apagada.

## Licencia

[MIT](LICENSE) © Tiziano Bertinetti

Las bibliotecas que usa tienen sus propias licencias: ver [LICENCIAS_DE_TERCEROS.md](LICENCIAS_DE_TERCEROS.md). Qué datos maneja la app: [POLITICA_DE_PRIVACIDAD.md](POLITICA_DE_PRIVACIDAD.md).
