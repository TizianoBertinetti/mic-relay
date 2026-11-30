# PROJECT_STATUS — Mic Relay

> **Nota (30/11/2026):** la app de PC pasó de Python/PySide6 a Rust (`pc-rust/`), con los mismos protocolos y
> el mismo cifrado. Las auditorías de abajo se hicieron sobre la versión en Python: las rutas `pc/…` y las pruebas
> con pytest corresponden a esa versión. El estado actual de la PC y sus pruebas está en el README.


## Actualización 23/10/2026 (después de la auditoría v2)

Arreglado desde el informe de abajo (PRs #10, #11 y #12):

- **Seguridad:** protocolo `MRA3` con autenticación mutua; la sesión se reemplaza recién con un registro válido
  (N3); el UDP del micrófono usa la clave de su sesión TCP, contador con ventana anti-replay e IP fijada (N1);
  «Clave nueva» corta las sesiones (N4); tope de handshakes y registro agrupado (N7); línea de control acotada.
  Los ataques F1-F6 y F9 quedaron como tests de regresión.
- **PC:** QR oculto detrás de un botón (N5), config atómica y validada (C9), clave cifrada con DPAPI (N9),
  guardado diferido (P1), grabación de prueba con tope (C5), huella visible.
- **Android:** parlante vuelve a descartar el atraso (N2); sin emparejar no arranca nada (N6, N11); aviso y
  huella al reemplazar la clave (N8); clave en el Keystore (N9); C4, C6, C8, C12, P4 y `targetSdk 36` (D1).
- **Docs y CI:** protocolo en el README, política de privacidad, aviso de licencias y CI también en Windows.

Sigue pendiente: release firmado y R8 (D2, necesita la clave de firma), instalador de PC, carrera al reiniciar
servicios (C2), `join` en el hilo principal (P2), duplicación de servicios y motores (A1-A3), capturas reales del
README y probar todo de punta a punta con un teléfono.

---
*Última actualización: 2026-10-21 · Fuente: auditoría v2 (`AUDITORIA_CODIGO.md`, `AUDITORIA_UI.md`), `main` en `452dab3`, árbol limpio · Objetivo declarado (20/10): **publicar**.*

---

## 1. Resumen

Mic Relay convierte un celular Android en **micrófono, webcam y parlante inalámbricos de una PC con Windows**, gratis y sin límite de tiempo. La app Android (Kotlin/Compose) manda el micrófono (PCM u Opus, por TCP o UDP) y la cámara (H.264 por hardware o JPEG) por WiFi, o por USB con `adb reverse`. El cliente de PC (Python/PySide6) pasa el audio a VB-Cable y el video a OBS Virtual Camera o a un enlace MJPEG para OBS. Además hay parlante (audio de la PC en el teléfono), control remoto desde la PC y efectos de voz estilo Sonar. Desde el 20/10, el teléfono se **empareja con una clave del QR** y el tráfico va **cifrado con AES-256-GCM**. Es para streamers, gamers y gente que hace videollamadas con un celular mejor que su webcam o su micrófono.

## 2. Estado actual

**Etapa: MVP con seguridad base** (v1: MVP de uso personal). Todavía **no publicable**: `targetSdk 35`, sin release firmado, sin instalador de PC y sin política de privacidad.

**Completitud: ~48 % → ~65 %** respecto de "app competente y distribuible". Criterio explícito, con los mismos pesos que en la v1:

| Dimensión | Peso | v1 | v2 | Aporte v2 | Por qué |
|---|---|---|---|---|---|
| Funcionalidades núcleo | 40 % | 85 % | 85 % | 34 | Sin features nuevas; "Perfiles" quitado (no era núcleo). |
| Robustez y correctitud | 15 % | 50 % | 60 % | 9 | Se fueron el crash en API 26-27 y los cierres por excepciones de runtime. Quedan las carreras de reinicio, la batería, la grabación trabada y la regresión de atraso del parlante (N2). |
| Seguridad y privacidad | 15 % | 10 % | 65 % | 9,75 | TCP autenticado y cifrado, probado con ataques; confirmación del deep link. Falla el UDP (replay y secuestro, N1); la clave nueva no revoca; el QR queda expuesto. |
| Testing y CI | 10 % | 0 % | 60 % | 6 | 64 pytest + 18 JUnit, vectores comunes, CI verde con lint. Faltan video, parlante, servicios Android, CI en Windows y cobertura. |
| Distribución | 10 % | 15 % | 20 % | 2 | El CI produce un APK debug. Nada más. |
| Documentación y legal | 10 % | 35 % | 55 % | 5,5 | README profesional y LICENSE MIT. Faltan privacidad, `PROTOCOL.md` y capturas; el status del repo está viejo. |
| **Total** | | **≈48 %** | | **≈66 % (~65 %)** | |

Puntajes: **Código 4,7 → 6,1 · UI 6,5 → 6,7** (PC 6,7 → 6,9 · Android 6,3 → 6,4).
Hallazgos v1 (código + UI, 72): **✅ 9 · 🟡 14 · ❌ 47 · ⚠️ 2**. Nuevos: 13 de código (1 Alto, 5 Medios) y 6 de UI.

## 3. Qué funciona hoy (con evidencia)

> Sigue sin haber teléfono ni emulador: **ninguna transmisión de punta a punta con un dispositivo se verificó**. Lo que sí se verificó ahora es la interop real Kotlin ↔ Python por sockets.

| Feature | Evidencia |
|---|---|
| Compila, pasa el lint y los tests en Android | `testDebugUnitTest` 18/18, `lintDebug` 0 errores, `assembleDebug` OK (copia local); CI verde en `main` (run 39681276319). |
| Tests de PC | 64/64 en 3,2 s; `ruff` limpio. |
| Emparejamiento por QR con clave + confirmación | `Pairing.kt:18-34`, `MainActivity.kt:207-254`; `PairingTest`. |
| Reto HMAC y cifrado AES-GCM en TCP (mic, cam, spk, ctl) | Resistió downgrade, replay, reflexión y confusión de canal (`evidencia\test_ataques.py` A1-A6). |
| **Interop real teléfono ↔ PC** del handshake y los registros | `evidencia\InteropTest.kt` contra los motores reales: control en los dos sentidos y PCM `MIC2` intacto. |
| Micrófono PCM/Opus por TCP/UDP con jitter buffer adaptativo | `test_audio_engine.py` (13), `test_jitter_buffer.py` (7). |
| Efectos de voz | `test_voice_fx.py` (14); la página renderiza (`capturas\pc_voice_*.png`). |
| UI de PC en las 8 secciones y los 2 temas, con el kit común | 22 capturas nuevas en `capturas\`. |
| Detección de VB-Cable | Badge "VB-Cable detectado" en `pc_audio_light.png`. |
| Cámara, webcam virtual, enlace OBS y parlante | Código completo, sin cambios desde la v1; sin tests de punta a punta. |

## 4. Qué está roto o incompleto

**Bugs y fallas confirmados:**
- **UDP del micrófono:** replay de audio capturado, secuestro del audio en vivo con un datagrama y mezcla con el TCP en vivo (probado; N1).
- **Parlante:** el descarte de atraso dejó de funcionar con el cifrado; la demora puede crecer sin techo (probado; N2).
- **"Clave nueva"** no corta las sesiones abiertas (probado; N4).
- Una PC falsa en el medio puede cortar la sesión del teléfono real (relay; N3).
- El camino "escribí la IP" ya no funciona y la ayuda sigue proponiéndolo (N6).
- Config corrupta → clave nueva generada en silencio → teléfono desemparejado (C9 empeorado).
- Siguen de la v1: carreras al reiniciar servicios (C2), botón de batería que no funciona (C4), grabación de prueba trabada (C5), `ControlService` reiniciado en cada tecla (C6), defaults 1080/720 (C8).

**Incompleto:** `targetSdk 36`, release firmado, instalador de PC, política de privacidad, `PROTOCOL.md`, puertos de control y OBS en Ajustes de la PC, permisos denegados en Android, vista previa de cámara, controles de cámara, USB automático e i18n.

**TODO/FIXME:** 0 en el código.

## 5. Deuda técnica priorizada

| Prioridad | Deuda | Esfuerzo |
|---|---|---|
| P0 | **UDP con clave por sesión, contador con ventana anti-replay, emisor fijado** y exclusión TCP/UDP simultáneos (N1, C11) | M |
| P0 | Reemplazar la sesión solo tras el primer registro válido + autenticación mutua; "Clave nueva" que corte todo (N3, N4) | S |
| P0 | Arreglar `available()` de `SecureLink` o la medición de atraso del parlante, con test de regresión (N2) | S |
| P1 | QR oculto por defecto + ayudas y flujo de IP manual coherentes con el emparejamiento (N5, N6, N11) | S |
| P1 | Ciclo de vida de los servicios (token de generación o coroutines) y sacar los `join` del hilo principal (C2, P2) | M |
| P1 | `targetSdk 36` + release firmado + R8 + ícono (D1, D2) | M |
| P1 | Escritura atómica y validación de `Settings`; clave en DPAPI/Keystore (C9, N9) | S |
| P2 | CI en Windows, cobertura y los ataques de la auditoría como tests de regresión (N10) | S |
| P2 | `pyproject` con `requires-python` + lock + PyInstaller + instalador (D3) | M |
| P2 | Clase base de servicios Android, servidor TCP común, ViewModel, partir `main_window.py` (A1-A3) | M |
| P3 | Debounce de guardado, MJPEG compartido, wakelocks con timeout (P1, P3, P4) | S |

## 6. Mapa de funcionalidades

| Feature | v1 | v2 | Notas |
|---|---|---|---|
| Micrófono PCM/Opus por TCP | ✅ | ✅ | Cifrado; probado contra la PC real desde Kotlin (PCM). |
| Micrófono Opus por UDP | ✅ | 🟡 | Funciona y va cifrado, pero sin anti-replay (N1). |
| Selección de micrófono | 🟡 | ✅ | Crash en API 26-27 arreglado. |
| Jitter buffer adaptativo | ✅ | ✅ | Con tests. |
| VB-Cable y tono de prueba | ✅ | ✅ | |
| Cámara H.264/JPEG, bitrate adaptativo | ✅ | ✅ | Cifrada; sin tests de `video_core`. |
| Webcam virtual / enlace OBS | ✅ | ✅ | El puerto OBS no se configura en la UI. |
| Teléfono como parlante | ✅ | 🟡 | Regresión de atraso (N2). |
| Control remoto | 🟡 | 🟡 | Autenticado; sin lista blanca y con la carrera de reinicio. |
| Efectos de voz | 🟡 | 🟡 | Con tests; siguen la grabación trabada y el guardado por tick. |
| Descubrimiento en la LAN | 🟡 | 🟡 | Muestra la huella; el anuncio no está firmado. |
| Emparejamiento por QR / deep link | 🟡 | ✅ | Clave + confirmación; QR siempre visible (N5). |
| Autenticación | ❌ | 🟡 | TCP ✅; relay y revocación pendientes. |
| Cifrado | ❌ | 🟡 | TCP ✅; UDP débil. |
| Reconexión automática | ✅ | ✅ | Sin pareo reintenta para siempre (N11). |
| Excepción de batería | ❌ | ❌ | |
| Modo USB | 🟡 | 🟡 | Manual. |
| Bandeja, instancia única, inicio con Windows | ✅ | ✅ | |
| Tema claro/oscuro con kit común | ✅ | ✅ | `uplifto-ui`, contraste AA. |
| Perfiles de calidad | ❌ | — | Quitados a propósito (PR #7). |
| Tests / CI | ❌ | ✅ | 82 tests, CI verde; hay huecos. |
| Licencia | ❌ | ✅ | MIT. |
| Vista previa y controles de cámara, sincronía A/V | ❌ | ❌ | |
| Instalador PC / APK firmado / Play | ❌ | ❌ | |
| i18n, macOS/Linux, iOS | ❌ | ❌ | |

## 7. Brecha para ser una app competente

### 7.1 Mercado
Sin cambios respecto de la v1 (detalle y fuentes en `_auditoria\Microfono APP\PROJECT_STATUS.md`, sección 7.1): **DroidCam** (driver propio, freemium), **Iriun Webcam** (hasta 4K, freemium), **Camo** (controles pro, suscripción), **WO Mic** (micrófono virtual propio), **AudioRelay** (parlante y micrófono) y **Phone Link de Windows 11** (cámara gratis integrada). Mic Relay sigue siendo el único que junta mic + cámara + parlante + control + FX de voz gratis. Ahora además cifra el tráfico, algo que estos competidores no suelen destacar; es un punto de venta si se cierra el UDP.

### 7.2 Brechas (actualizadas)

| Área | Brecha | Clasificación | Estado v2 |
|---|---|---|---|
| Seguridad | Emparejamiento autenticado + cifrado | Imprescindible | 🟡 TCP hecho; UDP, revocación y relay pendientes |
| Estabilidad | Sin crashes en API 26-36, sin carreras, permisos denegados manejados | Imprescindible | 🟡 crashes conocidos fuera; carreras y permisos pendientes |
| Distribución | Instalador de Windows con venv embebido y guía de VB-Cable/OBS | Imprescindible | ❌ |
| Distribución | APK firmado, `targetSdk 36`, Play o GitHub Releases con actualizaciones | Imprescindible | ❌ (solo un APK debug en el CI) |
| Funcionalidad | USB automático | Imprescindible | ❌ |
| Funcionalidad | Controles de cámara | Imprescindible para competir como webcam | ❌ |
| Funcionalidad | Sincronía A/V | Diferenciador | ❌ |
| Funcionalidad | Supresión de ruido con ML; webcam y micrófono virtuales propios; multicámara | Diferenciador / Nice-to-have | ❌ |
| UX | Onboarding coherente con el QR, errores humanos, vista previa, a11y | Imprescindible | 🟡 contraste ✅; el resto pendiente |
| Soporte | Exportar el registro, diagnóstico, FAQ | Imprescindible | ❌ |
| Legal | Licencia, privacidad, GPLv2 de `pyvirtualcam`, justificación de `specialUse` | Imprescindible para publicar | 🟡 solo la licencia |
| Monetización | Freemium o donaciones | Nice-to-have | ❌ |

## 8. Roadmap recomendado (actualizado)

### Fase 0 — Arreglos críticos (1-2 semanas)

| Tarea | Esfuerzo | Depende de | Estado |
|---|---|---|---|
| ~~Fix de `getAddress()` (API 28) y `lintDebug` en verde~~ | S | — | ✅ hecho |
| ~~Confirmación al aplicar un QR o deep link, solo IPs privadas, bloqueado al transmitir~~ | S | — | ✅ hecho |
| ~~`catch (Exception)` en los bucles y validación de cabeceras~~ | S | — | ✅ hecho |
| ~~Commitear o descartar "Perfiles"~~ | S | — | ✅ hecho (PR #7) |
| **UDP seguro:** clave por sesión, contador anti-replay, emisor fijado, sin TCP+UDP a la vez | M | — | **nuevo, P0** |
| **Sesiones:** reemplazar solo tras un registro válido, "Clave nueva" que corte todo, tope de handshakes | S | — | **nuevo** |
| **Atraso del parlante** (`available()`) con test de regresión | S | — | **nuevo** |
| Token de generación en los servicios y sin `join` en el hilo principal | M | — | pendiente |
| Botón de batería (pantalla de ajustes general) y timeout de la grabación | S | — | pendiente |
| Borrar `pc.rar` y los `__pycache__` del disco | S | — | pendiente (el status decía "se borra") |

### Fase 1 — MVP sólido (3-5 semanas)

| Tarea | Esfuerzo | Depende de | Estado |
|---|---|---|---|
| ~~Emparejamiento autenticado: clave en el QR + HMAC por canal~~ | M | — | ✅ hecho |
| ~~Cifrado de TCP~~ | L | — | ✅ hecho |
| ~~Suite de pytest/JUnit + CI~~ | M | — | ✅ hecho (falta ampliar) |
| ~~LICENSE y README~~ | S | — | ✅ hecho |
| QR oculto por defecto, ayudas y flujo de IP manual coherentes, "Olvidar teléfono" | S | Fase 0 | **nuevo** |
| `PROTOCOL.md` con el handshake y los formatos; capturas reales en el README; reemplazar el status del repo | S | — | pendiente |
| CI en `windows-latest`, cobertura, ataques como regresión, tests de `video_core`/`spk_core` | S | Fase 0 | pendiente |
| Permisos denegados, errores de red legibles, ícono adaptativo, splash | S | — | pendiente |
| `targetSdk 36`, edge-to-edge, release firmado, R8 | S | — | pendiente |
| `pyproject` + lock + PyInstaller + instalador con chequeo de VB-Cable/OBS | M | — | pendiente |
| Puertos de control y OBS en Ajustes de la PC, política de privacidad, clave en DPAPI/Keystore | S | — | pendiente |

### Fase 2 — Competitividad (1-2 meses)
USB automático (M) · controles de cámara desde el teléfono y la PC (M) · vista previa local (S) · sincronía A/V (M, depende de `PROTOCOL.md`) · onboarding y a11y en los dos clientes (M) · refactor de servicios, ViewModel y `main_window.py` (M, con la red de tests de la Fase 1) · publicación en Play o GitHub Releases con actualizador (M).

### Fase 3 — Diferenciación (2-4 meses)
Supresión de ruido con ML (M) · webcam y micrófono virtuales propios (L) · multicámara (L, depende de la clave por dispositivo) · integración con Streamer Hub (M; el kit común ya está) · cliente macOS (L).

## 9. Riesgos y bloqueos

| Tipo | Riesgo | Mitigación |
|---|---|---|
| Seguridad | Inyección o secuestro del audio por UDP en redes compartidas; clave filtrada en un stream (QR visible); revocación que no revoca. El README promete más de lo que hay en UDP. | Fase 0 y 1 (N1, N3-N5). |
| Plataforma Android | `targetSdk 35` bloquea la publicación en Play; `specialUse` revisado; batería según el fabricante. | Fase 1; rediseñar el control dentro de los FGS de mic y cámara. |
| Calidad | Regresiones que los tests no ven: N2 entró con el cifrado porque nada prueba el parlante; el CI no corre en Windows. | Tests del parlante y de video, job en Windows. |
| Dependencias de terceros | VB-Cable y OBS instalados aparte; Phone Link compite gratis en video. | Concentrar el valor en audio + combo; drivers propios en la Fase 3. |
| Legal | GPLv2 de `pyvirtualcam` frente a una distribución binaria con licencia MIT; falta la política de privacidad. *No es asesoramiento legal.* | Nota de licencias de terceros; aislar la vcam o elegir una licencia compatible antes de distribuir binarios. |
| Proceso | 7 PRs en un día, con merges seguidos que cancelaron 5 corridas del CI en `main`. | Mergear de a uno o desactivar `cancel-in-progress` en `main`. |

## 10. Próximos 5 pasos (por impacto/esfuerzo)

1. **Cerrar el UDP**: clave por sesión derivada de un handshake, contador de 64 bits con ventana anti-replay, emisor fijado y rechazo de UDP con TCP activo. Convertir `test_F5/F6/F9` en tests del proyecto. *M*
2. **Sesiones bien cerradas**: reemplazar solo tras el primer registro válido, que "Clave nueva" corte las 4 sesiones, tope de handshakes en curso (`test_F1/F2/F3`). *S*
3. **Arreglar el atraso del parlante** (`SecureLink.available()` o medición propia) con su test JUnit. *S*
4. **Emparejamiento coherente en la UI**: QR oculto por defecto, ayudas sin "escribí la IP", `NotPaired` como error terminal con CTA, aviso si cambia la clave. *S*
5. **Camino a publicar**: `targetSdk 36` + firma + R8 + ícono, política de privacidad, y el instalador de PC (`pyproject` + lock + PyInstaller). *M*
