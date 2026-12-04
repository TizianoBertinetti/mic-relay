# Mic Relay

[![CI](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml)
![Android](https://img.shields.io/badge/Android-8.0%2B-3DDC84?logo=android&logoColor=white)
![Kotlin](https://img.shields.io/badge/Kotlin-Jetpack%20Compose-7F52FF?logo=kotlin&logoColor=white)
![Rust](https://img.shields.io/badge/PC-Rust-B7410E?logo=rust&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D6?logo=windows&logoColor=white)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

**Usá el micrófono, la cámara y el parlante del celular desde la PC, por WiFi y sin límite de tiempo.**

Mic Relay convierte un teléfono Android en el micrófono y la webcam de una PC con Windows. El celular transmite
audio y video por la red local; la app de escritorio los recibe, les aplica efectos y los entrega como un
micrófono y una cámara más, que Discord, OBS, Zoom, Meet o cualquier juego pueden usar sin configuración extra.

> *English:* Mic Relay turns an Android phone into a low-latency wireless microphone, webcam and speaker for a
> Windows PC. Kotlin/Compose app on the phone, a single native Rust executable on the PC, custom encrypted TCP/UDP
> protocols in between.

<!-- Capturas: ver docs/screenshots/README.md. Cuando estén, va acá la tabla Escritorio | Celular. -->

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
- **Efectos de voz** estilo "Sonar", en DSP propio en Rust: ecualizador de 5 bandas con curva de respuesta,
  pasa-altos/pasa-bajos, reducción de ruido con RNNoise, puerta de ruido, compresor y limitador. Diez preajustes,
  favoritos, preajustes propios y grabación de prueba para comparar con y sin efectos.
- **Push-to-talk** con la tecla que elijas (se captura apretándola) y atajos globales para silenciar o cambiar de
  preajuste, con un indicador flotante.

**Video**
- Cualquier cámara o lente del teléfono, hasta **4K** y en 16:9 o 4:3, con codificación **H.264 o H.265 por hardware**
  (o JPEG). En la PC se decodifica por hardware con Media Foundation, con OpenH264 de respaldo.
- Desde la PC se ajustan enfoque (y distancia de foco), exposición, ISO, balance de blancos, anti-parpadeo,
  reducción de ruido, zoom y bitrate.
- Salida a **OBS Virtual Camera** (sirve como webcam en cualquier app) y enlace MJPEG local para una fuente
  *Navegador* de OBS (apagado por defecto; solo atiende a `127.0.0.1` y `localhost`).
- Rotación, espejo y resolución/fps de salida configurables en vivo.

**Parlante**
- El audio de la PC suena también en el teléfono (captura *loopback* de WASAPI).

**Comodidad**
- **Descubrimiento automático:** la PC se anuncia en la red y el teléfono la encuentra sin escribir la IP. Si la PC
  emparejada cambia de IP, la app (abierta) la sigue sola.
- **Emparejamiento por QR** (`micrelay://pair?...`), leído desde la app o con la cámara del sistema. El QR lleva una
  clave secreta: los cinco canales piden un reto HMAC con esa clave y la PC rechaza a cualquier otro teléfono
  (ver `pc-rust/src/auth.rs`); la PC también prueba que tiene la clave. Después todo viaja cifrado con AES-256-GCM (claves por sesión y por sentido). El UDP del micrófono usa la clave de una sesión TCP que queda abierta mientras dura el audio, con un contador que la PC no acepta dos veces.
- **Control remoto:** desde la PC se inicia/detiene la cámara, el micrófono y el parlante del teléfono y se
  cambia cámara, resolución, fps, códec, ajustes de imagen y modo de audio.
- Reconexión automática, servicio en primer plano para sesiones largas, bandeja del sistema e inicio con Windows.
- Si se desconecta la salida de audio de la PC, la app la reabre cuando vuelve. Si el teléfono pasa 2 minutos sin
  encontrar la PC, deja de retener la CPU y el WiFi para cuidar la batería (con la pantalla apagada, reconectar
  puede demorar más).

**Interfaz**
- Las dos apps comparten un estilo propio inspirado en el papel washi (tonos de papel y tinta, acento bermellón),
  con tema claro y oscuro. El contrato visual está en [DESIGN.md](DESIGN.md).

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

    subgraph PC["PC · Windows (Rust, un solo .exe)"]
        ENG[mic.rs<br/>jitter buffer + voice_fx]
        VID[video.rs<br/>Media Foundation / OpenH264]
        SPK[speaker.rs<br/>loopback WASAPI]
        CTL[control.rs]
        BEA[discovery.rs]
        UI[ui/<br/>interfaz CreamUI]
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

La app de PC separa los **motores sin interfaz** (`mic`, `video`, `speaker`, `control`, `discovery`, `voice_fx`)
de la **interfaz** (`pc-rust/src/ui/`, hecha con [CreamUI](https://github.com/sammwyy/creamui)). Los motores le
avisan a la interfaz por eventos, así se reutilizan en el receptor de consola y se prueban sin abrir ventanas.

## Instalación

### Requisitos

| | |
|---|---|
| PC | Windows 10/11, procesador con AVX2 (x86-64-v3) y [VB-Cable](https://vb-audio.com/Cable/) (gratis). Para compilar: [Rust](https://rustup.rs) estable |
| Cámara virtual (opcional) | [OBS Studio](https://obsproject.com/download) (incluye *OBS Virtual Camera*) |
| Celular | Android 8.0+ (Opus requiere Android 10+) |
| Red | PC y celular en la misma red WiFi, o USB con `adb reverse` |

### PC

1. Instalá VB-Cable. Crea la salida `CABLE Input` y el micrófono `CABLE Output`.
2. Compilá y abrí la app (es un solo ejecutable, sin instalar nada más):

   ```bash
   cd pc-rust
   cargo build --release           # target/release/mic_relay.exe
   ./target/release/mic_relay.exe
   ```

   La primera vez, permití `mic_relay.exe` en el Firewall de Windows para **redes privadas**.
3. En Discord/OBS/etc. elegí **CABLE Output** como micrófono.
4. Para la cámara, activá «Enviar a la cámara virtual» y elegí **OBS Virtual Camera** como webcam.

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
4. Para sesiones largas, en Ajustes tocá «Evitar cortes de batería en Android» y permití la excepción.
5. Para quitarle el acceso a un teléfono, usá «Revocar teléfonos» o «Clave nueva» en la PC: los que quieran seguir
   conectándose tienen que escanear el QR otra vez.

### Secciones de la app de PC

| Sección | Qué hay |
|---|---|
| Conexión | Iniciar/detener el receptor, IP, QR, vúmetro, volumen y silencio |
| Audio | Salida (por defecto `CABLE Input`), tono de prueba, latencia, push-to-talk y atajos |
| Voz | Efectos del micrófono: preajustes, ecualizador de 5 bandas, ruido, puerta, compresor |
| Cámara | Vista previa, girar/espejar, cámara virtual y enlace para OBS |
| Parlante | El audio de la PC suena en el teléfono |
| Control | Manejo remoto del teléfono: cámara y lente, formato, enfoque, exposición y demás ajustes |
| Registro | Conexiones y desconexiones |
| Ajustes | Tema claro/oscuro, puertos, descubrimiento, bandeja, inicio con Windows |

La configuración se guarda en `%APPDATA%\MicRelay\config.json`. Si la app se cierra por un error interno, queda
anotado en `panic.log`, en la misma carpeta.

### Receptor de consola

```bash
mic_relay.exe --list                                   # salidas de audio disponibles
mic_relay.exe --headless --port 5005 --device "CABLE" --latency 60 --gain 1.0
```

### Por USB (menor latencia)

```bash
adb reverse tcp:5005 tcp:5005   # micrófono
adb reverse tcp:5006 tcp:5006   # cámara
adb reverse tcp:5008 tcp:5008   # parlante
adb reverse tcp:5009 tcp:5009   # control
```

y en la app usá la IP `127.0.0.1`.

## Protocolos

Todos los enteros van en *big endian*; el audio es PCM 16-bit *little endian* mono.

Cada conexión TCP empieza con el emparejamiento `MRA3` (detalle en `pc-rust/src/auth.rs`): la PC manda `MRA3` + su reto
(16 bytes), el teléfono contesta HMAC-SHA256 de la clave sobre el canal y los dos retos (32 bytes) + su reto, la PC
contesta su propia prueba (32 bytes) y el teléfono abre con un registro cifrado `MRA3 ok`. Desde ahí, lo que
dice la tabla viaja dentro de registros AES-256-GCM: largo (u32) + cifrado + etiqueta (16 bytes).

| Canal | Puerto | Transporte | Formato |
|---|---|---|---|
| Micrófono | 5005 | TCP | `MIC1` + rate (u32) + canales (u8) + bits (u8), luego PCM sin fin |
| | | TCP | `MIC2` + lo mismo + códec (u8: 0 = PCM, 1 = Opus, 2 = Opus por UDP); con Opus, cada paquete va precedido de su largo (u16) |
| | | UDP | con el códec 2: nonce (4 bytes en cero + contador u64) + AES-256-GCM de `MU` + seq (u16) + paquete Opus de 20 ms a 48 kHz, con la clave UDP de esa sesión TCP |
| Cámara | 5006 | TCP | `CAM2` + códec (u8: 0 = JPEG, 1 = H.264, 2 = H.265); por paquete `>IHB` (largo, rotación, flags) + datos |
| Enlace OBS | 5007 | HTTP | MJPEG en `http://127.0.0.1:5007/` |
| Parlante | 5008 | TCP | `SPK1` + rate (u32) + canales (u8) + bits (u8), luego PCM entrelazado |
| Control | 5009 | TCP | JSON, un mensaje por línea (`hello`, `state`, `result` / `camera`, `mic`, `speaker`, `get_state`) |
| Descubrimiento | 5010 | UDP broadcast | `{"app": "micrelay", "v": 1, "name": ..., "mic": ..., "cam": ..., "spk": ..., "ctl": ..., "id": huella}` cada 2 s |

Los detalles están documentados al principio de cada módulo de `pc-rust/src/`.

## Pruebas

```bash
cd pc-rust && cargo test                    # PC
cd android && ./gradlew testDebugUnitTest   # Android
```

| Módulo | Qué cubre |
|---|---|
| `auth.rs` | Emparejamiento `MRA3` completo, claves equivocadas o de otro canal, vectores compartidos con Android, ventana anti-replay del UDP |
| `mic.rs` | Receptor de micrófono de punta a punta (PCM `MIC1`), *jitter buffer*, elección de VB-Cable, grabación con y sin efectos |
| `voice_fx.rs` | Cadena de filtros, curva de respuesta, preajustes y archivos de preajustes viejos |
| `video.rs` | Escalado y rotación de cuadros 4K, recorte y conversión de color |
| `settings.rs` | Configuración persistente con la clave cifrada por DPAPI, archivos dañados o de versiones viejas |
| `control.rs`, `discovery.rs` | Canal de control de punta a punta y anuncio en la red |

En Android se prueban el emparejamiento por QR, la autenticación con los mismos vectores que la PC, las órdenes
del control remoto, los errores y la elección de cámara, resolución y fps. La [CI](.github/workflows/ci.yml) corre
todo en cada *push* y *pull request*: la PC en Windows y Android en Linux, con lint y el APK de depuración.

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
├── pc-rust/                    App de escritorio (Rust, un solo .exe)
│   └── src/
│       ├── main.rs                 interfaz o receptor de consola (--headless)
│       ├── auth.rs                 emparejamiento y cifrado MRA3
│       ├── mic.rs                  motor de audio + jitter buffer
│       ├── voice_fx.rs             efectos de voz (DSP propio + RNNoise)
│       ├── video.rs, mf_decoder.rs motor de video, decodificación y salidas
│       ├── speaker.rs              parlante (loopback WASAPI)
│       ├── control.rs              canal de control
│       ├── discovery.rs            anuncio en la red
│       ├── hotkeys.rs              push-to-talk, atajos e indicador flotante
│       ├── settings.rs, tray.rs    configuración (DPAPI) y bandeja del sistema
│       └── ui/                     interfaz CreamUI, una página por sección
├── docs/screenshots/           capturas del README
└── .github/workflows/ci.yml    CI: pruebas de PC (Windows) y Android + lint + APK
```

## Decisiones técnicas

- **Protocolos propios y simples** en lugar de WebRTC: una cabecera fija y datos crudos alcanzan en una red
  local, mantienen la latencia mínima y son fáciles de depurar con un `nc`.
- **"Último cuadro gana"** en el video: un hilo decodifica todo (H.264 lo exige) y otro procesa solo el cuadro
  más reciente, así la PC nunca acumula atraso.
- **Opus por UDP con números de secuencia:** los paquetes repetidos o fuera de orden se descartan y los
  perdidos se ocultan repitiendo el último sonido atenuado, para evitar clics.
- **Motores sin interfaz**, compartidos por la app gráfica y la de consola, y testeables sin abrir ventanas.
- **De Python a Rust** en la PC: la primera versión (PySide6 + PyAV) necesitaba instalar Python y sus dependencias.
  La de Rust es un solo ejecutable, decodifica el video por hardware y mantiene los mismos protocolos y el
  mismo cifrado que la versión anterior.
- **Servicios en primer plano** en Android, para que el sistema no corte transmisiones largas con la
  pantalla apagada.

## Licencia

[MIT](LICENSE) © Tiziano Bertinetti

Las bibliotecas que usa tienen sus propias licencias: ver [LICENCIAS_DE_TERCEROS.md](LICENCIAS_DE_TERCEROS.md). Qué datos maneja la app: [POLITICA_DE_PRIVACIDAD.md](POLITICA_DE_PRIVACIDAD.md).
