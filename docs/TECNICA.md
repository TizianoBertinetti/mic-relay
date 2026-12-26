# MicRelay: documentación técnica

Versión descrita: 1.1.0 (22/12/2026). Las rutas son relativas a la raíz del repo. Para abreviar, los `.rs` sin carpeta están en `pc-rust/src/` y los `.kt` sin carpeta en `android/app/src/main/java/com/micrelay/`.

## 1. Qué resuelve y para quién

MicRelay usa un teléfono Android como micrófono, cámara y parlante de una PC con Windows, por WiFi o por cable USB. Está pensado para quien no tiene micrófono o cámara en la PC, o tiene un teléfono que capta mejor, y no quiere pasar por un servidor externo: el audio y el video van directo entre los dos equipos.

Son dos programas:

- **PC**: un `.exe` nativo en Rust con interfaz CreamUI. Requiere Windows 10/11 de 64 bits y un procesador con AVX2.
- **Teléfono**: una app Kotlin con Compose. Requiere Android 8 o superior; Opus necesita Android 10.

Windows no permite que un programa común cree un micrófono o una cámara, así que se apoya en dos componentes ajenos:

- **VB-Cable**: MicRelay reproduce en `CABLE Input` y las demás apps graban de `CABLE Output`. Hace falta para usar el micrófono.
- **Cámara virtual de OBS**: opcional. Alcanza con tener OBS instalado para que su cámara quede registrada; MicRelay escribe los cuadros en ella.

## 2. Mapa de componentes

```mermaid
flowchart LR
  subgraph TEL["Teléfono Android"]
    UI_A["MainActivity y pestañas"]
    MIC_A["StreamService"]
    CAM_A["VideoService"]
    SPK_A["SpeakerService"]
    CTL_A["ControlService"]
    DISC_A["Discovery"]
  end
  subgraph PC["PC Windows"]
    MIC_P["mic.rs"]
    FX["voice_fx.rs"]
    CAM_P["video.rs + mf_decoder.rs"]
    SPK_P["speaker.rs"]
    CTL_P["control.rs"]
    DISC_P["discovery.rs"]
    UI_P["ui/mod.rs (un solo hilo)"]
  end
  MIC_A -->|"5005 TCP / UDP"| MIC_P
  MIC_P --> FX --> CABLE["VB-Cable"]
  CAM_A -->|"5006 TCP"| CAM_P
  CAM_P --> OBS["Cámara virtual de OBS"]
  CAM_P --> HTTP["MJPEG en 127.0.0.1:5007"]
  SPK_P -->|"5008 TCP"| SPK_A
  CTL_A <-->|"5009 TCP, JSON"| CTL_P
  DISC_P -->|"5010 UDP broadcast"| DISC_A
  UI_A --> CTL_A
  MIC_P & CAM_P & SPK_P & CTL_P -->|"EngineEvent"| UI_P
```

La PC siempre escucha y el teléfono siempre se conecta. Cada canal tiene su puerto, su sesión y su clave de sesión: si se cae la cámara, el micrófono sigue.

| Pieza | PC | Teléfono |
|---|---|---|
| Autenticación y cifrado | `auth.rs` | `Auth.kt` |
| Servidor TCP común, QR, USB | `net_common.rs` | `Pairing.kt` |
| Ciclo de vida de la sesión | `net_common.rs` y cada motor | `Session.kt`, `SessionLocks.kt` |
| Preferencias | `settings.rs` | `Prefs.kt`, `MainForm.kt` |
| Actualización de la app Android | `phone_app.rs`, `ui/phone_update.rs` | `Updater.kt` |

## 3. Flujos principales

### 3.1 Emparejar y autenticar

1. En el primer arranque, `run_gui` (`ui/mod.rs`) genera una clave de 32 bytes si no hay una guardada.
2. `ui/page_phone.rs` muestra un QR con el enlace que arma `net_common::pairing_uri`. Se oculta solo a los 60 segundos.
3. `Pairing.kt` lo lee, exige una clave válida y una IPv4 privada o loopback, y pide confirmación mostrando la huella de la clave.
4. A partir de ahí, cada conexión TCP empieza con el protocolo `MRA3` (`auth.rs`, `Auth.kt`):

```mermaid
sequenceDiagram
  participant T as Teléfono
  participant P as PC
  P->>T: "MRA3" + nonce de 16 bytes
  T->>P: HMAC-SHA256 (32) + nonce de 16 bytes
  P->>T: HMAC-SHA256 (32)
  T->>P: registro cifrado "MRA3 ok"
  Note over T,P: datos en registros AES-256-GCM
```

Los dos lados prueban que conocen la clave sin mandarla. El nombre del canal (`mic`, `cam`, `spk`, `ctl`) entra en cada HMAC, así que una prueba hecha para un canal no sirve en otro.

### 3.2 Micrófono: del teléfono a una llamada

1. `StreamService.kt` graba a 48 kHz, mono, en bloques de 20 ms. Los manda como PCM o como Opus a 64 kbps; si el equipo no tiene codificador Opus, usa PCM.
2. `mic.rs` acepta la sesión, valida la cabecera (8.000 a 192.000 Hz, mono, 16 bits) y recién entonces abre la salida de audio. Una sesión nueva reemplaza a la anterior.
3. Decodifica si hace falta y pasa el audio por `VoiceChain` (`voice_fx.rs`): reducción de ruido, filtros, ecualizador de 5 bandas, compuerta, compresor, ganancia y limitador. Con el editor de voz a la vista, además mide bloques de 20 ms antes y después (`Scope` en `mic.rs`): `ui/widgets.rs` (`wave_strip`) dibuja la onda en vivo y permite arrastrar las bandas del ecualizador (`eq_curve`), mientras que `ui/page_voice.rs` (`wave_stats`, `suggested_gain`) calcula el ruido de fondo y ofrece «Ajustar volumen» para llevar la voz a -6 dB.
4. El resultado entra en `JitterBuffer` (`mic.rs`), que absorbe las variaciones de la red.
5. El callback de cpal lo saca, remuestrea, aplica volumen y silencio, y lo escribe en `CABLE Input`.

El búfer se adapta: arranca en la latencia configurada (40 ms por defecto en la interfaz, 60 ms en `--headless`), sube a `×1,4 + 10 ms` cuando le falta audio (hasta 300 ms) y baja de a 5 ms tras 4 segundos sin faltantes. Si se acumula demasiado, recorta para no arrastrar demora.

En modo UDP la sesión TCP queda abierta y aporta la clave. Los paquetes perdidos se tapan repitiendo hasta tres veces el último sonido, cada vez más bajo; los que llegan fuera de orden se descartan.

### 3.3 Cámara: del sensor a OBS

1. `VideoService.kt` abre la cámara con CameraX. Para H.264 y H.265 conecta la imagen directo a la superficie de `MediaCodec`; para JPEG comprime cuadro por cuadro.
2. Cada paquete lleva largo, rotación y marcas (frontal, cuadro clave, configuración). El formato está en `VideoPackets.kt` y `video.rs`.
3. `read_loop` (`video.rs`) decodifica **todos** los paquetes con `mf_decoder.rs`, porque un cuadro H.264 depende de los anteriores. Tras un error espera un cuadro clave.
4. El cuadro decodificado va a `LatestSlot`, que guarda solo el último. Un hilo de la sesión lo toma y `scaler.rs` aplica recorte, zoom, rotación, espejo y la matriz de color que declara el video; la nitidez (`sharpen.rs`) actúa sobre la luma ya escalada, antes de pasar a RGB, y después va el color. Las filas se reparten entre hasta cuatro hilos: en 4K uno solo no llega a 30 fps. Si nadie mira (vista previa, cámara virtual ni enlace), prepara solo dos por segundo.
5. La salida es 16:9, de 720p a 2160p. En automático es siempre 1080p, porque los programas negocian el tamaño al abrir la webcam y no conviene que cambie, y sube de 30 a 60 fps si el teléfono los manda (nunca baja sola). `wait_frame` despierta a la cámara virtual y al MJPEG apenas hay un cuadro nuevo; `FrameClock` limita los fps solo si la fuente viene más rápido. La cámara virtual sale en BT.709 limitado, como la de OBS.

El teléfono codifica y manda en hilos separados, con `SendQueue` en el medio (`VideoFlow.kt`). Si lo más viejo pasa de 400 ms, tira la cola y pide un cuadro clave. `BitrateControl` baja si un cuadro tarda más de 100 ms en salir y sube cada 3 s buenos (más espera si una suba falló). Si falla el codificador o la PC rechaza el códec (`REJECT_CODEC`, 1), pasa de H.265 a H.264 y de ahí a JPEG.

**Calidad automática** (`AutoQuality.kt`, `Encoders.kt`). `AutoQuality.pick` cruza los tamaños y fps de la lente con lo que el codificador declara (`VideoCapabilities`): 1080p60 si alguno lo sostiene y, si no, 1080p30; «Más nitidez» busca el tamaño más grande a 24 fps o más. `AutoGuard` mira un aviso por segundo: ISO por exposición (menos luz que ISO 800 a 1/60 baja a 30), fps que salieron de verdad, bitrate que aguanta la red y estado térmico. Baja rápido, sube despacio y duplica la espera si no aguantó, porque cada cambio reinicia la cámara. La preferencia es `cam_quality`; viaja como `quality` en las órdenes y en `cfg`, y lo elegido en `cam_auto`. Una PC anterior que cambia resolución, fps o códec pasa el teléfono a manual.

`h264_sps.rs` completa la cabecera H.264 cuando no declara el orden de los cuadros: sin eso, el decodificador de Windows retiene hasta 16. Tras un error, la PC pide un cuadro clave (`REQUEST_KEY`, 2) si el teléfono marcó que lo entiende.

**Color** (`color.rs`). Una tabla por canal junta exposición, balance de blancos (en luz lineal), brillo, sombras, luces y contraste; todas las curvas dejan 0 en 0 y 255 en 255. La saturación va aparte y cuida lo que ya es vivo. Un tramado de 4x4 evita escalones. `from_old_scale` pasa los valores de -50 a 50 de antes.

**Fondo** (`background.rs`), después del color y sobre el cuadro ya achicado. Un hilo propio corre el modelo a 256x144; el cuadro lo espera hasta 9 ms y si no llega usa el recorte anterior. Un filtro guiado lleva el recorte a los bordes reales y la mezcla solo calcula píxel por píxel en el borde. Mientras carga tapa todo; si falla, avisa y queda el original.

- **Decisión:** MediaPipe Selfie Segmentation (landscape) en ONNX opset 9, con Windows ML, que ya viene con Windows. Primero la placa de video y después el procesador, limitado a unos 20 recortes por segundo.
- **Trade-off:** no suma bibliotecas y el modelo pesa 448 KB, a cambio de un recorte de 256x144: el pelo suelto y los objetos en la mano no salen perfectos. ONNX Runtime con DirectML sumaba una DLL grande para el mismo modelo.
- **Riesgo:** Windows ML está en mantenimiento. El opset 9 anda desde Windows 10 2004.
- **Origen:** `https://storage.googleapis.com/mediapipe-models/image_segmenter/selfie_segmenter_landscape/float16/latest/selfie_segmenter_landscape.tflite`, SHA-256 `490e9ea734313e0de10fa0cd9e3c6133e36ea4db2b7a49bde9ef019f72796b8e`, Apache 2.0 según su ficha oficial. La conversión a ONNX es propia, no de un tercero: SHA-256 `a9f2bd6421f491b2aeb075297f959ce053cd0834e9b3a1e784dff93faeab113c`.

### 3.4 Control remoto desde la PC

`ControlService.kt` mantiene abierta la conexión 5009 e informa cámaras, micrófonos, batería y estado. La PC manda órdenes que `ControlCommands.kt` valida contra una lista blanca antes de ejecutar.

Desde la PC, un servicio detenido solo se puede iniciar si la app está a la vista en el teléfono. `ui/device.rs` combina lo que sabe el motor de la PC con lo que informa el teléfono para decidir qué estado y qué botón mostrar.

## 4. Datos y dónde se guardan

No hay base de datos ni servidor propio.

| Dato | Lugar | Notas |
|---|---|---|
| Configuración de la PC | `%APPDATA%\MicRelay\config.json` | Se escribe en un temporal y se renombra; los cambios se agrupan 500 ms |
| Clave de emparejamiento (PC) | campo `pair_key` del mismo archivo | Cifrada con DPAPI (prefijo `dpapi:`) |
| Teléfonos conocidos | campo `paired_devices` | Nombre, IP y última conexión, sin cifrar |
| Configuración ilegible | `config.json.corrupto` | Se aparta y se arranca con valores por defecto |
| Fallos | `%APPDATA%\MicRelay\panic.log` | Hasta 256 KiB (`crash.rs`) |
| Puerto de instancia única | `%APPDATA%\MicRelay\hub.port` | Para traer al frente la ventana ya abierta (`tray.rs`) |
| Inicio con Windows | `HKCU\...\Run` | Solo si se activa |
| Fotos | `%USERPROFILE%\Pictures\MicRelay` | PNG |
| Preferencias del teléfono | SharedPreferences `mic` | `allowBackup=false` |
| Clave en el teléfono | la misma, prefijo `ks:` | Sellada con una clave de Android Keystore |

La grabación de prueba y el registro de actividad (500 líneas) viven en memoria y se pierden al cerrar.

`settings.rs` acota los valores al cargar: los puertos tienen que estar entre 1024 y 65535 y los números fuera de rango se corrigen.

## 5. Protocolos, puertos y contratos

| Puerto | Transporte | Sentido | Contenido |
|---|---|---|---|
| 5005 | TCP y UDP | teléfono → PC | Micrófono |
| 5006 | TCP | teléfono → PC | Cámara |
| 5007 | HTTP, solo `127.0.0.1` | local | MJPEG, apagado por defecto |
| 5008 | TCP | PC → teléfono | Parlante |
| 5009 | TCP | ambos | Control, un JSON por línea |
| 5010 | UDP broadcast | PC → red local | Anuncio cada 2 s |

Los puertos TCP se pueden cambiar y viajan en el QR y en el anuncio. Los de la tabla son los valores por defecto (`settings.rs`).

**Registro cifrado (TCP).** Largo `u32` big endian, datos cifrados y etiqueta de 16 bytes; máximo 1 MiB. El nonce son 4 bytes en cero más un contador `u64`; cada sentido tiene su clave y su contador.

**Cabeceras de cada canal**, ya dentro del cifrado:

| Canal | Cabecera | Después |
|---|---|---|
| Micrófono | `MIC1` + frecuencia `u32` + canales `u8` + bits `u8` | PCM de 16 bits |
| Micrófono | `MIC2` + lo mismo + códec (0 PCM, 1 Opus, 2 Opus por UDP) | Opus por TCP: largo `u16` por paquete |
| Micrófono UDP | nonce de 12 bytes | cifrado de `MU` + secuencia `u16` + Opus de 20 ms |
| Cámara | `CAM1` (JPEG) o `CAM2` + códec (0 JPEG, 1 H.264, 2 H.265) | largo `u32` + rotación `u16` + marcas `u8` + datos, hasta 16 MiB |
| Parlante | `SPK1` + frecuencia `u32` + canales `u8` + bits `u8` | PCM de 16 bits little endian |

Las marcas de video son 1 = cámara frontal, 2 = cuadro clave, 4 = configuración del códec, 8 = el teléfono entiende pedidos. La PC contesta con un byte: 1 = no puede con el códec, 2 = necesita un cuadro clave.

**Control.** Cada línea mide como máximo 64 KiB; un JSON inválido corta la conexión.

- Teléfono a PC, campo `evt`: `hello`, `state` (al cambiar o cada 4 s), `result`, `update_get`, `update_ready`, `update_error`.
- PC a teléfono, campo `cmd`: `camera`, `mic`, `speaker`, `display`, `update`, `get_state`.

**Enlace de emparejamiento.** `micrelay://pair` con `host`, `name`, `mic`, `cam`, `spk`, `ctl` y `key`. Contiene la clave: no compartir capturas del QR.

**Anuncio.** JSON con `app`, `v`, `name`, los cuatro puertos e `id`, que es la huella de la clave (8 bytes de un SHA-256). Permite reconocer a la PC emparejada si cambia de IP, sin revelar la clave.

**USB.** `net_common::setup_adb_usb` abre `adb reverse` para los cuatro puertos TCP en el equipo elegido (si hay varios, `ui/page_phone.rs` deja elegir) y el teléfono se conecta a `127.0.0.1`. `adb reverse` no lleva UDP: por cable, `StreamService.kt` pasa Opus por UDP a Opus por TCP. Si sacan el cable y la PC emparejada se anuncia en la red, la app sigue por WiFi (`Pairing.movedTo`).

**Actualizar la app del teléfono.** El APK va al lado del `.exe` como `MicRelay.apk` (`phone_app.rs`). El `.exe` publicado lleva su SHA-256: si la copia falta o es otra, baja la de su versión. La PC ofrece tamaño, SHA-256 y versión; el teléfono pide pedazos de 32 KiB, verifica todo y Android pide confirmación. También se puede instalar por USB eligiendo el equipo.

**Actualizar la PC** (`updater.rs`). Con un clic baja el `.zip` y `SHA256SUMS.txt` de la release con `curl.exe` de System32, solo por HTTPS, compara la suma, descomprime con `tar.exe` y cambia los archivos por nombre, todos o ninguno. El `.exe` en uso queda como `.old` y se borra al reabrir. La suma detecta descargas rotas, no una cuenta de GitHub tomada: para eso haría falta firmar el paquete.

Si cambiás un formato, hay que tocar los dos lados. `auth.rs` y `AuthTest.kt` comparten vectores fijos, así que un cambio en un solo lado del cifrado hace fallar las pruebas.

## 6. Concurrencia y errores

### PC

Usa hilos del sistema, sin runtime asíncrono. Los hilos llevan nombre: `accept-{canal}`, `auth-{canal}`, `mic-session`, `mic-udp`, `mic-playback`, `ctl-writer`, `ui-tick`, `hotkeys-overlay`.

- **La interfaz vive en un solo hilo.** Los motores emiten `EngineEvent` (`net_common.rs`) y la bandeja, los atajos y el reloj mandan `UiMsg` por un canal. Nadie más modifica `UiState`.
- **Lo lento va aparte.** adb, PowerShell y la consulta a GitHub corren con `spawn_background`.
- **La red no frena a la interfaz.** El control escribe desde su propio hilo, con una cola de 64 mensajes; si se llena, corta la conexión.
- **Se prefiere perder antes que atrasarse.** El video guarda solo el último cuadro y el parlante descarta el bloque más viejo cuando junta 25.

### Teléfono

Cada función es un servicio en primer plano. `Session.kt` garantiza una sola sesión viva: cancelar cierra los sockets sin bloquear el hilo principal y la sesión nueva espera a la anterior hasta 6 segundos. `SessionLocks.kt` suelta los bloqueos de WiFi y de suspensión tras 2 minutos sin PC.

### Qué pasa cuando algo falla

| Falla | Respuesta |
|---|---|
| Se corta la red | El teléfono da por muerta la conexión si la PC no confirma datos en 10 s, y reintenta con espera de 1 a 5 s |
| La PC no recibe datos durante 10 s | Da la sesión por muerta |
| La clave no coincide | El servicio se detiene y pide emparejar de nuevo |
| Desaparece la salida de audio | `audio_recovery.rs` intenta reabrirla cada segundo |
| Desaparece el dispositivo del parlante | Se corta la sesión y el teléfono reconecta |
| Error al decodificar video | Se descarta hasta el próximo cuadro clave |
| Sin AVX2 | `cpu.rs` avisa y cierra antes de arrancar |
| Pánico en Rust | `crash.rs` lo anota y el proceso termina (`panic = "abort"`) |

`Errors.kt` traduce los errores de red a mensajes entendibles.

## 7. Seguridad y privacidad

**Qué cubre.** Alguien en la misma red no puede escuchar, inyectar audio o video, ni hacerse pasar por ninguno de los dos equipos sin la clave.

- Autenticación mutua y cifrado AES-256-GCM en todos los canales con datos del usuario.
- Comparación de HMAC en tiempo constante.
- UDP con ventana de 256 paquetes contra repeticiones, que se marca después de verificar la etiqueta, y solo desde la IP de la sesión TCP.
- Límites para conexiones sin autenticar: 5 segundos en total, 8 pendientes y 4 por IP.
- El MJPEG escucha solo en `127.0.0.1`, acepta 4 clientes y valida `Host` para que una página web no pueda leerlo con DNS rebinding.
- `ControlCommands.kt` rechaza toda orden fuera de la lista.

**Qué no cubre.**

- No hay secreto hacia adelante: quien grabe el tráfico y después consiga la clave puede descifrarlo.
- Todos los teléfonos comparten la clave. Quitar uno genera otra y obliga a escanear el QR de nuevo en los demás.
- El anuncio de red va sin cifrar e incluye el nombre de la PC.
- El MJPEG local no pide clave: cualquier programa de la misma PC puede verlo mientras esté activado.
- Si DPAPI falla, la clave queda en claro y la app lo avisa.

**Salidas a internet del código de la PC.** `update_check.rs` consulta a GitHub la última versión publicada; no manda la versión instalada y se puede apagar. El detalle para usuarios está en `POLITICA_DE_PRIVACIDAD.md`.

## 8. Decisiones técnicas

| Decisión | Alternativa | Qué se gana | Qué cuesta |
|---|---|---|---|
| Protocolo propio sobre TCP y UDP | WebRTC | Control del búfer y sin dependencia grande | Mantener dos implementaciones y no tener secreto hacia adelante |
| Códecs de Windows (Media Foundation) | OpenH264 | No distribuir un códec con patentes | Las ediciones N sin el paquete multimedia quedan solo con JPEG |
| Compilar para `x86-64-v3` | `x86-64-v2` | Procesamiento de color 5 a 6 veces más rápido | No corre en equipos sin AVX2 |
| Guardar solo el último cuadro | Cola de cuadros | La demora no se acumula | Se pierden cuadros si la PC no da abasto |
| Opus por UDP opcional | Solo TCP | Un paquete perdido no frena a los siguientes | Hay que ocultar pérdidas y no funciona por USB |
| Una clave para todos los teléfonos | Clave por equipo | Emparejar con un solo QR | Quitar un teléfono afecta a todos |
| MJPEG apagado por defecto | Siempre activo | No exponer la cámara a otros programas | Hay que activarlo a mano |
| `panic = "abort"` | Desenrollar la pila | No seguir con un motor roto | Un fallo en cualquier hilo cierra la app |

La PC antes estaba escrita en Python con PySide6 y PyAV; se reemplazó por el ejecutable nativo actual.

## 9. Rendimiento

La única medición guardada está en `pc-rust/.cargo/config.toml`. Se hizo en la PC de desarrollo y no tiene fecha registrada.

| Operación | `x86-64-v2` | `x86-64-v3` |
|---|---|---|
| Ajuste de color de un cuadro 4K | 43 ms | 9 ms |
| Conversión y nitidez | 30 a 90 % más | referencia |

A 30 fps hay 33 ms por cuadro: con v2 el color solo ya no entraba.

**Sin medir:** latencia de punta a punta, consumo de batería, y uso de CPU y memoria en sesiones largas. Los 40 ms iniciales del búfer son configuración, no la latencia total.

## 10. Pruebas

| Área | Cubierto | Dónde |
|---|---|---|
| Autenticación y cifrado | Vectores comunes, clave o canal equivocado, repeticiones, plazos, cupos | `auth.rs`, `AuthTest.kt` |
| Micrófono | Búfer, bloques de onda, frecuencias inválidas, PCM por TCP de punta a punta con salida simulada | `mic.rs` |
| Voz | Cadena de efectos | `voice_fx.rs` |
| Video | Rotación y escala en 4K, recorte, validación de `Host`, decodificación de H.264 y H.265 reales | `video.rs`, `mf_decoder.rs` |
| Control | Ida y vuelta, que no bloquee, actualización, lista blanca | `control.rs`, `ControlCommandsTest.kt` |
| Emparejamiento y red | Enlaces, IP permitidas, seguir a la PC | `discovery.rs`, `PairingTest.kt`, `FollowPcTest.kt` |
| Actualización | Versiones, orden de los pedazos, SHA-256 | `phone_app.rs`, `update_check.rs`, `UpdaterTest.kt` |
| Sesión Android | Cancelación, reinicio, bloqueos | `SessionTest.kt` |
| Interfaz | Estados de dispositivo, batería, onda y ajuste de volumen, ecualizador, contraste de colores | `ui/device.rs`, `ui/phone.rs`, `ui/page_voice.rs`, `ui/widgets.rs`, `ThemeContrastTest.kt` |

Las pruebas de Android están en `android/app/src/test/java/com/micrelay/`.

**Sin prueba automática:** captura y reproducción con hardware real, Opus por UDP de punta a punta, la cámara virtual de OBS, `speaker.rs`, `hotkeys.rs`, `tray.rs` y el recorrido visual de las pantallas.

`.github/workflows/ci.yml` corre las pruebas y clippy sin avisos en Windows, y las pruebas, lint y compilación de depuración de Android en Ubuntu.

## 11. Compilar, empaquetar y publicar

Hace falta Rust con el destino MSVC, el SDK de Android y JDK 17. El orden no importa: el APK ya no va dentro del `.exe`.

```powershell
cd android
.\gradlew.bat assembleDebug

cd ..\pc-rust
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --release
```

- Para probar la instalación en el teléfono, copiar el APK como `MicRelay.apk` al lado del `.exe`.
- `MICRELAY_TEST_DOWNLOADS`, al compilar, apunta el actualizador a un servidor local. `empaquetar.ps1` se niega a empaquetar con ella.
- La versión sale de `pc-rust/Cargo.toml` y Android la reutiliza: `1.1.0` da `versionCode` 10100.
- `mic_relay.exe --list` muestra las salidas de audio. `--minimized` arranca en la bandeja. `--headless` (con `--port`, `--device`, `--latency`, `--gain`) recibe solo el micrófono y necesita una clave ya creada.

**Paquete.** `scripts/empaquetar.ps1` corre las pruebas, compila el APK y el `.exe`, comprueba que no queden rutas privadas en el binario, junta las licencias con `scripts/avisos.py` y deja todo en `dist/` con `SHA256SUMS.txt`. Con `-SinTests` saltea las pruebas. Si falta la firma de Android, el nombre del archivo lo indica.

**Publicación.** Una etiqueta `vX.Y.Z` dispara `.github/workflows/release.yml`, que comprueba que coincida con la versión y crea un borrador. Publicarlo es un paso manual.

## 12. Limitaciones y deuda conocida

**Del producto**

- Un solo teléfono por función a la vez.
- Sin instalador ni firma Authenticode en el `.exe`.
- Seguir a la PC cuando cambia de IP funciona solo con la app abierta.
- La búsqueda automática depende de que la red deje pasar broadcast; si no, queda el QR o la IP a mano.

**Del código**

- `video.rs` y `mic.rs` son los archivos más largos (unas 2.000 y 1.600 líneas, con sus pruebas).
- Los callbacks de audio usan mutex y reservan memoria, lo que puede causar cortes con mucha carga.
- Algunos comentarios todavía citan archivos de la versión en Python.

**Pendiente de probar en la 1.1.0**

- Con un teléfono real: interfaz de una sola pantalla, actualización por WiFi y USB, y video con los códecs de Windows.
- En una edición N de Windows.

## 13. Mapa del repo

```text
README.md, CHANGELOG.md            presentación e historial de cambios
POLITICA_DE_PRIVACIDAD.md          qué datos se usan
LICENSE, LICENCIAS_DE_TERCEROS.md  MIT y licencias de dependencias
.github/workflows/                 ci.yml y release.yml
scripts/                           empaquetar.ps1 y avisos.py
pc-rust/
  .cargo/config.toml               destino de CPU y CRT estático
  build.rs                         versión, ícono y carga diferida de DLL
  testdata/                        videos H.264 y H.265 para las pruebas
  src/main.rs                      arranque y opciones de consola
  src/{mic,video,speaker,control}.rs   un motor por canal
  src/{auth,net_common,discovery}.rs   seguridad y red
  src/ui/                          ventana, pantallas y componentes
android/app/src/
  main/java/com/micrelay/          servicios, red y pantallas
  main/java/com/micrelay/ui/       tema y componentes
  test/java/com/micrelay/          pruebas JUnit
```

### Por dónde empezar según el cambio

| Quiero | Archivos |
|---|---|
| Agregar un efecto o preajuste de voz | `voice_fx.rs`, `ui/page_voice.rs` |
| Agregar una orden remota | `ControlCommands.kt`, `ControlService.kt`, `ui/phone.rs` |
| Cambiar un ajuste guardado | `settings.rs`, `ui/page_settings.rs` |
| Tocar el formato de video | `VideoPackets.kt`, `VideoService.kt`, `video.rs` |
| Cambiar el emparejamiento | `auth.rs`, `Auth.kt`, `Pairing.kt`, `net_common.rs` y sus pruebas |
| Ajustar la demora del micrófono | `JitterBuffer` en `mic.rs`, `ui/page_mic.rs` |
