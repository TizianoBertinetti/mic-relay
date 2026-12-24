# Cambios

La versión es una sola para la PC y el celular; vive en `pc-rust/Cargo.toml`.

## [1.1.0] - sin publicar

Primera versión pública.

### Qué trae

- El celular Android como micrófono, cámara (hasta 4K) y parlante de una PC con Windows, por WiFi o USB.
- Emparejamiento por QR y audio y video cifrados (AES-256-GCM) dentro de tu red.
- Efectos de voz, push-to-talk, atajos globales y cámara virtual con OBS.
- Control de la cámara y del micrófono desde la PC.
- Visita guiada que señala en la ventana qué tocar, y que instala la app del celular por cable, por depuración
  inalámbrica o con un link.
- La app del celular se actualiza desde la PC.

### Cambios respecto de las compilaciones previas

- Aviso de versión nueva (consulta GitHub al abrir; se apaga en Sistema) y «Actualizar y reiniciar» con un clic: baja la
  versión de GitHub, comprueba su SHA-256 y, si algo falla, deja todo como estaba.
- La app del celular viaja como `MicRelay.apk` al lado del programa. Se borra sola una vez instalada y
  se vuelve a bajar si hace falta.
- Botón para borrar los datos de los teléfonos guardados en la PC, y política de privacidad corregida (incluye lo
  que envía a Google el lector de QR).
- El `.exe` ya no necesita el redistribuible de Visual C++ y avisa si el procesador no tiene AVX2.
- El video se decodifica solo con los códecs de Windows: se quitó OpenH264 y la opción «Decodificar con la GPU».
- Los códecs de Windows usan la placa de video (AMD, Intel o NVIDIA) y, si falla, siguen por procesador.
- Editor de voz nuevo: la onda viaja del celular a la PC y se ve qué cambian los efectos, el ecualizador se arrastra y
  «Ajustar volumen» lleva tu voz a un nivel claro. El desplegable de efectos ya no queda desfasado al editar.
- H.265 funciona en la PC: antes la app no lograba abrir el decodificador de Windows y siempre terminaba en H.264.
- Si la PC no puede abrir H.265, el celular pasa solo a H.264 en lugar de reintentar sin fin, y se avisa el motivo.
- El túnel USB pregunta con qué equipo armarse si hay más de uno, y por USB «Opus por UDP» va por TCP.
- Cámara virtual pareja: cada cuadro sale apenas llega. Antes, un reloj aparte podía perder y repetir cuadros aunque el
  celular mandara 30 por segundo.
- Mejor imagen al cambiar de tamaño o hacer zoom (sin bordes dentados) y colores según lo que declara el video.
- Calidad «Automático»: el celular elige resolución, fps y códec según lo que dan la lente y su codificador, y se adapta
  a la luz, a la red y a la temperatura. «Más nitidez» usa el tamaño más grande que pueda codificar. En los dos casos se
  ve qué eligió. Es lo inicial en instalaciones nuevas; quien ya la usaba conserva sus ajustes.
- La webcam sube sola a 60 fps si el celular los manda, y se puede sacar en 1440p o 4K.
- Nitidez nueva en la PC: realza a lo ancho y a lo alto, no afila el grano y no dibuja halos. Tiene nivel automático.
- El celular ya no ofrece resoluciones que su codificador no acepta.
- Fondo de la cámara en la PC: desenfocado, de un color (verde incluido) o una imagen propia. El modelo viene en el
  programa y usa la placa de video; si no puede, el procesador.
- Sección «Pro»: velocidad e ISO a mano partiendo de lo que la cámara estaba usando, balance de blancos en kelvin y
  tinte, bloqueos separados y valores reales en vivo. Los perfiles también guardan estos ajustes.
- Color de la PC rehecho: brillo, contraste y temperatura ya no lavan ni tiñen el negro. Suma exposición, luces,
  sombras y tinte. Los valores guardados se pasan a la escala nueva; los que estaban muy altos se ven más suaves.
- La PC no prepara la imagen si no la está mirando nadie, y usa menos procesador cuando sí.
- Con el Wi-Fi flojo, el celular descarta lo atrasado y ajusta la calidad más rápido: la demora no se acumula.
- El celular suelta la cámara tras 30 segundos sin PC y baja los fps si se calienta mucho.
- Con estabilización activada se usa la óptica si el celular la tiene; la digital, solo si no.
- Corregido: hasta medio segundo de demora con celulares que no declaran el orden de los cuadros en H.264.
- Corregido: el error de la cámara virtual desaparecía de la pantalla y no se podía volver a probar.
- Corregido: las filas ofrecían «Detener» sin nada iniciado, y la ayuda de la puerta de ruido estaba al revés.
- Corregido: el video de Media Foundation podía mostrar filas de relleno (por ejemplo, 1088 en vez de 1080).
