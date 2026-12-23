use std::env;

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
    // La suma del APK de esta versión, que pone `empaquetar.ps1`
    println!("cargo:rerun-if-env-changed=MICRELAY_APK_SHA256");
    println!("cargo:rerun-if-env-changed=MICRELAY_TEST_DOWNLOADS");
}
