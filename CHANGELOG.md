# Cambios

La versión es una sola para la PC y el celular; vive en `pc-rust/Cargo.toml`.

## [1.1.0] - sin publicar

Primera versión pública.

### Qué trae

- El celular Android como micrófono, cámara (hasta 4K) y parlante de una PC con Windows, por WiFi o USB.
- Emparejamiento por QR y audio y video cifrados (AES-256-GCM) dentro de tu red.
- Efectos de voz, push-to-talk, atajos globales y cámara virtual con OBS.
- Control de la cámara y del micrófono desde la PC.
- La app del celular se descarga con un QR desde la guía y se actualiza desde la PC.

### Cambios respecto de las compilaciones previas

- Aviso de versión nueva (consulta GitHub al abrir; se apaga en Sistema).
- Botón para borrar los datos de los teléfonos guardados en la PC, y política de privacidad corregida (incluye lo
  que envía a Google el lector de QR).
- El `.exe` ya no necesita el redistribuible de Visual C++ y avisa si el procesador no tiene AVX2.
- El video se decodifica solo con los códecs de Windows: se quitó OpenH264 y la opción «Decodificar con la GPU».
- Los códecs de Windows usan la placa de video (AMD, Intel o NVIDIA) y, si falla, siguen por procesador.
- Si la PC no puede abrir H.265, el celular pasa solo a H.264 en lugar de reintentar sin fin, y se avisa el motivo.
- El túnel USB pregunta con qué equipo armarse si hay más de uno, y por USB «Opus por UDP» va por TCP.
- Cámara virtual pareja: cada cuadro sale apenas llega. Antes, un reloj aparte podía perder y repetir cuadros aunque el
  celular mandara 30 por segundo.
- Mejor imagen al cambiar de tamaño o hacer zoom (sin bordes dentados) y colores según lo que declara el video.
- La PC no prepara la imagen si no la está mirando nadie, y usa menos procesador cuando sí.
- Con el Wi-Fi flojo, el celular descarta lo atrasado y ajusta la calidad más rápido: la demora no se acumula.
- El celular suelta la cámara tras 30 segundos sin PC y baja los fps si se calienta mucho.
- Con estabilización activada se usa la óptica si el celular la tiene; la digital, solo si no.
- Corregido: hasta medio segundo de demora con celulares que no declaran el orden de los cuadros en H.264.
- Corregido: el error de la cámara virtual desaparecía de la pantalla y no se podía volver a probar.
- Corregido: las filas ofrecían «Detener» sin nada iniciado, y la ayuda de la puerta de ruido estaba al revés.
- Corregido: el video de Media Foundation podía mostrar filas de relleno (por ejemplo, 1088 en vez de 1080).
