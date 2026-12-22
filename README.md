# Mic Relay

[![CI](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml)
![Android](https://img.shields.io/badge/Android-8.0%2B-3DDC84?logo=android&logoColor=white)
![Kotlin](https://img.shields.io/badge/Kotlin-Jetpack%20Compose-7F52FF?logo=kotlin&logoColor=white)
![Rust](https://img.shields.io/badge/PC-Rust-B7410E?logo=rust&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D6?logo=windows&logoColor=white)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

Usá el micrófono, la cámara y el parlante del celular desde la PC, por WiFi y sin límite de tiempo.

Mic Relay convierte un teléfono Android en el micrófono y la webcam de una PC con Windows. El celular transmite audio y video por la red local; la app de escritorio los recibe, les aplica efectos y los entrega como un micrófono y una cámara más, que Discord, OBS, Zoom, Meet o cualquier juego pueden usar sin configuración extra.

> English: Mic Relay turns an Android phone into a wireless microphone, webcam and speaker for a Windows PC. Kotlin/Compose app on the phone, a single native Rust executable on the PC, custom encrypted TCP/UDP protocols in between.

**[Descargar la última versión](https://github.com/TizianoBertinetti/mic-relay/releases/latest)** · [Cambios](CHANGELOG.md) · [Privacidad](POLITICA_DE_PRIVACIDAD.md)

![Mic Relay en la PC: visor de la cámara, niveles y filas de cada dispositivo](docs/screenshots/pc-inicio.png)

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

Para usarla: [Requisitos](#requisitos) · [Descargar e instalar](#descargar-e-instalar) · [Primer uso](#primer-uso) · [Limitaciones](#limitaciones) · [Problemas frecuentes](#problemas-frecuentes) · [Datos y privacidad](#datos-y-privacidad) · [Reportar un problema](#reportar-un-problema)

Para desarrolladores: [Arquitectura](#arquitectura) · [Compilar](#compilar) · [Protocolos](#protocolos) · [Pruebas](#pruebas) · [Estructura](#estructura-del-proyecto) · [Decisiones técnicas](#decisiones-técnicas)

## Requisitos

| | |
|---|---|
| PC | Windows 10 u 11 de 64 bits, con un procesador con AVX2 (x86-64-v3): en general, Intel Core de 4.ª generación o AMD Ryzen en adelante. Algunos Pentium y Celeron no lo tienen |
| Micrófono virtual | [VB-Cable](https://vb-audio.com/Cable/) (gratis, de VB-Audio) |
| Cámara virtual (opcional) | [OBS Studio](https://obsproject.com/download), que incluye OBS Virtual Camera. No hace falta abrirlo |
| Celular | Android 8.0 o posterior (Opus requiere Android 10) |
| Red | PC y celular en la misma red WiFi. Por USB hace falta además `adb` ([Platform Tools](https://developer.android.com/tools/releases/platform-tools)) |

Video: Mic Relay usa los códecs de Windows. H.264 viene incluido (en las ediciones N hay que instalar el «Media Feature Pack»; sin él la app debería abrir igual y usar solo JPEG, pero no se probó en una edición N). H.265 puede pedir las «Extensiones de video HEVC» de Microsoft Store; si no están, usá H.264 o JPEG.

## Descargar e instalar

Los archivos están en la [página de la última versión](https://github.com/TizianoBertinetti/mic-relay/releases/latest):

| Archivo | Qué es |
|---|---|
| `MicRelay-X.Y.Z-windows-x64.zip` | La app de PC, con la del celular adentro, la licencia, los avisos de terceros y la política de privacidad |
| `MicRelay-X.Y.Z.apk` | La app del celular |
| `SHA256SUMS.txt` | Sumas para comprobar las descargas |

### En la PC

1. Instalá [VB-Cable](https://vb-audio.com/Cable/) como administrador y reiniciá si lo pide. Crea la salida `CABLE Input` y el micrófono `CABLE Output`.
2. Bajá el `.zip` y descomprimilo en una carpeta fija (por ejemplo, Documentos). Opcional, para comprobar la descarga en PowerShell: `Get-FileHash .\MicRelay-X.Y.Z-windows-x64.zip` y compará con `SHA256SUMS.txt`.
3. Abrí `mic_relay.exe`. No hay instalador ni hace falta el redistribuible de Visual C++.
4. El `.exe` **no tiene firma de código**, así que Windows SmartScreen puede mostrar «Windows protegió su PC». Si lo bajaste de la página de arriba: «Más información» › «Ejecutar de todas formas».
5. Cuando el Firewall de Windows pregunte, permití las redes privadas.

### En el celular

1. Lo más simple: en la guía que aparece al abrir la app de PC, tocá «QR de descarga» y escanealo con la cámara del celular. Bajá el `.apk`.
2. Al abrirlo, Android pide permitir «instalar apps desconocidas» para el navegador (es porque la app no viene de Play Store). Permitilo, instalá y, si querés, volvé a desactivarlo. Play Protect puede mostrar un aviso.
3. Por cable, como alternativa: con la depuración USB activada y `adb` en la PC, «Instalar por USB» (guía o fila Teléfono).

Para desinstalar: borrá la carpeta del `.exe` y `%APPDATA%\MicRelay`, y desinstalá la app del celular. Antes, desactivá «Iniciar con Windows» si lo habías activado.

## Primer uso

1. Abrí la app de PC: empieza a escuchar sola y muestra la guía.
2. Abrí Mic Relay en el celular, tocá «Escanear QR» y apuntá al QR de emparejamiento de la guía (una sola vez: después la PC aparece sola).
3. Tocá «Iniciar micrófono» o «Iniciar cámara» y aceptá los permisos. Con el control desde la PC activado, también se puede iniciar desde la PC.
4. En Discord, Meet o tu juego elegí `CABLE Output` como micrófono. Para la cámara, marcá «Mostrarla como webcam» en la fila Cámara y elegí `OBS Virtual Camera`.
5. Para sesiones largas, en el celular: Ajustes › «Evitar cortes de batería en Android».

## Limitaciones

- Solo Windows en la PC y Android en el celular, y las dos apps están en castellano.
- Ni la latencia ni el consumo de batería están medidos, así que no se publican cifras.
- La versión 1.1.0 no se probó en un Windows recién instalado ni en un procesador sin AVX2, y su interfaz y la actualización del teléfono desde la PC no tienen todavía una prueba completa registrada con un teléfono.
- Ni el `.exe` tiene firma de código ni las apps se distribuyen por una tienda.
- Todos los teléfonos emparejados comparten la clave de la PC: revocar el acceso obliga a todos a escanear el QR de nuevo. No hay secreto hacia adelante ([detalle](#protocolos)).
- Está pensada para tu red. No la expongas a internet.

## Problemas frecuentes

| Problema | Qué probar |
|---|---|
| El celular no encuentra la PC | Misma red WiFi (no la de invitados), red marcada como privada en Windows y la app permitida en el Firewall. El QR sirve aunque el descubrimiento falle |
| Se conecta pero no se escucha | Instalar VB-Cable y elegir `CABLE Output` en el programa (no `CABLE Input`) |
| No aparece la webcam | Instalar OBS Studio y marcar «Mostrarla como webcam» |
| La cámara no se ve en H.265 | Cambiar el códec a H.264 |
| El audio se corta con la pantalla apagada | Permitir la excepción de batería en Ajustes |
| «No se pudo instalar» al actualizar | La app instalada está firmada con otra clave (por ejemplo, una compilada por vos): desinstalala e instalá la de la release |

## Datos y privacidad

No hay servidores propios ni cuentas, Mic Relay no agrega analíticas propias, y el audio y el video no salen de tu red. El lector de QR del celular es de Google (ML Kit) y [envía a Google datos de diagnóstico y de uso](https://developers.google.com/ml-kit/android-data-disclosure): dispositivo, app, identificadores y métricas. La PC guarda en disco el nombre, la IP y la última conexión de cada teléfono (se borran desde la app) y al abrir consulta a GitHub si hay una versión nueva (se apaga en Sistema). El detalle está en la [política de privacidad](POLITICA_DE_PRIVACIDAD.md).

## Reportar un problema

Abrí un [issue](https://github.com/TizianoBertinetti/mic-relay/issues) con la versión (la PC la muestra en la fila Sistema; el celular, en Ajustes), la versión de Windows y de Android, qué hiciste y qué pasó. Sirven el registro (fila Sistema) y `%APPDATA%\MicRelay\panic.log`; revisalos antes, porque los issues son públicos. **Nunca** publiques el QR, la clave ni `config.json`.

## Características

| Área | Qué hace |
|---|---|
| Audio | Micrófono del teléfono como micrófono de la PC vía VB-Cable. Tres modos de transmisión: PCM por TCP (máxima calidad), Opus por TCP (~10 veces menos datos) y Opus por UDP (menor demora, con ocultamiento de paquetes perdidos). Búfer de jitter adaptativo que sube la latencia si la red se vuelve inestable y vuelve a bajar cuando se normaliza. |
| Efectos de voz (DSP) | Cadena en Rust estilo "Sonar": ecualizador de 5 bandas con curva de respuesta, pasa-altos/pasa-bajos, reducción de ruido con RNNoise, puerta de ruido, compresor y limitador. Incluye 10 preajustes, favoritos, preajustes propios y grabación de prueba para comparar con y sin efectos. |
| Atajos y push-to-talk | Push-to-talk con la tecla que elijas (se captura apretándola) y atajos globales para silenciar o cambiar de preajuste, con indicador flotante. |
| Video y cámara virtual | Cualquier cámara o lente del teléfono, hasta 4K en 16:9 o 4:3, con codificación H.264 o H.265 por hardware (o JPEG). En la PC decodifica con los códecs de Windows (Media Foundation), con control remoto de enfoque, exposición, ISO, balance de blancos, anti-parpadeo, reducción de ruido, zoom, bitrate, rotación y espejo. Salida a OBS Virtual Camera y enlace MJPEG local (`127.0.0.1` / `localhost`, apagado por defecto). |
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
        VID["video.rs: Media Foundation"]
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

## La app de PC

Es una sola pantalla. A la izquierda, el **visor**: la cámara, los niveles del micrófono y del parlante, y las lecturas de cuadros, datos y búfer. A la derecha, **filas** que se abren ahí mismo, de a una:

| Fila | A la vista | En "Más ajustes" |
|---|---|---|
| Cámara | Lente, resolución, zoom, enfoque y webcam virtual | Exposición y color, encuadre, códec y enlace para OBS |
| Micrófono | Volumen, efecto de voz, push-to-talk y entrada | Salida (por defecto `CABLE Input`), envío, latencia y atajos |
| Parlante | Origen del audio de la PC | |
| Teléfono | QR, túnel USB, control desde la PC y actualizar la app del celular | IP y puertos, recepción, red y teléfonos conocidos |
| Sistema | Tema, inicio con Windows, bandeja y registro | Puertos y descubrimiento en la red |

Si hay una versión nueva publicada, aparece un botón arriba que abre la página de descarga; el aviso se apaga en Sistema. Arriba se ve el teléfono conectado con su batería y temperatura. El editor de voz y el registro se abren en el lugar del visor. La primera vez aparece una guía para emparejar el teléfono y ver qué falta instalar.

La configuración se guarda en `%APPDATA%\MicRelay\config.json`. Si la app se cierra por un error interno, queda anotado en `panic.log`, en la misma carpeta.

## Actualizar

**La PC:** bajá el `.zip` nuevo y reemplazá `mic_relay.exe` (cerrala antes, también de la bandeja). La configuración se conserva.

**El celular:** el `.exe` de la release lleva adentro la app de la misma versión. Si el teléfono tiene una versión anterior, la fila Teléfono lo avisa:

- **Por la conexión de siempre** (WiFi o túnel USB): "Actualizar a la …" manda el APK por el canal cifrado y Android pide confirmar en el teléfono. La primera vez también pide permitir que Mic Relay instale apps.
- **Por USB**, con la depuración activada: "Instalar por USB". Sirve para un teléfono nuevo o con una app anterior a la 1.1.

### Receptor de consola

```bash
mic_relay.exe --list                                   # salidas de audio disponibles
mic_relay.exe --headless --port 5005 --device "CABLE" --latency 60 --gain 1.0
```

### Por USB

```bash
adb reverse tcp:5005 tcp:5005   # micrófono
adb reverse tcp:5006 tcp:5006   # cámara
adb reverse tcp:5008 tcp:5008   # parlante
adb reverse tcp:5009 tcp:5009   # control
```

y en la app usá la IP `127.0.0.1`.

## Compilar

Hace falta [Rust](https://rustup.rs) estable, JDK 17 y el SDK de Android. libopus 1.3 no se compila: viene precompilada dentro del crate `audiopus_sys`. **Primero Android y después la PC**, para que el `.exe` incluya la app:

```powershell
cd android; .\gradlew.bat assembleDebug
cd ..\pc-rust; cargo build --release
```

`MICRELAY_APK` permite indicar otro APK (con su `output-metadata.json` al lado).

### Versiones y paquete de release

La versión es una sola y vive en `pc-rust/Cargo.toml`; Android la lee de ahí (`versionCode` = 1.2.3 → 10203). Para publicar: subirla, anotar los cambios en `CHANGELOG.md` y correr

```powershell
./scripts/empaquetar.ps1         # tests, APK, .exe, avisos de terceros y SHA-256 en dist/ (necesita Python 3)
```

El APK se firma si existe `android/keystore.properties` (no se versiona) con `storeFile`, `storePassword`, `keyAlias` y `keyPassword`. Sin ese archivo el paquete sale marcado como `SIN-FIRMAR` / `SIN-APK` y no sirve para publicar. Al subir un tag `vX.Y.Z`, [release.yml](.github/workflows/release.yml) hace lo mismo y deja la release en borrador; la firma sale de los secretos `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` y `ANDROID_KEY_PASSWORD`. Todas las versiones tienen que firmarse con la misma clave o Android rechaza la actualización.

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
| `mf_decoder.rs` | Decodificación H.264 con el decodificador de Windows |
| `cpu.rs`, `update_check.rs` | Requisito de procesador y lectura de la última release |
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
│       ├── cpu.rs, update_check.rs chequeo de AVX2 y aviso de versión nueva
│       ├── speaker.rs              parlante (loopback WASAPI)
│       ├── control.rs              canal de control
│       ├── discovery.rs            anuncio en la red
│       ├── hotkeys.rs              push-to-talk, atajos e indicador flotante
│       ├── settings.rs, tray.rs    configuración (DPAPI) y bandeja del sistema
│       └── ui/                     interfaz CreamUI: una sola pantalla con visor y filas
├── docs/screenshots/           capturas del README
├── scripts/                    empaquetado de releases y avisos de terceros
└── .github/workflows/          CI (ci.yml) y release en borrador (release.yml)
```

## Decisiones técnicas

- Protocolos propios y simples en lugar de WebRTC: una cabecera fija y datos crudos alcanzan en una red local, mantienen la latencia mínima y son fáciles de depurar con `nc`.
- "Último cuadro gana" en el video: un hilo decodifica todo (H.264 lo exige) y otro procesa solo el cuadro más reciente, así la PC nunca acumula atraso.
- Opus por UDP con números de secuencia: los paquetes repetidos o fuera de orden se descartan y los perdidos se ocultan repitiendo el último sonido atenuado para evitar clics.
- Motores sin interfaz compartidos entre la app gráfica y la de consola, testeables sin abrir ventanas.
- De Python a Rust en la PC: la primera versión (PySide6 + PyAV) necesitaba instalar Python y sus dependencias; la de Rust es un solo ejecutable y mantiene los mismos protocolos y cifrado.
- Video con los códecs de Windows y de Android, sin códecs propios: menos binario y sin redistribuir H.264 ([por qué se sacó OpenH264](LICENCIAS_DE_TERCEROS.md#h264-y-h265)).
- La PC se compila para `x86-64-v3`: con `x86-64-v2` el ajuste de color por cuadro tardaba entre 5 y 6 veces más (medido en la PC de desarrollo). Al arrancar se comprueba el procesador y se avisa.
- Servicios en primer plano en Android para que el sistema no corte transmisiones largas con la pantalla apagada.

## Licencia

[MIT](LICENSE) © Tiziano Bertinetti

Las bibliotecas que usa tienen sus propias licencias: ver [LICENCIAS_DE_TERCEROS.md](LICENCIAS_DE_TERCEROS.md). Qué datos maneja la app: [POLITICA_DE_PRIVACIDAD.md](POLITICA_DE_PRIVACIDAD.md).
