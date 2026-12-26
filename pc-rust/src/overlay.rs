//! Indicador flotante: una ventanita siempre visible que dice si el micrófono y la cámara están en vivo.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub struct OverlayShared {
    pub visible: AtomicBool,
    pub mic_live: AtomicBool,
    pub muted: AtomicBool,
    pub cam_live: AtomicBool,
    pub ptt_active: AtomicBool,
}

/// Lo que se ve en un momento dado.
#[derive(Clone, Copy, Default, PartialEq)]
struct Shown {
    mic: bool,
    muted: bool,
    cam: bool,
    ptt: bool,
}

impl OverlayShared {
    fn shown(&self) -> Shown {
        let on = |flag: &AtomicBool| flag.load(Ordering::Relaxed);
        Shown { mic: on(&self.mic_live), muted: on(&self.muted), cam: on(&self.cam_live), ptt: on(&self.ptt_active) }
    }
}

impl Shown {
    fn label(self) -> &'static str {
        match (self.mic, self.muted, self.cam, self.ptt) {
            (_, true, true, true) => "PTT MUTE · CAM",
            (_, true, _, _) => "MIC SILENCIADO",
            (true, false, true, _) => "MIC VIVO · CAM",
            (true, false, false, _) => "MIC EN VIVO",
            (false, false, true, _) => "CAM EN VIVO",
            _ => "MIC RELAY",
        }
    }

    /// Colores del borde y del punto, en el orden de Windows (azul, verde, rojo).
    fn colors(self) -> (u32, u32) {
        if self.muted {
            (0x002B_40C8, 0x003A_40D4) // rojo
        } else if self.mic {
            (0x0058_8C3E, 0x0058_8C3E) // verde
        } else {
            (0x003D_444C, 0x006A_727A) // gris
        }
    }
}

#[cfg(windows)]
pub use window::OverlayWindow;

#[cfg(windows)]
mod window {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect,
        InvalidateRect, RoundRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HDC,
        PAINTSTRUCT, PS_SOLID, TRANSPARENT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics, GetWindowLongPtrW, RegisterClassW,
        SetWindowLongPtrW, ShowWindow, GWLP_USERDATA, HTCAPTION, SM_CXSCREEN, SW_HIDE, SW_SHOWNOACTIVATE,
        WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    use super::{Ordering, OverlayShared, Shown};

    const WIDTH: i32 = 176;
    const HEIGHT: i32 = 34;
    const BACKGROUND: u32 = 0x001D_2022;
    const TEXT: u32 = 0x00EE_EEF2;

    /// Se crea y se usa siempre en el mismo hilo, que es el que recibe sus mensajes.
    pub struct OverlayWindow<'a> {
        shared: &'a OverlayShared,
        hwnd: HWND,
        visible: bool,
        last: Shown,
    }

    impl<'a> OverlayWindow<'a> {
        /// Escondida. Si Windows no la deja crear, lo demás funciona igual.
        pub fn open(shared: &'a OverlayShared) -> Self {
            let class = wide("MicRelayOverlayWnd");
            let title = wide("Mic Relay Status");
            // SAFETY: las cadenas viven hasta el final de la llamada, y `shared` más que la ventana
            let hwnd = unsafe {
                let mut wc: WNDCLASSW = std::mem::zeroed();
                wc.lpfnWndProc = Some(wnd_proc);
                wc.lpszClassName = class.as_ptr();
                RegisterClassW(&wc);
                let x = (GetSystemMetrics(SM_CXSCREEN) - WIDTH - 24).max(16);
                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    x,
                    20,
                    WIDTH,
                    HEIGHT,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                );
                if !hwnd.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, shared as *const OverlayShared as isize);
                }
                hwnd
            };
            Self { shared, hwnd, visible: false, last: Shown::default() }
        }

        /// La muestra, la esconde o la vuelve a dibujar si algo cambió.
        pub fn refresh(&mut self) {
            if self.hwnd.is_null() {
                return;
            }
            let visible = self.shared.visible.load(Ordering::Relaxed);
            let shown = self.shared.shown();
            // SAFETY: la ventana es de este hilo y sigue abierta
            unsafe {
                if visible != self.visible {
                    self.visible = visible;
                    ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
                }
                if visible && shown != self.last {
                    self.last = shown;
                    InvalidateRect(self.hwnd, null(), 0);
                }
            }
        }
    }

    impl Drop for OverlayWindow<'_> {
        fn drop(&mut self) {
            if !self.hwnd.is_null() {
                // SAFETY: se cierra en el hilo que la creó
                unsafe {
                    DestroyWindow(self.hwnd);
                }
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            // Se arrastra desde cualquier punto
            WM_NCHITTEST => HTCAPTION as isize,
            WM_PAINT => {
                let shared = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const OverlayShared;
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                if let Some(shared) = shared.as_ref() {
                    paint(hdc, shared.shown());
                }
                EndPaint(hwnd, &ps);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn paint(hdc: HDC, shown: Shown) {
        let (border, dot) = shown.colors();
        let brush = CreateSolidBrush(BACKGROUND);
        FillRect(hdc, &RECT { left: 0, top: 0, right: WIDTH, bottom: HEIGHT }, brush);
        DeleteObject(brush);
        with_colors(hdc, border, 2, BACKGROUND, || {
            RoundRect(hdc, 0, 0, WIDTH - 1, HEIGHT - 1, 6, 6);
        });
        with_colors(hdc, dot, 1, dot, || {
            Ellipse(hdc, 12, 11, 24, 23);
        });
        paint_label(hdc, shown.label());
    }

    /// Dibuja con ese borde y ese relleno, y deja el lienzo como estaba.
    unsafe fn with_colors(hdc: HDC, border: u32, thickness: i32, fill: u32, draw: impl FnOnce()) {
        let (pen, brush) = (CreatePen(PS_SOLID, thickness, border), CreateSolidBrush(fill));
        let (old_pen, old_brush) = (SelectObject(hdc, pen), SelectObject(hdc, brush));
        draw();
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
        DeleteObject(pen);
        DeleteObject(brush);
    }

    unsafe fn paint_label(hdc: HDC, label: &str) {
        let face = wide("Segoe UI");
        let font = CreateFontW(14, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 0, 0, face.as_ptr());
        let old = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, TEXT);
        let mut area = RECT { left: 28, top: 0, right: WIDTH - 8, bottom: HEIGHT };
        let mut text = wide(label);
        let len = (text.len() - 1) as i32;
        DrawTextW(hdc, text.as_mut_ptr(), len, &mut area, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(hdc, old);
        DeleteObject(font);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_silencio_manda_sobre_lo_demas() {
        for bits in 0..16 {
            let on = |b: i32| bits >> b & 1 == 1;
            let shown = Shown { mic: on(0), muted: on(1), cam: on(2), ptt: on(3) };
            let label = shown.label();
            assert_eq!(shown.muted, label.contains("SILENCIADO") || label.contains("MUTE"), "{label}");
            assert_eq!(!shown.muted && shown.mic, label.starts_with("MIC VIVO") || label == "MIC EN VIVO", "{label}");
            if shown.cam && (!shown.muted || shown.ptt) {
                assert!(label.contains("CAM"), "{label}");
            }
            assert_eq!(shown.colors().0 == 0x002B_40C8, shown.muted);
        }
    }
}
