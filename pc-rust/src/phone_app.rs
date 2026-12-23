//! La app de Android que va al lado del `.exe`: conseguirla si falta, mandarla por el canal de control (el teléfono pide
//! pedazo por pedazo) o instalarla por `adb`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde_json::{json, Value};

use crate::net_common::{adb_program, hidden_command};
use crate::updater;

/// Tamaño de cada pedazo: en base64 entra en una línea del protocolo de control.
pub const CHUNK: usize = 32 * 1024;
const PACKAGE: &str = "com.micrelay";

/// La app de Android que corresponde a esta PC: siempre van en la misma versión.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Suma del APK de esta versión. Sin ella (compilada a mano) se acepta el que esté al lado.
const APK_SHA256: Option<&str> = option_env!("MICRELAY_APK_SHA256");

/// El mismo número que arma Gradle: 1.2.3 es 10203.
pub fn version_code() -> u32 {
    VERSION.split('.').fold(0, |code, part| code * 100 + part.parse::<u32>().unwrap_or(0))
}

#[derive(Debug, Clone)]
pub struct PhoneApk {
    pub bytes: Arc<[u8]>,
}

pub fn local_apk() -> PathBuf {
    updater::exe_path().with_file_name(updater::APK)
}

/// Tamaño en bytes de la copia guardada, si hay.
pub fn saved_size() -> Option<u64> {
    fs::metadata(local_apk()).ok().filter(|m| m.is_file()).map(|m| m.len())
}

impl PhoneApk {
    /// La copia guardada o, si falta o es de otra versión, la de la release. Tarda: no llamar en el hilo de la UI.
    pub fn load() -> Result<Self, String> {
        let path = local_apk();
        let read = || fs::read(&path).ok().filter(|b| fits(b, APK_SHA256));
        if let Some(bytes) = read() {
            return Ok(Self { bytes: bytes.into() });
        }
        updater::download_apk(VERSION, &path).map_err(|e| format!("App de Android: {e}"))?;
        let bytes = read().ok_or("App de Android: la descarga no es la de esta versión.")?;
        Ok(Self { bytes: bytes.into() })
    }

    pub fn offer(&self) -> Value {
        json!({
            "cmd": "update",
            "action": "offer",
            "size": self.bytes.len(),
            "sha256": updater::sha256_hex(&self.bytes),
            "version_code": version_code(),
            "version": VERSION,
        })
    }

    /// El pedazo que pidió el teléfono; `None` si el lugar no existe.
    pub fn chunk(&self, offset: u64) -> Option<Value> {
        let start = usize::try_from(offset).ok()?;
        let rest = self.bytes.get(start..).filter(|r| !r.is_empty())?;
        let part = &rest[..rest.len().min(CHUNK)];
        Some(json!({
            "cmd": "update",
            "action": "data",
            "offset": offset,
            "data": B64.encode(part),
        }))
    }
}

/// Si un APK es el que se espera.
fn fits(bytes: &[u8], sha256: Option<&str>) -> bool {
    sha256.is_none_or(|want| updater::sha256_hex(bytes).eq_ignore_ascii_case(want))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbDevice {
    pub serial: String,
    pub model: String,
    pub authorized: bool,
}

/// Lee la salida de `adb devices -l`.
fn parse_devices(text: &str) -> Vec<AdbDevice> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let serial = words.next()?.to_string();
            let state = words.next()?;
            if !matches!(state, "device" | "unauthorized") {
                return None;
            }
            let model = words
                .find_map(|w| w.strip_prefix("model:"))
                .map_or_else(|| serial.clone(), |m| m.replace('_', " "));
            Some(AdbDevice { serial, model, authorized: state == "device" })
        })
        .collect()
}

/// Equipos conectados por USB (o por depuración inalámbrica). Lanza un proceso: no llamar en el hilo de la UI.
pub fn adb_devices() -> Result<Vec<AdbDevice>, String> {
    let out = hidden_command(&adb_program())
        .args(["devices", "-l"])
        .output()
        .map_err(|_| "No encontré adb: instalá Android Platform Tools.".to_string())?;
    let list = parse_devices(&String::from_utf8_lossy(&out.stdout));
    if list.is_empty() {
        return Err("No hay ningún equipo por USB con la depuración USB activada.".to_string());
    }
    if list.iter().all(|d| !d.authorized) {
        return Err("Aceptá la depuración USB en la pantalla del teléfono y probá de nuevo.".to_string());
    }
    Ok(list.into_iter().filter(|d| d.authorized).collect())
}

/// Instala o actualiza conservando los datos, y abre la app. Tarda: no llamar en el hilo de la UI.
pub fn adb_install(serial: &str, apk: &PhoneApk) -> Result<(), String> {
    let path = std::env::temp_dir().join(format!("mic-relay-{}.apk", std::process::id()));
    fs::write(&path, &apk.bytes).map_err(|e| format!("No se pudo preparar el APK: {e}"))?;
    let adb = adb_program();
    let res = hidden_command(&adb)
        .args(["-s", serial, "install", "-r"])
        .arg(&path)
        .output();
    let _ = fs::remove_file(&path);
    let out = res.map_err(|e| format!("No se pudo usar adb: {e}"))?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() || !text.contains("Success") {
        return Err(install_error(&text));
    }
    let _ = hidden_command(&adb)
        .args(["-s", serial, "shell", "am", "start", "-n"])
        .arg(format!("{PACKAGE}/.MainActivity"))
        .output();
    Ok(())
}

fn install_error(text: &str) -> String {
    let known = [
        ("UPDATE_INCOMPATIBLE", "La app instalada está firmada con otra clave: desinstalala del teléfono y probá de nuevo."),
        ("VERSION_DOWNGRADE", "El teléfono ya tiene una versión más nueva."),
        ("USER_RESTRICTED", "El teléfono no dejó instalar: aceptá el aviso en su pantalla (en Xiaomi, activá «Instalar vía USB»)."),
        ("INSUFFICIENT_STORAGE", "No hay lugar en el teléfono."),
        ("OLDER_SDK", "Este Android es muy viejo: hace falta Android 8 o más nuevo."),
    ];
    known
        .iter()
        .find(|(code, _)| text.contains(code))
        .map(|(_, msg)| msg.to_string())
        .unwrap_or_else(|| {
            let last = text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("sin detalle");
            format!("No se pudo instalar: {}", last.chars().take(120).collect::<String>())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_apk_se_arma_de_nuevo_con_los_pedazos() {
        let bytes = vec![7u8; CHUNK * 2 + 10];
        let apk = PhoneApk { bytes: bytes.clone().into() };
        let mut got = Vec::new();
        while let Some(msg) = apk.chunk(got.len() as u64) {
            assert_eq!(msg["offset"], got.len());
            assert!(msg.to_string().len() < crate::control::MAX_LINE);
            got.extend(B64.decode(msg["data"].as_str().unwrap()).unwrap());
        }
        assert_eq!(got, bytes);
        assert!(apk.chunk(u64::MAX).is_none());
        assert_eq!(apk.offer()["size"], bytes.len());
        assert_eq!(apk.offer()["version"], VERSION);
    }

    #[test]
    fn solo_sirve_el_apk_de_esta_version() {
        let sum = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert!(fits(b"abc", Some(sum)) && fits(b"abc", None));
        assert!(!fits(b"abd", Some(sum)));
        assert!(version_code() >= 10100);
    }

    #[test]
    fn lee_los_equipos_de_adb() {
        let text = "List of devices attached\n\
                    259d5ff7               device product:xun model:Redmi_Pad device:xun transport_id:1\n\
                    ABC123                 unauthorized usb:1-2 transport_id:2\n\
                    emulator-5554          offline transport_id:3\n\n";
        let list = parse_devices(text);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].model.as_str(), list[0].authorized), ("Redmi Pad", true));
        assert_eq!((list[1].model.as_str(), list[1].authorized), ("ABC123", false));
    }

    #[test]
    fn traduce_los_errores_de_instalacion() {
        let msg = install_error("Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: signatures do not match]");
        assert!(msg.contains("otra clave"));
        assert!(install_error("algo\nraro\n").contains("raro"));
    }
}
