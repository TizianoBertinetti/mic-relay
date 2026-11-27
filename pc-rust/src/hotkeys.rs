//! Atajos globales de teclado (Mute / Siguiente Preset), Push-to-Talk e indicador flotante Win32.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum HotkeyEvent {
    ToggleMute,
    NextPreset,
    PttState(bool),
}

pub const PTT_KEYS: [&str; 6] = ["F8", "F9", "F10", "F7", "V", "B"];

#[derive(Default)]
pub struct OverlayShared {
    pub visible: AtomicBool,
    pub mic_live: AtomicBool,
    pub muted: AtomicBool,
    pub cam_live: AtomicBool,
    pub ptt_active: AtomicBool,
}

pub struct HotkeyManager {
    pub overlay: Arc<OverlayShared>,
    hotkey_mute_enabled: Arc<AtomicBool>,
    ptt_enabled: Arc<AtomicBool>,
    ptt_vk: Arc<AtomicI32>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl HotkeyManager {
    pub fn start(on_event: impl Fn(HotkeyEvent) + Send + Sync + 'static) -> Self {
        let overlay = Arc::new(OverlayShared::default());
        let hotkey_mute_enabled = Arc::new(AtomicBool::new(true));
        let ptt_enabled = Arc::new(AtomicBool::new(false));
        let ptt_vk = Arc::new(AtomicI32::new(vk_from_name("F8")));
        let stop = Arc::new(AtomicBool::new(false));

        let ov = overlay.clone();
        let hk_en = hotkey_mute_enabled.clone();
        let ptt_en = ptt_enabled.clone();
        let ptt_k = ptt_vk.clone();
        let st = stop.clone();

        let handle = thread::Builder::new()
            .name("hotkeys-overlay".to_string())
            .spawn(move || {
                run_win32_loop(ov, hk_en, ptt_en, ptt_k, st, on_event);
            })
            .ok();

        Self {
            overlay,
            hotkey_mute_enabled,
            ptt_enabled,
            ptt_vk,
            stop,
            handle,
        }
    }

    pub fn configure(
        &self,
        hotkey_mute_enabled: bool,
        ptt_enabled: bool,
        ptt_key: &str,
        overlay_visible: bool,
    ) {
        self.hotkey_mute_enabled
            .store(hotkey_mute_enabled, Ordering::Relaxed);
        self.ptt_enabled.store(ptt_enabled, Ordering::Relaxed);
        self.ptt_vk.store(vk_from_name(ptt_key), Ordering::Relaxed);
        self.overlay.visible.store(overlay_visible, Ordering::Relaxed);
    }

    pub fn update_status(&self, mic_live: bool, muted: bool, cam_live: bool, ptt_active: bool) {
        self.overlay.mic_live.store(mic_live, Ordering::Relaxed);
        self.overlay.muted.store(muted, Ordering::Relaxed);
        self.overlay.cam_live.store(cam_live, Ordering::Relaxed);
        self.overlay.ptt_active.store(ptt_active, Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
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
    match name.trim().to_uppercase().as_str() {
        "F7" => 0x76,
        "F8" => 0x77,
        "F9" => 0x78,
        "F10" => 0x79,
        "V" => 0x56,
        "B" => 0x42,
        _ => 0x77,
    }
}

#[cfg(windows)]
fn run_win32_loop(
    overlay: Arc<OverlayShared>,
    hotkey_mute_enabled: Arc<AtomicBool>,
    ptt_enabled: Arc<AtomicBool>,
    ptt_vk: Arc<AtomicI32>,
    stop: Arc<AtomicBool>,
    on_event: impl Fn(HotkeyEvent) + Send + Sync + 'static,
) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
        FillRect, InvalidateRect, LineTo, MoveToEx, RoundRect, SelectObject, SetBkMode,
        SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetSystemMetrics,
        PeekMessageW, RegisterClassW, SetWindowLongPtrW, GetWindowLongPtrW, ShowWindow,
        TranslateMessage, GWLP_USERDATA, HTCAPTION, MSG, PM_REMOVE, SM_CXSCREEN, SW_HIDE,
        SW_SHOWNOACTIVATE, WM_HOTKEY, WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    const ID_HK_MUTE: i32 = 1;
    const ID_HK_PRESET: i32 = 2;
    const OV_W: i32 = 176;
    const OV_H: i32 = 34;

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCHITTEST => HTCAPTION as isize,
            WM_PAINT => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const OverlayShared;
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                if !ptr.is_null() {
                    let st = &*ptr;
                    let mic_live = st.mic_live.load(Ordering::Relaxed);
                    let muted = st.muted.load(Ordering::Relaxed);
                    let cam_live = st.cam_live.load(Ordering::Relaxed);
                    let ptt = st.ptt_active.load(Ordering::Relaxed);

                    let bg = CreateSolidBrush(0x001D_2022); // #22201D BGR
                    let rect = RECT {
                        left: 0,
                        top: 0,
                        right: OV_W,
                        bottom: OV_H,
                    };
                    FillRect(hdc, &rect, bg);
                    DeleteObject(bg);

                    let border_col = if muted {
                        0x002B_40C8
                    } else if mic_live {
                        0x0058_8C3E
                    } else {
                        0x003D_444C
                    };
                    let pen = CreatePen(PS_SOLID as i32, 2, border_col);
                    let old_pen = SelectObject(hdc, pen);
                    let old_br = SelectObject(hdc, CreateSolidBrush(0x001D_2022));
                    RoundRect(hdc, 0, 0, OV_W - 1, OV_H - 1, 6, 6);
                    DeleteObject(SelectObject(hdc, old_br));
                    SelectObject(hdc, old_pen);
                    DeleteObject(pen);

                    // Indicador circular
                    let dot_col = if muted {
                        0x003A_40D4 // rojo
                    } else if mic_live {
                        0x0058_8C3E // verde
                    } else {
                        0x006A_727A // gris
                    };
                    let dot_br = CreateSolidBrush(dot_col);
                    let dot_pen = CreatePen(PS_SOLID as i32, 1, dot_col);
                    let ob = SelectObject(hdc, dot_br);
                    let op = SelectObject(hdc, dot_pen);
                    windows_sys::Win32::Graphics::Gdi::Ellipse(hdc, 12, 11, 24, 23);
                    SelectObject(hdc, ob);
                    SelectObject(hdc, op);
                    DeleteObject(dot_br);
                    DeleteObject(dot_pen);

                    let label = match (mic_live, muted, cam_live, ptt) {
                        (_, true, true, true) => "PTT MUTE · CAM",
                        (_, true, _, _) => "MIC SILENCIADO",
                        (true, false, true, _) => "MIC VIVO · CAM",
                        (true, false, false, _) => "MIC EN VIVO",
                        (false, false, true, _) => "CAM EN VIVO",
                        _ => "MIC RELAY",
                    };
                    let face = wide("Segoe UI");
                    let font = CreateFontW(
                        14,
                        0,
                        0,
                        0,
                        600,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        face.as_ptr(),
                    );
                    let old_f = SelectObject(hdc, font);
                    SetBkMode(hdc, TRANSPARENT as i32);
                    SetTextColor(hdc, 0x00EE_EEF2);
                    let mut text_rect = RECT {
                        left: 28,
                        top: 0,
                        right: OV_W - 8,
                        bottom: OV_H,
                    };
                    let mut txt = wide(label);
                    DrawTextW(
                        hdc,
                        txt.as_mut_ptr(),
                        (txt.len() - 1) as i32,
                        &mut text_rect,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    SelectObject(hdc, old_f);
                    DeleteObject(font);
                    let _ = (MoveToEx, LineTo);
                }
                EndPaint(hwnd, &mut ps);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    let cls_name = wide("MicRelayOverlayWnd");
    unsafe {
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: null_mut(),
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let x = (screen_w - OV_W - 24).max(16);
        let y = 20;
        let title = wide("Mic Relay Status");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            x,
            y,
            OV_W,
            OV_H,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );

        let ov_ptr = Arc::as_ptr(&overlay) as isize;
        if !hwnd.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ov_ptr);
        }

        let mut hk_registered = false;
        let mut last_vis = false;
        let mut last_sig: (bool, bool, bool, bool) = (false, false, false, false);
        let mut last_ptt_down = false;

        let mut msg: MSG = std::mem::zeroed();
        while !stop.load(Ordering::Relaxed) {
            let want_hk = hotkey_mute_enabled.load(Ordering::Relaxed);
            if want_hk && !hk_registered {
                let mods = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
                let _ = RegisterHotKey(null_mut(), ID_HK_MUTE, mods, 0x4D); // Ctrl+Shift+M
                let _ = RegisterHotKey(null_mut(), ID_HK_PRESET, mods, 0x50); // Ctrl+Shift+P
                hk_registered = true;
            } else if !want_hk && hk_registered {
                let _ = UnregisterHotKey(null_mut(), ID_HK_MUTE);
                let _ = UnregisterHotKey(null_mut(), ID_HK_PRESET);
                hk_registered = false;
            }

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

            if ptt_enabled.load(Ordering::Relaxed) {
                let vk = ptt_vk.load(Ordering::Relaxed);
                let down = (GetAsyncKeyState(vk) as u16 & 0x8000) != 0;
                if down != last_ptt_down {
                    last_ptt_down = down;
                    on_event(HotkeyEvent::PttState(down));
                }
            } else if last_ptt_down {
                last_ptt_down = false;
            }

            if !hwnd.is_null() {
                let vis = overlay.visible.load(Ordering::Relaxed);
                if vis != last_vis {
                    last_vis = vis;
                    ShowWindow(hwnd, if vis { SW_SHOWNOACTIVATE } else { SW_HIDE });
                }
                if vis {
                    let sig = (
                        overlay.mic_live.load(Ordering::Relaxed),
                        overlay.muted.load(Ordering::Relaxed),
                        overlay.cam_live.load(Ordering::Relaxed),
                        overlay.ptt_active.load(Ordering::Relaxed),
                    );
                    if sig != last_sig {
                        last_sig = sig;
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
            }

            let sleep_ms = if ptt_enabled.load(Ordering::Relaxed) {
                20
            } else {
                50
            };
            thread::sleep(Duration::from_millis(sleep_ms));
        }

        if hk_registered {
            let _ = UnregisterHotKey(null_mut(), ID_HK_MUTE);
            let _ = UnregisterHotKey(null_mut(), ID_HK_PRESET);
        }
        if !hwnd.is_null() {
            DestroyWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
fn run_win32_loop(
    _overlay: Arc<OverlayShared>,
    _hotkey_mute_enabled: Arc<AtomicBool>,
    _ptt_enabled: Arc<AtomicBool>,
    _ptt_vk: Arc<AtomicI32>,
    stop: Arc<AtomicBool>,
    _on_event: impl Fn(HotkeyEvent) + Send + Sync + 'static,
) {
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(100));
    }
}
