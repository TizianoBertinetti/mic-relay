//! Motor de video de Mic Relay (sin interfaz): recibe la cámara del teléfono y la reparte.
//!
//! Protocolo `"CAM2"` (TCP cifrado `MRA3`): `"CAM2" + codec(u8: 0=JPEG, 1=H.264, 2=H.265)` y por paquete
//! `>IHB` (longitud u32, rotación horaria u16, flags u8: bit0=frontal, bit1=keyframe, bit2=SPS/PPS).
//! La PC contesta con un byte: `REJECT_CODEC` si no puede con ese códec (cierra y el teléfono vuelve con el
//! siguiente: H.265 -> H.264 -> JPEG) y `REQUEST_KEY` si perdió la imagen y necesita un cuadro clave.
//! Lo segundo solo se le manda a un teléfono que marcó `FLAG_REQUESTS` (bit3): uno viejo cortaría.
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
use crate::background::{self, Backdrop, Background};
use crate::color::{self, Grader, Look};
use crate::sharpen;
use crate::scaler::{Framing, Scaler, YuvColor};

pub const MAGIC_V1: &[u8; 4] = b"CAM1";
pub const MAGIC_V2: &[u8; 4] = b"CAM2";
pub const CODEC_JPEG: u8 = 0;
pub const CODEC_H264: u8 = 1;
pub const CODEC_HEVC: u8 = 2;
/// Respuesta al teléfono: esta PC no puede decodificar el códec anunciado.
pub const REJECT_CODEC: u8 = 1;
/// Pedido al teléfono: un cuadro clave ya, sin esperar los 2 s del próximo.
pub const REQUEST_KEY: u8 = 2;
/// Cada cuánto se puede repetir ese pedido.
const KEY_REQUEST_EVERY: Duration = Duration::from_millis(500);
/// Cuadros clave seguidos que fallan (llegan cada 2 s) antes de pedir otro códec.
const MAX_KEY_FAILURES: u32 = 4;
pub const FLAG_KEY: u8 = 2;
pub const FLAG_CONFIG: u8 = 4;
pub const FLAG_REQUESTS: u8 = 8;
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const DEFAULT_CAM_PORT: u16 = 5006;
pub const DEFAULT_HTTP_PORT: u16 = 5007;
/// Sin nadie mirando (ni vista previa, ni cámara virtual, ni enlace) alcanza con un cuadro cada tanto.
const UNWATCHED_EVERY: Duration = Duration::from_millis(500);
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
            Self::create_named("OBSVirtualCamVideo", cx, cy, fps)
        }

        /// Con otro nombre, las pruebas no chocan con la cámara virtual de verdad.
        pub(super) fn create_named(name: &str, cx: u32, cy: u32, fps: u32) -> Result<Self, String> {
            let name: Vec<u16> = OsStr::new(name)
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
            let (w, h) = (self.cx as usize, self.cy as usize);
            if rgb.len() < w * h * 3 {
                return;
            }
            crate::scaler::rgb_to_nv12(rgb, w, h, &mut self.nv12_buf);
            self.resend(timestamp_100ns);
        }

        /// Vuelve a mandar el último cuadro sin convertirlo otra vez.
        pub fn resend(&mut self, timestamp_100ns: u64) {
            unsafe {
                let qh = self.view.Value as *mut QueueHeader;
                let inc = std::ptr::read_volatile(&(*qh).write_idx).wrapping_add(1);
                std::ptr::write_volatile(&mut (*qh).write_idx, inc);
                let idx = (inc as usize) % 3;

                std::ptr::write_volatile(self.ts_ptrs[idx], timestamp_100ns);
                std::ptr::copy_nonoverlapping(self.nv12_buf.as_ptr(), self.frame_ptrs[idx], self.nv12_buf.len());

                std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
                std::ptr::write_volatile(&mut (*qh).read_idx, inc);
                std::ptr::write_volatile(&mut (*qh).state, SHARED_QUEUE_STATE_READY);
            }
        }
    }

    #[cfg(test)]
    impl ObsVirtualCam {
        /// Direcciones de lo que lee el filtro de OBS: índice de lectura y luma de cada uno de los tres cuadros.
        pub(super) fn reader(&self) -> (usize, [usize; 3]) {
            let qh = self.view.Value as *const QueueHeader;
            (unsafe { std::ptr::addr_of!((*qh).read_idx) } as usize, self.frame_ptrs.map(|p| p as usize))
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
    pub color: YuvColor,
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

/// Límite de cuadros por segundo. Si la fuente ya viene al ritmo pedido (o hasta un 10 % más) pasa todo:
/// comparar cada cuadro contra un reloj tiraba los que llegaban apenas antes por el temblor de la red.
#[derive(Default)]
struct FrameClock {
    last: Option<Instant>,
    next: Option<Instant>,
    /// Separación media entre cuadros, en intervalos pedidos (1 = justo al ritmo).
    spacing: Option<f64>,
}

impl FrameClock {
    fn accept(&mut self, now: Instant, interval: Duration) -> bool {
        let gap = self.last.replace(now).map_or(1.0, |t| now.saturating_duration_since(t).as_secs_f64() / interval.as_secs_f64());
        let spacing = self.spacing.unwrap_or(1.0);
        let spacing = spacing + (gap.min(2.0) - spacing) / 16.0;
        self.spacing = Some(spacing);
        if spacing >= 0.9 {
            self.next = Some(now + interval);
            return true;
        }
        let next = self.next.filter(|&n| n <= now + interval * 2).unwrap_or(now);
        if now + interval / 4 < next {
            return false;
        }
        // Mantiene el compás; si se atrasó más de un intervalo, arranca de nuevo desde acá
        self.next = Some(if now > next + interval { now } else { next } + interval);
        true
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
    look: Mutex<(Look, Grader)>,
    background: Mutex<Background>,
    /// El fondo recién elegido, hasta que quien tenga `background` lo aplique: así la ventana nunca lo espera.
    new_backdrop: Mutex<Option<Backdrop>>,
    /// Copia para la ventana: el hilo del video tiene tomado `background` mientras compone cada cuadro.
    background_status: Mutex<Option<background::Status>>,
    /// Porcentaje de la imagen sin detalle por exceso de luz.
    clipped_pct: AtomicU32,
    sharpness: AtomicI32,
    paused: AtomicBool,
    frozen: AtomicBool,
    idle_image_path: Mutex<String>,
    out_size: Mutex<(u32, u32)>,
    out_fps: AtomicU32,
    /// La salida sube sola a 60 si el celular manda más de 30.
    out_fps_auto: AtomicBool,
    /// Segundos seguidos con más cuadros de los que salen.
    faster_for: AtomicU32,
    state: Mutex<String>,
    source_size: Mutex<(u32, u32)>,
    fps_bits: AtomicU32,
    mbps_bits: AtomicU32,
    codec_name: Mutex<String>,
    frame_id: AtomicU64,
    latest: Mutex<Option<VideoFrame>>,
    /// Avisa de cada cambio de `frame_id`; va con el candado de `latest`.
    new_frame: Condvar,
    /// Cuadros que ya se reemplazaron: su memoria se reusa cuando los suelta quien los esté leyendo.
    retired: Mutex<Vec<Arc<Vec<u8>>>>,
    scaler: Mutex<Scaler>,
    preview_on: AtomicBool,
    http_viewers: AtomicUsize,
    last_render: Mutex<Option<Instant>>,
    /// Ancho, alto e imagen van juntos: si no coinciden, el codificador JPEG cierra la app.
    idle: Mutex<(u32, u32, Arc<Vec<u8>>)>,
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
        self.swap_frame(|latest| *latest = None);
        self.fps_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.mbps_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        *self.source_size.lock().unwrap() = (0, 0);
    }

    /// Cambia lo que se muestra y despierta a quien espera un cuadro nuevo.
    fn swap_frame<T>(&self, change: impl FnOnce(&mut Option<VideoFrame>) -> T) -> T {
        let mut latest = self.latest.lock().unwrap();
        let out = change(&mut latest);
        self.frame_id.fetch_add(1, Ordering::SeqCst);
        self.new_frame.notify_all();
        out
    }

    /// Espera hasta que haya algo distinto de `last` o se cumpla el plazo; devuelve el id y el cuadro (sin
    /// cuadro si no hay señal o está en pausa).
    fn wait_frame(&self, last: u64, timeout: Duration) -> (u64, Option<VideoFrame>) {
        let latest = self.latest.lock().unwrap();
        let (latest, _) = self
            .new_frame
            .wait_timeout_while(latest, timeout, |_| self.frame_id.load(Ordering::SeqCst) == last)
            .unwrap();
        let frame = if self.paused.load(Ordering::Relaxed) { None } else { latest.clone() };
        (self.frame_id.load(Ordering::SeqCst), frame)
    }

    fn take_canvas(&self) -> Vec<u8> {
        let mut retired = self.retired.lock().unwrap();
        let free = retired.iter().position(|c| Arc::strong_count(c) == 1);
        free.and_then(|i| Arc::try_unwrap(retired.swap_remove(i)).ok()).unwrap_or_default()
    }

    fn publish_canvas(&self, ow: u32, oh: u32, canvas: Vec<u8>) {
        let next = VideoFrame { width: ow, height: oh, rgb: Arc::new(canvas) };
        if let Some(old) = self.swap_frame(|latest| latest.replace(next)) {
            let mut retired = self.retired.lock().unwrap();
            retired.push(old.rgb);
            if retired.len() > 3 {
                retired.remove(0);
            }
        }
    }

    /// Tamaño y fps de la cámara virtual.
    fn out_format(&self) -> ((u32, u32), u32) {
        (*self.out_size.lock().unwrap(), self.out_fps.load(Ordering::Relaxed))
    }

    /// Si vale la pena preparar este cuadro: hay alguien mirando o hace rato que no se prepara ninguno.
    fn should_render(&self) -> bool {
        let watched = self.preview_on.load(Ordering::Relaxed)
            || self.vcam_running.load(Ordering::Relaxed)
            || self.http_viewers.load(Ordering::Relaxed) > 0;
        let mut last = self.last_render.lock().unwrap();
        let due = watched || last.is_none_or(|t| t.elapsed() >= UNWATCHED_EVERY);
        if due {
            *last = Some(Instant::now());
        }
        due
    }

    /// Cuenta un cuadro recibido para los fps y Mbps que se muestran.
    fn count_frame(&self) {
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
                self.follow_fps(f32::from_bits(self.fps_bits.load(Ordering::Relaxed)));
            }
        }
    }

    /// Una vez por segundo. Solo sube: bajar cuando el celular baja (por ejemplo, con poca luz) cortaría la webcam
    /// a cada rato, y con 60 de salida los 30 que llegan se ven igual.
    fn follow_fps(&self, fps: f32) {
        let faster = self.out_fps_auto.load(Ordering::Relaxed) && self.out_fps.load(Ordering::Relaxed) < 60 && fps > 40.0;
        if !faster {
            self.faster_for.store(0, Ordering::Relaxed);
        } else if self.faster_for.fetch_add(1, Ordering::Relaxed) >= 2 {
            self.out_fps.store(60, Ordering::Relaxed);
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
        self.render((sw, sh), frame_rot, |scaler, fr, canvas| scaler.rgb(src_rgb, (sw, sh), fr, canvas));
    }

    fn render_yuv(&self, yf: &YuvFrame) {
        self.render((yf.width, yf.height), yf.rotation, |scaler, fr, canvas| scaler.yuv(yf, fr, canvas));
    }

    fn take_new_backdrop(&self, background: &mut Background) {
        if let Some(backdrop) = self.new_backdrop.lock().unwrap().take() {
            background.set(backdrop);
        }
    }

    fn render(&self, (sw, sh): (usize, usize), frame_rot: i32, draw: impl FnOnce(&mut Scaler, &Framing, &mut Vec<u8>)) {
        *self.source_size.lock().unwrap() = (sw as u32, sh as u32);
        if self.frozen.load(Ordering::Relaxed) || self.paused.load(Ordering::Relaxed) {
            return;
        }
        let (ow, oh) = *self.out_size.lock().unwrap();
        let (zoom_pct, pan_x, pan_y) = self.step_ptz();
        let fr = Framing {
            angle_deg: frame_rot + self.rotation.load(Ordering::Relaxed) as i32,
            mirror: self.mirror.load(Ordering::Relaxed),
            zoom_pct,
            pan_x,
            pan_y,
            out: (ow as usize, oh as usize),
            sharpness: self.sharpness.load(Ordering::Relaxed),
        };
        let mut canvas = self.take_canvas();
        draw(&mut self.scaler.lock().unwrap(), &fr, &mut canvas);
        self.clipped_pct.store(color::clipped_pct(&canvas), Ordering::Relaxed);
        {
            let (look, grader) = &mut *self.look.lock().unwrap();
            grader.apply(&mut canvas, ow as usize, *look);
        }
        let mut background = self.background.lock().unwrap();
        self.take_new_backdrop(&mut background);
        background.apply(&mut canvas, (ow as usize, oh as usize));
        drop(background);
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
                look: Mutex::new(Default::default()),
                background: Mutex::new(Background::default()),
                new_backdrop: Mutex::new(None),
                background_status: Mutex::new(None),
                clipped_pct: AtomicU32::new(0),
                sharpness: AtomicI32::new(0),
                paused: AtomicBool::new(false),
                frozen: AtomicBool::new(false),
                idle_image_path: Mutex::new(String::new()),
                out_size: Mutex::new((1280, 720)),
                out_fps: AtomicU32::new(30),
                out_fps_auto: AtomicBool::new(false),
                faster_for: AtomicU32::new(0),
                state: Mutex::new("stopped".to_string()),
                source_size: Mutex::new((0, 0)),
                fps_bits: AtomicU32::new(0.0f32.to_bits()),
                mbps_bits: AtomicU32::new(0.0f32.to_bits()),
                codec_name: Mutex::new(String::new()),
                frame_id: AtomicU64::new(0),
                latest: Mutex::new(None),
                new_frame: Condvar::new(),
                retired: Mutex::new(Vec::new()),
                scaler: Mutex::new(Scaler::default()),
                preview_on: AtomicBool::new(false),
                http_viewers: AtomicUsize::new(0),
                last_render: Mutex::new(None),
                idle: Mutex::new((1280, 720, Arc::new(idle))),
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

    pub fn set_look(&self, look: Look, sharpness: i32) {
        self.inner.look.lock().unwrap().0 = look;
        self.inner.sharpness.store(sharpness.clamp(sharpen::AUTO, 100), Ordering::Relaxed);
    }

    pub fn set_background(&self, backdrop: Backdrop) {
        *self.inner.new_backdrop.lock().unwrap() = Some(backdrop);
        if let Ok(mut background) = self.inner.background.try_lock() {
            self.inner.take_new_backdrop(&mut background);
        }
    }

    /// None con el fondo original.
    pub fn background_status(&self) -> Option<background::Status> {
        let mut last = self.inner.background_status.lock().unwrap();
        if let Ok(mut background) = self.inner.background.try_lock() {
            self.inner.take_new_backdrop(&mut background);
            *last = background.status();
        }
        last.clone()
    }

    pub fn clipped_pct(&self) -> u32 {
        self.inner.clipped_pct.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.inner.paused.store(paused, Ordering::Relaxed);
        self.inner.swap_frame(|_| ());
    }

    /// La ventana avisa si la vista previa está a la vista: si nadie mira, no se prepara cada cuadro.
    pub fn set_preview_on(&self, on: bool) {
        self.inner.preview_on.store(on, Ordering::Relaxed);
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

    /// Guarda el cuadro actual en Imágenes/MicRelay y avisa con `SnapshotSaved`.
    /// Comprimir el PNG tarda (hasta segundos en 4K), así que va en otro hilo para no trabar la ventana.
    pub fn save_snapshot(&self) -> Result<(), String> {
        let frame = self
            .inner
            .latest
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "No hay señal de cámara para capturar".to_string())?;
        let emit = self.inner.emit.clone();
        thread::Builder::new()
            .name("cam-photo".to_string())
            .spawn(move || emit(EngineEvent::SnapshotSaved(write_snapshot(&frame))))
            .map(|_| ())
            .map_err(|e| format!("No se pudo guardar la foto: {e}"))
    }

    pub fn set_idle_image(&self, path: &str) -> Result<(), String> {
        let trimmed = path.trim();
        let (ow, oh) = *self.inner.out_size.lock().unwrap();
        if trimmed.is_empty() {
            self.inner.idle_image_path.lock().unwrap().clear();
            *self.inner.idle.lock().unwrap() = (ow, oh, Arc::new(make_idle_rgb(ow, oh)));
            self.inner.swap_frame(|_| ());
            return Ok(());
        }
        let img = image::open(trimmed).map_err(|e| format!("No se pudo abrir la imagen: {e}"))?;
        let rgb = img.to_rgb8();
        let (sw, sh) = rgb.dimensions();
        let mut canvas = Vec::new();
        let fr = Framing::fit((ow as usize, oh as usize));
        Scaler::default().rgb(rgb.as_raw(), (sw as usize, sh as usize), &fr, &mut canvas);
        *self.inner.idle_image_path.lock().unwrap() = trimmed.to_string();
        *self.inner.idle.lock().unwrap() = (ow, oh, Arc::new(canvas));
        self.inner.swap_frame(|_| ());
        Ok(())
    }

    /// 0 es automático: siempre 1080p. Lo más grande se achica con más detalle, y así los programas que ya abrieron la
    /// webcam no ven cambiar el tamaño si el celular cambia el suyo.
    pub fn set_out_height(&self, height: u32) {
        let h = match height {
            0 => 1080,
            1..=1079 => 720,
            1080..=1439 => 1080,
            1440..=2159 => 1440,
            _ => 2160,
        };
        let w = h * 16 / 9;
        *self.inner.out_size.lock().unwrap() = (w, h);
        let path = self.inner.idle_image_path.lock().unwrap().clone();
        if path.is_empty() || self.set_idle_image(&path).is_err() {
            *self.inner.idle.lock().unwrap() = (w, h, Arc::new(make_idle_rgb(w, h)));
        }
    }

    /// `auto` arranca en `fps` y sube a 60 si el celular los manda.
    pub fn set_out_fps(&self, fps: u32, auto: bool) {
        self.inner.out_fps_auto.store(auto, Ordering::Relaxed);
        self.inner.out_fps.store(fps.max(1), Ordering::Relaxed);
    }

    pub fn out_fps(&self) -> u32 {
        self.inner.out_fps.load(Ordering::Relaxed)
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
        let result = Self::open_session(&inner, &conn, &peer).and_then(|opened| {
            let Some((codec, decoder)) = opened else { return Ok(()) };
            connected = true;
            let slot = LatestSlot::new();
            let done = AtomicBool::new(false);
            thread::scope(|scope| {
                scope.spawn(|| Self::render_loop(&inner, &slot, &done));
                let end = Self::read_loop(&inner, &conn, codec, decoder, &slot);
                done.store(true, Ordering::SeqCst);
                end
            })
        });
        let stopping = inner.stop.load(Ordering::SeqCst);
        match result {
            Err(SessionEnd::Lost(err)) if !stopping => {
                inner.log("warn", format!("{peer} desconectado de la cámara ({err})"));
            }
            Err(SessionEnd::Codec(why)) if !stopping => {
                inner.log("warn", format!("Cámara: {why}"));
                (inner.emit)(EngineEvent::CamCodecRejected { reason: why });
                reject_codec(&conn);
            }
            _ => {}
        }
        conn.shutdown();
        let was_current = inner.current_session.lock().unwrap().take_if(|c| Arc::ptr_eq(c, &conn)).is_some();
        if connected && was_current && !inner.stop.load(Ordering::SeqCst) {
            inner.clear_frame();
            inner.set_state("listening", "");
        }
    }

    /// Lee la cabecera y prepara el decodificador. `None` si lo que llega no es una cámara nuestra.
    fn open_session(inner: &Inner, conn: &SecureSocket, peer: &str) -> Result<Option<(u8, Option<MfVideoDecoder>)>, SessionEnd> {
        let _ = conn.set_nodelay(true);
        let _ = conn.set_read_timeout(Some(DEAD_PEER_TIMEOUT));
        let mut magic = [0u8; 4];
        conn.read_exact(&mut magic).map_err(|e| e.to_string())?;
        let mut codec = [CODEC_JPEG];
        if &magic == MAGIC_V2 {
            conn.read_exact(&mut codec).map_err(|e| e.to_string())?;
        } else if &magic != MAGIC_V1 {
            inner.log("warn", format!("{peer}: cabecera de cámara no válida, descartado"));
            return Ok(None);
        }
        // Antes de anunciarla: si falta el decodificador no hay sesión que mostrar
        let (name, decoder) = match codec[0] {
            CODEC_JPEG => ("JPEG", None),
            CODEC_H264 => ("H.264", Some(open_decoder(MfCodec::H264)?)),
            CODEC_HEVC => ("H.265", Some(open_decoder(MfCodec::Hevc)?)),
            other => {
                inner.log("warn", format!("{peer}: códec de video desconocido ({other})"));
                return Ok(None);
            }
        };
        *inner.codec_name.lock().unwrap() = name.to_string();
        inner.set_state("connected", peer);
        inner.log("ok", format!("{peer} conectado (cámara, {name})"));
        Ok(Some((codec[0], decoder)))
    }

    /// Procesa el último cuadro que haya llegado; los que no alcanza a mostrar se saltean.
    fn render_loop(inner: &Inner, slot: &LatestSlot, done: &AtomicBool) {
        while !done.load(Ordering::Relaxed) && !inner.stop.load(Ordering::Relaxed) {
            let Some(item) = slot.take(Duration::from_millis(200)) else {
                continue;
            };
            inner.count_frame();
            if !inner.should_render() {
                if let RawSlotItem::Yuv(yf) = item {
                    slot.recycle_yuv(yf);
                }
                continue;
            }
            match item {
                RawSlotItem::Jpeg { bytes, rotation } => {
                    if let Ok(img) =
                        image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg)
                    {
                        let rgb = img.to_rgb8();
                        let (w, h) = rgb.dimensions();
                        inner.render_rgb(
                            rgb.as_raw(),
                            w as usize,
                            h as usize,
                            rotation,
                        );
                    }
                }
                RawSlotItem::Yuv(yf) => {
                    inner.render_yuv(&yf);
                    slot.recycle_yuv(yf);
                }
            }
        }
    }

    fn read_loop(
        inner: &Arc<Inner>,
        conn: &Arc<SecureSocket>,
        codec: u8,
        mut nal_dec: Option<MfVideoDecoder>,
        slot: &LatestSlot,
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
        let mut key_asked: Option<Instant> = None;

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

                if codec == CODEC_H264 && flags & (FLAG_CONFIG | FLAG_KEY) != 0 {
                    if let Some(fixed) = crate::h264_sps::declare_no_reordering(&h264_payload) {
                        h264_payload = fixed;
                    }
                }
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
                let mut need_key = false;
                match dec.decode(pkt_slice, &mut yf) {
                    Ok(true) => {
                        key_failures = 0;
                        slot.put(RawSlotItem::Yuv(yf));
                    }
                    Ok(false) => slot.recycle_yuv(yf),
                    Err(e) => {
                        slot.recycle_yuv(yf);
                        have_key = false;
                        need_key = true;
                        key_failures += 1;
                        if key_failures >= MAX_KEY_FAILURES {
                            return Err(SessionEnd::Codec(format!("Windows no pudo decodificar {base} ({e})")));
                        }
                    }
                }
                if on_gpu && !dec.on_gpu() {
                    on_gpu = false;
                    need_key = true;
                    *inner.codec_name.lock().unwrap() = format!("{base} · procesador");
                    inner.log("warn", "La placa de video dejó de decodificar: sigue el procesador");
                }
                let can_ask = flags & FLAG_REQUESTS != 0 && key_asked.is_none_or(|t| t.elapsed() >= KEY_REQUEST_EVERY);
                if need_key && can_ask {
                    key_asked = Some(Instant::now());
                    conn.send_all(&[REQUEST_KEY]).map_err(|e| e.to_string())?;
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
        let mut first = true;
        loop {
            let ((w, h), fps) = inner.out_format();
            let mut cam = obs_vcam::ObsVirtualCam::create(w, h, fps);
            // Al cambiar de tamaño o de fps, el programa que la usa tarda un momento en soltar la anterior
            for _ in 0..40 {
                if first || cam.is_ok() || stop.load(Ordering::Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
                cam = obs_vcam::ObsVirtualCam::create(w, h, fps);
            }
            if !Self::vcam_run(&inner, &stop, (w, h), fps, cam) {
                return;
            }
            first = false;
        }
    }

    /// Devuelve si hay que abrirla de nuevo porque cambió el tamaño o los fps de salida.
    #[cfg(windows)]
    fn vcam_run(
        inner: &Inner,
        stop: &AtomicBool,
        (w, h): (u32, u32),
        fps: u32,
        cam: Result<obs_vcam::ObsVirtualCam, String>,
    ) -> bool {
        let error = match cam {
            Ok(mut cam) => {
                inner.vcam_running.store(true, Ordering::Relaxed);
                (inner.emit)(EngineEvent::Vcam {
                    running: true,
                    error: String::new(),
                });
                inner.log("ok", "Cámara virtual activa: OBS Virtual Camera");

                let interval = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
                // El filtro de OBS da por muerta la cola tras 10 lecturas sin cuadro nuevo
                let keep_alive = interval * 4;
                let start = Instant::now();
                let mut clock = FrameClock::default();
                let mut last_id = u64::MAX;
                let mut skipped = false;

                while !stop.load(Ordering::Relaxed) {
                    if inner.out_format() != ((w, h), fps) {
                        return true;
                    }
                    // Cada cuadro sale apenas está listo, no en el próximo turno de un reloj aparte
                    let (id, frame) = inner.wait_frame(last_id, keep_alive);
                    let ts_100ns = (start.elapsed().as_nanos() / 100) as u64;
                    if id == last_id && !skipped {
                        cam.resend(ts_100ns);
                        continue;
                    }
                    if id != last_id && frame.is_some() && !clock.accept(Instant::now(), interval) {
                        // Más fps que los pedidos. Si no llega ningún otro, este sale al vencer la espera
                        (last_id, skipped) = (id, true);
                        continue;
                    }
                    (last_id, skipped) = (id, false);
                    if let Some(f) = frame.filter(|f| f.width == w && f.height == h) {
                        cam.send_rgb(&f.rgb, ts_100ns);
                    } else {
                        let (iw, ih, idle) = inner.idle.lock().unwrap().clone();
                        if (iw, ih) == (w, h) {
                            cam.send_rgb(&idle, ts_100ns);
                        }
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
        false
    }

    #[cfg(not(windows))]
    fn vcam_loop(inner: Arc<Inner>, _stop: Arc<AtomicBool>) {
        (inner.emit)(EngineEvent::Vcam {
            running: false,
            error: "Solo disponible en Windows".to_string(),
        });
    }

    // --- Servidor HTTP MJPEG para OBS ---
    pub fn set_http(&self, enabled: bool, port: u16) -> Result<(), String> {
        self.http_stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.http_thread.lock().unwrap().take() {
            let _ = h.join();
        }
        if !enabled {
            return Ok(());
        }
        self.http_stop.store(false, Ordering::SeqCst);
        let listener = match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => l,
            Err(exc) => {
                let error = format!("Enlace para OBS: no se pudo usar el puerto {port} ({exc})");
                self.inner.log("error", error.clone());
                return Err(error);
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
        Ok(())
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
            inner.http_viewers.fetch_add(1, Ordering::Relaxed);
            let mut last_id = u64::MAX;
            let mut clock = FrameClock::default();
            while !stop.load(Ordering::SeqCst) {
                // Sin cambios se repite cada tanto: así se nota si el cliente se fue
                let (id, latest) = inner.wait_frame(last_id, Duration::from_secs(1));
                let changed = std::mem::replace(&mut last_id, id) != id;
                let interval = Duration::from_secs_f64(1.0 / f64::from(inner.out_fps.load(Ordering::Relaxed).max(1)));
                if changed && latest.is_some() && !clock.accept(Instant::now(), interval) {
                    continue;
                }

                let (w, h, rgb_arc): (u32, u32, Arc<Vec<u8>>) = match latest {
                    Some(f) => (f.width, f.height, f.rgb),
                    None => inner.idle.lock().unwrap().clone(),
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
            }
            inner.http_viewers.fetch_sub(1, Ordering::Relaxed);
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

fn write_snapshot(frame: &VideoFrame) -> Result<std::path::PathBuf, String> {
    let base_dir = std::env::var_os("USERPROFILE")
        .map(|p| std::path::PathBuf::from(p).join("Pictures").join("MicRelay"))
        .unwrap_or_else(|| crate::settings::config_dir().join("snapshots"));
    std::fs::create_dir_all(&base_dir).map_err(|e| format!("No se pudo crear carpeta: {e}"))?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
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

impl Drop for VideoEngine {
    fn drop(&mut self) {
        self.stop();
        self.set_vcam(false);
        let _ = self.set_http(false, DEFAULT_HTTP_PORT);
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
            ..Default::default()
        }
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

    #[test]
    fn cambiar_el_fondo_no_espera_al_cuadro_en_curso() {
        let engine = VideoEngine::new(crate::net_common::noop_emit());
        let pending = || engine.inner.new_backdrop.lock().unwrap().is_some();
        let in_use = engine.inner.background.lock().unwrap();
        // Con la espera de antes, esto no volvía nunca
        engine.set_background(Backdrop::Original);
        assert!(pending());
        drop(in_use);
        engine.background_status();
        assert!(!pending(), "se aplica aunque no lleguen más cuadros");
        engine.set_background(Backdrop::Original);
        assert!(!pending());
    }

    /// Lo que ve OBS sin señal: un JPEG del tamaño de la salida, también justo después de cambiarlo.
    #[test]
    fn el_enlace_para_obs_manda_la_imagen_de_espera() {
        let engine = VideoEngine::new(crate::net_common::noop_emit());
        for (height, size) in [(720, (1280, 720)), (1080, (1920, 1080))] {
            engine.set_out_height(height);
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let (server, _) = listener.accept().unwrap();
            let (inner, stop) = (engine.inner.clone(), Arc::new(AtomicBool::new(false)));
            let stop_c = stop.clone();
            let served = thread::spawn(move || VideoEngine::handle_http(server, inner, stop_c));
            client.write_all(b"GET /video HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            let (mut got, mut chunk) = (Vec::new(), [0u8; 16 * 1024]);
            let find = |data: &[u8], what: &[u8]| data.windows(what.len()).position(|w| w == what);
            let jpeg = loop {
                let n = client.read(&mut chunk).unwrap();
                assert!(n > 0, "cortó antes de mandar la imagen");
                got.extend_from_slice(&chunk[..n]);
                if let (Some(a), Some(b)) = (find(&got, &[0xFF, 0xD8]), find(&got, &[0xFF, 0xD9])) {
                    break got[a..b + 2].to_vec();
                }
            };
            assert!(got.starts_with(b"HTTP/1.1 200"));
            let img = image::load_from_memory(&jpeg).unwrap();
            assert_eq!((img.width(), img.height()), size);
            stop.store(true, Ordering::SeqCst);
            drop(client);
            served.join().unwrap();
        }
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

    fn engine() -> VideoEngine {
        VideoEngine::new(Arc::new(|_| {}))
    }

    #[test]
    fn el_limite_de_fps_no_tira_de_mas() {
        let t0 = Instant::now();
        let count = |src: f64, fps: f64, jitter: &[f64]| {
            let mut clock = FrameClock::default();
            (1..=300)
                .filter(|&n| {
                    let ms = f64::from(n) * 1000.0 / src + jitter[n as usize % jitter.len()] + 20.0;
                    clock.accept(t0 + Duration::from_secs_f64(ms / 1e3), Duration::from_secs_f64(1.0 / fps))
                })
                .count()
        };
        assert_eq!(count(30.0, 30.0, &[0.0, 6.0, -5.0, 7.0, -7.0]), 300);
        assert_eq!(count(24.0, 30.0, &[0.0, 5.0, -5.0]), 300);
        assert!((148..=154).contains(&count(60.0, 30.0, &[0.0, 2.0, -2.0])));
        assert!((238..=246).contains(&count(30.0, 24.0, &[0.0])));
    }

    /// La cámara virtual se rearma sola al cambiar la salida y se cierra enseguida al apagarla, con señal o sin ella.
    #[cfg(windows)]
    #[test]
    fn la_camara_virtual_se_rearma_y_se_cierra() {
        let e = engine();
        e.set_out_height(720);
        e.set_out_fps(30, true);
        let stop = Arc::new(AtomicBool::new(false));
        let run = |name: &str| {
            let ((w, h), fps) = e.inner.out_format();
            let cam = obs_vcam::ObsVirtualCam::create_named(name, w, h, fps);
            let (inner, stop) = (e.inner.clone(), stop.clone());
            thread::spawn(move || VideoEngine::vcam_run(&inner, &stop, (w, h), fps, cam))
        };
        let ends = |t: JoinHandle<bool>| {
            let t0 = Instant::now();
            while !t.is_finished() {
                assert!(t0.elapsed() < Duration::from_secs(3), "la cámara virtual quedó colgada");
                thread::sleep(Duration::from_millis(5));
            }
            t.join().unwrap()
        };
        let first = run("MicRelayPruebaRearme");
        thread::sleep(Duration::from_millis(60));
        // Con la cola abierta por otro, se informa y no se insiste para siempre
        assert!(!ends(run("MicRelayPruebaRearme")));
        (0..3).for_each(|_| e.inner.follow_fps(60.0));
        assert!(ends(first), "tenía que pedir que la abran de nuevo a 60");
        // El mismo nombre queda libre enseguida
        let second = run("MicRelayPruebaRearme");
        thread::sleep(Duration::from_millis(60));
        assert!(e.vcam_running());
        stop.store(true, Ordering::Relaxed);
        assert!(!ends(second));
        assert!(!e.vcam_running());
    }

    #[test]
    fn la_salida_automatica_sube_a_60_y_no_vuelve() {
        let e = engine();
        e.set_out_fps(30, true);
        for fps in [60.0, 60.0, 30.0, 60.0, 60.0] {
            e.inner.follow_fps(fps); // un pico no alcanza
        }
        assert_eq!(e.out_fps(), 30);
        e.inner.follow_fps(59.0);
        assert_eq!(e.out_fps(), 60);
        (0..10).for_each(|_| e.inner.follow_fps(30.0));
        assert_eq!(e.out_fps(), 60);
        e.set_out_fps(30, false);
        (0..10).for_each(|_| e.inner.follow_fps(60.0));
        assert_eq!(e.out_fps(), 30);
    }

    #[test]
    fn el_tamano_de_salida_automatico_no_depende_del_celular() {
        let e = engine();
        for (asked, want) in [(0, 1080), (720, 720), (1080, 1080), (1440, 1440), (2160, 2160), (99999, 2160)] {
            e.set_out_height(asked);
            assert_eq!(e.inner.out_format().0, (want * 16 / 9, want));
        }
    }

    #[test]
    fn sin_nadie_mirando_no_se_prepara_cada_cuadro() {
        let e = engine();
        assert!(e.inner.should_render(), "el primero siempre: sirve para la foto");
        assert!(!e.inner.should_render());
        e.set_preview_on(true);
        assert!(e.inner.should_render() && e.inner.should_render());
        e.set_preview_on(false);
        e.inner.http_viewers.store(1, Ordering::Relaxed);
        assert!(e.inner.should_render());
    }

    #[test]
    fn la_memoria_de_los_cuadros_se_reusa() {
        let e = engine();
        e.inner.publish_canvas(2, 1, vec![1; 6]);
        let held = e.latest().unwrap();
        e.inner.publish_canvas(2, 1, vec![2; 6]);
        assert!(e.inner.take_canvas().is_empty(), "alguien lo sigue leyendo");
        assert_eq!(*held.rgb, [1; 6]);
        drop(held);
        assert_eq!(e.inner.take_canvas(), [1; 6]);
    }

    #[test]
    fn quien_espera_se_entera_de_cada_cambio() {
        let e = engine();
        let (id, frame) = e.inner.wait_frame(u64::MAX, Duration::ZERO);
        assert!(frame.is_none());
        let inner = e.inner.clone();
        let waiter = thread::spawn(move || inner.wait_frame(id, Duration::from_secs(5)));
        thread::sleep(Duration::from_millis(20));
        e.inner.publish_canvas(2, 1, vec![7; 6]);
        let (next, frame) = waiter.join().unwrap();
        assert!(next != id && frame.is_some());
        e.set_paused(true);
        assert!(e.inner.wait_frame(next, Duration::ZERO).1.is_none());
    }

    /// Sesión completa con un teléfono de mentira: cabecera, configuración repetida, cuadros y desconexión.
    #[cfg(windows)]
    #[test]
    fn una_sesion_entera_muestra_la_imagen() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, addr) = listener.accept().unwrap();
        let (a, b, z) = ([1u8; 32], [2u8; 32], [0u8; 32]);
        let phone = SecureSocket::new(client, b, a, z).unwrap();
        let e = engine();
        e.set_preview_on(true);
        VideoEngine::start_session(&e.inner, Arc::new(SecureSocket::new(server, a, b, z).unwrap()), addr);
        phone.send_all(&[&MAGIC_V2[..], &[CODEC_H264]].concat()).unwrap();
        let stream = include_bytes!("../testdata/rojo_709.h264");
        let mut at: Vec<usize> =
            stream.windows(5).enumerate().filter(|(_, w)| *w == [0, 0, 0, 1, 9]).map(|(i, _)| i).collect();
        at.push(stream.len());
        for (i, unit) in at.windows(2).map(|p| &stream[p[0]..p[1]]).enumerate() {
            let flags = FLAG_REQUESTS | if i == 0 { FLAG_KEY } else { 0 };
            let mut packet = (unit.len() as u32).to_be_bytes().to_vec();
            packet.extend_from_slice(&[0, 0, flags]);
            packet.extend_from_slice(unit);
            phone.send_all(&packet).unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while e.latest().is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        let frame = e.latest().expect("no llegó la imagen");
        assert_eq!((frame.width, frame.height, e.source_size()), (1280, 720, (320, 180)));
        let px = &frame.rgb[(360 * 1280 + 640) * 3..][..3];
        assert!(px[0] > 245 && px[1] < 12 && px[2] < 12, "{px:?}");
        phone.shutdown();
        while e.latest().is_some() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(e.latest().is_none(), "quedó la imagen vieja");
    }

    /// Un cuadro roto hace pedir otro clave, pero solo al teléfono que avisó que lo entiende.
    #[cfg(windows)]
    #[test]
    fn pide_un_cuadro_clave_solo_a_quien_lo_entiende() {
        for flag in [0, FLAG_REQUESTS] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (server, _) = listener.accept().unwrap();
            let (a, b, z) = ([1u8; 32], [2u8; 32], [0u8; 32]);
            let pc = Arc::new(SecureSocket::new(server, a, b, z).unwrap());
            let phone = SecureSocket::new(client, b, a, z).unwrap();
            let e = engine();
            let inner = e.inner.clone();
            let reader = thread::spawn(move || {
                let mut dec = MfVideoDecoder::open(MfCodec::H264, false).unwrap();
                dec.fail_next();
                let _ = VideoEngine::read_loop(&inner, &pc, CODEC_H264, Some(dec), &Arc::new(LatestSlot::new()));
            });
            let stream = include_bytes!("../testdata/rojo_320x180.h264");
            let mut packet = (stream.len() as u32).to_be_bytes().to_vec();
            packet.extend_from_slice(&[0, 0, FLAG_KEY | flag]);
            packet.extend_from_slice(stream);
            phone.send_all(&packet).unwrap();
            let _ = phone.set_read_timeout(Some(Duration::from_millis(if flag == 0 { 700 } else { 5_000 })));
            let mut got = [0u8; 1];
            let answer = phone.read_exact(&mut got);
            assert_eq!(answer.is_ok(), flag != 0);
            assert!(flag == 0 || got[0] == REQUEST_KEY);
            phone.shutdown();
            reader.join().unwrap();
        }
    }

    /// Tablero de frecuencias (de liso a muy fino), con color; `scale` agranda sin cambiar el dibujo.
    fn chart(w: usize, h: usize) -> YuvFrame {
        let mut f = make_4k_yuv_frame(0, 0, 0);
        (f.width, f.height, f.y_stride, f.uv_stride) = (w, h, w, w / 2);
        let wave = |x: usize, y: usize| {
            let (fx, fy) = (x as f64 / w as f64, y as f64 / h as f64);
            126.0 + 90.0 * (fx * fx * 500.0 + fy * fy * 280.0).sin()
        };
        f.y = (0..w * h).map(|i| wave(i % w, i / w) as u8).collect();
        f.u = vec![110; w / 2 * (h / 2)];
        f.v = vec![150; w / 2 * (h / 2)];
        f
    }

    /// Cada etapa con los ajustes puestos: `cargo test --release -- --ignored mide_etapas --nocapture`
    #[test]
    #[ignore]
    fn mide_etapas() {
        let engine = VideoEngine::new(Arc::new(|_| {}));
        let mut yf = chart(2560, 1440);
        yf.rotation = 90;
        engine.set_out_height(2160);
        for (name, sharpness, exposure, saturation) in
            [("sola", 0, 0, 0), ("nitidez", -1, 0, 0), ("color", 0, -4, 0), ("color vivo", 0, -4, 20), ("todo", -1, -4, 20)]
        {
            engine.set_look(Look { exposure, saturation, ..Look::default() }, sharpness);
            let mut ms: Vec<f64> = (0..60)
                .map(|_| {
                    let t = Instant::now();
                    engine.inner.render_yuv(&yf);
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            println!("1440 girado -> 4K, {name}: mediana {:.1} ms, p95 {:.1} ms", ms[30], ms[57]);
        }
    }

    /// `cargo test --release -- --ignored mide_transformacion --nocapture`
    #[test]
    #[ignore]
    fn mide_transformacion() {
        let engine = VideoEngine::new(Arc::new(|_| {}));
        for (name, (w, h), out_h, rot, zoom) in [
            ("720 -> 720", (1280, 720), 720, 0, 100),
            ("1080 -> 720", (1920, 1080), 720, 0, 100),
            ("1080 -> 1080", (1920, 1080), 1080, 0, 100),
            ("4K -> 720", (3840, 2160), 720, 0, 100),
            ("4K -> 1080", (3840, 2160), 1080, 0, 100),
            ("1080 girado 90 -> 1080", (1920, 1080), 1080, 90, 100),
            ("4K girado 90 -> 1080", (3840, 2160), 1080, 90, 100),
            ("1080 zoom 150 -> 1080", (1920, 1080), 1080, 0, 150),
            ("1440 -> 1440", (2560, 1440), 1440, 0, 100),
            ("1440 girado 90 -> 1440", (2560, 1440), 1440, 90, 100),
        ] {
            let mut yf = chart(w, h);
            yf.rotation = rot;
            engine.set_out_height(out_h);
            engine.set_zoom_pct(zoom);
            for _ in 0..40 {
                engine.inner.step_ptz();
            }
            let mut ms: Vec<f64> = (0..60)
                .map(|_| {
                    let t = Instant::now();
                    engine.inner.render_yuv(&yf);
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            // Lo que U=110 y V=150 le restan al verde en la matriz en uso
            let green_shift = -0.391 * 18.0 + 0.813 * 22.0;
            // Nitidez fiel: contra el mismo dibujo calculado directo al tamaño de salida, promediando 8x8 puntos
            let mut psnr = String::new();
            if rot == 0 && zoom == 100 && h != out_h as usize {
                let (ow, oh) = (out_h as usize * 16 / 9, out_h as usize);
                let frame = engine.latest().unwrap();
                let mut err = 0f64;
                for y in 0..oh {
                    for x in 0..ow {
                        let mut sum = 0f64;
                        for k in 0..64 {
                            let fx = (x as f64 + ((k % 8) as f64 + 0.5) / 8.0) / ow as f64;
                            let fy = (y as f64 + ((k / 8) as f64 + 0.5) / 8.0) / oh as f64;
                            sum += 126.0 + 90.0 * (fx * fx * 500.0 + fy * fy * 280.0).sin();
                        }
                        // Con el mismo color en todo el cuadro, el verde sigue a la luma (escala 255/219)
                        let px = f64::from(frame.rgb[(y * ow + x) * 3 + 1]);
                        let y_out = (px + green_shift) * 219.0 / 255.0 + 16.0;
                        err += (y_out - sum / 64.0).powi(2);
                    }
                }
                psnr = format!(", PSNR {:.1} dB", 10.0 * (255.0f64.powi(2) / (err / (ow * oh) as f64)).log10());
            }
            eprintln!("{name}: mediana {:.2} ms, p95 {:.2} ms{psnr}", ms[30], ms[57]);
        }
    }

    /// Un cuadro completo, de la imagen decodificada a la webcam, con todo prendido.
    #[test]
    #[ignore]
    fn mide_todo_junto() {
        use crate::background::{Backdrop, Status};
        let e = engine();
        e.set_out_height(1080);
        let src = chart(1920, 1080);
        let look = Look { exposure: 2, contrast: 10, saturation: 10, temp: 5, ..Look::default() };
        for (name, look, backdrop) in [
            ("solo escala y nitidez", Look::default(), Backdrop::Original),
            ("con color", look, Backdrop::Original),
            ("con color y fondo liso", look, Backdrop::Color([0, 177, 64])),
            ("con color y desenfoque", look, Backdrop::Blur),
        ] {
            e.set_look(look, sharpen::AUTO);
            e.set_background(backdrop);
            while e.background_status() == Some(Status::Loading) {
                thread::sleep(Duration::from_millis(20));
            }
            let cpu0 = crate::mf_decoder::tests::cpu_ms();
            let mut ms: Vec<f64> = (0..300)
                .map(|_| {
                    let t = Instant::now();
                    e.inner.render_yuv(&src);
                    let took = t.elapsed();
                    thread::sleep(Duration::from_micros(16_667).saturating_sub(took));
                    took.as_secs_f64() * 1e3
                })
                .collect();
            let cpu = (crate::mf_decoder::tests::cpu_ms() - cpu0) / 300.0;
            ms.sort_by(f64::total_cmp);
            eprintln!("{name}: mediana {:.2} ms, p95 {:.2} ms, procesador {cpu:.2} ms por cuadro ({:.0} % de un núcleo a 30 fps, {:.0} % a 60)", ms[150], ms[285], cpu * 3.0, cpu * 6.0);
        }
    }

    /// Cámara de mentira a 30 fps con temblor de ±6 ms contra la cámara virtual, leída como lo hace OBS.
    /// `cargo test --release -- --ignored mide_camara_virtual --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn mide_camara_virtual() {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let cpu_ms = || {
            let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
            let [a, b, k, u] = &mut t;
            unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) };
            let ms = |f: &FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 1e4;
            ms(k) + ms(u)
        };
        for (src_fps, fps, h) in [
            (30.0, 30, 1080usize),
            (30.0, 60, 1080),
            (60.0, 60, 1080),
            (60.0, 30, 1080),
            (24.0, 30, 1080),
            (0.0, 30, 1080),
            (30.0, 30, 1440),
            (60.0, 60, 1440),
            (30.0, 30, 2160),
        ] {
            let engine = VideoEngine::new(Arc::new(|_| {}));
            engine.set_out_height(h as u32);
            engine.set_out_fps(fps, false);
            let w = h * 16 / 9;
            let cam = obs_vcam::ObsVirtualCam::create_named(&format!("MicRelayPrueba{src_fps}-{fps}-{h}"), w as u32, h as u32, fps).unwrap();
            let (idx, frames) = cam.reader();
            let (stop, inner) = (Arc::new(AtomicBool::new(false)), engine.inner.clone());
            let (st, inn) = (stop.clone(), inner.clone());
            let writer = thread::spawn(move || VideoEngine::vcam_run(&inn, &st, (w as u32, h as u32), fps, Ok(cam)));
            let sent = Arc::new(Mutex::new(vec![Instant::now(); 256]));
            let (sent_r, st) = (sent.clone(), stop.clone());
            let reader = thread::spawn(move || {
                let (mut last, mut writes, mut seen, mut lat) = (0u32, 0u32, Vec::new(), Vec::new());
                while !st.load(Ordering::Relaxed) {
                    let i = unsafe { std::ptr::read_volatile(idx as *const u32) };
                    if i != last {
                        (last, writes) = (i, writes + 1);
                        let id = unsafe { std::ptr::read_volatile((frames[i as usize % 3] + w * (h / 2)) as *const u8) };
                        if seen.last().map(|(l, _)| *l) != Some(id) {
                            seen.push((id, Instant::now()));
                            lat.push(sent_r.lock().unwrap()[id as usize].elapsed().as_secs_f64() * 1e3);
                        }
                    }
                    thread::sleep(Duration::from_micros(500));
                }
                (writes, seen, lat)
            });
            let (t0, c0, mut n) = (Instant::now(), cpu_ms(), 0u32);
            while t0.elapsed() < Duration::from_secs(8) {
                if src_fps == 0.0 {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
                n += 1;
                let jitter = [0.0, 5.0, -3.0, 6.0, -6.0, 2.0, -1.0][n as usize % 7] * if src_fps > 30.0 { 0.5 } else { 1.0 };
                let due = Duration::from_secs_f64((f64::from(n) * 1000.0 / src_fps + jitter) / 1e3);
                thread::sleep(due.saturating_sub(t0.elapsed()));
                // Grises separados: la luma de salida identifica al cuadro
                let gray = 20 + (n % 20) as u8 * 10;
                let luma = ((220 * i32::from(gray) + 128) >> 8) + 16;
                let mut canvas = inner.take_canvas();
                canvas.resize(w * h * 3, 0);
                canvas.fill(gray);
                for d in -1..=1 {
                    sent.lock().unwrap()[(luma + d) as usize] = Instant::now();
                }
                inner.publish_canvas(w as u32, h as u32, canvas);
            }
            let (secs, cpu) = (t0.elapsed().as_secs_f64(), cpu_ms() - c0);
            stop.store(true, Ordering::Relaxed);
            writer.join().unwrap();
            let (writes, seen, mut lat) = reader.join().unwrap();
            lat.sort_by(f64::total_cmp);
            let mut gaps: Vec<f64> = seen.windows(2).map(|p| (p[1].1 - p[0].1).as_secs_f64() * 1e3).collect();
            gaps.sort_by(f64::total_cmp);
            let pct = |v: &[f64], p: usize| v.get(v.len() * p / 100).copied().unwrap_or(0.0);
            eprintln!(
                "entran {src_fps} fps, salida {h}p{fps}: {:.1} cuadros nuevos/s, {:.1} escrituras/s, demora mediana {:.1} ms p95 {:.1} ms, \
                 separación p5 {:.0} p95 {:.0} ms, CPU {:.1} % de un núcleo",
                seen.len() as f64 / secs, f64::from(writes) / secs, pct(&lat, 50), pct(&lat, 95), pct(&gaps, 5), pct(&gaps, 95),
                cpu / secs / 10.0
            );
        }
    }
}
