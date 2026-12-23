//! Motor de video de Mic Relay (sin interfaz): recibe la cámara del teléfono y la reparte.
//!
//! Protocolo `"CAM2"` (TCP cifrado `MRA3`): `"CAM2" + codec(u8: 0=JPEG, 1=H.264, 2=H.265)` y por paquete
//! `>IHB` (longitud u32, rotación horaria u16, flags u8: bit0=frontal, bit1=keyframe, bit2=SPS/PPS).
//! La PC solo contesta si no puede con ese códec: manda `REJECT_CODEC` (u8) y cierra; el teléfono
//! vuelve con el siguiente (H.265 -> H.264 -> JPEG).
//! También acepta `"CAM1"` (solo JPEG).
//!
//! Salidas:
//! - Vista previa (`latest_frame()`)
//! - Cámara virtual OBS (memoria compartida `OBSVirtualCamVideo` en NV12)
//! - Servidor HTTP MJPEG local (`http://127.0.0.1:PUERTO/`)

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::{ColorType, ImageFormat};

use crate::auth::SecureSocket;
use crate::mf_decoder::{MfCodec, MfVideoDecoder};
use crate::net_common::{Emit, EngineEvent, TcpChannelServer, AUTH_FAIL, DEAD_PEER_TIMEOUT};

pub const MAGIC_V1: &[u8; 4] = b"CAM1";
pub const MAGIC_V2: &[u8; 4] = b"CAM2";
pub const CODEC_JPEG: u8 = 0;
pub const CODEC_H264: u8 = 1;
pub const CODEC_HEVC: u8 = 2;
/// Respuesta al teléfono: esta PC no puede decodificar el códec anunciado.
pub const REJECT_CODEC: u8 = 1;
/// Cuadros clave seguidos que fallan (llegan cada 2 s) antes de pedir otro códec.
const MAX_KEY_FAILURES: u32 = 4;
pub const FLAG_KEY: u8 = 2;
pub const FLAG_CONFIG: u8 = 4;
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const DEFAULT_CAM_PORT: u16 = 5006;
pub const DEFAULT_HTTP_PORT: u16 = 5007;
const MAX_HTTP_CLIENTS: usize = 4;

/// Solo se atiende a quien pide `127.0.0.1` o `localhost`: una web que apunte su dominio a esta PC
/// (DNS rebinding) manda su propio nombre en `Host`.
fn is_local_host(request: &str) -> bool {
    let host = request.lines().skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("host").then(|| value.trim())
    });
    host.is_some_and(|h| {
        let name = h.rsplit_once(':').map_or(h, |(name, _port)| name);
        name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
    })
}

#[cfg(windows)]
pub fn vcam_available() -> (bool, String) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY_CLASSES_ROOT, KEY_READ,
    };

    let subkey: Vec<u16> = OsStr::new("CLSID\\{A3FCE0F5-3493-419F-958A-ABA1250EC20B}")
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut hkey = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
    if rc == 0 {
        unsafe {
            RegCloseKey(hkey);
        }
        (true, "Disponible".to_string())
    } else {
        (
            false,
            "OBS Virtual Camera no está instalada (instalá OBS Studio)".to_string(),
        )
    }
}

#[cfg(not(windows))]
pub fn vcam_available() -> (bool, String) {
    (false, "Solo disponible en Windows".to_string())
}

// ---------------------------------------------------------------------------
// Escritor nativo de cola en memoria compartida de OBS Virtual Camera
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod obs_vcam {
    use std::ffi::OsStr;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
        FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
    };

    const SHARED_QUEUE_STATE_STARTING: u32 = 1;
    const SHARED_QUEUE_STATE_READY: u32 = 2;
    const SHARED_QUEUE_STATE_STOPPING: u32 = 3;
    const FRAME_HEADER_SIZE: usize = 32;

    #[repr(C)]
    struct QueueHeader {
        write_idx: u32,
        read_idx: u32,
        state: u32,
        offsets: [u32; 3],
        queue_type: u32,
        cx: u32,
        cy: u32,
        interval: u64,
        reserved: [u32; 8],
    }

    pub struct ObsVirtualCam {
        handle: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        cx: u32,
        cy: u32,
        ts_ptrs: [*mut u64; 3],
        frame_ptrs: [*mut u8; 3],
        nv12_buf: Vec<u8>,
    }

    unsafe impl Send for ObsVirtualCam {}

    fn align32(v: usize) -> usize {
        (v + 31) & !31
    }

    impl ObsVirtualCam {
        pub fn create(cx: u32, cy: u32, fps: u32) -> Result<Self, String> {
            let name: Vec<u16> = OsStr::new("OBSVirtualCamVideo")
                .encode_wide()
                .chain(Some(0))
                .collect();

            unsafe {
                let existing = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
                if !existing.is_null() {
                    CloseHandle(existing);
                    return Err(
                        "La cámara virtual de OBS ya está en uso (cerrala en OBS antes)"
                            .to_string(),
                    );
                }

                let frame_size = (cx as usize) * (cy as usize) * 3 / 2;
                let mut offset_frame = [0u32; 3];
                let mut size = align32(size_of::<QueueHeader>());
                for slot in &mut offset_frame {
                    *slot = size as u32;
                    size = align32(size + frame_size + FRAME_HEADER_SIZE);
                }

                let handle = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    null(),
                    PAGE_READWRITE,
                    0,
                    size as u32,
                    name.as_ptr(),
                );
                if handle.is_null() {
                    return Err("No se pudo crear la memoria compartida de OBS Virtual Camera".to_string());
                }

                let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, 0);
                if view.Value.is_null() {
                    CloseHandle(handle);
                    return Err("No se pudo mapear la memoria compartida de OBS Virtual Camera".to_string());
                }

                let header_ptr = view.Value as *mut QueueHeader;
                std::ptr::write_bytes(header_ptr, 0, 1);
                (*header_ptr).state = SHARED_QUEUE_STATE_STARTING;
                (*header_ptr).offsets = offset_frame;
                (*header_ptr).cx = cx;
                (*header_ptr).cy = cy;
                (*header_ptr).interval = 10_000_000u64 / (fps.max(1) as u64);

                let base = view.Value as *mut u8;
                let ts_ptrs = [
                    base.add(offset_frame[0] as usize) as *mut u64,
                    base.add(offset_frame[1] as usize) as *mut u64,
                    base.add(offset_frame[2] as usize) as *mut u64,
                ];
                let frame_ptrs = [
                    base.add(offset_frame[0] as usize + FRAME_HEADER_SIZE),
                    base.add(offset_frame[1] as usize + FRAME_HEADER_SIZE),
                    base.add(offset_frame[2] as usize + FRAME_HEADER_SIZE),
                ];

                Ok(Self {
                    handle,
                    view,
                    cx,
                    cy,
                    ts_ptrs,
                    frame_ptrs,
                    nv12_buf: vec![0u8; frame_size],
                })
            }
        }

        pub fn send_rgb(&mut self, rgb: &[u8], timestamp_100ns: u64) {
            let w = self.cx as usize;
            let h = self.cy as usize;
            if rgb.len() < w * h * 3 {
                return;
            }
            rgb24_to_nv12(rgb, w, h, &mut self.nv12_buf);
            let y_size = w * h;
            let uv_size = y_size / 2;

            unsafe {
                let qh = self.view.Value as *mut QueueHeader;
                let inc = std::ptr::read_volatile(&(*qh).write_idx).wrapping_add(1);
                std::ptr::write_volatile(&mut (*qh).write_idx, inc);
                let idx = (inc as usize) % 3;

                std::ptr::write_volatile(self.ts_ptrs[idx], timestamp_100ns);
                std::ptr::copy_nonoverlapping(self.nv12_buf.as_ptr(), self.frame_ptrs[idx], y_size);
                std::ptr::copy_nonoverlapping(
                    self.nv12_buf.as_ptr().add(y_size),
                    self.frame_ptrs[idx].add(y_size),
                    uv_size,
                );

                std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
                std::ptr::write_volatile(&mut (*qh).read_idx, inc);
                std::ptr::write_volatile(&mut (*qh).state, SHARED_QUEUE_STATE_READY);
            }
        }
    }

    impl Drop for ObsVirtualCam {
        fn drop(&mut self) {
            unsafe {
                if !self.view.Value.is_null() {
                    let qh = self.view.Value as *mut QueueHeader;
                    std::ptr::write_volatile(&mut (*qh).state, SHARED_QUEUE_STATE_STOPPING);
                    UnmapViewOfFile(self.view);
                }
                if !self.handle.is_null() {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    fn rgb24_to_nv12(rgb: &[u8], w: usize, h: usize, nv12: &mut [u8]) {
        let y_plane_len = w * h;
        let (y_plane, uv_plane) = nv12.split_at_mut(y_plane_len);

        // Plano Y (luma BT.601 full-swing clamped)
        for (i, px) in rgb.chunks_exact(3).take(y_plane_len).enumerate() {
            let r = px[0] as i32;
            let g = px[1] as i32;
            let b = px[2] as i32;
            let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
            y_plane[i] = y.clamp(16, 235) as u8;
        }

        // Plano UV submuestreado 2x2
        let mut uv_idx = 0usize;
        for row in (0..h).step_by(2) {
            let r0 = row * w * 3;
            let r1 = (row + 1).min(h - 1) * w * 3;
            for col in (0..w).step_by(2) {
                let c0 = col * 3;
                let c1 = (col + 1).min(w - 1) * 3;
                let p00 = &rgb[r0 + c0..r0 + c0 + 3];
                let p01 = &rgb[r0 + c1..r0 + c1 + 3];
                let p10 = &rgb[r1 + c0..r1 + c0 + 3];
                let p11 = &rgb[r1 + c1..r1 + c1 + 3];

                let r = (p00[0] as i32 + p01[0] as i32 + p10[0] as i32 + p11[0] as i32) >> 2;
                let g = (p00[1] as i32 + p01[1] as i32 + p10[1] as i32 + p11[1] as i32) >> 2;
                let b = (p00[2] as i32 + p01[2] as i32 + p10[2] as i32 + p11[2] as i32) >> 2;

                let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                uv_plane[uv_idx] = u.clamp(16, 240) as u8;
                uv_plane[uv_idx + 1] = v.clamp(16, 240) as u8;
                uv_idx += 2;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Frame buffer y transformaciones RGB
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub rgb: Arc<Vec<u8>>,
}

#[derive(Default)]
pub struct YuvFrame {
    pub width: usize,
    pub height: usize,
    pub y_stride: usize,
    pub uv_stride: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub rotation: i32,
}

enum RawSlotItem {
    Jpeg { bytes: Vec<u8>, rotation: i32 },
    Yuv(YuvFrame),
}

struct LatestSlot {
    mu: Mutex<Option<RawSlotItem>>,
    recycle: Mutex<Option<YuvFrame>>,
    cv: Condvar,
}

impl LatestSlot {
    fn new() -> Self {
        Self {
            mu: Mutex::new(None),
            recycle: Mutex::new(None),
            cv: Condvar::new(),
        }
    }

    fn take_reusable_yuv(&self) -> YuvFrame {
        self.recycle
            .lock()
            .ok()
            .and_then(|mut r| r.take())
            .unwrap_or_default()
    }

    fn recycle_yuv(&self, yf: YuvFrame) {
        if let Ok(mut r) = self.recycle.lock() {
            *r = Some(yf);
        }
    }

    fn put(&self, item: RawSlotItem) {
        let displaced = if let Ok(mut g) = self.mu.lock() {
            let prev = g.replace(item);
            self.cv.notify_one();
            prev
        } else {
            None
        };
        if let Some(RawSlotItem::Yuv(old)) = displaced {
            self.recycle_yuv(old);
        }
    }

    fn take(&self, timeout: Duration) -> Option<RawSlotItem> {
        let g = self.mu.lock().ok()?;
        let (mut g, _) = self
            .cv
            .wait_timeout_while(g, timeout, |item| item.is_none())
            .ok()?;
        g.take()
    }
}

/// Fuente bitmap mínima 5x7 para dibujar "SIN SENAL DEL TELEFONO" en el frame idle (cero dependencias de fuentes/Qt).
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        _ => [0; 7],
    }
}

fn make_idle_rgb(w: u32, h: u32) -> Vec<u8> {
    let w = w as usize;
    let h = h as usize;
    let mut buf = vec![0u8; w * h * 3];
    for px in buf.chunks_exact_mut(3) {
        px[0] = 0x14;
        px[1] = 0x13;
        px[2] = 0x0F;
    }
    let text = "SIN SENAL DEL TELEFONO";
    let scale = (h / 180).max(2);
    let _char_w = 5 * scale;
    let char_h = 7 * scale;
    let step = 6 * scale;
    let total_w = text.len() * step - scale;
    let start_x = w.saturating_sub(total_w) / 2;
    let start_y = h.saturating_sub(char_h) / 2;
    for (ci, ch) in text.chars().enumerate() {
        let rows = glyph_5x7(ch);
        let cx = start_x + ci * step;
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits >> (4 - rx)) & 1 == 1 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let px = cx + rx * scale + dx;
                            let py = start_y + ry * scale + dy;
                            if px < w && py < h {
                                let off = (py * w + px) * 3;
                                buf[off] = 0x8F;
                                buf[off + 1] = 0x87;
                                buf[off + 2] = 0x79;
                            }
                        }
                    }
                }
            }
        }
    }
    buf
}

fn build_bc_lut(brightness: i32, contrast: i32) -> [u8; 256] {
    let b = brightness as f32 * 2.0; // -100..+100
    let c = (100.0 + contrast as f32) / 100.0; // 0.5..1.5
    let mut lut = [0u8; 256];
    for (i, out) in lut.iter_mut().enumerate() {
        let v = ((i as f32 - 128.0) * c + 128.0 + b).round().clamp(0.0, 255.0);
        *out = v as u8;
    }
    lut
}

fn apply_color_adjust(
    canvas: &mut [u8],
    brightness: i32,
    contrast: i32,
    saturation: i32,
    temp: i32,
) {
    if brightness == 0 && contrast == 0 && saturation == 0 && temp == 0 {
        return;
    }
    let has_bc = brightness != 0 || contrast != 0;
    let lut = if has_bc {
        build_bc_lut(brightness, contrast)
    } else {
        [0u8; 256]
    };
    let sat_fp = ((100 + saturation * 2).clamp(0, 200) * 256) / 100; // 256 = 1.0x
    let r_shift = (temp * 3) / 4; // -37..+37
    let b_shift = -r_shift;
    for px in canvas.chunks_exact_mut(3) {
        let mut r = if has_bc { lut[px[0] as usize] } else { px[0] } as i32;
        let mut g = if has_bc { lut[px[1] as usize] } else { px[1] } as i32;
        let mut b = if has_bc { lut[px[2] as usize] } else { px[2] } as i32;
        if temp != 0 {
            r = (r + r_shift).clamp(0, 255);
            b = (b + b_shift).clamp(0, 255);
        }
        if saturation != 0 {
            let luma = (77 * r + 150 * g + 29 * b) >> 8;
            r = (luma + (((r - luma) * sat_fp) >> 8)).clamp(0, 255);
            g = (luma + (((g - luma) * sat_fp) >> 8)).clamp(0, 255);
            b = (luma + (((b - luma) * sat_fp) >> 8)).clamp(0, 255);
        }
        px[0] = r as u8;
        px[1] = g as u8;
        px[2] = b as u8;
    }
}

/// Nitidez ligera (unsharp horizontal 3-tap) sin asignaciones extra por cuadro.
fn apply_sharpness(canvas: &mut [u8], ow: usize, oh: usize, amount: i32) {
    if amount <= 0 || ow < 3 || oh < 1 || canvas.len() < ow * oh * 3 {
        return;
    }
    let k = (amount.clamp(0, 100) * 128) / 100; // 0..128 (0.0..0.5 en punto fijo >> 8)
    let row_stride = ow * 3;
    for y in 0..oh {
        let row = &mut canvas[y * row_stride..(y + 1) * row_stride];
        let mut prev_r = row[0] as i32;
        let mut prev_g = row[1] as i32;
        let mut prev_b = row[2] as i32;
        for x in 1..ow - 1 {
            let i = x * 3;
            let cr = row[i] as i32;
            let cg = row[i + 1] as i32;
            let cb = row[i + 2] as i32;
            let nr = row[i + 3] as i32;
            let ng = row[i + 4] as i32;
            let nb = row[i + 5] as i32;
            let avg_r = (prev_r + nr) >> 1;
            let avg_g = (prev_g + ng) >> 1;
            let avg_b = (prev_b + nb) >> 1;
            row[i] = (cr + (((cr - avg_r) * k) >> 7)).clamp(0, 255) as u8;
            row[i + 1] = (cg + (((cg - avg_g) * k) >> 7)).clamp(0, 255) as u8;
            row[i + 2] = (cb + (((cb - avg_b) * k) >> 7)).clamp(0, 255) as u8;
            prev_r = cr;
            prev_g = cg;
            prev_b = cb;
        }
    }
}

fn crop_window(
    sw: usize,
    sh: usize,
    zoom_pct: f32,
    pan_x: f32,
    pan_y: f32,
) -> (usize, usize, usize, usize) {
    let z = zoom_pct.clamp(100.0, 300.0);
    if z <= 100.5 || sw < 4 || sh < 4 {
        return (0, 0, sw, sh);
    }
    let cw = (((sw as f32) * 100.0 / z).round() as usize).clamp(2, sw);
    let ch = (((sh as f32) * 100.0 / z).round() as usize).clamp(2, sh);
    let max_x = sw - cw;
    let max_y = sh - ch;
    let fx = ((pan_x.clamp(-100.0, 100.0) + 100.0) * 0.5) / 100.0;
    let fy = ((pan_y.clamp(-100.0, 100.0) + 100.0) * 0.5) / 100.0;
    let cx = ((max_x as f32 * fx).round() as usize).min(max_x);
    let cy = ((max_y as f32 * fy).round() as usize).min(max_y);
    (cx, cy, cw, ch)
}

fn fit_dims(sw: usize, sh: usize, angle_deg: i32, ow: usize, oh: usize) -> (i32, usize, usize) {
    // La rotación llega del teléfono y de la configuración: se lleva a un cuarto de vuelta
    let angle = angle_deg.rem_euclid(360) / 90 * 90;
    let turned = angle == 90 || angle == 270;
    let (dw, dh) = if turned { (sh, sw) } else { (sw, sh) };
    let scale = (ow as f32 / dw as f32).min(oh as f32 / dh as f32);
    let tw = (((dw as f32 * scale) as usize) / 2 * 2).max(2).min(ow);
    let th = (((dh as f32 * scale) as usize) / 2 * 2).max(2).min(oh);
    (angle, tw, th)
}

#[allow(clippy::too_many_arguments)] // ruta caliente: parámetros sueltos, sin armar estructuras
fn transform_to_canvas_into(
    src_rgb: &[u8],
    sw: usize,
    sh: usize,
    angle_deg: i32,
    mirror: bool,
    zoom_pct: f32,
    pan_x: f32,
    pan_y: f32,
    ow: usize,
    oh: usize,
    canvas: &mut Vec<u8>,
) {
    let out_len = ow * oh * 3;
    canvas.resize(out_len, 0);
    if sw == 0 || sh == 0 || ow == 0 || oh == 0 {
        canvas.fill(0);
        return;
    }

    let (cx0, cy0, cw, ch) = crop_window(sw, sh, zoom_pct, pan_x, pan_y);
    let (angle, tw, th) = fit_dims(cw, ch, angle_deg, ow, oh);
    if angle == 0 && !mirror && zoom_pct <= 100.5 && sw == ow && sh == oh && src_rgb.len() >= out_len {
        canvas.copy_from_slice(&src_rgb[..out_len]);
        return;
    }

    if tw < ow || th < oh {
        canvas.fill(0);
    }
    let x0 = (ow - tw) / 2;
    let y0 = (oh - th) / 2;

    match angle {
        0 | 180 => {
            let sx_table: Vec<usize> = (0..tw)
                .map(|dx| {
                    let ux = if mirror { tw - 1 - dx } else { dx };
                    let rx = ((ux * cw) / tw).min(cw - 1);
                    cx0 + if angle == 180 { cw - 1 - rx } else { rx }
                })
                .collect();
            let sy_table: Vec<usize> = (0..th)
                .map(|dy| {
                    let ry = ((dy * ch) / th).min(ch - 1);
                    cy0 + if angle == 180 { ch - 1 - ry } else { ry }
                })
                .collect();

            for (dy, &sy) in sy_table.iter().enumerate() {
                let dst_row_off = ((y0 + dy) * ow + x0) * 3;
                let dst_row = &mut canvas[dst_row_off..dst_row_off + tw * 3];
                let src_row_off = sy * sw * 3;
                for (px, &sx) in dst_row.chunks_exact_mut(3).zip(sx_table.iter()) {
                    let s_off = src_row_off + sx * 3;
                    px.copy_from_slice(&src_rgb[s_off..s_off + 3]);
                }
            }
        }
        90 | 270 => {
            let sy_of_dx: Vec<usize> = (0..tw)
                .map(|dx| {
                    let ux = if mirror { tw - 1 - dx } else { dx };
                    let ry = ((ux * ch) / tw).min(ch - 1);
                    cy0 + if angle == 90 { ch - 1 - ry } else { ry }
                })
                .collect();
            let sx_of_dy: Vec<usize> = (0..th)
                .map(|dy| {
                    let rx = ((dy * cw) / th).min(cw - 1);
                    cx0 + if angle == 270 { cw - 1 - rx } else { rx }
                })
                .collect();

            for (dy, &sx) in sx_of_dy.iter().enumerate() {
                let dst_row_off = ((y0 + dy) * ow + x0) * 3;
                let dst_row = &mut canvas[dst_row_off..dst_row_off + tw * 3];
                for (px, &sy) in dst_row.chunks_exact_mut(3).zip(sy_of_dx.iter()) {
                    let s_off = (sy * sw + sx) * 3;
                    px.copy_from_slice(&src_rgb[s_off..s_off + 3]);
                }
            }
        }
        _ => unreachable!(),
    }
}

#[allow(clippy::too_many_arguments)]
fn yuv420_to_canvas_into(
    yf: &YuvFrame,
    angle_deg: i32,
    mirror: bool,
    zoom_pct: f32,
    pan_x: f32,
    pan_y: f32,
    ow: usize,
    oh: usize,
    canvas: &mut Vec<u8>,
) {
    let sw = yf.width;
    let sh = yf.height;
    let out_len = ow * oh * 3;
    canvas.resize(out_len, 0);
    if sw == 0 || sh == 0 || ow == 0 || oh == 0 {
        canvas.fill(0);
        return;
    }

    let (cx0, cy0, cw, ch) = crop_window(sw, sh, zoom_pct, pan_x, pan_y);
    let (angle, tw, th) = fit_dims(cw, ch, angle_deg, ow, oh);
    if tw < ow || th < oh {
        canvas.fill(0);
    }
    let x0 = (ow - tw) / 2;
    let y0 = (oh - th) / 2;

    let ys = yf.y_stride;
    let uvs = yf.uv_stride;
    let y_plane = &yf.y;
    let u_plane = &yf.u;
    let v_plane = &yf.v;
    let max_uv_y = (sh / 2).saturating_sub(1);

    match angle {
        0 | 180 => {
            let sx_table: Vec<usize> = (0..tw)
                .map(|dx| {
                    let ux = if mirror { tw - 1 - dx } else { dx };
                    let rx = ((ux * cw) / tw).min(cw - 1);
                    cx0 + if angle == 180 { cw - 1 - rx } else { rx }
                })
                .collect();
            let sy_table: Vec<usize> = (0..th)
                .map(|dy| {
                    let ry = ((dy * ch) / th).min(ch - 1);
                    cy0 + if angle == 180 { ch - 1 - ry } else { ry }
                })
                .collect();

            for (dy, &sy) in sy_table.iter().enumerate() {
                let dst_row_off = ((y0 + dy) * ow + x0) * 3;
                let dst_row = &mut canvas[dst_row_off..dst_row_off + tw * 3];
                let y_row = &y_plane[sy * ys..];
                let uv_row_off = (sy >> 1).min(max_uv_y) * uvs;
                let u_row = &u_plane[uv_row_off..];
                let v_row = &v_plane[uv_row_off..];
                for (px, &sx) in dst_row.chunks_exact_mut(3).zip(sx_table.iter()) {
                    let c = y_row[sx] as i32 - 16;
                    let uv_x = sx >> 1;
                    let d = u_row[uv_x] as i32 - 128;
                    let e = v_row[uv_x] as i32 - 128;
                    let c298 = 298 * c + 128;
                    px[0] = ((c298 + 409 * e) >> 8).clamp(0, 255) as u8;
                    px[1] = ((c298 - 100 * d - 208 * e) >> 8).clamp(0, 255) as u8;
                    px[2] = ((c298 + 516 * d) >> 8).clamp(0, 255) as u8;
                }
            }
        }
        90 | 270 => {
            let sy_of_dx: Vec<usize> = (0..tw)
                .map(|dx| {
                    let ux = if mirror { tw - 1 - dx } else { dx };
                    let ry = ((ux * ch) / tw).min(ch - 1);
                    cy0 + if angle == 90 { ch - 1 - ry } else { ry }
                })
                .collect();
            let sx_of_dy: Vec<usize> = (0..th)
                .map(|dy| {
                    let rx = ((dy * cw) / th).min(cw - 1);
                    cx0 + if angle == 270 { cw - 1 - rx } else { rx }
                })
                .collect();

            for (dy, &sx) in sx_of_dy.iter().enumerate() {
                let dst_row_off = ((y0 + dy) * ow + x0) * 3;
                let dst_row = &mut canvas[dst_row_off..dst_row_off + tw * 3];
                let uv_x = sx >> 1;
                for (px, &sy) in dst_row.chunks_exact_mut(3).zip(sy_of_dx.iter()) {
                    let c = y_plane[sy * ys + sx] as i32 - 16;
                    let uv_off = (sy >> 1).min(max_uv_y) * uvs + uv_x;
                    let d = u_plane[uv_off] as i32 - 128;
                    let e = v_plane[uv_off] as i32 - 128;
                    let c298 = 298 * c + 128;
                    px[0] = ((c298 + 409 * e) >> 8).clamp(0, 255) as u8;
                    px[1] = ((c298 - 100 * d - 208 * e) >> 8).clamp(0, 255) as u8;
                    px[2] = ((c298 + 516 * d) >> 8).clamp(0, 255) as u8;
                }
            }
        }
        _ => unreachable!(),
    }
}

/// Por qué terminó una sesión de cámara.
enum SessionEnd {
    Lost(String),
    /// La PC no puede con el códec: el teléfono tiene que mandar otro.
    Codec(String),
}

impl From<String> for SessionEnd {
    fn from(err: String) -> Self {
        SessionEnd::Lost(err)
    }
}

fn open_decoder(codec: MfCodec) -> Result<MfVideoDecoder, SessionEnd> {
    MfVideoDecoder::new(codec).map_err(|e| {
        SessionEnd::Codec(match codec {
            MfCodec::H264 => format!(
                "falta el decodificador H.264 de Windows ({e}). En Windows N instalá el «Media Feature Pack»; \
                 mientras tanto el teléfono manda JPEG"
            ),
            MfCodec::Hevc => format!(
                "Windows no puede abrir H.265 ({e}). Instalá «Extensiones de video HEVC» de Microsoft Store; \
                 mientras tanto el teléfono manda H.264"
            ),
        })
    })
}

/// Le avisa al teléfono y espera a que cierre: cerrar con datos sin leer borraría el aviso en camino.
fn reject_codec(conn: &SecureSocket) {
    let deadline = Instant::now() + Duration::from_secs(2);
    let _ = conn.set_read_timeout(Some(Duration::from_millis(500)));
    if conn.send_all(&[REJECT_CODEC]).is_err() {
        return;
    }
    let mut trash = [0u8; 16 * 1024];
    while Instant::now() < deadline && conn.recv(&mut trash).is_ok_and(|n| n > 0) {}
}

struct Inner {
    emit: Emit,
    rotation: AtomicU32, // 0, 90, 180, 270
    mirror: AtomicBool,
    zoom_pct: AtomicU32,
    pan_x: AtomicI32,
    pan_y: AtomicI32,
    ptz_smooth: Mutex<(f32, f32, f32)>, // (zoom, pan_x, pan_y) interpolados
    brightness: AtomicI32,
    contrast: AtomicI32,
    saturation: AtomicI32,
    temp: AtomicI32,
    sharpness: AtomicI32,
    paused: AtomicBool,
    frozen: AtomicBool,
    idle_image_path: Mutex<String>,
    out_size: Mutex<(u32, u32)>,
    out_fps: AtomicU32,
    state: Mutex<String>,
    source_size: Mutex<(u32, u32)>,
    fps_bits: AtomicU32,
    mbps_bits: AtomicU32,
    codec_name: Mutex<String>,
    frame_id: AtomicU64,
    latest: Mutex<Option<VideoFrame>>,
    canvas_pool: Mutex<Vec<u8>>,
    idle_rgb: Mutex<Arc<Vec<u8>>>,
    stop: AtomicBool,
    session_lock: Mutex<()>,
    current_session: Mutex<Option<Arc<SecureSocket>>>,
    times: Mutex<Vec<Instant>>,
    bytes_rx: AtomicU64,
    bytes_t0: Mutex<Instant>,
    vcam_running: AtomicBool,
}

impl Inner {
    fn log(&self, level: &str, text: impl Into<String>) {
        (self.emit)(EngineEvent::Log {
            level: level.to_string(),
            text: text.into(),
        });
    }

    fn set_state(&self, state: &str, detail: &str) {
        *self.state.lock().unwrap() = state.to_string();
        (self.emit)(EngineEvent::CamState {
            state: state.to_string(),
            detail: detail.to_string(),
        });
    }

    fn clear_frame(&self) {
        *self.latest.lock().unwrap() = None;
        self.frame_id.fetch_add(1, Ordering::SeqCst);
        self.fps_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.mbps_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        *self.source_size.lock().unwrap() = (0, 0);
    }

    fn take_canvas(&self) -> Vec<u8> {
        std::mem::take(&mut *self.canvas_pool.lock().unwrap())
    }

    fn publish_canvas(&self, ow: u32, oh: u32, canvas: Vec<u8>) {
        self.frame_id.fetch_add(1, Ordering::SeqCst);
        let prev = self.latest.lock().unwrap().replace(VideoFrame {
            width: ow,
            height: oh,
            rgb: Arc::new(canvas),
        });
        if let Some(old_frame) = prev {
            if let Ok(mut recycled) = Arc::try_unwrap(old_frame.rgb) {
                recycled.clear();
                *self.canvas_pool.lock().unwrap() = recycled;
            }
        }

        let now = Instant::now();
        {
            let mut times = self.times.lock().unwrap();
            times.retain(|t| now.duration_since(*t) < Duration::from_secs(1));
            times.push(now);
            self.fps_bits
                .store((times.len() as f32).to_bits(), Ordering::Relaxed);
        }
        {
            let mut t0 = self.bytes_t0.lock().unwrap();
            let elapsed = now.duration_since(*t0).as_secs_f32();
            if elapsed >= 1.0 {
                let b = self.bytes_rx.swap(0, Ordering::Relaxed);
                let mbps = (b as f32) * 8.0 / 1_000_000.0 / elapsed;
                self.mbps_bits.store(mbps.to_bits(), Ordering::Relaxed);
                *t0 = now;
            }
        }
    }

    fn step_ptz(&self) -> (f32, f32, f32) {
        let tz = self.zoom_pct.load(Ordering::Relaxed) as f32;
        let tx = self.pan_x.load(Ordering::Relaxed) as f32;
        let ty = self.pan_y.load(Ordering::Relaxed) as f32;
        let mut cur = self.ptz_smooth.lock().unwrap();
        let lerp = |a: f32, b: f32| {
            if (b - a).abs() < 0.35 {
                b
            } else {
                a + (b - a) * 0.28
            }
        };
        cur.0 = lerp(cur.0, tz);
        cur.1 = lerp(cur.1, tx);
        cur.2 = lerp(cur.2, ty);
        *cur
    }

    fn render_rgb(&self, src_rgb: &[u8], sw: usize, sh: usize, frame_rot: i32) {
        *self.source_size.lock().unwrap() = (sw as u32, sh as u32);
        if self.frozen.load(Ordering::Relaxed) || self.paused.load(Ordering::Relaxed) {
            return;
        }
        let (ow, oh) = *self.out_size.lock().unwrap();
        let eng_rot = self.rotation.load(Ordering::Relaxed) as i32;
        let mirror = self.mirror.load(Ordering::Relaxed);
        let (zoom_pct, pan_x, pan_y) = self.step_ptz();
        let mut canvas = self.take_canvas();
        transform_to_canvas_into(
            src_rgb,
            sw,
            sh,
            frame_rot + eng_rot,
            mirror,
            zoom_pct,
            pan_x,
            pan_y,
            ow as usize,
            oh as usize,
            &mut canvas,
        );
        apply_color_adjust(
            &mut canvas,
            self.brightness.load(Ordering::Relaxed),
            self.contrast.load(Ordering::Relaxed),
            self.saturation.load(Ordering::Relaxed),
            self.temp.load(Ordering::Relaxed),
        );
        apply_sharpness(
            &mut canvas,
            ow as usize,
            oh as usize,
            self.sharpness.load(Ordering::Relaxed),
        );
        self.publish_canvas(ow, oh, canvas);
    }

    fn render_yuv(&self, yf: &YuvFrame) {
        *self.source_size.lock().unwrap() = (yf.width as u32, yf.height as u32);
        if self.frozen.load(Ordering::Relaxed) || self.paused.load(Ordering::Relaxed) {
            return;
        }
        let (ow, oh) = *self.out_size.lock().unwrap();
        let eng_rot = self.rotation.load(Ordering::Relaxed) as i32;
        let mirror = self.mirror.load(Ordering::Relaxed);
        let (zoom_pct, pan_x, pan_y) = self.step_ptz();
        let mut canvas = self.take_canvas();
        yuv420_to_canvas_into(
            yf,
            yf.rotation + eng_rot,
            mirror,
            zoom_pct,
            pan_x,
            pan_y,
            ow as usize,
            oh as usize,
            &mut canvas,
        );
        apply_color_adjust(
            &mut canvas,
            self.brightness.load(Ordering::Relaxed),
            self.contrast.load(Ordering::Relaxed),
            self.saturation.load(Ordering::Relaxed),
            self.temp.load(Ordering::Relaxed),
        );
        apply_sharpness(
            &mut canvas,
            ow as usize,
            oh as usize,
            self.sharpness.load(Ordering::Relaxed),
        );
        self.publish_canvas(ow, oh, canvas);
    }
}

pub struct VideoEngine {
    inner: Arc<Inner>,
    tcp_server: Mutex<Option<TcpChannelServer>>,
    vcam_stop: Arc<AtomicBool>,
    vcam_thread: Mutex<Option<JoinHandle<()>>>,
    http_stop: Arc<AtomicBool>,
    http_thread: Mutex<Option<JoinHandle<()>>>,
}

impl VideoEngine {
    pub fn new(emit: Emit) -> Self {
        let idle = make_idle_rgb(1280, 720);
        Self {
            inner: Arc::new(Inner {
                emit,
                rotation: AtomicU32::new(0),
                mirror: AtomicBool::new(false),
                zoom_pct: AtomicU32::new(100),
                pan_x: AtomicI32::new(0),
                pan_y: AtomicI32::new(0),
                ptz_smooth: Mutex::new((100.0, 0.0, 0.0)),
                brightness: AtomicI32::new(0),
                contrast: AtomicI32::new(0),
                saturation: AtomicI32::new(0),
                temp: AtomicI32::new(0),
                sharpness: AtomicI32::new(0),
                paused: AtomicBool::new(false),
                frozen: AtomicBool::new(false),
                idle_image_path: Mutex::new(String::new()),
                out_size: Mutex::new((1280, 720)),
                out_fps: AtomicU32::new(30),
                state: Mutex::new("stopped".to_string()),
                source_size: Mutex::new((0, 0)),
                fps_bits: AtomicU32::new(0.0f32.to_bits()),
                mbps_bits: AtomicU32::new(0.0f32.to_bits()),
                codec_name: Mutex::new(String::new()),
                frame_id: AtomicU64::new(0),
                latest: Mutex::new(None),
                canvas_pool: Mutex::new(Vec::new()),
                idle_rgb: Mutex::new(Arc::new(idle)),
                stop: AtomicBool::new(false),
                session_lock: Mutex::new(()),
                current_session: Mutex::new(None),
                times: Mutex::new(Vec::new()),
                bytes_rx: AtomicU64::new(0),
                bytes_t0: Mutex::new(Instant::now()),
                vcam_running: AtomicBool::new(false),
            }),
            tcp_server: Mutex::new(None),
            vcam_stop: Arc::new(AtomicBool::new(false)),
            vcam_thread: Mutex::new(None),
            http_stop: Arc::new(AtomicBool::new(false)),
            http_thread: Mutex::new(None),
        }
    }

    pub fn set_rotation(&self, deg: i32) {
        let norm = deg.rem_euclid(360) as u32;
        self.inner.rotation.store(norm, Ordering::Relaxed);
    }

    pub fn set_mirror(&self, mirror: bool) {
        self.inner.mirror.store(mirror, Ordering::Relaxed);
    }

    pub fn set_zoom_pct(&self, pct: i32) {
        self.inner
            .zoom_pct
            .store(pct.clamp(100, 300) as u32, Ordering::Relaxed);
    }

    pub fn set_pan(&self, pan_x: i32, pan_y: i32) {
        self.inner
            .pan_x
            .store(pan_x.clamp(-100, 100), Ordering::Relaxed);
        self.inner
            .pan_y
            .store(pan_y.clamp(-100, 100), Ordering::Relaxed);
    }

    pub fn set_ptz(&self, zoom_pct: i32, pan_x: i32, pan_y: i32) {
        self.set_zoom_pct(zoom_pct);
        self.set_pan(pan_x, pan_y);
    }

    pub fn set_color_adjust(
        &self,
        brightness: i32,
        contrast: i32,
        saturation: i32,
        temp: i32,
        sharpness: i32,
    ) {
        self.inner
            .brightness
            .store(brightness.clamp(-50, 50), Ordering::Relaxed);
        self.inner
            .contrast
            .store(contrast.clamp(-50, 50), Ordering::Relaxed);
        self.inner
            .saturation
            .store(saturation.clamp(-50, 50), Ordering::Relaxed);
        self.inner
            .temp
            .store(temp.clamp(-50, 50), Ordering::Relaxed);
        self.inner
            .sharpness
            .store(sharpness.clamp(0, 100), Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.inner.paused.store(paused, Ordering::Relaxed);
        self.inner.frame_id.fetch_add(1, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.inner.paused.load(Ordering::Relaxed)
    }

    pub fn set_frozen(&self, frozen: bool) {
        self.inner.frozen.store(frozen, Ordering::Relaxed);
    }

    pub fn is_frozen(&self) -> bool {
        self.inner.frozen.load(Ordering::Relaxed)
    }

    pub fn save_snapshot(&self) -> Result<std::path::PathBuf, String> {
        let frame = self
            .inner
            .latest
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "No hay señal de cámara para capturar".to_string())?;
        let base_dir = std::env::var_os("USERPROFILE")
            .map(|p| std::path::PathBuf::from(p).join("Pictures").join("MicRelay"))
            .unwrap_or_else(|| crate::settings::config_dir().join("snapshots"));
        std::fs::create_dir_all(&base_dir).map_err(|e| format!("No se pudo crear carpeta: {e}"))?;
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = base_dir.join(format!("MicRelay_{ts}.png"));
        image::save_buffer_with_format(
            &path,
            &frame.rgb,
            frame.width,
            frame.height,
            ColorType::Rgb8,
            ImageFormat::Png,
        )
        .map_err(|e| format!("Error al guardar PNG: {e}"))?;
        Ok(path)
    }

    pub fn set_idle_image(&self, path: &str) -> Result<(), String> {
        let trimmed = path.trim();
        *self.inner.idle_image_path.lock().unwrap() = trimmed.to_string();
        let (ow, oh) = *self.inner.out_size.lock().unwrap();
        if trimmed.is_empty() {
            *self.inner.idle_rgb.lock().unwrap() = Arc::new(make_idle_rgb(ow, oh));
            return Ok(());
        }
        let img = image::open(trimmed).map_err(|e| format!("No se pudo abrir la imagen: {e}"))?;
        let rgb = img.to_rgb8();
        let (sw, sh) = rgb.dimensions();
        let mut canvas = Vec::new();
        transform_to_canvas_into(
            rgb.as_raw(),
            sw as usize,
            sh as usize,
            0,
            false,
            100.0,
            0.0,
            0.0,
            ow as usize,
            oh as usize,
            &mut canvas,
        );
        *self.inner.idle_rgb.lock().unwrap() = Arc::new(canvas);
        Ok(())
    }

    pub fn set_out_height(&self, height: u32) {
        let h = if height >= 1080 { 1080 } else { 720 };
        let w = h * 16 / 9;
        *self.inner.out_size.lock().unwrap() = (w, h);
        let path = self.inner.idle_image_path.lock().unwrap().clone();
        if path.is_empty() || self.set_idle_image(&path).is_err() {
            *self.inner.idle_rgb.lock().unwrap() = Arc::new(make_idle_rgb(w, h));
        }
    }

    pub fn set_out_fps(&self, fps: u32) {
        self.inner.out_fps.store(fps.max(1), Ordering::Relaxed);
    }

    pub fn state(&self) -> String {
        self.inner.state.lock().unwrap().clone()
    }

    pub fn frame_id(&self) -> u64 {
        self.inner.frame_id.load(Ordering::SeqCst)
    }

    pub fn latest(&self) -> Option<VideoFrame> {
        if self.inner.paused.load(Ordering::Relaxed) {
            return None;
        }
        self.inner.latest.lock().unwrap().clone()
    }

    pub fn source_size(&self) -> (u32, u32) {
        *self.inner.source_size.lock().unwrap()
    }

    pub fn fps(&self) -> f32 {
        f32::from_bits(self.inner.fps_bits.load(Ordering::Relaxed))
    }

    pub fn mbps(&self) -> f32 {
        f32::from_bits(self.inner.mbps_bits.load(Ordering::Relaxed))
    }

    pub fn codec_name(&self) -> String {
        self.inner.codec_name.lock().unwrap().clone()
    }

    pub fn vcam_running(&self) -> bool {
        self.inner.vcam_running.load(Ordering::Relaxed)
    }

    pub fn start(&self, port: u16) -> io::Result<u16> {
        let mut guard = self.tcp_server.lock().unwrap();
        if let Some(srv) = guard.as_ref() {
            return Ok(srv.local_port);
        }
        self.inner.stop.store(false, Ordering::SeqCst);
        let inner_ok = self.inner.clone();
        let inner_fail = self.inner.clone();

        let srv = TcpChannelServer::bind_and_start(
            port,
            "cam",
            move |conn, addr| {
                Self::start_session(&inner_ok, conn, addr);
            },
            move |peer| {
                inner_fail.log("warn", format!("{peer}: {AUTH_FAIL}"));
            },
        )?;
        let actual_port = srv.local_port;
        *guard = Some(srv);
        drop(guard);

        self.inner.set_state("listening", &format!("puerto {actual_port}"));
        self.inner
            .log("ok", format!("Escuchando la cámara en el puerto {actual_port}"));
        Ok(actual_port)
    }

    pub fn stop(&self) {
        let srv = self.tcp_server.lock().unwrap().take();
        if srv.is_none() {
            return;
        }
        self.inner.stop.store(true, Ordering::SeqCst);
        self.drop_sessions();
        drop(srv);
        self.inner.clear_frame();
        self.inner.set_state("stopped", "");
        self.inner.log("idle", "Receptor de cámara detenido");
    }

    pub fn drop_sessions(&self) {
        let _g = self.inner.session_lock.lock().unwrap();
        if let Some(c) = self.inner.current_session.lock().unwrap().take() {
            c.shutdown();
        }
    }

    fn start_session(inner: &Arc<Inner>, conn: Arc<SecureSocket>, addr: SocketAddr) {
        let _g = inner.session_lock.lock().unwrap();
        if inner.stop.load(Ordering::SeqCst) {
            conn.shutdown();
            return;
        }
        if let Some(prev) = inner.current_session.lock().unwrap().take() {
            prev.shutdown();
        }
        *inner.current_session.lock().unwrap() = Some(conn.clone());

        let inner_c = inner.clone();
        let _ = thread::Builder::new()
            .name("cam-session".to_string())
            .spawn(move || Self::session_loop(inner_c, conn, addr));
    }

    fn session_loop(inner: Arc<Inner>, conn: Arc<SecureSocket>, addr: SocketAddr) {
        let peer = addr.ip().to_string();
        let mut connected = false;
        let slot = Arc::new(LatestSlot::new());
        let session_done = Arc::new(AtomicBool::new(false));
        let mut worker_handle: Option<JoinHandle<()>> = None;

        let res = (|| -> Result<(), SessionEnd> {
            let _ = conn.set_nodelay(true);
            let _ = conn.set_read_timeout(Some(DEAD_PEER_TIMEOUT));

            let mut magic = [0u8; 4];
            conn.read_exact(&mut magic).map_err(|e| e.to_string())?;
            let codec = if &magic == MAGIC_V1 {
                CODEC_JPEG
            } else if &magic == MAGIC_V2 {
                let mut c = [0u8; 1];
                conn.read_exact(&mut c).map_err(|e| e.to_string())?;
                c[0]
            } else {
                inner.log("warn", format!("{peer}: cabecera de cámara no válida, descartado"));
                return Ok(());
            };

            let cname = match codec {
                CODEC_JPEG => "JPEG",
                CODEC_H264 => "H.264",
                CODEC_HEVC => "H.265",
                _ => {
                    inner.log("warn", format!("{peer}: códec de video desconocido ({codec})"));
                    return Ok(());
                }
            };

            // Antes de anunciarla: si falta el decodificador no hay sesión que mostrar
            let decoder = match codec {
                CODEC_H264 => Some(open_decoder(MfCodec::H264)?),
                CODEC_HEVC => Some(open_decoder(MfCodec::Hevc)?),
                _ => None,
            };

            connected = true;
            *inner.codec_name.lock().unwrap() = cname.to_string();
            inner.set_state("connected", &peer);
            inner.log("ok", format!("{peer} conectado (cámara, {cname})"));

            let inner_w = inner.clone();
            let slot_w = slot.clone();
            let done_w = session_done.clone();
            worker_handle = thread::Builder::new()
                .name("cam-worker".to_string())
                .spawn(move || {
                    while !done_w.load(Ordering::Relaxed) && !inner_w.stop.load(Ordering::Relaxed) {
                        let Some(item) = slot_w.take(Duration::from_millis(200)) else {
                            continue;
                        };
                        match item {
                            RawSlotItem::Jpeg { bytes, rotation } => {
                                if let Ok(img) =
                                    image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg)
                                {
                                    let rgb = img.to_rgb8();
                                    let (w, h) = rgb.dimensions();
                                    inner_w.render_rgb(
                                        rgb.as_raw(),
                                        w as usize,
                                        h as usize,
                                        rotation,
                                    );
                                }
                            }
                            RawSlotItem::Yuv(yf) => {
                                inner_w.render_yuv(&yf);
                                slot_w.recycle_yuv(yf);
                            }
                        }
                    }
                })
                .ok();

            Self::read_loop(&inner, &conn, codec, decoder, &slot)
        })();

        session_done.store(true, Ordering::SeqCst);
        if let Some(wh) = worker_handle {
            let _ = wh.join();
        }
        match res {
            _ if inner.stop.load(Ordering::SeqCst) => {}
            Ok(()) => {}
            Err(SessionEnd::Lost(err)) => {
                inner.log("warn", format!("{peer} desconectado de la cámara ({err})"));
            }
            Err(SessionEnd::Codec(why)) => {
                inner.log("warn", format!("Cámara: {why}"));
                (inner.emit)(EngineEvent::CamCodecRejected { reason: why });
                reject_codec(&conn);
            }
        }
        conn.shutdown();
        let is_cur = {
            let mut cur = inner.current_session.lock().unwrap();
            if cur.as_ref().is_some_and(|c| Arc::ptr_eq(c, &conn)) {
                *cur = None;
                true
            } else {
                false
            }
        };
        if connected && is_cur && !inner.stop.load(Ordering::SeqCst) {
            inner.clear_frame();
            inner.set_state("listening", "");
        }
    }

    fn read_loop(
        inner: &Arc<Inner>,
        conn: &Arc<SecureSocket>,
        codec: u8,
        mut nal_dec: Option<MfVideoDecoder>,
        slot: &Arc<LatestSlot>,
    ) -> Result<(), SessionEnd> {
        // Solo los decodificadores de Windows: no se distribuye ningún códec de video propio
        let base = if codec == CODEC_HEVC { "H.265" } else { "H.264" };
        let mut on_gpu = nal_dec.as_ref().is_some_and(MfVideoDecoder::on_gpu);
        if nal_dec.is_some() {
            let how = if on_gpu { "GPU" } else { "procesador" };
            *inner.codec_name.lock().unwrap() = format!("{base} · {how}");
            inner.log("ok", format!("Decodificador {base} de Windows activo ({how})"));
        }
        let mut key_failures = 0u32;
        let mut config_nal: Vec<u8> = Vec::new();
        let mut h264_payload: Vec<u8> = Vec::new();
        let mut pkt_with_cfg: Vec<u8> = Vec::new();
        let mut have_key = false;
        let mut hdr = [0u8; 7];

        loop {
            if inner.stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            conn.read_exact(&mut hdr).map_err(|e| e.to_string())?;
            let length = u32::from_be_bytes(hdr[0..4].try_into().unwrap()) as usize;
            let rotation = u16::from_be_bytes(hdr[4..6].try_into().unwrap()) as i32;
            let flags = hdr[6];

            if length == 0 || length > MAX_FRAME_BYTES {
                return Err("paquete inválido".to_string().into());
            }

            if let Some(dec) = nal_dec.as_mut() {
                h264_payload.resize(length, 0);
                conn.read_exact(&mut h264_payload)
                    .map_err(|e| e.to_string())?;
                inner
                    .bytes_rx
                    .fetch_add((length + 7) as u64, Ordering::Relaxed);

                if (flags & FLAG_CONFIG) != 0 {
                    config_nal.clear();
                    config_nal.extend_from_slice(&h264_payload);
                    continue;
                }
                let pkt_slice: &[u8] = if (flags & FLAG_KEY) != 0 {
                    have_key = true;
                    if !config_nal.is_empty() {
                        pkt_with_cfg.clear();
                        pkt_with_cfg.extend_from_slice(&config_nal);
                        pkt_with_cfg.extend_from_slice(&h264_payload);
                        &pkt_with_cfg
                    } else {
                        &h264_payload
                    }
                } else {
                    if !have_key {
                        continue;
                    }
                    &h264_payload
                };

                let mut yf = slot.take_reusable_yuv();
                yf.rotation = rotation;
                match dec.decode(pkt_slice, &mut yf) {
                    Ok(true) => {
                        key_failures = 0;
                        slot.put(RawSlotItem::Yuv(yf));
                    }
                    Ok(false) => slot.recycle_yuv(yf),
                    Err(e) => {
                        slot.recycle_yuv(yf);
                        have_key = false;
                        key_failures += 1;
                        if key_failures >= MAX_KEY_FAILURES {
                            return Err(SessionEnd::Codec(format!("Windows no pudo decodificar {base} ({e})")));
                        }
                    }
                }
                if on_gpu && !dec.on_gpu() {
                    on_gpu = false;
                    *inner.codec_name.lock().unwrap() = format!("{base} · procesador");
                    inner.log("warn", "La placa de video dejó de decodificar: sigue el procesador");
                }
            } else {
                let mut payload = vec![0u8; length];
                conn.read_exact(&mut payload).map_err(|e| e.to_string())?;
                inner
                    .bytes_rx
                    .fetch_add((length + 7) as u64, Ordering::Relaxed);
                slot.put(RawSlotItem::Jpeg {
                    bytes: payload,
                    rotation,
                });
            }
        }
    }

    // --- Cámara virtual OBS ---
    pub fn set_vcam(&self, enabled: bool) {
        if enabled {
            // Un hilo que ya terminó (no pudo abrirla) no impide probar de nuevo
            if self.vcam_thread.lock().unwrap().as_ref().is_some_and(|h| !h.is_finished()) {
                return;
            }
            let (ok, reason) = vcam_available();
            if !ok {
                (self.inner.emit)(EngineEvent::Vcam {
                    running: false,
                    error: reason,
                });
                return;
            }
            self.vcam_stop.store(false, Ordering::SeqCst);
            let inner = self.inner.clone();
            let stop = self.vcam_stop.clone();
            let handle = thread::Builder::new()
                .name("obs-vcam".to_string())
                .spawn(move || Self::vcam_loop(inner, stop))
                .ok();
            *self.vcam_thread.lock().unwrap() = handle;
        } else {
            self.vcam_stop.store(true, Ordering::SeqCst);
            if let Some(h) = self.vcam_thread.lock().unwrap().take() {
                let _ = h.join();
            }
        }
    }

    #[cfg(windows)]
    fn vcam_loop(inner: Arc<Inner>, stop: Arc<AtomicBool>) {
        let (w, h) = *inner.out_size.lock().unwrap();
        let fps = inner.out_fps.load(Ordering::Relaxed);
        Self::vcam_run(&inner, &stop, (w, h), fps, obs_vcam::ObsVirtualCam::create(w, h, fps));
    }

    #[cfg(windows)]
    fn vcam_run(
        inner: &Inner,
        stop: &AtomicBool,
        (w, h): (u32, u32),
        fps: u32,
        cam: Result<obs_vcam::ObsVirtualCam, String>,
    ) {
        let error = match cam {
            Ok(mut cam) => {
                inner.vcam_running.store(true, Ordering::Relaxed);
                (inner.emit)(EngineEvent::Vcam {
                    running: true,
                    error: String::new(),
                });
                inner.log("ok", "Cámara virtual activa: OBS Virtual Camera");

                let frame_dur = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
                let start = Instant::now();
                let mut next_tick = Instant::now();

                while !stop.load(Ordering::Relaxed) {
                    let frame = if inner.paused.load(Ordering::Relaxed) {
                        None
                    } else {
                        inner.latest.lock().unwrap().clone()
                    };
                    let ts_100ns = (start.elapsed().as_nanos() / 100) as u64;
                    if let Some(f) = frame.filter(|f| f.width == w && f.height == h) {
                        cam.send_rgb(&f.rgb, ts_100ns);
                    } else {
                        let idle = inner.idle_rgb.lock().unwrap().clone();
                        if idle.len() == (w as usize) * (h as usize) * 3 {
                            cam.send_rgb(&idle, ts_100ns);
                        }
                    }
                    next_tick += frame_dur;
                    let now = Instant::now();
                    if next_tick > now {
                        thread::sleep(next_tick - now);
                    } else {
                        next_tick = now;
                    }
                }
                String::new()
            }
            Err(err) => {
                inner.log("error", format!("Cámara virtual: {err}"));
                err
            }
        };
        inner.vcam_running.store(false, Ordering::Relaxed);
        (inner.emit)(EngineEvent::Vcam { running: false, error });
    }

    #[cfg(not(windows))]
    fn vcam_loop(inner: Arc<Inner>, _stop: Arc<AtomicBool>) {
        (inner.emit)(EngineEvent::Vcam {
            running: false,
            error: "Solo disponible en Windows".to_string(),
        });
    }

    // --- Servidor HTTP MJPEG para OBS ---
    pub fn set_http(&self, enabled: bool, port: u16) {
        self.http_stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.http_thread.lock().unwrap().take() {
            let _ = h.join();
        }
        if !enabled {
            return;
        }
        self.http_stop.store(false, Ordering::SeqCst);
        let listener = match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => l,
            Err(exc) => {
                self.inner.log(
                    "error",
                    format!("Enlace para OBS: no se pudo usar el puerto {port} ({exc})"),
                );
                return;
            }
        };
        let _ = listener.set_nonblocking(true);
        self.inner
            .log("ok", format!("Enlace para OBS: http://127.0.0.1:{port}/"));

        let inner = self.inner.clone();
        let stop = self.http_stop.clone();
        let clients = Arc::new(AtomicUsize::new(0));
        let handle = thread::Builder::new()
            .name("obs-http".to_string())
            .spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            if clients.load(Ordering::SeqCst) >= MAX_HTTP_CLIENTS {
                                continue;
                            }
                            clients.fetch_add(1, Ordering::SeqCst);
                            let _ = stream.set_nonblocking(false);
                            // Un cliente que deja de leer no puede ocupar su lugar para siempre
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                            let in_c = inner.clone();
                            let st_c = stop.clone();
                            let done = clients.clone();
                            let spawned = thread::Builder::new()
                                .name("obs-http-client".to_string())
                                .spawn(move || {
                                    Self::handle_http(stream, in_c, st_c);
                                    done.fetch_sub(1, Ordering::SeqCst);
                                });
                            if spawned.is_err() {
                                clients.fetch_sub(1, Ordering::SeqCst);
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(25));
                        }
                        Err(_) => {
                            thread::sleep(Duration::from_millis(25));
                        }
                    }
                }
            })
            .ok();
        *self.http_thread.lock().unwrap() = handle;
    }

    fn handle_http(mut stream: TcpStream, inner: Arc<Inner>, stop: Arc<AtomicBool>) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut req_buf = [0u8; 2048];
        let Ok(n) = stream.read(&mut req_buf) else {
            return;
        };
        let req = std::str::from_utf8(&req_buf[..n]).unwrap_or("");
        if !is_local_host(req) {
            let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
        let path = req
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("/");

        if path.starts_with("/video") {
            let hdr = b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=frame\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
            if stream.write_all(hdr).is_err() {
                return;
            }
            let mut last_id = u64::MAX;
            while !stop.load(Ordering::SeqCst) {
                let cur_id = inner.frame_id.load(Ordering::SeqCst);
                let latest = if inner.paused.load(Ordering::Relaxed) {
                    None
                } else {
                    inner.latest.lock().unwrap().clone()
                };
                if cur_id == last_id && latest.is_some() {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
                last_id = cur_id;

                let (w, h, rgb_arc): (u32, u32, Arc<Vec<u8>>) = match latest {
                    Some(f) => (f.width, f.height, f.rgb),
                    None => {
                        let (ow, oh) = *inner.out_size.lock().unwrap();
                        (ow, oh, inner.idle_rgb.lock().unwrap().clone())
                    }
                };

                let mut jpeg = Vec::with_capacity(64 * 1024);
                let mut enc = JpegEncoder::new_with_quality(&mut jpeg, 82);
                if enc.encode(&rgb_arc, w, h, ColorType::Rgb8.into()).is_err() {
                    break;
                }
                let part_hdr = format!(
                    "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                    jpeg.len()
                );
                if stream.write_all(part_hdr.as_bytes()).is_err()
                    || stream.write_all(&jpeg).is_err()
                    || stream.write_all(b"\r\n").is_err()
                {
                    break;
                }
                let fps = inner.out_fps.load(Ordering::Relaxed).max(1);
                thread::sleep(Duration::from_millis(1000 / fps as u64));
            }
        } else {
            let page = b"<!doctype html><meta charset=utf-8><style>html,body{margin:0;height:100%;background:#000}img{width:100%;height:100%;object-fit:contain}</style><img src=/video>";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                page.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.write_all(page);
        }
    }
}

impl Drop for VideoEngine {
    fn drop(&mut self) {
        self.stop();
        self.set_vcam(false);
        self.set_http(false, DEFAULT_HTTP_PORT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_4k_yuv_frame(y_val: u8, u_val: u8, v_val: u8) -> YuvFrame {
        let w = 3840;
        let h = 2160;
        let uv_len = (w / 2) * (h / 2);
        YuvFrame {
            width: w,
            height: h,
            y_stride: w,
            uv_stride: w / 2,
            y: vec![y_val; w * h],
            u: vec![u_val; uv_len],
            v: vec![v_val; uv_len],
            rotation: 0,
        }
    }

    #[test]
    fn test_yuv420_4k_downscale_and_rotate() {
        let yf = make_4k_yuv_frame(235, 128, 128);
        let mut canvas = Vec::new();
        for rot in [0, 90, 180, 270] {
            yuv420_to_canvas_into(&yf, rot, false, 100.0, 0.0, 0.0, 1280, 720, &mut canvas);
            assert_eq!(canvas.len(), 1280 * 720 * 3);
            let cy = (720 / 2) * 1280 + (1280 / 2);
            let px = &canvas[cy * 3..cy * 3 + 3];
            assert!(px[0] > 245 && px[1] > 245 && px[2] > 245, "rot={rot} px={px:?}");
        }

        let t0 = Instant::now();
        for _ in 0..30 {
            yuv420_to_canvas_into(&yf, 0, false, 100.0, 0.0, 0.0, 1920, 1080, &mut canvas);
        }
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("4K->1080p YUV420 x30 frames in {elapsed_ms:.2} ms ({:.2} ms/frame)", elapsed_ms / 30.0);
        assert_eq!(canvas.len(), 1920 * 1080 * 3);
    }

    #[cfg(windows)]
    #[test]
    fn el_error_de_la_camara_virtual_no_se_borra() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let engine = VideoEngine::new(Arc::new(move |ev| {
            if let EngineEvent::Vcam { error, .. } = ev {
                seen.lock().unwrap().push(error);
            }
        }));
        let stop = AtomicBool::new(false);
        VideoEngine::vcam_run(&engine.inner, &stop, (1280, 720), 30, Err("en uso".to_string()));
        assert_eq!(events.lock().unwrap().last().map(String::as_str), Some("en uso"));
        assert!(!engine.vcam_running());
    }

    /// El aviso tiene que llegar aunque el teléfono siga mandando cuadros: sin leerlos, cerrar lo borraría.
    #[test]
    fn el_rechazo_del_codec_llega_al_telefono() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let (a, b, z) = ([1u8; 32], [2u8; 32], [0u8; 32]);
        let pc = SecureSocket::new(server, a, b, z).unwrap();
        let phone = Arc::new(SecureSocket::new(client, b, a, z).unwrap());
        let tx = phone.clone();
        let sender = thread::spawn(move || while tx.send_all(&[0u8; 60_000]).is_ok() {});
        let rejecter = thread::spawn(move || {
            reject_codec(&pc);
            pc.shutdown();
        });
        thread::sleep(Duration::from_millis(100));
        let mut got = [0u8; 1];
        phone.read_exact(&mut got).expect("el aviso se perdió");
        assert_eq!(got[0], REJECT_CODEC);
        phone.shutdown();
        sender.join().unwrap();
        rejecter.join().unwrap();
    }

    #[test]
    fn test_only_local_host_header_is_served() {
        let req = |host: &str| format!("GET /video HTTP/1.1\r\nHost: {host}\r\n\r\n");
        assert!(is_local_host(&req("127.0.0.1:5007")));
        assert!(is_local_host(&req("localhost:5007")));
        assert!(is_local_host(&req("LOCALHOST")));
        assert!(!is_local_host(&req("evil.example:5007")));
        assert!(!is_local_host(&req("127.0.0.1.evil.example")));
        assert!(!is_local_host("GET / HTTP/1.1\r\n\r\n"));
    }

    #[test]
    fn test_odd_rotation_does_not_panic() {
        let yf = make_4k_yuv_frame(128, 128, 128);
        let src = vec![0u8; 64 * 36 * 3];
        let mut canvas = Vec::new();
        for rot in [-45, 1, 45, 91, 359, 65_535] {
            yuv420_to_canvas_into(&yf, rot, false, 100.0, 0.0, 0.0, 64, 36, &mut canvas);
            transform_to_canvas_into(&src, 64, 36, rot, false, 100.0, 0.0, 0.0, 64, 36, &mut canvas);
            assert_eq!(canvas.len(), 64 * 36 * 3);
        }
    }

    #[test]
    fn test_transform_rgb_fastpath_and_crop() {
        let src = vec![0x7Au8; 1280 * 720 * 3];
        let mut canvas = Vec::new();
        transform_to_canvas_into(&src, 1280, 720, 0, false, 100.0, 0.0, 0.0, 1280, 720, &mut canvas);
        assert_eq!(canvas, src);
    }
}
