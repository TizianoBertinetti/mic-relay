//! Con `panic = "abort"` y sin consola, un panic cierra la app sin dejar rastro: se anota en un archivo.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 256 * 1024;

pub fn install(path: PathBuf) {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        append(&path, thread.name().unwrap_or("?"), &info.to_string());
        default_hook(info);
    }));
}

/// Agrega una entrada; si el archivo creció demasiado, empieza de cero. Nunca falla.
fn append(path: &Path, thread: &str, message: &str) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = fs::remove_file(path);
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(
            file,
            "[unix {secs}] v{} hilo {thread}: {message}",
            env!("CARGO_PKG_VERSION")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_append_keeps_entries_and_restarts_when_too_big() {
        let dir = std::env::temp_dir().join(format!("micrelay-crash-{}", std::process::id()));
        let path = dir.join("panic.log");
        append(&path, "uno", "primero");
        append(&path, "dos", "segundo");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("hilo uno: primero") && text.contains("hilo dos: segundo"));

        fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize + 1]).unwrap();
        append(&path, "tres", "tercero");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("[unix ") && text.contains("tercero"));
        let _ = fs::remove_dir_all(&dir);
    }
}
