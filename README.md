<img src="pc-rust/assets/logo_72.png" width="72" alt="">

# Mic Relay

[![CI](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/mic-relay/actions/workflows/ci.yml)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D6?logo=windows&logoColor=white)
![Android](https://img.shields.io/badge/Android-8.0%2B-3DDC84?logo=android&logoColor=white)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

**Usá el celular Android como micrófono, cámara y parlante de una PC con Windows, por Wi-Fi o USB.** Discord, OBS, Zoom o un juego lo ven como un micrófono y una webcam más.

[Versiones](https://github.com/TizianoBertinetti/mic-relay/releases) · [Documentación técnica](docs/TECNICA.md) · [Cambios](CHANGELOG.md) · [Reportar un problema](https://github.com/TizianoBertinetti/mic-relay/issues)

![Mic Relay en la PC: imagen de la cámara, niveles de audio y las filas de cámara, micrófono, parlante y teléfono](docs/screenshots/pc-inicio.png)

## Por qué existe

El micrófono y la cámara de tu celular suelen ser mejores que los de la notebook, y una PC de escritorio muchas veces no tiene ninguno. Mic Relay los pone en la PC sin comprar nada y sin que tu voz pase por el servidor de otro: va directo de un equipo al otro.

## Qué hace

- **Tu voz sale limpia:** reduce el ruido y trae 10 preajustes. Si querés más control, el editor te muestra la onda antes y después de cada efecto.
- **El celular pasa a ser tu webcam,** hasta 4K, con cualquiera de sus lentes. Podés desenfocar o cambiar el fondo, y ajustar la imagen a mano.
- **También hace de parlante:** el audio de la PC suena en el celular.
- **No hace falta tocar el celular:** zoom, enfoque y silencio se manejan desde la PC, con atajos o pulsando para hablar.
- **Escaneás un QR una vez** y después se conecta solo. El audio y el video van cifrados y no salen de tu red.

<table>
  <tr>
    <td width="60%"><img src="docs/screenshots/pc-voz.webp" alt="Editor de voz: la onda entra desde el celular y sale con los efectos aplicados"></td>
    <td width="20%"><img src="docs/screenshots/android-inicio.png" alt="App del celular: iniciar micrófono, cámara y parlante"></td>
    <td width="20%"><img src="docs/screenshots/android-camara.png" alt="App del celular: lente, resolución y códec de la cámara"></td>
  </tr>
</table>

## Instalar

**Todavía no hay una versión publicada.** Cuando salga va a estar en [Releases](https://github.com/TizianoBertinetti/mic-relay/releases); hasta entonces hay que [compilarla](#compilar).

| Necesitás | Para qué |
|---|---|
| Windows 10 u 11 de 64 bits, con procesador AVX2 | La app de PC. Lo tienen casi todos los Intel Core desde la 4.ª generación y los Ryzen |
| Android 8.0 o posterior | La app del celular |
| [VB-Cable](https://vb-audio.com/Cable/) (gratis) | Que Windows vea el micrófono |
| [OBS Studio](https://obsproject.com/download) (opcional) | Que Windows vea la cámara. No hace falta abrirlo |

1. Instalá VB-Cable como administrador y reiniciá si lo pide.
2. Bajá `MicRelay-X.Y.Z-windows-x64.zip` y descomprimilo en una carpeta fija. Para comprobar que es el original, abrí PowerShell en esa carpeta, escribí `Get-FileHash .\MicRelay-X.Y.Z-windows-x64.zip` y compará el resultado con `SHA256SUMS.txt`.
3. Abrí `mic_relay.exe`. Windows puede mostrar «Windows protegió su PC» porque el programa todavía no tiene firma digital. Si lo bajaste de acá, tocá **Más información → Ejecutar de todas formas**. Cuando pregunte el firewall, permití las redes privadas.
4. La visita guiada instala la app en el celular y te muestra cómo emparejarla. Si la bajás desde el celular, Android pide permiso para «instalar apps desconocidas» y Play Protect puede avisar, porque no viene de Play Store.
5. En el celular tocá **Iniciar micrófono** o **Iniciar cámara** y aceptá los permisos.
6. En Discord, Meet o tu juego, elegí `CABLE Output` como micrófono. Para la cámara, marcá antes **Mostrarla como webcam** en la PC y elegí `OBS Virtual Camera`.

<details>
<summary><b>Si algo no anda</b></summary>

| Qué pasa | Qué probar |
|---|---|
| El celular no encuentra la PC | Misma red Wi-Fi (no la de invitados), marcada como privada en Windows. El QR sirve aunque no la encuentre |
| Se conecta pero no se escucha | Elegí `CABLE Output` en el programa, no `CABLE Input` |
| No aparece la webcam | Instalá OBS Studio y marcá «Mostrarla como webcam» |
| Elegí H.265 y sale en H.264 | Instalá «Extensiones de video HEVC» de Microsoft Store y volvé a elegirlo |
| El audio se corta con la pantalla apagada | En el celular: Ajustes › «Evitar cortes de batería en Android» |
| «No se pudo instalar» al actualizar | La app instalada tiene otra firma: desinstalala e instalá la de la release |

Al reportar un problema, **nunca** publiques el QR, la clave ni `config.json`.

</details>

<details>
<summary><b>Actualizar, desinstalar y usar por USB</b></summary>

- **Actualizar:** la fila Sistema ofrece «Actualizar y reiniciar» cuando hay una versión nueva, y comprueba su SHA-256. Nunca lo hace sola.
- **Desinstalar:** borrá la carpeta del programa, `%APPDATA%\MicRelay` y la app del celular. Antes, desactivá «Iniciar con Windows» si lo usabas.
- **Por USB:** con la depuración activada, la fila Teléfono arma la conexión. Usa `adb`; si falta, la visita guiada ofrece bajarlo de Google.

</details>

## Límites conocidos

- La 1.1.0 abre en un Windows 11 recién instalado, pero falta una prueba completa registrada con un celular.
- El video solo se midió con placas AMD: en Intel y NVIDIA no se probó.
- La latencia y el consumo de batería no están medidos.
- Todos los celulares comparten la clave de la PC: quitarle el acceso a uno obliga a emparejar de nuevo a los demás.
- Está pensada para tu red: no la expongas a internet. Quien grabe el tráfico y después consiga la clave puede descifrarlo.
- El enlace de video local viene apagado. Si lo activás, cualquier programa de esa PC puede ver la cámara.
- En las ediciones N de Windows hace falta el «Media Feature Pack», y no se probó.

## Cómo funciona

```mermaid
flowchart LR
    CEL["Celular (Kotlin)"] -->|"micrófono y cámara, cifrados"| PC["PC (Rust, un solo .exe)"]
    PC -->|"audio de la PC y control"| CEL
    PC --> VBC["VB-Cable"] --> APPS["Discord, OBS, juegos"]
    PC --> CAM["OBS Virtual Camera"] --> APPS
```

- **Protocolo propio en lugar de WebRTC.** Alcanza para una red local y da control sobre la demora. A cambio, hay dos implementaciones para mantener, Rust y Kotlin.
- **Solo se procesa el último cuadro.** Todo el video se decodifica, pero el color y el recorte trabajan sobre lo más nuevo, así la demora no se acumula. A cambio, se pierden cuadros si la PC no da abasto.
- **Códecs de Windows y Android, ninguno incluido.** El programa pesa menos. A cambio, H.265 puede pedir una extensión de Microsoft.

El protocolo, el cifrado, los puertos y el resto de las decisiones están en la [documentación técnica](docs/TECNICA.md).

## Compilar

Con [Rust](https://rustup.rs) estable (MSVC), JDK 17 y el SDK de Android:

```powershell
cd android; .\gradlew.bat assembleDebug
cd ..\pc-rust; cargo build --release
Copy-Item ..\android\app\build\outputs\apk\debug\app-debug.apk target\release\MicRelay.apk
cargo test --locked
```

## Privacidad y licencia

Sin cuentas, analíticas ni servidores propios. La PC guarda el nombre, la IP y la última conexión de cada celular, y se pueden borrar desde la app. Al abrir, la PC consulta en GitHub si hay una versión nueva (se apaga en Sistema), y el lector de QR es de Google, que [recibe datos de diagnóstico y de uso](https://developers.google.com/ml-kit/android-data-disclosure). El detalle está en la [política de privacidad](POLITICA_DE_PRIVACIDAD.md).

[MIT](LICENSE) © Tiziano Bertinetti. Bibliotecas de terceros en [LICENCIAS_DE_TERCEROS.md](LICENCIAS_DE_TERCEROS.md).
