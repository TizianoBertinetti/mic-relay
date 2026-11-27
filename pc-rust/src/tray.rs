//! Bandeja del sistema en Windows, icono bermellón "M", AppUserModelID e instancia única.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::settings::config_dir;

#[derive(Debug, Clone)]
pub enum TrayCmd {
    Show,
    Toggle,
    ToggleMute,
    NextPreset,
    Quit,
}

#[cfg(windows)]
pub fn set_app_user_model_id() {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

    let id: Vec<u16> = OsStr::new("micrelay.hub")
        .encode_wide()
        .chain(Some(0))
        .collect();
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}

#[cfg(not(windows))]
pub fn set_app_user_model_id() {}

fn port_file() -> PathBuf {
    config_dir().join("hub.port")
}

pub struct SingleInstanceGuard {
    #[cfg(windows)]
    mutex_handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.mutex_handle.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.mutex_handle);
            }
        }
        let _ = fs::remove_file(port_file());
    }
}

/// Comprueba si ya existe otra instancia de Mic Relay; si es así, le pide mostrar su ventana y devuelve `None`.
/// Si esta es la instancia principal, devuelve `Some(guard)` que debe mantenerse vivo durante toda la app.
#[cfg(windows)]
pub fn acquire_single_instance(on_show: Sender<TrayCmd>) -> Option<SingleInstanceGuard> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = OsStr::new("Local\\MicRelayHubMutex")
        .encode_wide()
        .chain(Some(0))
        .collect();
    let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;

    if already {
        if !handle.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(handle);
            }
        }
        if let Ok(port_str) = fs::read_to_string(port_file()) {
            if let Ok(port) = port_str.trim().parse::<u16>() {
                if let Ok(mut stream) =
                    TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(300))
                {
                    let _ = stream.write_all(b"show");
                }
            }
        }
        return None;
    }

    let _ = fs::create_dir_all(config_dir());
    if let Ok(listener) = TcpListener::bind("127.0.0.1:0") {
        if let Ok(addr) = listener.local_addr() {
            let _ = fs::write(port_file(), addr.port().to_string());
            let _ = thread::Builder::new()
                .name("single-instance".to_string())
                .spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let mut s = stream;
                        let mut buf = [0u8; 16];
                        if let Ok(n) = s.read(&mut buf) {
                            if &buf[..n] == b"show" {
                                let _ = on_show.send(TrayCmd::Show);
                            }
                        }
                    }
                });
        }
    }

    Some(SingleInstanceGuard {
        mutex_handle: handle,
    })
}

#[cfg(not(windows))]
pub fn acquire_single_instance(_on_show: Sender<TrayCmd>) -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard {})
}

/// Genera el icono 32×32 RGBA del sello bermellón "M" (con punto verde si `connected` es true).
pub fn make_tray_icon_rgba(connected: bool) -> (Vec<u8>, u32, u32) {
    const SIZE: usize = 32;
    let mut rgba = include_bytes!("../assets/tray_32.rgba").to_vec();
    let paper = [0xF2u8, 0xEE, 0xE6, 0xFF];
    let ok_dot = [0x3Eu8, 0x8C, 0x58, 0xFF];

    let mut set_px = |x: usize, y: usize, col: [u8; 4]| {
        if x < SIZE && y < SIZE {
            let off = (y * SIZE + x) * 4;
            rgba[off..off + 4].copy_from_slice(&col);
        }
    };

    if connected {
        let cx = 24.5f32;
        let cy = 24.5f32;
        let outer_r = 6.2f32;
        let inner_r = 4.6f32;
        for y in 16..SIZE {
            for x in 16..SIZE {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist <= inner_r {
                    set_px(x, y, ok_dot);
                } else if dist <= outer_r {
                    set_px(x, y, paper);
                }
            }
        }
    }

    (rgba, SIZE as u32, SIZE as u32)
}

pub fn make_tray_icon(connected: bool) -> Result<Icon, String> {
    let (rgba, w, h) = make_tray_icon_rgba(connected);
    Icon::from_rgba(rgba, w, h).map_err(|e| format!("Tray icon error: {e}"))
}

pub struct AppTray {
    tray: TrayIcon,
    toggle_item: MenuItem,
    icon_idle: Icon,
    icon_connected: Icon,
    last_connected: bool,
    last_running: bool,
}

impl AppTray {
    pub fn build(sender: Sender<TrayCmd>) -> Result<Self, String> {
        let icon_idle = make_tray_icon(false)?;
        let icon_connected = make_tray_icon(true)?;

        let menu = Menu::new();
        let show_item = MenuItem::with_id("show", "Mostrar ventana", true, None);
        let toggle_item = MenuItem::with_id("toggle", "Iniciar receptor", true, None);
        let mute_item = MenuItem::with_id("mute", "Silenciar / Activar mic", true, None);
        let preset_item = MenuItem::with_id("preset", "Siguiente preset favorito", true, None);
        let sep = PredefinedMenuItem::separator();
        let quit_item = MenuItem::with_id("quit", "Salir", true, None);

        let _ = menu.append(&show_item);
        let _ = menu.append(&toggle_item);
        let _ = menu.append(&mute_item);
        let _ = menu.append(&preset_item);
        let _ = menu.append(&sep);
        let _ = menu.append(&quit_item);

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Mic Relay — Detenido")
            .with_icon(icon_idle.clone())
            .build()
            .map_err(|e| format!("TrayIconBuilder error: {e}"))?;

        let tx_click = sender.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tx_click.send(TrayCmd::Show);
            }
        }));

        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            match event.id.0.as_str() {
                "show" => {
                    let _ = sender.send(TrayCmd::Show);
                }
                "toggle" => {
                    let _ = sender.send(TrayCmd::Toggle);
                }
                "mute" => {
                    let _ = sender.send(TrayCmd::ToggleMute);
                }
                "preset" => {
                    let _ = sender.send(TrayCmd::NextPreset);
                }
                "quit" => {
                    let _ = sender.send(TrayCmd::Quit);
                }
                _ => {}
            }
        }));

        Ok(Self {
            tray,
            toggle_item,
            icon_idle,
            icon_connected,
            last_connected: false,
            last_running: false,
        })
    }

    pub fn update(&mut self, running: bool, connected: bool, status_text: &str) {
        if running != self.last_running {
            self.last_running = running;
            self.toggle_item.set_text(if running {
                "Detener receptor"
            } else {
                "Iniciar receptor"
            });
        }
        if connected != self.last_connected {
            self.last_connected = connected;
            let icon = if connected {
                self.icon_connected.clone()
            } else {
                self.icon_idle.clone()
            };
            let _ = self.tray.set_icon(Some(icon));
        }
        let _ = self.tray.set_tooltip(Some(format!("Mic Relay — {status_text}")));
    }
}
