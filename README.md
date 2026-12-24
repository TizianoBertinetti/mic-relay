# Mic Relay

[![CI](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

Usá el celular Android como micrófono, cámara y parlante de una PC con Windows, por WiFi o por cable USB, sin pasar por ningún servidor.

> English: Mic Relay turns an Android phone into a wireless microphone, webcam and speaker for a Windows PC. Kotlin/Compose app on the phone, a single native Rust executable on the PC, custom encrypted TCP/UDP protocols in between.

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

## Qué hace

El celular manda audio y video por la red local. La app de PC los recibe, les aplica efectos y los entrega como un micrófono y una cámara más, que Discord, OBS, Zoom, Meet o un juego pueden usar sin configuración extra. Windows no deja que un programa común cree esos dispositivos, así que Mic Relay se apoya en dos componentes ajenos: VB-Cable para el micrófono y la cámara virtual de OBS para la webcam.

| Área | Qué hace |
|---|---|
| Micrófono | El micrófono del celular llega a la PC por VB-Cable. Tres modos: PCM por TCP (máxima calidad), Opus por TCP (unas 10 veces menos datos) y Opus por UDP (menos demora, con ocultamiento de paquetes perdidos). Búfer adaptativo que sube la demora si la red se vuelve inestable y la baja cuando se normaliza |
| Efectos de voz | Cadena en Rust: reducción de ruido (RNNoise), filtros, ecualizador de 5 bandas, compuerta, compresor y limitador. 10 preajustes, favoritos y propios. El editor muestra la onda antes y después de los efectos, avisa si se te escucha bajo y ajusta el volumen con un botón |
| Atajos | Push-to-talk con la tecla que elijas y atajos globales para silenciar o cambiar de preajuste, con indicador flotante |
| Cámara | Cualquier cámara o lente del celular, hasta 4K, en H.264, H.265 (por hardware) o JPEG. Calidad automática según la lente, la luz, la red y la temperatura del celular. Fondo desenfocado, de un color o con una imagen propia, procesado en la PC sin mandar nada afuera. Sección Pro con ISO, velocidad, compensación, balance de blancos en kelvin y color. Zoom, enfoque, bitrate, rotación y espejo desde la PC. Salida a OBS Virtual Camera (720p a 4K, hasta 60 fps) y a un enlace MJPEG local (`127.0.0.1`, apagado por defecto) |
| Parlante | El audio de la PC suena también en el celular (captura loopback de WASAPI) |
| Conexión | Emparejamiento por QR, descubrimiento automático en la red local y reconexión sola. Por USB, con `adb` |

## Descargar e instalar

Los archivos de cada versión publicada están en [Releases](https://github.com/TizianoBertinetti/mic-relay/releases). La 1.1.0 figura como «sin publicar» en el [historial de cambios](CHANGELOG.md): si todavía no aparece, compilala (ver más abajo).

| Archivo | Qué es |
|---|---|
| `MicRelay-X.Y.Z-windows-x64.zip` | La app de PC, la del celular (`MicRelay.apk`), la licencia, los avisos de terceros y la política de privacidad |
| `MicRelay-X.Y.Z.apk` | La app del celular, suelta |
| `SHA256SUMS.txt` | Sumas para comprobar las descargas |

### Requisitos

| | |
|---|---|
| PC | Windows 10 u 11 de 64 bits, con un procesador con AVX2 (x86-64-v3): en general, Intel Core de 4.ª generación o AMD Ryzen en adelante. Algunos Pentium y Celeron no lo tienen |
| Micrófono virtual | [VB-Cable](https://vb-audio.com/Cable/) (gratis, de VB-Audio) |
| Cámara virtual (opcional) | [OBS Studio](https://obsproject.com/download), que incluye OBS Virtual Camera. No hace falta abrirlo |
| Celular | Android 8.0 o posterior (Opus requiere Android 10) |
| Red | PC y celular en la misma red WiFi. Por USB hace falta además `adb` ([Platform Tools](https://developer.android.com/tools/releases/platform-tools)) |

Video: Mic Relay usa los códecs de Windows. H.264 viene incluido (en las ediciones N hay que instalar el «Media Feature Pack»; sin él la app debería abrir igual y usar solo JPEG, pero no se probó en una edición N). H.265 puede pedir las «Extensiones de video HEVC» de Microsoft Store. Si la PC no puede abrir el códec elegido, el celular pasa solo al siguiente (H.265, H.264, JPEG) y las dos apps lo avisan. La decodificación la hace la placa de video por Direct3D 11, sin nada específico de AMD, Intel o NVIDIA; si la placa no puede, la hace el procesador. Solo se midió en AMD: en Intel y NVIDIA no se probó.

### En la PC

1. Instalá [VB-Cable](https://vb-audio.com/Cable/) como administrador y reiniciá si lo pide. Crea la salida `CABLE Input` y el micrófono `CABLE Output`.
2. Bajá el `.zip` y descomprimilo en una carpeta fija (por ejemplo, Documentos). Opcional, para comprobar la descarga en PowerShell: `Get-FileHash .\MicRelay-X.Y.Z-windows-x64.zip` y compará con `SHA256SUMS.txt`.
3. Abrí `mic_relay.exe`. No hay instalador ni hace falta el redistribuible de Visual C++.
4. El `.exe` **no tiene firma de código**, así que Windows SmartScreen puede mostrar «Windows protegió su PC». Si lo bajaste de Releases: «Más información» › «Ejecutar de todas formas».
5. Cuando el Firewall de Windows pregunte, permití las redes privadas.

### En el celular

La visita guiada que aparece al abrir la app de PC pregunta si ya tenés la app y, si no, ofrece tres formas:

1. **Con el cable USB:** te dice cómo activar la depuración USB, detecta el celular y la instala.
2. **Sin cable (Android 11 o más nuevo):** con la «Depuración inalámbrica» del celular, escaneando un QR.
3. **Bajarla desde el celular:** escaneá el QR con la cámara y bajá el `.apk`. Al abrirlo, Android pide permitir «instalar apps desconocidas» para el navegador (es porque la app no viene de Play Store). Permitilo, instalá y, si querés, volvé a desactivarlo. Play Protect puede mostrar un aviso.

Las dos primeras usan `adb`; si la PC no lo tiene, la visita ofrece bajarlo de Google. Una vez instalada, la copia que trae el programa se borra sola.

Para desinstalar: borrá la carpeta del `.exe` y `%APPDATA%\MicRelay`, y desinstalá la app del celular. Antes, desactivá «Iniciar con Windows» si lo habías activado.

**Actualizar.** En la PC, cuando hay una versión nueva, la fila Sistema ofrece «Actualizar y reiniciar»: baja el `.zip` de Releases, comprueba su SHA-256, reemplaza los archivos y se reabre. Nunca lo hace sola y la configuración se conserva. A mano: cerrala (también de la bandeja) y reemplazá los archivos por los del `.zip` nuevo. `MicRelay.apk` es la app del celular de esa misma versión; se borra sola cuando el celular ya la tiene (o a mano en Sistema › «Más ajustes»), y si hace falta se vuelve a bajar. Si el celular tiene una anterior, la fila Teléfono lo avisa y ofrece «Actualizar» por la conexión de siempre (Android pide confirmar en el celular) o «Instalar por USB», que sirve también para un celular nuevo.

## Primer uso

1. Abrí la app de PC: empieza a escuchar sola y arranca una visita que te marca qué tocar en cada paso. Se repite desde la fila Teléfono, en «Ver la visita guiada».
2. Abrí Mic Relay en el celular, tocá «Escanear QR» y apuntá al QR de la PC. Se hace una sola vez; después la PC aparece sola.
3. Tocá «Iniciar micrófono» o «Iniciar cámara» y aceptá los permisos. Con el control desde la PC activado, también se puede iniciar desde la PC.
4. En Discord, Meet o tu juego elegí `CABLE Output` como micrófono. Para la cámara, marcá «Mostrarla como webcam» en la fila Cámara y elegí `OBS Virtual Camera`.
5. Para sesiones largas, en el celular: Ajustes › «Evitar cortes de batería en Android».

La app de PC es una sola pantalla: a la izquierda, el visor (cámara, niveles y lecturas); a la derecha, las filas Cámara, Micrófono, Parlante, Teléfono y Sistema, que se abren de a una. La configuración queda en `%APPDATA%\MicRelay\config.json` y los errores internos en `panic.log`, en la misma carpeta.

**Por USB.** Con la depuración activada, la fila Teléfono arma el túnel (`adb reverse` para los cuatro puertos TCP) y el celular se conecta a `127.0.0.1`. `adb reverse` no lleva UDP: por cable, «Opus por UDP» se manda por TCP. Si hay más de un equipo enchufado, la app pregunta con cuál armar el túnel.

**Receptor de consola** (solo micrófono, necesita una clave ya creada abriendo antes la app con interfaz):

```powershell
mic_relay.exe --list                                   # salidas de audio disponibles
mic_relay.exe --headless --port 5005 --device "CABLE" --latency 60 --gain 1.0
```

### Problemas frecuentes

| Problema | Qué probar |
|---|---|
| El celular no encuentra la PC | Misma red WiFi (no la de invitados), red marcada como privada en Windows y la app permitida en el Firewall. El QR sirve aunque el descubrimiento falle |
| Se conecta pero no se escucha | Instalar VB-Cable y elegir `CABLE Output` en el programa (no `CABLE Input`) |
| No aparece la webcam | Instalar OBS Studio y marcar «Mostrarla como webcam» |
| Elegí H.265 y la cámara sale en H.264 | A Windows le falta el decodificador: instalar «Extensiones de video HEVC» de Microsoft Store y volver a elegir H.265 |
| El audio se corta con la pantalla apagada | Permitir la excepción de batería en Ajustes |
| «No se pudo instalar» al actualizar | La app instalada está firmada con otra clave (por ejemplo, una compilada por vos): desinstalala e instalá la de la release |

## Cómo funciona por dentro

La PC siempre escucha y el celular siempre se conecta. Cada función (micrófono, cámara, parlante, control) tiene su puerto y su sesión, así que si se cae la cámara el micrófono sigue.

```mermaid
flowchart LR
    subgraph Phone["Celular Android (Kotlin y Compose)"]
        MIC["StreamService: micrófono"]
        CAM["VideoService: cámara"]
        SPKA["SpeakerService: parlante"]
        CTLA["ControlService: JSON por líneas"]
        DISC["Discovery: escucha UDP 5010"]
    end

    subgraph PC["PC Windows (Rust, un solo .exe)"]
        ENG["mic.rs: búfer y voice_fx"]
        VID["video.rs: Media Foundation"]
        SPK["speaker.rs: loopback WASAPI"]
        CTL["control.rs"]
        BEA["discovery.rs"]
        UI["ui/: interfaz, un solo hilo"]
    end

    MIC -->|"TCP/UDP 5005"| ENG
    CAM -->|"TCP 5006"| VID
    SPK -->|"TCP 5008"| SPKA
    CTLA <-->|"TCP 5009"| CTL
    BEA -->|"UDP broadcast 5010"| DISC

    ENG --> VBC["VB-Cable"]
    VID --> VCAM["OBS Virtual Camera"]
    VID --> HTTP["MJPEG en 127.0.0.1:5007"]
    ENG & VID & SPK & CTL -->|"eventos"| UI
```

Las conexiones TCP empiezan con un reto HMAC-SHA256 mutuo basado en una clave de 32 bytes que viaja en el QR, y desde ahí todo va en registros AES-256-GCM. Los puertos de la figura son los de fábrica y se pueden cambiar. El anuncio de la red (UDP 5010) va sin cifrar e incluye el nombre de la PC.

Decisiones técnicas:

- **Protocolo propio en lugar de WebRTC.** Una cabecera fija y datos crudos alcanzan en una red local y dan control del búfer. Cuesta mantener dos implementaciones (Rust y Kotlin) y no hay secreto hacia adelante: quien grabe el tráfico y después consiga la clave puede descifrarlo.
- **Video: se decodifica todo, se procesa solo el último cuadro.** H.264 exige decodificar cada paquete, pero el recorte, el color y la salida trabajan solo con el cuadro más reciente, así la demora no se acumula. Cuesta cuadros perdidos si la PC no da abasto.
- **Códecs de Windows y de Android, sin códecs propios.** El binario es más chico y no se redistribuye H.264 ([por qué se sacó OpenH264](LICENCIAS_DE_TERCEROS.md#h264-y-h265)). Cuesta que las ediciones N de Windows sin el paquete multimedia queden solo con JPEG.
- **Compilación para `x86-64-v3` (AVX2).** Con `x86-64-v2`, el ajuste de color de un cuadro 4K tardaba 43 ms contra 9 ms (medido en la PC de desarrollo), más que los 33 ms que hay por cuadro a 30 fps. Cuesta que no corre en procesadores sin AVX2; al arrancar se comprueba y se avisa.
- **Opus por UDP opcional.** Un paquete perdido no frena a los siguientes; los repetidos o fuera de orden se descartan y los perdidos se tapan repitiendo el último sonido cada vez más bajo. Cuesta que hay que ocultar pérdidas y que no funciona por USB.

La PC antes estaba escrita en Python (PySide6 y PyAV); se reemplazó por un ejecutable nativo para no tener que instalar Python ni dependencias, con los mismos protocolos y cifrado.

## Compilar y probar

Hace falta [Rust](https://rustup.rs) estable (destino MSVC), JDK 17 y el SDK de Android. Para instalar en el celular desde una PC compilada a mano, copiá el APK como `MicRelay.apk` al lado del `.exe`:

```powershell
cd android; .\gradlew.bat assembleDebug
cd ..\pc-rust; cargo build --release
Copy-Item ..\android\app\build\outputs\apk\debug\app-debug.apk target\release\MicRelay.apk
```

Sin esa copia, la app baja de Releases el APK de su misma versión.

Pruebas, las mismas que corre la [CI](.github/workflows/ci.yml) (PC en Windows, Android en Linux, con lint):

```powershell
cd pc-rust; cargo test --locked; cargo clippy --locked --all-targets -- -D warnings
cd ..\android; .\gradlew.bat testDebugUnitTest lintDebug
```

Cubren la autenticación y el cifrado (con vectores compartidos entre Rust y Kotlin), el receptor de micrófono de punta a punta con PCM, el búfer, la cadena de voz, el escalado y el color del video, la decodificación de un H.264 real, la cola y el bitrate adaptable de la cámara, el canal de control, el descubrimiento y el emparejamiento. No tienen prueba automática la captura y reproducción con hardware real, Opus por UDP de punta a punta, H.265 ni la cámara virtual de OBS.

**Versiones y paquete.** La versión vive en `pc-rust/Cargo.toml` y Android la reutiliza (`versionCode`: 1.2.3 da 10203). Para armar el paquete: subir la versión, anotar los cambios en `CHANGELOG.md` y correr `./scripts/empaquetar.ps1` (pruebas, APK, `.exe`, avisos de terceros y SHA-256 en `dist/`; necesita Python 3; `-SinTests` saltea las pruebas). El APK se firma si existe `android/keystore.properties` (no se versiona) con `storeFile`, `storePassword`, `keyAlias` y `keyPassword`; sin él, el paquete sale marcado como `SIN-FIRMAR` y no sirve para publicar. Un tag `vX.Y.Z` dispara [release.yml](.github/workflows/release.yml), que deja una release en borrador; la firma sale de los secretos `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` y `ANDROID_KEY_PASSWORD`. Todas las versiones tienen que firmarse con la misma clave o Android rechaza la actualización.

## Limitaciones

- Solo Windows en la PC y Android en el celular, y las dos apps están en castellano.
- Un solo celular por función a la vez.
- Ni la latencia ni el consumo de batería están medidos, así que no se publican cifras.
- La versión 1.1.0 abre en un Windows 11 recién instalado, pero no se probó en una edición N, y su interfaz y la actualización del celular desde la PC no tienen todavía una prueba completa registrada con un celular.
- El `.exe` no tiene firma de código ni las apps se distribuyen por una tienda.
- Todos los celulares emparejados comparten la clave de la PC: revocar el acceso obliga a todos a escanear el QR de nuevo. No hay secreto hacia adelante.
- El enlace MJPEG local no pide clave: mientras esté activado, cualquier programa de la misma PC puede ver la cámara.
- Seguir a la PC cuando cambia de IP funciona solo con la app abierta, y el descubrimiento automático depende de que la red deje pasar broadcast; si no, queda el QR o la IP a mano.
- Está pensada para tu red. No la expongas a internet.

## Datos y privacidad

No hay servidores propios ni cuentas, Mic Relay no agrega analíticas propias, y el audio y el video no salen de tu red. El lector de QR del celular es de Google (ML Kit) y [envía a Google datos de diagnóstico y de uso](https://developers.google.com/ml-kit/android-data-disclosure): dispositivo, app, identificadores y métricas. La PC guarda en disco el nombre, la IP y la última conexión de cada celular (se borran desde la app), con la clave de emparejamiento cifrada con DPAPI, y al abrir consulta a GitHub si hay una versión nueva (se apaga en Sistema). El detalle está en la [política de privacidad](POLITICA_DE_PRIVACIDAD.md).

## Reportar un problema

Abrí un [issue](https://github.com/TizianoBertinetti/mic-relay/issues) con la versión (la PC la muestra en la fila Sistema; el celular, en Ajustes), la versión de Windows y de Android, qué hiciste y qué pasó. Sirven el registro (fila Sistema) y `%APPDATA%\MicRelay\panic.log`; revisalos antes, porque los issues son públicos. **Nunca** publiques el QR, la clave ni `config.json`.

## Licencia

[MIT](LICENSE) © Tiziano Bertinetti

Las bibliotecas que usa tienen sus propias licencias: ver [LICENCIAS_DE_TERCEROS.md](LICENCIAS_DE_TERCEROS.md).
