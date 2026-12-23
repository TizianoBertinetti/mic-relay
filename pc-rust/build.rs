use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        // La versión del archivo y del producto salen de Cargo.toml
        res.set("ProductName", "Mic Relay");
        res.set("FileDescription", "Mic Relay");
        res.set("CompanyName", "Tiziano Bertinetti");
        res.set("LegalCopyright", "Copyright (c) 2026 Tiziano Bertinetti. MIT");
        res.set("OriginalFilename", "mic_relay.exe");
        if let Err(e) = res.compile() {
            println!("cargo:warning=el .exe quedó sin ícono ni datos de versión: {e}");
        }
    }
    // Las ediciones N de Windows no traen mfplat.dll: con carga diferida la app igual abre (ver
    // `src/mf_decoder.rs`) y la cámara queda en JPEG
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:mfplat.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        // Las DLL del sistema se buscan solo en System32: el .exe suele abrirse desde Descargas y ahí
        // cualquiera pudo dejar una con el mismo nombre
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    embed_phone_app();
}

/// Mete el APK dentro del `.exe` para poder instalarlo o actualizarlo desde la PC. Toma el de
/// `MICRELAY_APK` o el más reciente de los compilados en `../android`. Sin APK la app compila igual, sin esa función.
fn embed_phone_app() {
    let outputs = Path::new("../android/app/build/outputs/apk");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MICRELAY_APK");
    // Un `rerun-if-changed` sobre algo que no existe recompilaría siempre
    if outputs.exists() {
        println!("cargo:rerun-if-changed={}", outputs.display());
    }

    let apk = match env::var_os("MICRELAY_APK") {
        Some(path) => Some(PathBuf::from(path)),
        // El de release sale sin firmar (`-unsigned`) si falta la clave: ese no se puede instalar
        None => ["release/app-release.apk", "debug/app-debug.apk"]
            .iter()
            .map(|p| outputs.join(p))
            .filter(|p| p.exists())
            .max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok()),
    }
    // Un `MICRELAY_APK` que no existe compila sin la app, aunque al lado haya metadatos de Gradle
    .filter(|p| p.exists());
    if let Some(path) = &apk {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let code = match apk.as_deref().and_then(|p| Some((p, version(p)?))) {
        Some((path, (code, name))) => {
            fs::copy(path, out.join("mic-relay.apk")).expect("no se pudo copiar el APK");
            format!(
                "Some(PhoneApk {{ version_code: {code}, version: {name:?}, \
                 bytes: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/mic-relay.apk\")) }})"
            )
        }
        None => "None".to_string(),
    };
    fs::write(out.join("phone_apk.rs"), code).expect("no se pudo escribir phone_apk.rs");
}

/// `versionCode` y `versionName` que Gradle deja en `output-metadata.json`, al lado del APK.
fn version(apk: &Path) -> Option<(u32, String)> {
    let meta = fs::read_to_string(apk.with_file_name("output-metadata.json")).ok()?;
    let field = |key: &str| -> Option<String> {
        let rest = meta.split_once(&format!("\"{key}\""))?.1.split_once(':')?.1;
        let value = rest.split([',', '\n', '}']).next()?;
        Some(value.trim().trim_matches('"').to_string())
    };
    Some((field("versionCode")?.parse().ok()?, field("versionName")?))
}
