# Mic Relay: guía para agentes

Teléfono Android como micrófono, cámara y parlante de una PC con Windows, por WiFi o USB.

- `pc-rust/`: Rust nativo + CreamUI (no es Tauri). Hilos de `std`, sin Tokio.
- `android/`: Kotlin + Jetpack Compose + CameraX.

## Comandos

PC (desde `pc-rust/`):

```powershell
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --release
```

Android (desde `android/`). Requiere JDK 17: con JDK 25 en `JAVA_HOME`, Gradle 8.13 falla.

```powershell
$env:JAVA_HOME = "C:\Program Files\Microsoft\jdk-17.0.20.101-hotspot"; .\gradlew.bat testDebugUnitTest lintDebug
.\gradlew.bat assembleDebug
```

`pc-rust/.cargo/config.toml` compila para `x86-64-v3` (CPU con AVX2).

## Mapa

- Motores sin UI: `mic`, `video`, `speaker`, `control`, `discovery`, `voice_fx`. Avisan a la UI por `EngineEvent`.
- `audio_recovery.rs` reabre la salida de audio; `crash.rs` anota los panics en `panic.log`.
- UI de PC: `pc-rust/src/ui/` (una página por sección; tokens en `theme.rs`).
- Android: un servicio en primer plano por canal, cada corrida en una `Session` (sin `join` en el hilo principal).
- UI de Android: `MainForm.kt` (estado), `HomeTab.kt`, `CaptureTab.kt`, `SettingsTab.kt` y componentes en `ui/`.

## Protocolo MRA3

Fuente de verdad: `pc-rust/src/auth.rs` y `android/.../Auth.kt`. Se cambian juntos, con tests en ambos lados.

- Clave compartida de 32 bytes; llega solo por el QR. En PC se guarda con DPAPI, en Android con Keystore.
- Handshake: PC `"MRA3" + nonce16`; teléfono `HMAC(phone) + nonce16`; PC `HMAC(pc)`; teléfono registro cifrado `"MRA3 ok"`.
- Etiquetas HMAC-SHA256: `micrelay3|{phone|pc}|{canal}|`, `micrelay|enc|{canal}|{emisor}|`, `micrelay3|enc|mic-udp|`.
- Canales: `mic`, `cam`, `spk`, `ctl`.
- TCP: `largo u32 BE + AES-256-GCM`, máximo 1 MiB de texto claro. Nonce = 4 ceros + contador u64 BE.
- Una clave y un contador por sentido y por sesión. Un registro inválido corta la conexión.
- UDP (solo micrófono): `nonce12 + cifrado`; ventana anti-replay de 256; se verifica el tag antes de marcar el contador.

Invariantes:
- Nunca reutilizar (clave, nonce). El contador no se reinicia dentro de una sesión.
- Comparar MACs en tiempo constante (`subtle`, `MessageDigest.isEqual`).
- Todo largo o formato que llega de la red se valida antes de reservar memoria o indexar.
- Un cambio incompatible sube el `MAGIC`.

## Convenciones

- `release` usa `panic = "abort"`: un panic en cualquier hilo cierra la app. Sin `unwrap`/`panic!`/`unreachable!` sobre datos externos.
- En callbacks de audio: no abrir dispositivos, no hacer E/S, no bloquear de más.
- Nada lento en el hilo de UI (PC ni Android): sin procesos, sockets ni `join`.
- Textos de interfaz en castellano rioplatense. En Android, los de pantalla y notificaciones van en
  `res/values/strings.xml`, y las claves de preferencias en `Prefs.kt`.
- Diseño: seguir `DESIGN.md`.
- No leer ni commitear `config.json`, `keystore.properties` ni claves de emparejamiento.

## Antes de dar algo por terminado

Correr los tests del lado tocado. Cámara, audio y parlante necesitan un teléfono real: si no se probó, decir "no verificado".
