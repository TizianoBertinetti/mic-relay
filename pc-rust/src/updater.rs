//! Actualizar Mic Relay y conservar la app de Android al lado del `.exe`. Todo sale de la release de GitHub y se
//! compara con su `SHA256SUMS.txt` antes de tocar nada. Corre solo cuando la persona lo pide.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::net_common::hidden_command;

/// `MICRELAY_TEST_DOWNLOADS` se fija al compilar, para probar contra un servidor local; `empaquetar.ps1` no la admite.
const TEST_DOWNLOADS: Option<&str> = option_env!("MICRELAY_TEST_DOWNLOADS");
const DOWNLOADS: &str = match TEST_DOWNLOADS {
    Some(url) => url,
    None => "https://github.com/TizianoBertinetti/mic-relay/releases/download",
};
const PROTOCOL: &str = if TEST_DOWNLOADS.is_some() { "=http" } else { "=https" };

pub const EXE: &str = "mic_relay.exe";
pub const APK: &str = "MicRelay.apk";
const NOTICES: &str = "AVISOS_DE_TERCEROS.txt";
const NO_WRITE: &str = "no se puede escribir en la carpeta del programa.";

static RESTART: AtomicBool = AtomicBool::new(false);

/// La ruta del programa, tomada una sola vez: al actualizar, el archivo en uso cambia de nombre.
pub fn exe_path() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| std::env::current_exe().unwrap_or_else(|_| PathBuf::from(EXE)))
}

/// Al cerrar, abrir de nuevo el programa.
pub fn ask_restart() {
    RESTART.store(true, Ordering::SeqCst);
}

/// Llamar con la instancia única ya suelta.
pub fn restart_if_asked() {
    if RESTART.load(Ordering::SeqCst) {
        let _ = std::process::Command::new(exe_path()).spawn();
    }
}

/// Borra el `.exe` anterior, que no se podía borrar mientras se cerraba.
pub fn clean_leftovers() {
    let old = old_name(exe_path());
    if !old.exists() {
        return;
    }
    thread::spawn(move || {
        for _ in 0..40 {
            if fs::remove_file(&old).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(250));
        }
    });
}

/// Baja la app de Android de esta misma versión y la deja en `dest`. Tarda: no llamar en el hilo de la UI.
pub fn download_apk(version: &str, dest: &Path) -> Result<(), String> {
    let work = WorkDir::beside(dest)?;
    let from = fetch_checked(version, &format!("MicRelay-{version}.apk"), &work.0)?;
    replace_files(&[(from, dest.to_path_buf())])
}

const PLATFORM_TOOLS: &str = "https://dl.google.com/android/repository/platform-tools-latest-windows.zip";

/// Baja las Platform-Tools de Google y deja `platform-tools\\adb.exe` dentro de `dir`.
pub fn download_adb(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("no se pudo crear la carpeta: {e}"))?;
    let zip = dir.join("platform-tools.zip");
    let got = hidden_command(&system32("curl.exe"))
        .args(["-q", "-fsSL", "--proto", "=https", "--connect-timeout", "15", "--max-time", "300", "-o"])
        .arg(&zip)
        .arg(PLATFORM_TOOLS)
        .status()
        .is_ok_and(|s| s.success());
    let unpacked =
        got && hidden_command(&system32("tar.exe")).arg("-xf").arg(&zip).arg("-C").arg(dir).status().is_ok_and(|s| s.success());
    let _ = fs::remove_file(&zip);
    if unpacked && dir.join("platform-tools").join("adb.exe").is_file() {
        Ok(())
    } else {
        Err("no se pudo bajar adb (¿hay internet?).".to_string())
    }
}

/// Baja la versión pedida y reemplaza el programa `exe` y lo que lo acompaña, todo o nada.
pub fn install(version: &str, exe: &Path) -> Result<(), String> {
    let work = WorkDir::beside(exe)?;
    let zip = fetch_checked(version, &format!("MicRelay-{version}-windows-x64.zip"), &work.0)?;
    let unpacked = work.0.join("nuevo");
    fs::create_dir(&unpacked).map_err(|_| NO_WRITE.to_string())?;
    let done = hidden_command(&system32("tar.exe")).arg("-xf").arg(&zip).arg("-C").arg(&unpacked).status();
    let swaps = swaps(&unpacked.join(format!("MicRelay-{version}")), exe);
    match (done, swaps) {
        (Ok(status), Some(swaps)) if status.success() => replace_files(&swaps),
        _ => Err("el paquete descargado está incompleto.".to_string()),
    }
}

/// Qué archivo nuevo va en lugar de cuál. None si al paquete le falta algo.
fn swaps(new: &Path, exe: &Path) -> Option<Vec<(PathBuf, PathBuf)>> {
    let dir = exe.parent()?;
    let mut out = vec![(new.join(EXE), exe.to_path_buf()), (new.join(APK), dir.join(APK))];
    if !out.iter().all(|(from, _)| from.is_file()) {
        return None;
    }
    // Los documentos, solo si la carpeta es la del paquete: suelto en Descargas, un LICENSE puede ser de otra cosa
    if dir.join(NOTICES).exists() {
        let docs = [NOTICES, "LICENSE", "POLITICA_DE_PRIVACIDAD.md"];
        out.extend(docs.iter().map(|d| (new.join(d), dir.join(d))).filter(|(from, _)| from.is_file()));
    }
    Some(out)
}

fn fetch(version: &str, name: &str, dir: &Path) -> Result<PathBuf, String> {
    let dest = dir.join(name);
    // `-q` primero: que un .curlrc de la persona no cambie nada
    let done = hidden_command(&system32("curl.exe"))
        .args(["-q", "-fsSL", "--proto", PROTOCOL, "--connect-timeout", "15", "--max-time", "600", "-o"])
        .arg(&dest)
        .arg(format!("{DOWNLOADS}/v{version}/{name}"))
        .status();
    match done {
        Ok(status) if status.success() => Ok(dest),
        _ => Err("no se pudo descargar (¿hay internet?).".to_string()),
    }
}

/// Baja un archivo de la release y lo compara con la suma publicada en esa misma release.
fn fetch_checked(version: &str, name: &str, dir: &Path) -> Result<PathBuf, String> {
    let sums = fetch(version, "SHA256SUMS.txt", dir)?;
    let file = fetch(version, name, dir)?;
    if !matches_sums(&sums, &file, name) {
        return Err("la descarga no coincide con su SHA-256: no se instala.".to_string());
    }
    Ok(file)
}

fn matches_sums(sums: &Path, file: &Path, name: &str) -> bool {
    let want = fs::read_to_string(sums).ok().and_then(|s| find_sha256(&s, name));
    let got = fs::read(file).ok().map(|data| sha256_hex(&data));
    want.is_some() && want == got
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// La suma de `name` en un `SHA256SUMS.txt` («hash  nombre» por línea).
fn find_sha256(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, rest) = line.split_once(' ')?;
        let file = rest.strip_prefix([' ', '*'])?;
        (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
    })
}

fn old_name(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

/// Pone cada archivo en su lugar, todos o ninguno. Windows deja renombrar un `.exe` abierto pero no pisarlo: lo
/// anterior se aparta como `.old`, vuelve si algo falla y se borra al final (el que está en uso, al reabrir).
fn replace_files(swaps: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    fn put(from: &Path, to: &Path) -> io::Result<()> {
        let old = old_name(to);
        if old.exists() {
            fs::remove_file(&old)?;
        }
        let existed = to.exists();
        if existed {
            fs::rename(to, &old)?;
        }
        fs::rename(from, to).inspect_err(|_| {
            if existed {
                let _ = fs::rename(&old, to);
            }
        })
    }
    for (i, (from, to)) in swaps.iter().enumerate() {
        if let Err(e) = put(from, to) {
            for (_, to) in swaps[..i].iter().rev() {
                let _ = fs::remove_file(to);
                let _ = fs::rename(old_name(to), to);
            }
            return Err(format!("no se pudieron reemplazar los archivos ({e})."));
        }
    }
    for (_, to) in swaps {
        let _ = fs::remove_file(old_name(to));
    }
    Ok(())
}

/// Carpeta de trabajo al lado del destino, para que el reemplazo sea un cambio de nombre en el mismo disco.
struct WorkDir(PathBuf);

impl WorkDir {
    fn beside(file: &Path) -> Result<Self, String> {
        // Una por destino: la app de la PC y la del celular se pueden actualizar a la vez
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let path = file.with_file_name(format!(".micrelay-{name}.tmp"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).map_err(|_| NO_WRITE.to_string())?;
        Ok(Self(path))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Ruta completa de un programa de Windows: nunca uno del mismo nombre que esté en otra carpeta.
#[cfg(windows)]
pub fn system32(name: &str) -> String {
    let mut buf = [0u16; 260];
    // SAFETY: Windows escribe como mucho el largo que se le pasa
    let len = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    format!("{}\\{name}", String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]))
}

#[cfg(not(windows))]
pub fn system32(name: &str) -> String {
    name.trim_end_matches(".exe").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_se_acepta_el_archivo_con_su_suma() {
        let dir = std::env::temp_dir().join(format!("micrelay-sumas-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (sums, file) = (dir.join("SHA256SUMS.txt"), dir.join("app.exe"));
        fs::write(&file, b"programa").unwrap();
        fs::write(&sums, format!("{}  app.exe\n", sha256_hex(b"programa"))).unwrap();
        assert!(matches_sums(&sums, &file, "app.exe"));
        assert!(!matches_sums(&sums, &file, "otra.exe"));
        assert!(!matches_sums(&dir.join("no-esta.txt"), &file, "app.exe"));
        fs::write(&file, b"programa cambiado").unwrap();
        assert!(!matches_sums(&sums, &file, "app.exe"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// Carpeta propia de cada prueba, que se borra al terminar.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("micrelay-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap_or_default()
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn encuentra_la_suma_del_archivo_exacto() {
        let (a, b) = ("a".repeat(64), "B".repeat(64));
        let sums = format!("{a}  MicRelay-1.2.0.apk\r\n{b} *MicRelay-1.2.0-windows-x64.zip\nbasura\n{}  corta\n", "c".repeat(63));
        assert_eq!(find_sha256(&sums, "MicRelay-1.2.0.apk"), Some(a));
        assert_eq!(find_sha256(&sums, "MicRelay-1.2.0-windows-x64.zip"), Some("b".repeat(64)));
        for name in ["1.2.0.apk", "corta", ""] {
            assert_eq!(find_sha256(&sums, name), None, "{name}");
        }
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn reemplaza_todo_y_no_deja_restos() {
        let d = Dir::new("reemplazo");
        let swaps = [(d.file("n/a", "a2"), d.file("a", "a1")), (d.file("n/b", "b2"), d.0.join("b"))];
        d.file("a.old", "de una vez anterior");
        replace_files(&swaps).unwrap();
        assert_eq!((d.read("a"), d.read("b")), ("a2".to_string(), "b2".to_string()));
        assert!(!d.0.join("a.old").exists());
    }

    #[test]
    fn si_uno_falla_vuelve_todo_atras() {
        let d = Dir::new("vuelta");
        let swaps = [
            (d.file("n/a", "a2"), d.file("a", "a1")),
            (d.file("n/b", "b2"), d.0.join("b")),
            (d.0.join("n/no-existe"), d.file("c", "c1")),
        ];
        assert!(replace_files(&swaps).is_err());
        assert_eq!((d.read("a"), d.read("c")), ("a1".to_string(), "c1".to_string()));
        assert!(!d.0.join("b").exists() && !d.0.join("a.old").exists() && !d.0.join("c.old").exists());
    }

    #[test]
    fn los_documentos_solo_se_pisan_en_la_carpeta_del_paquete() {
        let d = Dir::new("paquete");
        let exe = d.file("app/mic_relay.exe", "1");
        let new = d.0.join("nuevo");
        d.file("nuevo/mic_relay.exe", "2");
        assert!(swaps(&new, &exe).is_none(), "sin el APK está incompleto");
        for name in [APK, "LICENSE", NOTICES] {
            d.file(&format!("nuevo/{name}"), "2");
        }
        d.file("app/LICENSE", "de otra cosa");
        assert_eq!(swaps(&new, &exe).unwrap().len(), 2);
        d.file(&format!("app/{NOTICES}"), "1");
        assert_eq!(swaps(&new, &exe).unwrap().len(), 4);
    }

    #[test]
    fn sin_permiso_para_escribir_no_toca_nada() {
        let missing = std::env::temp_dir().join("micrelay-no-existe").join(EXE);
        assert_eq!(install("9.9.9", &missing), Err(NO_WRITE.to_string()));
    }

    /// Contra un servidor local: compilar con `MICRELAY_TEST_DOWNLOADS=http://127.0.0.1:PUERTO`, que sirva
    /// `v9.9.9` (buena), `v9.9.8` (suma que no coincide) y nada más.
    #[test]
    #[ignore]
    fn actualiza_desde_un_servidor_local() {
        assert!(TEST_DOWNLOADS.is_some_and(|u| u.starts_with("http://127.0.0.1:")), "falta MICRELAY_TEST_DOWNLOADS");
        let d = Dir::new("servidor ñ");
        let exe = d.file("mic_relay.exe", "viejo");
        d.file(NOTICES, "viejo");
        assert!(install("9.9.8", &exe).unwrap_err().contains("SHA-256"));
        assert!(install("9.9.7", &exe).unwrap_err().contains("descargar"));
        assert_eq!(d.read("mic_relay.exe"), "viejo");
        install("9.9.9", &exe).unwrap();
        assert_ne!(d.read("mic_relay.exe"), "viejo");
        assert_ne!(d.read(NOTICES), "viejo");
        fs::remove_file(d.0.join(APK)).unwrap();
        download_apk("9.9.9", &d.0.join(APK)).unwrap();
        assert!(d.0.join(APK).exists() && fs::read_dir(&d.0).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().starts_with(".micrelay-")));
    }
}
