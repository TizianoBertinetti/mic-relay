//! Atajos globales de teclado (Mute / Siguiente Preset) y Push-to-Talk. El mismo hilo lleva el indicador flotante.

#[cfg(windows)]
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::overlay::OverlayShared;
#[cfg(windows)]
use crate::overlay::OverlayWindow;

#[derive(Debug, Clone)]
pub enum HotkeyEvent {
    ToggleMute,
    NextPreset,
    PttState(bool),
    PttCaptured(Option<String>),
    /// Otro programa ya usa esa combinación.
    Taken(&'static str),
}

/// Lo que la ventana le cambia al hilo de los atajos mientras corre.
struct Controls {
    mute_enabled: AtomicBool,
    ptt_enabled: AtomicBool,
    ptt_vk: AtomicI32,
    capturing_ptt: AtomicBool,
    stop: AtomicBool,
}

pub struct HotkeyManager {
    pub overlay: Arc<OverlayShared>,
    controls: Arc<Controls>,
    handle: Option<JoinHandle<()>>,
}

impl HotkeyManager {
    pub fn start(on_event: impl Fn(HotkeyEvent) + Send + Sync + 'static) -> Self {
        let overlay = Arc::new(OverlayShared::default());
        let controls = Arc::new(Controls {
            mute_enabled: AtomicBool::new(true),
            ptt_enabled: AtomicBool::new(false),
            ptt_vk: AtomicI32::new(vk_from_name("F8")),
            capturing_ptt: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let (overlay_c, controls_c) = (overlay.clone(), controls.clone());
        let handle = thread::Builder::new()
            .name("hotkeys-overlay".to_string())
            .spawn(move || run_win32_loop(&overlay_c, &controls_c, on_event))
            .ok();
        Self { overlay, controls, handle }
    }

    pub fn start_ptt_capture(&self) {
        self.controls.capturing_ptt.store(true, Ordering::SeqCst);
    }

    pub fn cancel_ptt_capture(&self) {
        self.controls.capturing_ptt.store(false, Ordering::SeqCst);
    }

    pub fn configure(
        &self,
        hotkey_mute_enabled: bool,
        ptt_enabled: bool,
        ptt_key: &str,
        overlay_visible: bool,
    ) {
        self.controls.mute_enabled.store(hotkey_mute_enabled, Ordering::Relaxed);
        self.controls.ptt_enabled.store(ptt_enabled, Ordering::Relaxed);
        self.controls.ptt_vk.store(vk_from_name(ptt_key), Ordering::Relaxed);
        self.overlay.visible.store(overlay_visible, Ordering::Relaxed);
    }

    pub fn update_status(&self, mic_live: bool, muted: bool, cam_live: bool, ptt_active: bool) {
        self.overlay.mic_live.store(mic_live, Ordering::Relaxed);
        self.overlay.muted.store(muted, Ordering::Relaxed);
        self.overlay.cam_live.store(cam_live, Ordering::Relaxed);
        self.overlay.ptt_active.store(ptt_active, Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        self.controls.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn vk_from_name(name: &str) -> i32 {
    let s = name.trim().to_uppercase();
    if let Some(hex) = s.strip_prefix("VK_0X") {
        if let Ok(v) = i32::from_str_radix(hex, 16) {
            return v;
        }
    }
    if s.len() == 1 {
        let b = s.as_bytes()[0];
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return b as i32;
        }
    }
    if let Some(rest) = s.strip_prefix('F') {
        if let Ok(n) = rest.parse::<i32>() {
            if (1..=24).contains(&n) {
                return 0x6F + n;
            }
        }
    }
    if let Some(rest) = s.strip_prefix("NUM") {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return 0x60 + (rest.as_bytes()[0] - b'0') as i32;
        }
    }
    match s.as_str() {
        "MOUSEMIDDLE" | "MBUTTON" => 0x04,
        "MOUSE4" | "XBUTTON1" => 0x05,
        "MOUSE5" | "XBUTTON2" => 0x06,
        "BACKSPACE" => 0x08,
        "TAB" => 0x09,
        "ENTER" => 0x0D,
        "SHIFT" => 0x10,
        "CTRL" => 0x11,
        "ALT" => 0x12,
        "PAUSE" => 0x13,
        "CAPSLOCK" => 0x14,
        "SPACE" | "ESPACIO" => 0x20,
        "PAGEUP" => 0x21,
        "PAGEDOWN" => 0x22,
        "END" => 0x23,
        "HOME" => 0x24,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        "INSERT" => 0x2D,
        "DELETE" | "SUPR" => 0x2E,
        "LSHIFT" => 0xA0,
        "RSHIFT" => 0xA1,
        "LCTRL" => 0xA2,
        "RCTRL" => 0xA3,
        "LALT" => 0xA4,
        "RALT" => 0xA5,
        "NUM*" => 0x6A,
        "NUM+" => 0x6B,
        "NUM-" => 0x6D,
        "NUM." => 0x6E,
        "NUM/" => 0x6F,
        ";" => 0xBA,
        "=" => 0xBB,
        "," => 0xBC,
        "-" => 0xBD,
        "." => 0xBE,
        "/" => 0xBF,
        "`" => 0xC0,
        "[" => 0xDB,
        "\\" => 0xDC,
        "]" => 0xDD,
        "'" => 0xDE,
        _ => 0x77,
    }
}

pub fn name_from_vk(vk: i32) -> String {
    match vk {
        0x04 => "MouseMiddle".to_string(),
        0x05 => "Mouse4".to_string(),
        0x06 => "Mouse5".to_string(),
        0x08 => "Backspace".to_string(),
        0x09 => "Tab".to_string(),
        0x0D => "Enter".to_string(),
        0x13 => "Pause".to_string(),
        0x14 => "CapsLock".to_string(),
        0x20 => "Space".to_string(),
        0x21 => "PageUp".to_string(),
        0x22 => "PageDown".to_string(),
        0x23 => "End".to_string(),
        0x24 => "Home".to_string(),
        0x25 => "Left".to_string(),
        0x26 => "Up".to_string(),
        0x27 => "Right".to_string(),
        0x28 => "Down".to_string(),
        0x2D => "Insert".to_string(),
        0x2E => "Delete".to_string(),
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x6A => "Num*".to_string(),
        0x6B => "Num+".to_string(),
        0x6D => "Num-".to_string(),
        0x6E => "Num.".to_string(),
        0x6F => "Num/".to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0xA0 => "LShift".to_string(),
        0xA1 => "RShift".to_string(),
        0xA2 => "LCtrl".to_string(),
        0xA3 => "RCtrl".to_string(),
        0xA4 => "LAlt".to_string(),
        0xA5 => "RAlt".to_string(),
        0xBA => ";".to_string(),
        0xBB => "=".to_string(),
        0xBC => ",".to_string(),
        0xBD => "-".to_string(),
        0xBE => ".".to_string(),
        0xBF => "/".to_string(),
        0xC0 => "`".to_string(),
        0xDB => "[".to_string(),
        0xDC => "\\".to_string(),
        0xDD => "]".to_string(),
        0xDE => "'".to_string(),
        other => format!("VK_0x{other:02X}"),
    }
}

#[cfg(windows)]
fn run_win32_loop(overlay: &OverlayShared, controls: &Controls, on_event: impl Fn(HotkeyEvent)) {
    let mut window = OverlayWindow::open(overlay);
    let mut shortcuts = Shortcuts { registered: false };
    let mut ptt_down = false;
    while !controls.stop.load(Ordering::Relaxed) {
        shortcuts.set(controls.mute_enabled.load(Ordering::Relaxed), &on_event);
        pump_messages(&on_event);

        let ptt = controls.ptt_enabled.load(Ordering::Relaxed);
        let capturing = controls.capturing_ptt.load(Ordering::Relaxed);
        if capturing {
            if let Some(vk) = first_key_down() {
                controls.capturing_ptt.store(false, Ordering::SeqCst);
                on_event(HotkeyEvent::PttCaptured((vk != VK_ESC).then(|| name_from_vk(vk))));
                // Breve pausa para no disparar PTT inmediatamente con la tecla capturada
                thread::sleep(Duration::from_millis(220));
            }
        } else if ptt {
            let down = is_down(controls.ptt_vk.load(Ordering::Relaxed));
            if down != ptt_down {
                ptt_down = down;
                on_event(HotkeyEvent::PttState(down));
            }
        } else {
            ptt_down = false;
        }
        window.refresh();
        // Las teclas sueltas hay que mirarlas seguido; un atajo despierta solo
        wait_for_message(Duration::from_millis(if ptt || capturing { 20 } else { 100 }));
    }
    shortcuts.set(false, &on_event);
}

#[cfg(windows)]
const VK_ESC: i32 = 0x1B;
#[cfg(windows)]
const ID_HK_MUTE: i32 = 1;
#[cfg(windows)]
const ID_HK_PRESET: i32 = 2;

#[cfg(windows)]
struct Shortcuts {
    registered: bool,
}

#[cfg(windows)]
impl Shortcuts {
    fn set(&mut self, on: bool, on_event: &impl Fn(HotkeyEvent)) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
        };
        if on == self.registered {
            return;
        }
        self.registered = on;
        for (id, key, name) in [(ID_HK_MUTE, 0x4D, "Ctrl+Shift+M"), (ID_HK_PRESET, 0x50, "Ctrl+Shift+P")] {
            // SAFETY: sin ventana, los atajos llegan a la cola de este mismo hilo
            unsafe {
                if !on {
                    UnregisterHotKey(null_mut(), id);
                } else if RegisterHotKey(null_mut(), id, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, key) == 0 {
                    on_event(HotkeyEvent::Taken(name));
                }
            }
        }
    }
}

#[cfg(windows)]
fn pump_messages(on_event: &impl Fn(HotkeyEvent)) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, WM_HOTKEY,
    };
    // SAFETY: `msg` lo llena PeekMessageW antes de usarse
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            if msg.message == WM_HOTKEY {
                match msg.wParam as i32 {
                    ID_HK_MUTE => on_event(HotkeyEvent::ToggleMute),
                    ID_HK_PRESET => on_event(HotkeyEvent::NextPreset),
                    _ => {}
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Duerme hasta que llegue un mensaje (un atajo, la ventanita) o pase ese tiempo.
#[cfg(windows)]
fn wait_for_message(limit: Duration) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MsgWaitForMultipleObjects, QS_ALLINPUT};
    // SAFETY: sin manejadores, solo espera la cola de este hilo
    unsafe {
        MsgWaitForMultipleObjects(0, null(), 0, limit.as_millis() as u32, QS_ALLINPUT);
    }
}

#[cfg(windows)]
fn is_down(vk: i32) -> bool {
    // SAFETY: solo consulta el teclado
    unsafe { (windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

/// La primera tecla o botón del medio o lateral del mouse apretado.
#[cfg(windows)]
fn first_key_down() -> Option<i32> {
    // Sin Shift, Ctrl y Alt genéricos: también aparecen como izquierdo o derecho, que dice más
    (0x04..=0xFE).filter(|vk| !matches!(vk, 0x10..=0x12)).find(|&vk| is_down(vk))
}

#[cfg(not(windows))]
fn run_win32_loop(_overlay: &OverlayShared, controls: &Controls, _on_event: impl Fn(HotkeyEvent)) {
    while !controls.stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(100));
    }
}
