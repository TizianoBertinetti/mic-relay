# Mic Relay

[![CI](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml)
![Android](https://img.shields.io/badge/Android-8.0%2B-3DDC84?logo=android&logoColor=white)
![Kotlin](https://img.shields.io/badge/Kotlin-Jetpack%20Compose-7F52FF?logo=kotlin&logoColor=white)
![Rust](https://img.shields.io/badge/PC-Rust-B7410E?logo=rust&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D6?logo=windows&logoColor=white)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

Usá el micrófono, la cámara y el parlante del celular desde la PC, por WiFi y sin límite de tiempo.

Mic Relay convierte un teléfono Android en el micrófono y la webcam de una PC con Windows. El celular transmite audio y video por la red local; la app de escritorio los recibe, les aplica efectos y los entrega como un micrófono y una cámara más, que Discord, OBS, Zoom, Meet o cualquier juego pueden usar sin configuración extra.

> English: Mic Relay turns an Android phone into a low-latency wireless microphone, webcam and speaker for a Windows PC. Kotlin/Compose app on the phone, a single native Rust executable on the PC, custom encrypted TCP/UDP protocols in between.

<table>
  <tr>
    <td><img src="docs/screenshots/android-inicio.png" alt="Mic Relay en Android: Inicio y controles"></td>
    <td><img src="docs/screenshots/android-camara.png" alt="Mic Relay en Android: Cámara, resolución y códec"></td>
  </tr>
  <tr>
    <td align="center"><sub>Inicio y controles en Android</sub></td>
    <td align="center"><sub>Ajustes de cámara hasta 4K (H.264 / H.265)</sub></td>
  </tr>
</table>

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

| Área | Qué hace |
|---|---|
| Audio | Micrófono del teléfono como micrófono de la PC vía VB-Cable. Tres modos de transmisión: PCM por TCP (máxima calidad), Opus por TCP (~10 veces menos datos) y Opus por UDP (menor demora, con ocultamiento de paquetes perdidos). Búfer de jitter adaptativo que sube la latencia si la red se vuelve inestable y vuelve a bajar cuando se normaliza. |
| Efectos de voz (DSP) | Cadena en Rust estilo "Sonar": ecualizador de 5 bandas con curva de respuesta, pasa-altos/pasa-bajos, reducción de ruido con RNNoise, puerta de ruido, compresor y limitador. Incluye 10 preajustes, favoritos, preajustes propios y grabación de prueba para comparar con y sin efectos. |
| Atajos y push-to-talk | Push-to-talk con la tecla que elijas (se captura apretándola) y atajos globales para silenciar o cambiar de preajuste, con indicador flotante. |
| Video y cámara virtual | Cualquier cámara o lente del teléfono, hasta 4K en 16:9 o 4:3, con codificación H.264 o H.265 por hardware (o JPEG). En la PC decodifica por hardware con Media Foundation (OpenH264 de respaldo), con control remoto de enfoque, exposición, ISO, balance de blancos, anti-parpadeo, reducción de ruido, zoom, bitrate, rotación y espejo. Salida a OBS Virtual Camera y enlace MJPEG local (`127.0.0.1` / `localhost`, apagado por defecto). |
| Parlante | El audio de la PC suena también en el teléfono mediante captura loopback de WASAPI. |
| Descubrimiento y QR | La PC se anuncia en la red y el teléfono la encuentra sin escribir la IP (si cambia de IP, la app abierta la sigue sola). Emparejamiento por QR (`micrelay://pair?...`) con reto HMAC mutuo y cifrado AES-256-GCM en los cinco canales. |
| Resiliencia e interfaz | Reconexión automática, servicio en primer plano, bandeja del sistema e inicio con Windows. Si el teléfono pasa 2 minutos sin encontrar la PC libera CPU y WiFi para cuidar la batería. Ambas apps comparten estilo propio inspirado en papel washi (tema claro y oscuro, contrato en [DESIGN.md](DESIGN.md)). |

## Arquitectura

```mermaid
flowchart LR
    subgraph Phone["Celular Android (Kotlin y Compose)"]
        MIC["StreamService: AudioRecord a PCM u Opus"]
        CAM["VideoService: CameraX a H.264 o JPEG"]
        SPKA["SpeakerService: AudioTrack"]
        CTLA["ControlService: JSON por líneas"]
        DISC["Discovery: escucha UDP 5010"]
    end

    subgraph PC["PC Windows (Rust, un solo .exe)"]
        ENG["mic.rs: jitter buffer y voice_fx"]
        VID["video.rs: Media Foundation / OpenH264"]
        SPK["speaker.rs: loopback WASAPI"]
        CTL["control.rs"]
        BEA["discovery.rs"]
        UI["ui/: interfaz CreamUI"]
    end

    MIC -->|"TCP/UDP 5005"| ENG
    CAM -->|"TCP 5006"| VID
    SPK -->|"TCP 5008"| SPKA
    CTLA <-->|"TCP 5009"| CTL
    BEA -->|"UDP broadcast 5010"| DISC

    ENG --> VBC["VB-Cable (micrófono virtual)"]
    VID --> VCAM["OBS Virtual Camera"]
    VID --> HTTP["MJPEG http://127.0.0.1:5007"]
    UI --- ENG
    UI --- VID
    UI --- SPK
    UI --- CTL
    UI --- BEA
```

La app de PC separa los motores sin interfaz (`mic`, `video`, `speaker`, `control`, `discovery`, `voice_fx`) de la interfaz (`pc-rust/src/ui/`, hecha con [CreamUI](https://github.com/sammwyy/creamui)). Los motores le avisan a la interfaz por eventos, así se reutilizan en el receptor de consola y se prueban sin abrir ventanas.

## Instalación

### Requisitos

| | |
|---|---|
| PC | Windows 10/11, procesador con AVX2 (x86-64-v3) y [VB-Cable](https://vb-audio.com/Cable/) (gratis). Para compilar: [Rust](https://rustup.rs) estable |
| Cámara virtual (opcional) | [OBS Studio](https://obsproject.com/download) (incluye OBS Virtual Camera) |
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

   La primera vez, permití `mic_relay.exe` en el Firewall de Windows para redes privadas.
3. En Discord, OBS o la app que uses elegí `CABLE Output` como micrófono.
4. Para la cámara, en la fila Cámara marcá "Mostrarla como webcam" y elegí `OBS Virtual Camera` como webcam.

### Celular

Con Android Studio abrí la carpeta `android/`, o desde la terminal:

```bash
cd android
./gradlew assembleDebug        # APK en app/build/outputs/apk/debug/
```

Con la app ya compilada, el `.exe` de la PC la lleva adentro (ver abajo) y la instala por USB: fila Teléfono, "Instalar por USB".

Cada ejecución de la [CI](.github/workflows/ci.yml) también publica el APK de depuración como artefacto.

## Uso

1. Abrí la app de PC: empieza a escuchar sola y se anuncia en la red.
2. Abrí la app en el celular y escaneá el QR que muestra la guía de la PC (una sola vez: después la PC aparece sola en "PCs encontradas").
3. Tocá "Iniciar micrófono" o "Iniciar cámara". Si activaste el control desde la PC, también podés hacerlo con los botones de la PC.
4. Para sesiones largas, en Ajustes tocá "Evitar cortes de batería en Android" y permití la excepción.
5. Para quitarle el acceso a un teléfono, usá "Revocar teléfonos" o "Clave nueva" en la PC: los que quieran seguir conectándose tienen que escanear el QR otra vez.

### La app de PC

Es una sola pantalla. A la izquierda, el **visor**: la cámara, los niveles del micrófono y del parlante, y las lecturas de cuadros, datos y búfer. A la derecha, **filas** que se abren ahí mismo, de a una:

| Fila | A la vista | En "Más ajustes" |
|---|---|---|
| Cámara | Lente, resolución, zoom, enfoque y webcam virtual | Exposición y color, encuadre, códec y enlace para OBS |
| Micrófono | Volumen, efecto de voz, push-to-talk y entrada | Salida (por defecto `CABLE Input`), envío, latencia y atajos |
| Parlante | Origen del audio de la PC | |
| Teléfono | QR, túnel USB, control desde la PC y actualizar la app del celular | IP y puertos, recepción, red y teléfonos conocidos |
| Sistema | Tema, inicio con Windows, bandeja y registro | Puertos y descubrimiento en la red |

Arriba se ve el teléfono conectado con su batería y temperatura. El editor de voz y el registro se abren en el lugar del visor. La primera vez aparece una guía para emparejar el teléfono y ver qué falta instalar.

La configuración se guarda en `%APPDATA%\MicRelay\config.json`. Si la app se cierra por un error interno, queda anotado en `panic.log`, en la misma carpeta.

### Actualizar la app del celular

El `.exe` lleva adentro el último APK compilado en `android/`. Si el teléfono tiene una versión anterior, la fila Teléfono lo avisa:

- **Por la conexión de siempre** (WiFi o túnel USB): "Actualizar a la …" manda el APK por el canal cifrado y Android pide confirmar en el teléfono. La primera vez también pide permitir que Mic Relay instale apps.
- **Por USB**, con la depuración activada: "Instalar por USB". Sirve para un teléfono nuevo o con la app anterior a la 1.1.

Para sacar una versión nueva: subir `versionCode` y `versionName` en `android/app/build.gradle.kts`, compilar primero Android y después la PC. Las dos versiones tienen que estar firmadas con la misma clave, si no Android la rechaza. `MICRELAY_APK` permite indicar otro APK (con su `output-metadata.json` al lado).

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

Todos los enteros van en big endian; el audio es PCM 16-bit little endian mono.

Cada conexión TCP empieza con el emparejamiento `MRA3` (detalle en `pc-rust/src/auth.rs`): la PC manda `MRA3` más su reto (16 bytes), el teléfono contesta HMAC-SHA256 de la clave sobre el canal y los dos retos (32 bytes) más su propio reto, la PC contesta su prueba (32 bytes) y el teléfono abre con un registro cifrado `MRA3 ok`. Desde ahí, todo viaja dentro de registros AES-256-GCM: largo (`u32`) + cifrado + etiqueta (16 bytes).

```mermaid
sequenceDiagram
    participant T as Teléfono (Android)
    participant P as PC (Rust)

    T->>P: Conexión TCP al canal
    P->>T: MRA3 + reto PC (16 B)
    T->>P: HMAC-SHA256(clave, canal + retos) + reto teléfono (16 B)
    P->>T: HMAC-SHA256 de verificación (32 B)
    T->>P: Registro cifrado "MRA3 ok" (AES-256-GCM)
    T->>P: Tramas AES-256-GCM (TCP) o Opus UDP con contador anti-replay
```

| Canal | Puerto | Transporte | Formato |
|---|---|---|---|
| Micrófono | 5005 | TCP | `MIC1` + rate (`u32`) + canales (`u8`) + bits (`u8`), luego PCM sin fin |
| | | TCP | `MIC2` + lo mismo + códec (`u8`: 0 = PCM, 1 = Opus, 2 = Opus por UDP); con Opus, cada paquete va precedido de su largo (`u16`) |
| | | UDP | con el códec 2: nonce (4 bytes en cero + contador `u64`) + AES-256-GCM de `MU` + seq (`u16`) + paquete Opus de 20 ms a 48 kHz, con la clave UDP de esa sesión TCP |
| Cámara | 5006 | TCP | `CAM2` + códec (`u8`: 0 = JPEG, 1 = H.264, 2 = H.265); por paquete `>IHB` (largo, rotación, flags) + datos |
| Enlace OBS | 5007 | HTTP | MJPEG en `http://127.0.0.1:5007/` |
| Parlante | 5008 | TCP | `SPK1` + rate (`u32`) + canales (`u8`) + bits (`u8`), luego PCM entrelazado |
| Control | 5009 | TCP | JSON, un mensaje por línea (`hello`, `state`, `result`, `update_*` / `camera`, `mic`, `speaker`, `update`, `get_state`) |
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
| `phone_app.rs` | La app de Android incluida en el `.exe`: envío por control e instalación con `adb` |
| `mic.rs` | Receptor de micrófono de punta a punta (PCM `MIC1`), jitter buffer, elección de VB-Cable, grabación con y sin efectos |
| `voice_fx.rs` | Cadena de filtros, curva de respuesta, preajustes y archivos de preajustes viejos |
| `video.rs` | Escalado y rotación de cuadros 4K, recorte y conversión de color |
| `settings.rs` | Configuración persistente con la clave cifrada por DPAPI, archivos dañados o de versiones viejas |
| `control.rs`, `discovery.rs` | Canal de control de punta a punta y anuncio en la red |

En Android se prueban el emparejamiento por QR, la autenticación con los mismos vectores que la PC, las órdenes del control remoto, los errores y la elección de cámara, resolución y fps. La [CI](.github/workflows/ci.yml) corre todo en cada push y pull request: la PC en Windows y Android en Linux, con lint y el APK de depuración.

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
│       └── ui/                     interfaz CreamUI: una sola pantalla con visor y filas
├── docs/screenshots/           capturas del README
└── .github/workflows/ci.yml    CI: pruebas de PC (Windows) y Android + lint + APK
```

## Decisiones técnicas

- Protocolos propios y simples en lugar de WebRTC: una cabecera fija y datos crudos alcanzan en una red local, mantienen la latencia mínima y son fáciles de depurar con `nc`.
- "Último cuadro gana" en el video: un hilo decodifica todo (H.264 lo exige) y otro procesa solo el cuadro más reciente, así la PC nunca acumula atraso.
- Opus por UDP con números de secuencia: los paquetes repetidos o fuera de orden se descartan y los perdidos se ocultan repitiendo el último sonido atenuado para evitar clics.
- Motores sin interfaz compartidos entre la app gráfica y la de consola, testeables sin abrir ventanas.
- De Python a Rust en la PC: la primera versión (PySide6 + PyAV) necesitaba instalar Python y sus dependencias; la de Rust es un solo ejecutable, decodifica video por hardware y mantiene los mismos protocolos y cifrado.
- Servicios en primer plano en Android para que el sistema no corte transmisiones largas con la pantalla apagada.

## Licencia

[MIT](LICENSE) © Tiziano Bertinetti

Las bibliotecas que usa tienen sus propias licencias: ver [LICENCIAS_DE_TERCEROS.md](LICENCIAS_DE_TERCEROS.md). Qué datos maneja la app: [POLITICA_DE_PRIVACIDAD.md](POLITICA_DE_PRIVACIDAD.md).
