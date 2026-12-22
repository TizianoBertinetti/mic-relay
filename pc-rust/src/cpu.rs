//! La app se compila para `x86-64-v3` (ver `.cargo/config.toml`): en un procesador anterior moriría
//! con «instrucción no válida» sin decir nada. Se comprueba al arrancar y se explica.
//!
//! No se usa `is_x86_feature_detected!`: con la función activada al compilar responde siempre `true`.

/// `leaf1` = ECX de CPUID(1), `leaf7` = EBX de CPUID(7,0), `ext` = ECX de CPUID(0x8000_0001) y
/// `xcr0` = qué registros guarda Windows al cambiar de hilo.
fn has_v3(leaf1: u32, leaf7: u32, ext: u32, xcr0: u64) -> bool {
    // FMA, MOVBE, OSXSAVE, AVX, F16C
    const LEAF1: u32 = 1 << 12 | 1 << 22 | 1 << 27 | 1 << 28 | 1 << 29;
    // BMI1, AVX2, BMI2
    const LEAF7: u32 = 1 << 3 | 1 << 5 | 1 << 8;
    // LZCNT
    const EXT: u32 = 1 << 5;
    leaf1 & LEAF1 == LEAF1 && leaf7 & LEAF7 == LEAF7 && ext & EXT == EXT && xcr0 & 0b110 == 0b110
}

#[cfg(target_arch = "x86_64")]
#[allow(unused_unsafe)] // `__cpuid` es seguro o no según la versión de Rust
fn supported() -> bool {
    use std::arch::x86_64::{__cpuid, __cpuid_count, _xgetbv};
    unsafe {
        let max = __cpuid(0).eax;
        if max < 7 || __cpuid(0x8000_0000).eax < 0x8000_0001 {
            return false;
        }
        let leaf1 = __cpuid(1).ecx;
        // XGETBV solo existe si el sistema activó XSAVE
        let xcr0 = if leaf1 & (1 << 27) != 0 { _xgetbv(0) } else { 0 };
        has_v3(leaf1, __cpuid_count(7, 0).ebx, __cpuid(0x8000_0001).ecx, xcr0)
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn supported() -> bool {
    true
}

/// Muestra el motivo y sale si el procesador no alcanza.
pub fn require() {
    if supported() {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        // Textos armados al compilar: en esta rama no tiene que correr código vectorizado
        MessageBoxW(
            std::ptr::null_mut(),
            windows_sys::w!(
                "Este procesador no es compatible con Mic Relay.\n\nHace falta uno con AVX2 (x86-64-v3): \
                 en general, Intel Core de 4.ª generación (2013) o AMD Ryzen en adelante. \
                 Algunos Pentium y Celeron no lo tienen."
            ),
            windows_sys::w!("Mic Relay"),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exige_todo_el_nivel_v3() {
        let all = (u32::MAX, u32::MAX, u32::MAX, 0b111);
        assert!(has_v3(all.0, all.1, all.2, all.3));
        assert!(!has_v3(all.0, all.1 & !(1 << 5), all.2, all.3), "sin AVX2");
        assert!(!has_v3(all.0 & !(1 << 12), all.1, all.2, all.3), "sin FMA");
        assert!(!has_v3(all.0, all.1, 0, all.3), "sin LZCNT");
        assert!(!has_v3(all.0, all.1, all.2, 0b001), "el sistema no guarda los registros AVX");
    }

    #[test]
    fn la_pc_de_compilacion_alcanza() {
        assert!(supported());
    }
}
