#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Mic Relay: receptor de micrófono, cámara y parlante Android -> PC en Rust nativo.
//!
//! Modos:
//! - Sin argumentos (o `--minimized`): interfaz gráfica CreamUI + bandeja del sistema.
//! - `--list`: lista dispositivos de salida de audio y sale.
//! - `--headless` (o `--port` / `--device`): receptor por consola.

mod audio_recovery;
mod auth;
mod control;
mod cpu;
mod crash;
mod discovery;
mod h264_sps;
mod hotkeys;
mod mf_decoder;
mod mic;
mod net_common;
mod output;
mod overlay;
mod phone_app;
mod background;
mod color;
mod scaler;
mod sharpen;
mod settings;
mod speaker;
mod tray;
mod ui;
mod update_check;
mod updater;
mod video;
mod voice_fx;

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::mic::{find_cable, list_outputs, MicEngine, DEFAULT_PORT};
use crate::net_common::{local_ips, EngineEvent};
use crate::settings::Settings;

#[cfg(windows)]
fn attach_parent_console() {
    extern "system" {
        fn AttachConsole(dwProcessId: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

fn print_help() {
    println!(
        "Mic Relay {}\n\n\
         Uso:\n  \
           mic_relay.exe                  Abre la interfaz gráfica\n  \
           mic_relay.exe --minimized      Inicia minimizada en la bandeja del sistema\n  \
           mic_relay.exe --list           Lista los dispositivos de salida de audio y sale\n  \
           mic_relay.exe --headless [opciones]\n\n\
         Opciones headless:\n  \
           --port <PUERTO>     Puerto TCP/UDP (default 5005)\n  \
           --device <TEXTO>    Índice o parte del nombre de la salida (default: CABLE Input)\n  \
           --latency <MS>      Búfer objetivo en ms (default 60)\n  \
           --gain <FACTOR>     Ganancia del micrófono (default 1.0)",
        env!("CARGO_PKG_VERSION")
    );
}

fn run_headless(port: u16, device_hint: Option<String>, latency: u32, gain: f32) -> i32 {
    let devices = list_outputs();
    let device = if let Some(ref hint_raw) = device_hint {
        let hint = hint_raw.to_lowercase();
        // Primero el índice exacto: un número también puede ser parte del nombre de otra salida
        let found = devices
            .iter()
            .find(|d| d.index.to_string() == *hint_raw)
            .or_else(|| devices.iter().find(|d| d.name.to_lowercase().contains(&hint)))
            .cloned();
        match found {
            Some(d) => d,
            None => {
                eprintln!("No encontré ninguna salida que contenga '{hint_raw}'. Usá --list.");
                return 1;
            }
        }
    } else {
        match find_cable(&devices) {
            Some(d) => d,
            None => {
                eprintln!("No encontré 'CABLE Input' (VB-Cable). Instalalo o elegí una salida con --device.");
                return 1;
            }
        }
    };

    let settings = Settings::load();
    if auth::decode_key(&settings.pair_key).is_none() {
        eprintln!("Falta emparejar: abrí Mic Relay una vez sin --headless y escaneá su QR con el teléfono.");
        return 1;
    }
    auth::set_key(&settings.pair_key);

    let emit = Arc::new(|ev: EngineEvent| {
        if let EngineEvent::Log { level, text } = ev {
            let mark = match level.as_str() {
                "ok" => "○",
                "warn" => "△",
                "error" => "×",
                _ => "-",
            };
            println!("{mark} {text}");
        }
    });

    let engine = MicEngine::new(emit);
    engine.set_gain(gain);
    engine.set_latency_ms(latency);
    if let Err(e) = engine.start(port, Some(device)) {
        eprintln!("No se pudo abrir el puerto {port}: {e}");
        return 1;
    }

    let ips = local_ips();
    println!("IP(s) de esta PC para la app: {}", ips.join(", "));
    println!("Ctrl+C para salir.\n");

    loop {
        thread::sleep(Duration::from_secs(1));
    }
}

fn main() {
    // Primero, y con `main` mínimo: el resto del programa ya usa AVX2
    cpu::require();
    run();
}

#[inline(never)]
fn run() {
    crash::install(settings::config_dir().join("panic.log"));

    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        attach_parent_console();
        print_help();
        return;
    }

    if args.iter().any(|a| a == "--list") {
        attach_parent_console();
        for d in list_outputs() {
            println!("{:3}  {}", d.index, d.label());
        }
        return;
    }

    let mut headless = args.iter().any(|a| a == "--headless");
    let mut port = DEFAULT_PORT;
    let mut device: Option<String> = None;
    let mut latency = 60u32;
    let mut gain = 1.0f32;
    let mut minimized = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--minimized" => minimized = true,
            "--headless" => headless = true,
            "--port" if i + 1 < args.len() => {
                headless = true;
                if let Ok(p) = args[i + 1].parse() {
                    port = p;
                }
                i += 1;
            }
            "--device" if i + 1 < args.len() => {
                headless = true;
                device = Some(args[i + 1].clone());
                i += 1;
            }
            "--latency" if i + 1 < args.len() => {
                if let Ok(l) = args[i + 1].parse() {
                    latency = l;
                }
                i += 1;
            }
            "--gain" if i + 1 < args.len() => {
                if let Ok(g) = args[i + 1].parse() {
                    gain = g;
                }
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }

    if headless {
        attach_parent_console();
        let code = run_headless(port, device, latency, gain);
        std::process::exit(code);
    }

    ui::run_gui(minimized);
    updater::restart_if_asked();
}
