# PROJECT_STATUS — Mic Relay

## Actualización 20/10/2026

> **Objetivo del proyecto (decidido por Tiziano el 20/10/2026): publicar las 4 apps** (Streamer Hub, Mic Relay, Castly y Postulaciones). Este informe se escribió con la idea de que eran herramientas personales; donde dice "no publicar" o "solo uso privado", leer "falta para publicar".
>
> **Plan de corrección**, en el orden de la auditoría: 1) limpieza y status al día; 2) arreglos urgentes en los cuatro; 3) CI y kit de UI común; 4) camino a publicar, proyecto por proyecto.

- **Se publicará.** Antes de sumar funciones: emparejamiento con confirmación, cifrado, tests y targetSdk 36 (pasos 2 y 4 del plan).
- **Basura:** `pc.rar` se borra del disco (ya estaba ignorado por `*.rar`).
- En GitHub hay una rama `claude/portfolio-polish` del 20/10 con README, pruebas y CI. Cuando se integre, la sección "Testing y CI" de este informe queda desactualizada.

---

*Última actualización: 2026-10-20 · Fuente: auditoría (`AUDITORIA_CODIGO.md`, `AUDITORIA_UI.md`) · Estado auditado: working tree con cambios sin commitear (se está quitando la feature "Perfiles").*

---

## 1. Resumen

Mic Relay convierte un celular Android en **micrófono, webcam y parlante inalámbricos de una PC con Windows**, sin límite de tiempo y gratis. La app Android (Kotlin/Compose) transmite por WiFi (o por USB con `adb reverse`) el micrófono (PCM u Opus, por TCP o UDP) y la cámara (H.264 por hardware o JPEG). El cliente de PC (Python/PySide6) recibe y redirige: el audio a **VB-Cable** (aparece como micrófono "CABLE Output" en Discord, OBS o juegos) y el video a **OBS Virtual Camera** o a un enlace MJPEG para OBS. Además, el teléfono puede reproducir el audio de la PC, la PC puede controlar el teléfono a distancia, y hay efectos de voz al estilo SteelSeries Sonar. Está pensado para streamers, gamers y gente que hace videollamadas y tiene un celular mejor que su webcam o su micrófono. Resuelve el "no tengo micrófono o webcam decentes" sin pagar suscripciones ni instalar drivers propietarios.

## 2. Estado actual

**Etapa: MVP de uso personal** (funciona para el autor en su red de casa; **no es publicable**).

**Completitud estimada: ~48 %** respecto de "app competente y distribuible". Criterio explícito, ponderado:

| Dimensión | Peso | Avance | Aporte | Por qué |
|---|---|---|---|---|
| Funcionalidades núcleo (mic, cámara, parlante, control, FX, descubrimiento, QR) | 40 % | 85 % | 34 | Todo implementado; falta USB automático, controles de cámara y sincronía A/V. |
| Robustez y correctitud | 15 % | 50 % | 7,5 | Crash en Android 8.x, carreras al reiniciar, hilos sin `catch` de runtime. |
| Seguridad y privacidad | 15 % | 10 % | 1,5 | Sin autenticación ni cifrado; deep link explotable. |
| Testing y CI | 10 % | 0 % | 0 | No hay tests ni CI. |
| Distribución (instalador, release firmado, store) | 10 % | 15 % | 1,5 | APK debug, `.bat` con `pip install`, targetSdk no publicable. |
| Documentación y legal | 10 % | 35 % | 3,5 | README bueno pero desactualizado; sin licencia ni política de privacidad. |
| **Total** | | | **≈ 48 %** | |

Puntajes de la auditoría: **Código 4,7/10 · UI 6,5/10** (PC 6,7 · Android 6,3).

## 3. Qué funciona hoy (con evidencia)

> **Importante:** no hubo teléfono ni emulador disponible, así que **ninguna transmisión de punta a punta se verificó**. "Verificado" acá significa que compila, importa o renderiza, y que el código está completo.

| Feature | Evidencia |
|---|---|
| La app Android compila | `gradlew assembleDebug` OK en 41 s, 0 warnings de Kotlin, APK de 11,5 MB (sobre una copia del working tree actual). |
| El cliente de PC arranca y renderiza sus 8 secciones en tema claro y oscuro | `MainWindow` instanciada y capturada sin errores; los 13 módulos importan; `ast` 16/16. |
| Detección de VB-Cable | La captura muestra "VB-Cable detectado" en la máquina auditada (`main_window.py:845-850`). |
| Detección de OBS Virtual Camera | Badge "Disponible, desactivada" en la captura (`video_core.py:45-57`). |
| Micrófono PCM/Opus por TCP/UDP con jitter buffer adaptativo | Código completo en ambos extremos: `StreamService.kt:181-294`, `mic_core.py:151-586`. |
| Cámara H.264 por hardware o JPEG con bitrate y calidad adaptativos, hasta 4K | `VideoService.kt:231-476`, `video_core.py:383-474`. |
| Webcam virtual (pyvirtualcam) y enlace MJPEG para OBS en `127.0.0.1` | `video_core.py:171-265`. |
| Teléfono como parlante (loopback WASAPI) | `spk_core.py`, `SpeakerService.kt`. |
| Control remoto desde la PC | `control_core.py`, `ControlService.kt`, `ui/control_page.py`. |
| Efectos de voz (EQ de 5 bandas, HP/LP, reducción de ruido, puerta, compresor, preajustes, favoritos, prueba A/B) | `voice_fx.py`, `ui/voice_page.py`; la página renderiza. |
| Descubrimiento por UDP broadcast y QR de emparejamiento | `discovery.py`, `Discovery.kt`, `qr_widget.py`, `Pairing.kt`. |
| Bandeja, instancia única, inicio con Windows y configuración persistente | `mic_hub.pyw`, `settings.py`, `main_window.py:310-331`. |
| Repo sin secretos | Revisión del código y de `git log -p --all` (6 commits). |

## 4. Qué está roto o incompleto

**Bugs conocidos** (detalle en `AUDITORIA_CODIGO.md`):
- **Crash al abrir en Android 8.0/8.1**: `AudioDeviceInfo.getAddress()` es API 28 y `minSdk` es 26 (`MicDevices.kt:15`; error de lint `NewApi`).
- **Un deep link `micrelay://pair` cambia la PC destino sin confirmación**; con el control remoto activo, eso permite redirigir cámara y micrófono a un tercero (`MainActivity.kt:204-210`, `AndroidManifest.xml:32-37`).
- El botón "Evitar que Android corte la transmisión" no surte efecto: falta el permiso `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS` (`MainActivity.kt:523-531`).
- Carreras al reiniciar servicios: pueden quedar dos hilos transmitiendo (`StreamService.kt:140-152` y equivalentes).
- `RuntimeException` en los hilos de trabajo tiran la app entera (`SpeakerService.kt:158-182`, `StreamService.kt:297-307`).
- La grabación de prueba de voz puede quedar trabada si se corta el audio (`mic_core.py:340-351`).
- Con el control remoto activo, cada tecla del campo IP reinicia el servicio de control (`MainActivity.kt:186-199`).
- Error de lint `MissingPermission` en `StreamService.kt:263`; `lintDebug` falla.

**Incompleto o a medias:**
- La feature "Perfiles" se está quitando (`Profiles.kt` borrado sin commitear), pero el último commit la anuncia.
- Los puertos de control (5009) y del enlace OBS (5007) no se pueden configurar en la UI, aunque el README lo dice (`README.md:34`).
- La sección de protocolo del README está desactualizada (`MIC1`/`CAM1` contra `MIC2`/`CAM2` reales, `README.md:70-76`).
- USB solo de forma manual (`adb reverse` a mano).
- Sin vista previa de la cámara en el teléfono, sin controles de enfoque, zoom, exposición ni linterna.
- Los rótulos japoneses del sistema de diseño están vacíos (`ui_theme.py:135-144`).

**TODO/FIXME en el código:** ninguno (0 marcadores). La deuda no está anotada en el código: está en este documento.

## 5. Deuda técnica priorizada

| Prioridad | Deuda | Esfuerzo |
|---|---|---|
| P0 | Autenticación + cifrado de los 5 canales (token en el QR, HMAC de desafío, TLS-PSK o DTLS) | L |
| P0 | Confirmación al emparejar + validación de host y de cabeceras de red | S |
| P0 | Fix de API 28 en `MicDevices` y `catch` de `Exception` en todos los bucles de trabajo | S |
| P1 | Cero tests: suite mínima (jitter buffer, parsers de protocolo, voice_fx, settings, `Pairing.parse`) + CI | M |
| P1 | Protocolo especificado en `PROTOCOL.md` con vectores de prueba compartidos Kotlin/Python | M |
| P1 | Ciclo de vida de los servicios Android: token de generación o coroutines con cancelación; sin `join` en el hilo principal | M |
| P2 | Clase base para los 4 servicios Android y servidor TCP común en Python (hoy hay 4 copias de cada uno) | M |
| P2 | `ViewModel` + DataStore con claves tipadas en Android; partir `main_window.py` (1.024 líneas) | M |
| P2 | Empaquetado: `pyproject` + lock, Python ≥ 3.12 declarado, PyInstaller + instalador; release Android firmado + R8 | M |
| P3 | Kit de UI forkeado de Streamer Hub (142/94 líneas de diferencia, código muerto): extraer a un paquete común | M |
| P3 | Guardado de configuración con debounce y escritura atómica | S |

## 6. Mapa de funcionalidades

| Feature | Estado | Notas |
|---|---|---|
| Micrófono PCM por TCP | ✅ | E2E no verificado. |
| Micrófono Opus por TCP/UDP + ocultamiento de pérdidas | ✅ | Requiere Android 10+ con encoder Opus; si no hay, cae a PCM. |
| Selección de micrófono (interno, cable, USB, Bluetooth) | 🟡 | Crashea en Android 8.x (API 28). |
| Jitter buffer adaptativo y latencia configurable | ✅ | |
| Salida a VB-Cable con selección de dispositivo y tono de prueba | ✅ | Depende de que el usuario instale VB-Cable. |
| Cámara H.264 (hasta 2160p) / JPEG (hasta 1440p) | ✅ | Resoluciones y fps según las capacidades reales de la cámara. |
| Bitrate y calidad adaptativos según la red | ✅ | |
| Webcam virtual (OBS Virtual Camera) | ✅ | Depende de que el usuario instale OBS. |
| Enlace MJPEG para OBS | ✅ | Solo `127.0.0.1`; puerto no configurable en la UI. |
| Rotación y espejo en la PC | ✅ | |
| Teléfono como parlante | ✅ | Solo Windows (WASAPI loopback). |
| Control remoto desde la PC | 🟡 | Funciona por diseño, pero sin autenticación (riesgo crítico combinado con el deep link). |
| Efectos de voz (EQ, NR, puerta, compresor, preajustes, favoritos, A/B) | 🟡 | Completo; bug de grabación trabada; guarda a disco en cada tick. |
| Descubrimiento automático en la LAN | 🟡 | Funciona; se puede falsificar. |
| Emparejamiento por QR / deep link | 🟡 | Sin secreto ni confirmación. |
| Reconexión automática | ✅ | Backoff de 1-5 s en todos los canales. |
| Excepción de batería | ❌ | El botón no funciona sin el permiso. |
| Modo USB | 🟡 | Manual (`adb reverse`), sin detección ni UI. |
| Bandeja, instancia única, inicio con Windows | ✅ | |
| Tema claro/oscuro (PC y Android) | ✅ | |
| Perfiles de calidad en la app | ❌ | Se están quitando (cambio sin commitear). |
| Vista previa de la cámara en el teléfono | ❌ | |
| Controles de cámara (enfoque, zoom, exposición, linterna, balance de blancos) | ❌ | |
| Sincronía audio/video | ❌ | Canales independientes; no hay timestamps compartidos. |
| Autenticación / cifrado | ❌ | |
| Tests / CI | ❌ | |
| Instalador de PC / APK firmado / Play Store | ❌ | |
| Clientes macOS / Linux, app iOS | ❌ | `spk_core` y la detección de vcam son específicos de Windows. |
| i18n | ❌ | Strings hardcodeados en español en ambos clientes. |

## 7. Brecha para ser una app competente

### 7.1 Qué hace el mercado

| Competidor | Qué ofrece (resumen) | Modelo |
|---|---|---|
| **DroidCam** (Dev47Apps) | Android (y un cliente iOS nuevo) → Windows/Linux; WiFi o USB; **instala su propio driver** de webcam ("DroidCam Webcam") y su audio; uso gratis ilimitado en definición estándar. | Freemium (HD pago). |
| **Iriun Webcam** | Webcam inalámbrica o USB para Windows y macOS, hasta 4K. | Freemium. |
| **Camo** (Reincubate) | Webcam "pro" con controles de lente, exposición, encuadre, efectos y overlays; iOS/Android → Windows/macOS. *(Por conocimiento general; no se consultó la fuente oficial.)* | Suscripción. |
| **WO Mic** | Teléfono como micrófono por WiFi, USB o Bluetooth, con **driver de micrófono virtual propio**. | Gratis con funciones limitadas + suscripción (~USD 1/mes según reseñas). |
| **AudioRelay** | El teléfono como **parlante y como micrófono** de la PC por WiFi o USB, varios dispositivos a la vez. | Freemium (precio no publicado en la home). |
| **Windows 11 Phone Link — "cámara conectada"** | Integrado en Windows 11 (24H2): el Android aparece como webcam en Zoom, Teams o Meet, cambio de lente, gratis. Solo video. | Gratis, del sistema operativo. |
| Referencia para FX de voz: **NVIDIA Broadcast / SteelSeries Sonar** | Supresión de ruido con IA, ecualizador con preajustes. *(Conocimiento general.)* | Gratis, atado a su hardware o ecosistema. |

**Posicionamiento real:** Mic Relay es el único de la lista que junta **mic + cámara + parlante + control remoto + FX de voz, gratis y sin drivers propios**. Ese "sin drivers propios" es a la vez su ventaja (cero código de kernel) y su principal fricción: el usuario tiene que instalar VB-Cable y OBS aparte, mientras DroidCam y WO Mic lo resuelven en un instalador. Además, Phone Link ya cubre gratis el caso "solo webcam", así que el valor de Mic Relay está en el **combo** y en la **calidad de audio**.

### 7.2 Brechas

| Área | Brecha | Clasificación |
|---|---|---|
| Seguridad | Emparejamiento autenticado + cifrado; confirmación de deep link | **Imprescindible** |
| Estabilidad | Sin crashes en API 26-36, sin carreras, manejo de permisos denegados | **Imprescindible** |
| Distribución | Instalador de Windows de un clic (con el venv embebido) que guíe o incluya la instalación de VB-Cable (respetando su licencia) y de la cámara virtual | **Imprescindible** |
| Distribución | APK firmado, targetSdk 36, ficha en Play o al menos releases en GitHub, actualizaciones automáticas | **Imprescindible** |
| Funcionalidad | Modo USB automático (detectar `adb` y hacer `reverse` solo, o AOA) | **Imprescindible** (todos los competidores lo tienen) |
| Funcionalidad | Controles de cámara: enfoque/tap-to-focus, zoom, exposición, linterna, lente gran angular o tele | **Imprescindible** para competir como webcam |
| Funcionalidad | Sincronía A/V cuando se usan cámara y micrófono juntos (OBS/Discord) | Diferenciador → imprescindible para streamers |
| Funcionalidad | Supresión de ruido con ML (RNNoise o DeepFilterNet) además de `afftdn` | **Diferenciador** |
| Funcionalidad | Webcam virtual propia (sin depender de OBS), por ejemplo con la Media Foundation Virtual Camera API de Windows 11 | **Diferenciador** |
| Funcionalidad | Varios teléfonos a la vez (multicámara) | Nice-to-have |
| Funcionalidad | Fondos y desenfoque, encuadre automático | Nice-to-have (Camo y Broadcast ya lo hacen) |
| Plataformas | Cliente macOS/Linux; app iOS | Nice-to-have |
| UX | Onboarding (asistente de primera vez), mensajes de error humanos, vista previa en el teléfono, a11y (contraste, teclado, TalkBack) | **Imprescindible** |
| Soporte | Exportar registro y diagnóstico, reporte de crashes opt-in, FAQ (firewall, Bluetooth, batería por fabricante) | Imprescindible |
| Legal | Licencia del repo, política de privacidad, revisión de GPLv2 (`pyvirtualcam`), justificación del FGS `specialUse` | **Imprescindible** para publicar |
| Monetización | Si aplica: freemium (por ejemplo, gratis hasta 1080p/PCM y Pro con 4K, FX con ML y multicámara), o donaciones. Hoy no hay nada. | Nice-to-have |

## 8. Roadmap recomendado

### Fase 0 — Arreglos críticos (1-2 semanas)

| Tarea | Esfuerzo | Depende de |
|---|---|---|
| Fix de `getAddress()` (API 28) y pasar `lintDebug` a verde | S | — |
| Confirmación al aplicar un QR o deep link; rechazar hosts no privados; ignorar emparejamientos durante transmisiones | S | — |
| `catch (e: Exception)` en todos los bucles de trabajo y validación de cabeceras (`rate`, `channels`, `codec`) | S | — |
| Token de generación en los servicios (carrera de reinicio) y quitar los `join` del hilo principal | M | — |
| Arreglar el botón de batería (pantalla de ajustes general) y el timeout de la grabación de prueba | S | — |
| Commitear o descartar el retiro de "Perfiles"; borrar `pc.rar` y los `__pycache__` | S | — |

### Fase 1 — MVP sólido (3-5 semanas)

| Tarea | Esfuerzo | Depende de |
|---|---|---|
| Emparejamiento autenticado: token aleatorio en el QR, HMAC de desafío en cada canal, peer fijado | M | Fase 0 |
| Cifrado (TLS-PSK con el token, o Noise) para TCP; definir la política para UDP | L | Emparejamiento |
| `PROTOCOL.md` versionado + tests de protocolo en Kotlin y Python + suite `pytest` (jitter, FX, settings) + CI (ruff, pytest, `gradlew lint test`) | M | — |
| Manejo de permisos denegados, errores de red legibles, ícono adaptativo, splash | S | — |
| targetSdk 36, release firmado, R8 | S | — |
| `pyproject` + lock + PyInstaller + instalador (Inno Setup) con chequeo de VB-Cable/OBS | M | — |
| Completar Ajustes (puertos de control y OBS), README actualizado, LICENSE, política de privacidad | S | — |

### Fase 2 — Competitividad (1-2 meses)

| Tarea | Esfuerzo | Depende de |
|---|---|---|
| Modo USB automático (`adb reverse` gestionado desde la PC) | M | Fase 1 |
| Controles de cámara (tap-to-focus, zoom, exposición, linterna, selección de lente) desde el teléfono y desde la página Control | M | Fase 1 |
| Vista previa local en el teléfono | S | — |
| Sincronía A/V (timestamps comunes y compensación configurable) | M | `PROTOCOL.md` |
| Onboarding en ambos clientes; a11y (contraste, teclado, TalkBack, 48 dp) | M | — |
| Refactor: base común de servicios, `ViewModel`, partir `main_window.py` | M | Tests de Fase 1 |
| Publicación (Play o releases en GitHub con actualizador) | M | Fase 1 |

### Fase 3 — Diferenciación (2-4 meses)

| Tarea | Esfuerzo | Depende de |
|---|---|---|
| Supresión de ruido con ML (RNNoise o DeepFilterNet) en la cadena de voz | M | — |
| Webcam virtual propia (Media Foundation, Windows 11) y micrófono virtual propio o guiado, para no depender de OBS ni de VB-Cable | L | Fase 2 |
| Multicámara (varios teléfonos) | L | Emparejamiento |
| Integración con Streamer Hub (kit de UI compartido, control desde el hub) | M | Kit extraído |
| Cliente macOS | L | Core desacoplado de WASAPI |

## 9. Riesgos y bloqueos

| Tipo | Riesgo | Mitigación |
|---|---|---|
| Seguridad / privacidad | Espionaje de cámara y micrófono vía deep link + control remoto; inyección de audio y video en la LAN. Es el riesgo reputacional más grave si se publica así. | Fase 0 y Fase 1 (confirmación + autenticación + cifrado). |
| Plataforma (Android) | Restricciones de servicios en primer plano (Android 14-16): `specialUse` revisado por Play, inicio desde segundo plano prohibido, optimizaciones de batería de cada fabricante. | Rediseñar el control remoto dentro de los FGS de mic y cámara; FAQ por fabricante. |
| Plataforma (Play) | targetSdk 35 bloquea publicar; hace falta política de privacidad; la ficha de seguridad de los datos tiene que declarar transmisión de A/V. | Fase 1. |
| Dependencia de terceros | VB-Cable (donationware, licencia propia) y OBS Virtual Camera instalados aparte; si cambian o no están, la feature principal no anda. Phone Link de Windows compite gratis en video. | Drivers o APIs propias a futuro (Fase 3); concentrar el valor en el audio y el combo. |
| Legal / licencias | `pyvirtualcam` es GPLv2: distribuir un binario que la incluya condiciona la licencia del conjunto. El repo no tiene licencia. | Elegir una licencia compatible o aislar la vcam. *Esto no es asesoramiento legal: consultar si se va a distribuir comercialmente.* |
| Técnico | Python + GIL para decodificar 4K y procesar audio en tiempo real: posible contención (no medida). | Medir; si hace falta, mover la decodificación a un proceso aparte o usar hwaccel en PyAV. |
| Técnico | Python ≥ 3.12 requerido sin declarar; el `.bat` instala paquetes en el Python global en cada arranque. | Empaquetado en Fase 1. |
| Proceso | Cero tests y desarrollo muy rápido (5 commits grandes en un día): alta probabilidad de regresiones. | CI en Fase 1. |

## 10. Próximos 5 pasos (ordenados por impacto/esfuerzo)

1. **Confirmación obligatoria al aplicar un emparejamiento** (diálogo con nombre e IP, solo IPs privadas, bloqueado durante transmisiones). Cierra la cadena de espionaje más barata. *S*
2. **Fix de API 28 en `MicDevices.kt:15` + `catch (Exception)` en los bucles de los 4 servicios + validar cabeceras de red**, y dejar `lintDebug` en verde. Elimina los crashes conocidos. *S*
3. **Token de emparejamiento en el QR + autenticación HMAC en los 5 canales** (y fijar el peer en el UDP). Sin esto no hay forma responsable de distribuir la app. *M*
4. **Suite de tests mínima + CI** (jitter buffer, parsers de `MIC2`/`CAM2`/`SPK1`, voice_fx, settings, `Pairing.parse`) y `PROTOCOL.md`. Protege los pasos siguientes. *M*
5. **Empaquetado**: `pyproject` + lock + PyInstaller/instalador para la PC y release Android firmado con targetSdk 36, ícono propio y manejo de permisos denegados. Pasa de "funciona en mi PC" a "lo puede instalar otro". *M*

---

<sub>Fuentes de la investigación de competidores: [DroidCam (dev47apps.com)](https://www.dev47apps.com/), [AudioRelay (audiorelay.net)](https://audiorelay.net/), [AlternativeTo: WO Mic](https://alternativeto.net/software/wo-mic), [Techjockey: AudioRelay](https://www.techjockey.com/detail/audiorelay), [Android Authority: Phone Link webcam](https://www.androidauthority.com/android-phone-webcam-phone-link-3421537/), [9to5Mac: Windows 11 Android webcam](https://9to5mac.com/2024/02/29/windows-11-borrowing-apples-iphone-as-a-webcam-feature-for-android/), [Android Developers: requisito de target SDK](https://developer.android.com/google/play/requirements/target-sdk). Los datos de Camo, Iriun, NVIDIA Broadcast y SteelSeries Sonar salen de conocimiento general y listados de terceros; no se verificaron en sus sitios oficiales.</sub>
