//! La app de Android que va al lado del `.exe`: conseguirla si falta, mandarla por el canal de control (el teléfono pide
//! pedazo por pedazo) o instalarla por `adb`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde_json::{json, Value};

use crate::net_common::adb_command;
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

/// Borra la copia guardada: ya está en el celular. Vuelve con cada versión nueva, o se baja si hace falta.
pub fn drop_saved() {
    let _ = fs::remove_file(local_apk());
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

impl AdbDevice {
    /// Por depuración inalámbrica el «número de serie» es una dirección o un nombre de la red.
    pub fn is_wireless(&self) -> bool {
        self.serial.contains(':') || self.serial.contains("._adb-tls-connect")
    }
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
    let out = adb_command()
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdbScan {
    /// Esta PC no tiene adb.
    NoAdb,
    Devices(Vec<AdbDevice>),
}

/// El vínculo por QR de la depuración inalámbrica: el celular lee el nombre y la clave, se anuncia en la red con ese
/// nombre y la PC lo busca ahí. Sirve una sola vez.
#[derive(Debug, Clone)]
pub struct PairCode {
    name: String,
    password: String,
}

impl PairCode {
    pub fn new() -> Self {
        let mut bytes = [0u8; 12];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Self { name: format!("micrelay-{}", &hex[..8]), password: hex[8..].to_string() }
    }

    pub fn qr(&self) -> String {
        format!("WIFI:T:ADB;S:{};P:{};;", self.name, self.password)
    }

    /// La dirección donde espera el celular que leyó este QR, según `adb mdns services`.
    fn address(&self, services: &str) -> Option<String> {
        services.lines().find_map(|line| {
            let mut words = line.split_whitespace();
            let (name, kind, addr) = (words.next()?, words.next()?, words.next()?);
            (name == self.name && kind.starts_with("_adb-tls-pairing.")).then(|| addr.to_string())
        })
    }
}

/// Mira qué equipos hay y, si alguno leyó el QR de `pair`, lo vincula. Lanza procesos: no llamar en el hilo de la UI.
pub fn scan(pair: Option<&PairCode>) -> AdbScan {
    let run = |args: &[&str]| adb_command().args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    if let Some(pair) = pair {
        let services = run(&["mdns", "services"]).unwrap_or_default();
        if let Some(addr) = pair.address(&services) {
            // Vinculado, adb se conecta solo: aparece en la lista en la vuelta siguiente
            let _ = run(&["pair", &addr, &pair.password]);
        }
    }
    match run(&["devices", "-l"]) {
        Ok(text) => AdbScan::Devices(parse_devices(&text)),
        Err(_) => AdbScan::NoAdb,
    }
}

/// Baja adb de Google a la carpeta de datos de la app.
pub fn download_adb() -> Result<(), String> {
    updater::download_adb(&crate::net_common::own_adb_dir().ok_or("no encontré la carpeta de datos de Windows.")?)
}

/// Instala o actualiza conservando los datos, y abre la app. Tarda: no llamar en el hilo de la UI.
pub fn adb_install(serial: &str, apk: &PhoneApk) -> Result<(), String> {
    let path = std::env::temp_dir().join(format!("mic-relay-{}.apk", std::process::id()));
    fs::write(&path, &apk.bytes).map_err(|e| format!("No se pudo preparar el APK: {e}"))?;
    let res = adb_command()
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
    let _ = adb_command()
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

    #[test]
    fn encuentra_al_celular_que_leyo_el_qr() {
        let pair = PairCode::new();
        assert_eq!(pair.qr(), format!("WIFI:T:ADB;S:{};P:{};;", pair.name, pair.password));
        let list = format!(
            "List of discovered mdns services\nadb-X\t_adb-tls-connect._tcp\t10.0.0.2:1\notro\t_adb-tls-pairing._tcp\t10.0.0.3:2\n{}\t_adb-tls-pairing._tcp\t10.0.0.4:3\n",
            pair.name
        );
        assert_eq!(pair.address(&list).as_deref(), Some("10.0.0.4:3"));
        assert_eq!(pair.address("List of discovered mdns services\n"), None);
        assert_ne!(PairCode::new().password, pair.password);
    }

    #[test]
    fn distingue_el_cable_de_la_red() {
        let list = parse_devices(
            "List of devices attached\nR58 device model:SM_G996B\nadb-Z-u._adb-tls-connect._tcp device model:moto_g72\n10.0.0.2:5555 device\n",
        );
        assert_eq!(list.iter().map(AdbDevice::is_wireless).collect::<Vec<_>>(), [false, true, true]);
    }
}
