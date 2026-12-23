# Política de privacidad — Mic Relay

*Vigente desde el 22/12/2026. Corresponde a la versión 1.1.0.*

Mic Relay conecta tu teléfono Android con tu PC **dentro de tu propia red** (WiFi o USB). No tiene servidores
propios, cuentas ni publicidad, y Mic Relay no agrega analíticas propias. Tu audio y tu video no salen de tu red.
La única consulta a internet que hace por su cuenta la app de PC es la de versiones nuevas, que se puede apagar.
La app del celular incluye el lector de QR de Google, que **envía a Google datos de diagnóstico y de uso** (ver
[Lector de QR de Google](#lector-de-qr-de-google)).

## Qué datos maneja y dónde quedan

| Dato | Para qué | Dónde queda |
|---|---|---|
| Audio del micrófono, video de la cámara y audio de la PC (parlante) | Es la función de la app | Viaja solo entre tu teléfono y tu PC, cifrado con AES-256-GCM. No se graba, salvo la grabación de prueba de 5 s de Efectos de voz, que queda en la memoria de la PC hasta cerrar la app. |
| Fotos | Solo si tocás «Sacar foto» | Un archivo PNG en la carpeta `MicRelay` de Imágenes de tu PC. Quedan ahí hasta que las borres. |
| Nombre, dirección IP y hora de la última conexión de cada teléfono | Mostrar qué teléfonos se conectaron | En la PC, **guardados en disco sin cifrar**, en `%APPDATA%\MicRelay\config.json`. Se borran con «Borrar esta lista». |
| Clave de emparejamiento | Que solo tu teléfono pueda conectarse a tu PC | En la PC, cifrada con DPAPI en `config.json`. En el teléfono, cifrada con el Keystore de Android. Si el sistema no puede cifrarla, se guarda sin cifrar y la app lo avisa. Viaja solo en el QR. |
| Nombre de la PC, puertos y huella de la clave | Que el teléfono encuentre la PC (descubrimiento) | Se anuncian por broadcast en tu red local cada 2 s mientras el descubrimiento está prendido. La huella no permite deducir la clave. |
| Direcciones IP de tu red en el registro | Diagnosticar la conexión | El registro que se ve en la PC queda en memoria y se pierde al cerrar la app. |
| Errores internos | Saber por qué se cerró la app | `%APPDATA%\MicRelay\panic.log`, en tu PC. No se manda a ningún lado. |
| Ajustes (puertos, cámara, efectos, tema, IP de la PC) | Recordar tus preferencias | En la PC y en el teléfono, en archivos de cada app. |

## Consultas a internet

- **Aviso de versión nueva (PC):** al abrir, la app pregunta a `api.github.com` cuál es la última versión publicada.
  No manda datos tuyos ni la versión instalada; como en cualquier conexión, GitHub ve tu dirección IP. Se apaga en
  Sistema › «Avisar si hay una versión nueva». Lo que haga GitHub con esa consulta se rige por
  [su declaración de privacidad](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement).
- **Descargas (PC):** si tocás «Actualizar y reiniciar», o si instalás la app del celular y borraste su copia, la app baja
  los archivos de Releases en GitHub. No manda datos tuyos.
- **Enlaces:** los botones que abren páginas (descarga de la app, VB-Cable, OBS) y el QR de descarga abren tu
  navegador; a partir de ahí valen las políticas de cada sitio.

## Permisos de Android

- **Micrófono y cámara:** solo mientras transmitís; Android muestra una notificación fija todo ese tiempo.
- **Notificaciones:** para esa notificación y el botón «Detener».
- **Red y WiFi:** para conectarse a la PC y encontrarla en la red.
- **Instalar apps:** solo para actualizar Mic Relay con la versión que manda tu PC; Android te pide confirmarlo.
## Lector de QR de Google

Para escanear el QR, la app del celular usa el
[escáner de Google Play Services](https://developers.google.com/ml-kit/code-scanner) (ML Kit). Según Google, la
imagen se procesa en el teléfono y no la guarda. Pero ML Kit sí envía a Google, por HTTPS, para diagnóstico y
analítica de uso: datos del dispositivo (fabricante, modelo y versión de Android), de la app (nombre del paquete y
versión), identificadores (del dispositivo o de la instalación) y métricas y eventos de funcionamiento (por ejemplo,
demoras y códigos de error). La lista completa y actualizada está en
[la declaración de datos de ML Kit](https://developers.google.com/ml-kit/android-data-disclosure). Es un componente de Google, sujeto a sus términos; Mic Relay no recibe
esos datos.

## Lo que no hace

Mic Relay no vende datos, no tiene cuentas y no sube tu audio ni tu video a internet. No comparte los datos de la
tabla de arriba con nadie; lo que sale hacia terceros es lo descripto en «Consultas a internet» y en
«Lector de QR de Google».

## Borrar tus datos

- En la PC, los teléfonos guardados: fila Teléfono › «Más ajustes» › «Borrar esta lista». Si un teléfono sigue
  emparejado, se vuelve a anotar cuando se conecta. Para quitarle el acceso usá «Revocar teléfonos».
- En la PC, todo: cerrá Mic Relay y borrá la carpeta `%APPDATA%\MicRelay` (y las fotos que hayas sacado, en
  Imágenes). Si activaste «Iniciar con Windows», desactivalo antes.
- En el teléfono: Ajustes de Android › Apps › Mic Relay › Almacenamiento › Borrar datos, o desinstalá la app.

## Contacto

Consultas en el repositorio del proyecto: <https://github.com/TizianoBertinetti/mic-relay/issues>. Los reportes ahí
son públicos: no pegues el QR, la clave ni `config.json`.
