//! Aviso de versión nueva: pregunta a GitHub cuál es la última release publicada. No manda ningún dato
//! (ni siquiera la versión instalada), se puede apagar en Sistema y, si algo falla, no dice nada.

/// Página que se abre para descargar. Es fija: nunca se abre una dirección que venga de la respuesta.
/// Es la lista y no `/latest`, que da 404 mientras solo haya versiones de prueba (pre-release).
pub const RELEASES_URL: &str = "https://github.com/TizianoBertinetti/mic-relay/releases";
const API_HOST: &str = "api.github.com";
const API_PATH: &str = "/repos/TizianoBertinetti/mic-relay/releases/latest";
const MAX_BODY: usize = 512 * 1024;

/// `v1.2.3` o `1.2.3`.
fn parse_version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut out = [0u32; 3];
    for slot in &mut out {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// La versión publicada en la respuesta, solo si es posterior a `current`.
fn newer(body: &str, current: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(body).ok()?;
    let found = parse_version(json.get("tag_name")?.as_str()?)?;
    (found > parse_version(current)?).then(|| format!("{}.{}.{}", found[0], found[1], found[2]))
}

/// Bloquea hasta unos segundos: no llamar en el hilo de la interfaz.
pub fn check() -> Option<String> {
    newer(&get(API_HOST, API_PATH)?, env!("CARGO_PKG_VERSION"))
}

/// GET por HTTPS con WinHTTP (usa el proxy y los certificados de Windows). `None` si no es un 200.
#[cfg(windows)]
fn get(host: &str, path: &str) -> Option<String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinHttp::*;

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
    fn open(raw: *mut c_void) -> Option<Handle> {
        (!raw.is_null()).then(|| Handle(raw))
    }
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    // SAFETY: las cadenas viven hasta el final y los manejadores se cierran en orden inverso
    unsafe {
        let session = open(WinHttpOpen(
            wide("MicRelay").as_ptr(), // GitHub exige un User-Agent
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5_000, 5_000, 5_000, 5_000);
        let connection = open(WinHttpConnect(session.0, wide(host).as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = open(WinHttpOpenRequest(
            connection.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return None;
        }
        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            null_mut(),
        ) == 0
            || status != 200
        {
            return None;
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) == 0 {
                return None;
            }
            if read == 0 {
                return String::from_utf8(body).ok();
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_BODY {
                return None;
            }
        }
    }
}

#[cfg(not(windows))]
fn get(_host: &str, _path: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_avisa_si_la_publicada_es_posterior() {
        let body = |tag: &str| format!(r#"{{"tag_name":"{tag}","html_url":"https://otro.example"}}"#);
        assert_eq!(newer(&body("v1.2.0"), "1.1.0"), Some("1.2.0".to_string()));
        assert_eq!(newer(&body("1.10.0"), "1.9.9"), Some("1.10.0".to_string()));
        assert_eq!(newer(&body("v1.1.0"), "1.1.0"), None);
        assert_eq!(newer(&body("v1.0.9"), "1.1.0"), None);
    }

    #[test]
    fn calla_ante_respuestas_raras() {
        for body in [
            "",
            "no es json",
            r#"{"message":"Not Found"}"#,
            r#"{"tag_name":5}"#,
            r#"{"tag_name":"v2"}"#,
            r#"{"tag_name":"v2.0.0-beta"}"#,
            r#"{"tag_name":"v2.0.0.1"}"#,
            r#"{"tag_name":"v+2.0.0"}"#,
        ] {
            assert_eq!(newer(body, "1.1.0"), None, "{body}");
        }
    }

    /// Sale a internet: `cargo test -- --ignored` para probar WinHTTP contra un repo con releases.
    #[test]
    #[ignore]
    fn lee_una_release_real() {
        let body = get(API_HOST, "/repos/cli/cli/releases/latest").expect("sin respuesta");
        assert!(newer(&body, "0.0.1").is_some());
        assert!(get(API_HOST, "/repos/cli/cli/releases/tags/no-existe").is_none());
    }
}
