//! Configuración persistente de Mic Relay (`%APPDATA%\MicRelay\config.json`),
//! cifrado DPAPI de `pair_key` e inicio automático con Windows (`HKCU\...\Run`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD as B64_STD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::color::{from_old_scale, Look};
use crate::voice_fx::{custom_default, Voice};

pub const APP_NAME: &str = "MicRelay";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const DPAPI_PREFIX: &str = "dpapi:";

pub fn config_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join(APP_NAME);
        }
    }
    std::env::var("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(APP_NAME)
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

#[cfg(windows)]
fn dpapi(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if data.is_empty() {
        return None;
    }

    let mut src_buf = data.to_vec();
    let src = CRYPT_INTEGER_BLOB {
        cbData: src_buf.len() as u32,
        pbData: src_buf.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };

    let ok = unsafe {
        if protect {
            CryptProtectData(
                &src,
                null(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &src,
                null_mut(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(out.pbData as _);
    }
    Some(slice)
}

#[cfg(not(windows))]
fn dpapi(_data: &[u8], _protect: bool) -> Option<Vec<u8>> {
    None
}

pub fn protect_secret(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    if let Some(sealed) = dpapi(text.as_bytes(), true) {
        format!("{DPAPI_PREFIX}{}", B64_STD.encode(sealed))
    } else {
        text.to_string()
    }
}

/// `false` si DPAPI no está disponible y la clave quedaría guardada en claro.
pub fn secret_protection_works() -> bool {
    protect_secret("prueba").starts_with(DPAPI_PREFIX)
}

pub fn unprotect_secret(text: &str) -> String {
    let Some(rest) = text.strip_prefix(DPAPI_PREFIX) else {
        return text.to_string();
    };
    let Ok(raw) = B64_STD.decode(rest) else {
        return String::new();
    };
    let Some(plain) = dpapi(&raw, false) else {
        return String::new();
    };
    String::from_utf8(plain).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PairedDevice {
    pub name: String,
    pub ip: String,
    pub last_seen: String,
    pub allowed: bool,
}

impl Default for PairedDevice {
    fn default() -> Self {
        Self {
            name: String::new(),
            ip: String::new(),
            last_seen: String::new(),
            allowed: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PtzPreset {
    pub name: String,
    pub zoom_pct: i32,
    pub pan_x: i32,
    pub pan_y: i32,
    /// Lo de la sección Pro. Los perfiles guardados antes no lo tienen y no lo tocan.
    pub pro: Option<ProPreset>,
}

/// Color en la PC y ajustes de la cámara del teléfono que guarda un perfil.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProPreset {
    pub look: Look,
    pub sharpness: i32,
    /// None si no había teléfono conectado al guardarlo.
    pub phone: Option<PhonePro>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhonePro {
    pub ev: i32,
    pub iso: i32,
    pub shutter_us: i64,
    pub wb: String,
    pub wb_k: i32,
    pub wb_tint: i32,
}

impl Default for PtzPreset {
    fn default() -> Self {
        Self {
            name: "General".to_string(),
            zoom_pct: 100,
            pan_x: 0,
            pan_y: 0,
            pro: None,
        }
    }
}

pub fn default_ptz_presets() -> Vec<PtzPreset> {
    vec![
        PtzPreset {
            name: "General".to_string(),
            zoom_pct: 100,
            pan_x: 0,
            pan_y: 0,
            pro: None,
        },
        PtzPreset {
            name: "Primer plano".to_string(),
            zoom_pct: 165,
            pan_x: 0,
            pan_y: -12,
            pro: None,
        },
        PtzPreset {
            name: "Escritorio".to_string(),
            zoom_pct: 185,
            pan_x: 0,
            pan_y: 45,
            pro: None,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub port: u16,
    pub device: String,
    pub latency_ms: u32,
    pub jitter_adaptive: bool,
    pub gain_pct: i32,
    pub muted: bool,
    pub theme: String,
    pub auto_listen: bool,
    /// Preguntar a GitHub al abrir si hay una versión nueva.
    pub check_updates: bool,
    pub close_to_tray: bool,
    pub windows_startup: bool,
    // cámara
    pub cam_port: u16,
    pub cam_rotation: i32,
    pub cam_mirror: bool,
    /// 0 = automático.
    pub cam_out_height: u32,
    /// 0 = automático.
    pub cam_out_fps: u32,
    /// Hasta dónde llegó la salida en automático: la próxima vez arranca ahí.
    pub cam_auto_fps: u32,
    pub vcam_enabled: bool,
    pub obs_link_enabled: bool,
    pub obs_link_port: u16,
    pub cam_zoom_pct: i32,
    pub cam_pan_x: i32,
    pub cam_pan_y: i32,
    pub cam_look: Look,
    /// `original`, `blur`, `color` o `image`.
    pub cam_background: String,
    pub cam_bg_color: [u8; 3],
    pub cam_bg_image: String,
    pub cam_sharpness: i32,
    pub cam_grid: bool,
    pub cam_hide_preview: bool,
    pub cam_ptz_presets: Vec<PtzPreset>,
    pub cam_idle_image: String,
    // teléfono como parlante
    pub speaker_enabled: bool,
    pub speaker_source: String,
    pub speaker_port: u16,
    // descubrimiento y control
    pub discovery_enabled: bool,
    pub control_port: u16,
    // emparejamiento y dispositivos
    pub pair_key: String,
    pub paired_devices: Vec<PairedDevice>,
    /// Ya se emparejó un teléfono. No guarda datos suyos: sobrevive a «Borrar esta lista».
    pub has_paired: bool,
    /// Se cargó una configuración con teléfonos bloqueados por IP: hubo que descartar la clave.
    #[serde(skip)]
    pub revoked_on_load: bool,
    // atajos globales e indicador flotante
    pub hotkey_mute_enabled: bool,
    pub ptt_enabled: bool,
    pub ptt_key: String,
    pub overlay_enabled: bool,
    // efectos de voz
    pub voice_enabled: bool,
    pub voice_preset: String,
    pub voice_favorites: Vec<String>,
    pub voice_user: Vec<Voice>,
    pub voice_custom: Voice,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: 5005,
            device: String::new(),
            latency_ms: 40,
            jitter_adaptive: true,
            gain_pct: 100,
            muted: false,
            theme: "light".to_string(),
            auto_listen: true,
            check_updates: true,
            close_to_tray: true,
            windows_startup: false,
            cam_port: crate::video::DEFAULT_CAM_PORT,
            cam_rotation: 0,
            cam_mirror: false,
            cam_out_height: 0,
            cam_out_fps: 0,
            cam_auto_fps: 30,
            vcam_enabled: false,
            obs_link_enabled: false,
            obs_link_port: 5007,
            cam_zoom_pct: 100,
            cam_pan_x: 0,
            cam_pan_y: 0,
            cam_look: Look::default(),
            cam_background: "original".to_string(),
            cam_bg_color: [0, 177, 64],
            cam_bg_image: String::new(),
            cam_sharpness: crate::sharpen::AUTO,
            cam_grid: false,
            cam_hide_preview: false,
            cam_ptz_presets: default_ptz_presets(),
            cam_idle_image: String::new(),
            speaker_enabled: true,
            speaker_source: String::new(),
            speaker_port: crate::speaker::DEFAULT_SPK_PORT,
            discovery_enabled: true,
            control_port: crate::control::DEFAULT_CONTROL_PORT,
            pair_key: String::new(),
            paired_devices: Vec::new(),
            has_paired: false,
            revoked_on_load: false,
            hotkey_mute_enabled: true,
            ptt_enabled: false,
            ptt_key: "F8".to_string(),
            overlay_enabled: false,
            voice_enabled: true,
            voice_preset: "flat".to_string(),
            voice_favorites: Vec::new(),
            voice_user: Vec::new(),
            voice_custom: custom_default(),
        }
    }
}

fn get_port(obj: &serde_json::Map<String, Value>, key: &str, default: u16) -> u16 {
    if let Some(v) = obj.get(key).and_then(|v| v.as_u64()) {
        if (1024..=65535).contains(&v) {
            return v as u16;
        }
    }
    default
}

fn get_u32(obj: &serde_json::Map<String, Value>, key: &str, default: u32) -> u32 {
    obj.get(key)
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(default)
}

fn get_i32(obj: &serde_json::Map<String, Value>, key: &str, default: i32) -> i32 {
    obj.get(key)
        .and_then(|v| v.as_i64())
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(default)
}

fn get_bool(obj: &serde_json::Map<String, Value>, key: &str, default: bool) -> bool {
    obj.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

fn get_str(obj: &serde_json::Map<String, Value>, key: &str, default: String) -> String {
    obj.get(key)
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
        .unwrap_or(default)
}

/// `None` si no existe o no se puede leer. Un antivirus o una copia de seguridad lo pueden tener tomado un momento.
fn read_patiently(path: &Path) -> Option<String> {
    for attempt in 0.. {
        match fs::read_to_string(path) {
            Ok(text) => return Some(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
            Err(e) if e.kind() != io::ErrorKind::InvalidData && attempt < 10 => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(_) => break,
        }
    }
    set_aside(path);
    None
}

/// Guarda aparte el archivo ilegible, para no pisarlo.
fn set_aside(path: &Path) {
    let _ = fs::rename(path, path.with_extension("json.corrupto"));
}

impl Settings {
    pub fn load() -> Self {
        Self::load_from(&config_file())
    }

    pub fn load_from(path: &Path) -> Self {
        let Some(text) = read_patiently(path) else { return Self::default() };
        let Ok(val) = serde_json::from_str::<Value>(&text) else {
            set_aside(path);
            return Self::default();
        };
        val.as_object().map(Self::from_json).unwrap_or_default()
    }

    /// Lo que falta o no se entiende queda como viene de fábrica.
    fn from_json(obj: &Map<String, Value>) -> Self {
        let def = Self::default();
        let mut s = Self {
            port: get_port(obj, "port", def.port),
            device: get_str(obj, "device", def.device),
            latency_ms: get_u32(obj, "latency_ms", def.latency_ms).clamp(20, 500),
            jitter_adaptive: get_bool(obj, "jitter_adaptive", def.jitter_adaptive),
            gain_pct: get_i32(obj, "gain_pct", def.gain_pct).clamp(0, 300),
            muted: get_bool(obj, "muted", def.muted),
            theme: get_str(obj, "theme", def.theme),
            auto_listen: get_bool(obj, "auto_listen", def.auto_listen),
            check_updates: get_bool(obj, "check_updates", def.check_updates),
            close_to_tray: get_bool(obj, "close_to_tray", def.close_to_tray),
            windows_startup: get_bool(obj, "windows_startup", def.windows_startup),
            cam_port: get_port(obj, "cam_port", def.cam_port),
            cam_rotation: get_i32(obj, "cam_rotation", def.cam_rotation),
            cam_mirror: get_bool(obj, "cam_mirror", def.cam_mirror),
            cam_out_height: get_u32(obj, "cam_out_height", def.cam_out_height),
            cam_out_fps: get_u32(obj, "cam_out_fps", def.cam_out_fps),
            cam_auto_fps: if get_u32(obj, "cam_auto_fps", 30) >= 60 { 60 } else { 30 },
            vcam_enabled: get_bool(obj, "vcam_enabled", def.vcam_enabled),
            obs_link_enabled: get_bool(obj, "obs_link_enabled", def.obs_link_enabled),
            obs_link_port: get_port(obj, "obs_link_port", def.obs_link_port),
            cam_zoom_pct: get_i32(obj, "cam_zoom_pct", def.cam_zoom_pct).clamp(100, 300),
            cam_pan_x: get_i32(obj, "cam_pan_x", def.cam_pan_x).clamp(-100, 100),
            cam_pan_y: get_i32(obj, "cam_pan_y", def.cam_pan_y).clamp(-100, 100),
            cam_background: get_str(obj, "cam_background", def.cam_background),
            cam_bg_color: obj
                .get("cam_bg_color")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or(def.cam_bg_color),
            cam_bg_image: get_str(obj, "cam_bg_image", def.cam_bg_image),
            cam_look: match obj.get("cam_look") {
                Some(v) => serde_json::from_value(v.clone()).unwrap_or_default(),
                // Hasta la 1.0 eran cuatro valores de -50 a 50 con otras curvas
                None => {
                    let old = |key| get_i32(obj, key, 0).clamp(-50, 50);
                    from_old_scale(old("cam_brightness"), old("cam_contrast"), old("cam_saturation"), old("cam_temp"))
                }
            },
            cam_sharpness: get_i32(obj, "cam_sharpness", def.cam_sharpness).clamp(crate::sharpen::AUTO, 100),
            cam_grid: get_bool(obj, "cam_grid", def.cam_grid),
            cam_hide_preview: get_bool(obj, "cam_hide_preview", def.cam_hide_preview),
            cam_ptz_presets: obj
                .get("cam_ptz_presets")
                .and_then(|v| serde_json::from_value::<Vec<PtzPreset>>(v.clone()).ok())
                .filter(|v| v.len() == 3)
                .unwrap_or(def.cam_ptz_presets),
            cam_idle_image: get_str(obj, "cam_idle_image", def.cam_idle_image),
            speaker_enabled: get_bool(obj, "speaker_enabled", def.speaker_enabled),
            speaker_source: get_str(obj, "speaker_source", def.speaker_source),
            speaker_port: get_port(obj, "speaker_port", def.speaker_port),
            discovery_enabled: get_bool(obj, "discovery_enabled", def.discovery_enabled),
            control_port: get_port(obj, "control_port", def.control_port),
            pair_key: get_str(obj, "pair_key", def.pair_key),
            paired_devices: obj
                .get("paired_devices")
                .and_then(|v| serde_json::from_value::<Vec<PairedDevice>>(v.clone()).ok())
                .unwrap_or(def.paired_devices),
            has_paired: get_bool(obj, "has_paired", def.has_paired),
            revoked_on_load: false,
            hotkey_mute_enabled: get_bool(obj, "hotkey_mute_enabled", def.hotkey_mute_enabled),
            ptt_enabled: get_bool(obj, "ptt_enabled", def.ptt_enabled),
            ptt_key: get_str(obj, "ptt_key", def.ptt_key),
            overlay_enabled: get_bool(obj, "overlay_enabled", def.overlay_enabled),
            voice_enabled: get_bool(obj, "voice_enabled", def.voice_enabled),
            voice_preset: get_str(obj, "voice_preset", def.voice_preset),
            voice_favorites: obj
                .get("voice_favorites")
                .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
                .unwrap_or(def.voice_favorites),
            voice_user: obj
                .get("voice_user")
                .and_then(|v| serde_json::from_value::<Vec<Voice>>(v.clone()).ok())
                .unwrap_or(def.voice_user),
            voice_custom: obj
                .get("voice_custom")
                .and_then(|v| {
                    if v.is_object() {
                        serde_json::from_value::<Voice>(v.clone()).ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(def.voice_custom),
        };
        s.migrate();
        s
    }

    fn migrate(&mut self) {
        self.pair_key = unprotect_secret(&self.pair_key);
        // Antes "bloquear" era por IP y el teléfono conservaba la clave: revocar ahora es cambiarla
        if self.paired_devices.iter().any(|d| !d.allowed) {
            self.pair_key = String::new();
            self.paired_devices.clear();
            self.has_paired = false;
            self.revoked_on_load = true;
        }
        // Configuraciones anteriores a la marca
        self.has_paired |= !self.paired_devices.is_empty();
        if self.theme != "light" && self.theme != "dark" {
            self.theme = "light".to_string();
        }
    }

    /// Borra nombre, IP y última conexión de los teléfonos y guarda. La clave no cambia: siguen
    /// emparejados. Si no se pudo escribir, la lista queda como estaba, igual que en el disco.
    pub fn forget_phones_to(&mut self, path: &Path) -> io::Result<()> {
        let devices = std::mem::take(&mut self.paired_devices);
        self.save_to(path).inspect_err(|_| self.paired_devices = devices)
    }

    pub fn forget_phones(&mut self) -> io::Result<()> {
        self.forget_phones_to(&config_file())
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(&config_file())
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut copy = self.clone();
        copy.pair_key = protect_secret(&self.pair_key);
        let json = serde_json::to_string_pretty(&copy).map_err(io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        // Los datos tienen que estar en el disco antes del cambio de nombre: si se corta la luz, quedaba vacío
        let mut file = fs::File::create(&tmp)?;
        io::Write::write_all(&mut file, json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

pub fn startup_command() -> io::Result<String> {
    let exe = std::env::current_exe()?;
    Ok(format!("\"{}\" --minimized", exe.display()))
}

#[cfg(windows)]
pub fn set_windows_startup(enabled: bool) -> io::Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    let subkey = to_wide(RUN_KEY);
    let val_name = to_wide(APP_NAME);
    let mut hkey = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }

    struct KeyGuard(*mut core::ffi::c_void);
    impl Drop for KeyGuard {
        fn drop(&mut self) {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
    let _guard = KeyGuard(hkey);

    if enabled {
        let cmd = startup_command()?;
        let cmd_wide = to_wide(&cmd);
        let byte_len = (cmd_wide.len() * 2) as u32;
        let rc = unsafe {
            RegSetValueExW(
                hkey,
                val_name.as_ptr(),
                0,
                REG_SZ,
                cmd_wide.as_ptr() as *const u8,
                byte_len,
            )
        };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
    } else {
        let rc = unsafe { RegDeleteValueW(hkey, val_name.as_ptr()) };
        if rc != 0 && rc != ERROR_FILE_NOT_FOUND {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_windows_startup(_enabled: bool) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config(name: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("micrelay_test_{}_{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&dir);
        dir.join("MicRelay").join("config.json")
    }

    #[test]
    fn test_defaults_when_missing() {
        let path = temp_config("missing");
        let s = Settings::load_from(&path);
        assert_eq!(s, Settings::default());
        assert_eq!(
            (s.port, s.cam_port, s.speaker_port, s.control_port),
            (5005, 5006, 5008, 5009)
        );
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)] // se cambian campos sueltos a propósito
    fn test_save_and_load_roundtrip_with_dpapi() {
        let path = temp_config("roundtrip");
        let mut s = Settings::default();
        s.port = 6000;
        s.theme = "dark".to_string();
        s.voice_favorites = vec!["deep".to_string()];
        s.voice_custom.hp = 80.0;
        s.pair_key = "q".repeat(43);

        s.save_to(&path).unwrap();
        assert!(path.exists());
        assert!(!path.with_extension("json.tmp").exists());

        let raw_text = fs::read_to_string(&path).unwrap();
        let raw_json: Value = serde_json::from_str(&raw_text).unwrap();
        let raw_pk = raw_json["pair_key"].as_str().unwrap();
        assert!(raw_pk.starts_with(DPAPI_PREFIX));
        assert!(!raw_pk.contains(&"q".repeat(43)));

        let loaded = Settings::load_from(&path);
        assert_eq!(loaded, s);
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn borrar_telefonos_los_saca_del_disco_y_conserva_la_clave() {
        let path = temp_config("forget");
        let mut s = Settings { pair_key: "q".repeat(43), has_paired: true, ..Settings::default() };
        s.paired_devices.push(PairedDevice {
            name: "Pixel".to_string(),
            ip: "192.168.0.9".to_string(),
            last_seen: "10:00:00".to_string(),
            allowed: true,
        });
        s.save_to(&path).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("192.168.0.9"));
        // Un archivo donde debería haber una carpeta: no se puede escribir y la lista no se vacía
        assert!(s.forget_phones_to(&path.join("config.json")).is_err());
        assert_eq!(s.paired_devices.len(), 1);
        s.forget_phones_to(&path).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("192.168.0.9") && !raw.contains("Pixel"));
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.pair_key, s.pair_key);
        assert!(loaded.has_paired && loaded.paired_devices.is_empty());
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn configuracion_anterior_con_telefonos_cuenta_como_emparejada() {
        let path = temp_config("paired-mark");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, r#"{"paired_devices":[{"name":"x","ip":"192.168.0.9","last_seen":"","allowed":true}]}"#)
            .unwrap();
        assert!(Settings::load_from(&path).has_paired);
        fs::write(&path, "{}").unwrap();
        assert!(!Settings::load_from(&path).has_paired);
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn test_corrupt_file_kept_aside_and_falls_back() {
        let path = temp_config("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{no es json").unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded, Settings::default());
        assert_eq!(
            fs::read_to_string(path.with_extension("json.corrupto")).unwrap(),
            "{no es json"
        );
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn test_blocked_phone_from_old_config_forces_new_key() {
        let path = temp_config("blocked");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"pair_key":"vieja","paired_devices":[{"name":"x","ip":"192.168.0.9","last_seen":"","allowed":false}]}"#,
        )
        .unwrap();
        let s = Settings::load_from(&path);
        assert!(s.revoked_on_load && s.pair_key.is_empty() && s.paired_devices.is_empty());
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn test_wrong_types_and_ports_fall_back() {
        let path = temp_config("wrong_types");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"port":"5005","cam_port":80,"gain_pct":150,"muted":"si","removed_option":true}"#,
        )
        .unwrap();
        let s = Settings::load_from(&path);
        assert_eq!((s.port, s.cam_port, s.gain_pct, s.muted), (5005, 5006, 150, false));
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }
}
