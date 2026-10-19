# Mic Relay

Usa el micrófono **y la cámara** del celular en la PC por WiFi, **sin límite de tiempo**.

```
Celular (app Android)  --TCP/WiFi-->  PC (pc/mic_hub.pyw)  -->  VB-Cable (micrófono)      -->  Discord, OBS, juegos...
                                                          -->  OBS Virtual Camera (webcam)
                                                          -->  enlace http para OBS
```

## En la PC

1. Instalá un cable de audio virtual, p. ej. [VB-Cable](https://vb-audio.com/Cable/) (gratis). Crea la salida
   `CABLE Input` y el micrófono `CABLE Output`.
2. Abrí `pc\Abrir Mic Relay.bat` (instala las dependencias la primera vez y abre la interfaz).
   La primera vez, permití Python en el Firewall de Windows para **redes privadas**.
3. En Discord/OBS/etc. elegí **CABLE Output** como micrófono.
4. Para la cámara: instalá [OBS Studio](https://obsproject.com/download) (trae la *OBS Virtual Camera*), activá
   «Enviar a la cámara virtual» en la sección Cámara y elegí **OBS Virtual Camera** en Discord/Meet/Zoom.
   Alternativa sin webcam virtual: en OBS, fuente *Navegador* con el enlace `http://127.0.0.1:5007/`.

### Interfaz (`pc\mic_hub.pyw`)
Mismo estilo que Streamer Hub (papel washi / sello bermellón, tema claro y oscuro).

| Sección | Qué hay |
|---|---|
| 00 Conexión | Iniciar/detener el receptor, IP y puerto para copiar a la app, vúmetro, volumen y silenciar |
| 01 Audio | Elegir la salida (por defecto `CABLE Input`), probar tono, latencia |
| 02 Voz | Efectos del micrófono estilo Sonar: preajustes (Flat, Clarity, Broadcast, Deep Voice, Walkie Talkie…), ecualizador de 5 bandas con curva, reducción de ruido, puerta, compresor, favoritos, preajustes propios y prueba de grabación con/sin efectos |
| 03 Cámara | Vista previa, girar/espejar, salida a webcam virtual (OBS Virtual Camera) y enlace para una fuente Navegador de OBS |
| 04 Parlante | El audio de la PC suena también en el teléfono (captura loopback de WASAPI, puerto 5008) |
| 05 Control | Maneja el teléfono desde la PC: iniciar/detener cámara, micrófono y parlante, y cambiar lente, resolución, fps, códec, modo de audio y entrada en vivo |
| 06 Registro | Conexiones y desconexiones del teléfono |
| 07 Ajustes | Tema, puertos (micrófono 5005, cámara 5006, parlante 5008, control 5009), descubrimiento, escuchar al abrir, seguir en la bandeja, iniciar con Windows |

### Comodidad
- **Descubrimiento automático:** la PC se anuncia en la red (UDP de difusión, puerto 5010) y la app muestra
  «PCs encontradas»; con una sola, completa la IP y los puertos sola.
- **QR de emparejamiento:** la sección Conexión muestra un QR (`micrelay://pair?...`). La app lo escanea con
  «Escanear QR de la PC», o se puede leer con la cámara normal del teléfono.
- **Perfiles** en la app: «Directo 1080p», «Calidad máxima 4K», «Solo voz eficiente», «Mínima demora» y los tuyos.
- **Control remoto:** en la app, «Activar control desde la PC»; después se maneja todo desde la sección Control.
  Android solo deja *iniciar desde cero* la cámara o el micrófono con la app a la vista; cambiar o detener lo que
  ya corre funciona con la pantalla apagada.

La configuración se guarda en `%APPDATA%\MicRelay\config.json`. Con "Iniciar con Windows" la app queda en la
bandeja y el receptor arranca solo: el celular se conecta cuando lo abrís.

### Sin interfaz (opcional)
`pc\receptor_consola.bat` o `python pc\mic_receiver.py`: `--port 5005`, `--device "texto"` o índice
(ver `--list`), `--latency 60` (ms), `--gain 1.0`.

## En el celular

1. Compilá e instalá `android/` (Android Studio, o `gradlew assembleDebug` y el APK en
   `android/app/build/outputs/apk/debug/`).
2. Abrí la app y escribí la IP de la PC. Tocá **Iniciar micrófono** y/o **Iniciar cámara** (puertos 5005 y 5006,
   cada uno por separado; la cámara permite elegir trasera/frontal y 480p/720p/1080p).
3. Tocá "Evitar que Android corte la transmisión" y permití la excepción de batería, para sesiones largas.

El celular y la PC deben estar en la misma red WiFi. Si se corta la señal, la app reconecta sola.

## Por USB (opcional, menor latencia)

```
adb reverse tcp:5005 tcp:5005
adb reverse tcp:5006 tcp:5006
```
y en la app usá la IP `127.0.0.1`.

## Protocolo

Micrófono (TCP 5005): cabecera de 10 bytes (`MIC1`, sample rate int32 BE, canales=1, bits=16) y luego PCM 16-bit LE mono a 48 kHz.

Control (TCP 5009): JSON por líneas, ver `pc/control_core.py`.

Cámara (TCP 5006): `CAM1` y por cada fotograma `>IHB` (largo del JPEG, rotación en grados, flags: bit0 = frontal) + el JPEG.
