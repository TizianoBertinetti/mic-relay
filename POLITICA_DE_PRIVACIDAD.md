# Política de privacidad — Mic Relay

*Vigente desde el 23/10/2026.*

Mic Relay conecta tu teléfono Android con tu PC **dentro de tu propia red** (WiFi o USB). No tiene servidores,
cuentas, publicidad ni analíticas, y no manda nada a internet.

## Qué datos maneja y dónde quedan

| Dato | Para qué | Dónde queda |
|---|---|---|
| Audio del micrófono, video de la cámara y audio de la PC (parlante) | Es la función de la app | Viaja solo entre tu teléfono y tu PC, cifrado con AES-256-GCM. No se graba, salvo la grabación de prueba de 5 s de Efectos de voz, que queda en la memoria de la PC hasta cerrar la app. |
| Clave de emparejamiento | Que solo tu teléfono pueda conectarse a tu PC | En la PC, cifrada con DPAPI en `%APPDATA%\MicRelay\config.json`. En el teléfono, cifrada con el Keystore de Android. Si el sistema no puede cifrarla, se guarda sin cifrar y la app lo avisa. Viaja solo en el QR. |
| Nombre de la PC, puertos y huella de la clave | Que el teléfono encuentre la PC (descubrimiento) | Se anuncian por broadcast en tu red local cada 2 s mientras el descubrimiento está prendido. La huella no permite deducir la clave. |
| Direcciones IP de tu red | Conectar y mostrar quién está conectado | En el registro de la PC, en memoria (no se guarda en disco). |
| Ajustes (puertos, cámara, efectos, tema) | Recordar tus preferencias | En la PC y en el teléfono, en archivos privados de cada app. |

## Permisos de Android

- **Micrófono y cámara:** solo mientras transmitís; Android muestra una notificación fija todo ese tiempo.
- **Notificaciones:** para esa notificación y el botón «Detener».
- **Red y WiFi:** para conectarse a la PC y encontrarla en la red.
- **Instalar apps:** solo para actualizar Mic Relay con la versión que manda tu PC; Android te pide confirmarlo.
- **Escaneo del QR:** usa el escáner de Google Play Services; la imagen de la cámara no sale del teléfono.

## Lo que no hace

No vende ni comparte datos, no tiene cuentas, no usa servicios de terceros en internet y no guarda tu audio ni tu
video.

## Borrar tus datos

- En la PC: «Clave nueva» invalida el emparejamiento; para borrar todo, desinstalá y borrá `%APPDATA%\MicRelay`.
- En el teléfono: Ajustes de Android › Apps › Mic Relay › Almacenamiento › Borrar datos.

## Contacto

Consultas en el repositorio del proyecto: <https://github.com/TizianoBertinetti/mic-relay/issues>.