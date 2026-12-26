//! Motor del "teléfono como parlante" de Mic Relay (sin interfaz).
//!
//! Captura el audio que suena en una salida de la PC (loopback WASAPI vía `cpal`)
//! y lo envía al teléfono por TCP cifrado (`MRA3`):
//! `"SPK1" + rate(u32 BE) + canales(u8) + bits(u8 = 16)` seguido de PCM 16-bit LE entrelazado.

use std::collections::VecDeque;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};

use crate::auth::SecureSocket;
use crate::net_common::{Emit, EngineEvent, TcpChannelServer, AUTH_FAIL};

pub const MAGIC: &[u8; 4] = b"SPK1";
pub const DEFAULT_SPK_PORT: u16 = 5008;
pub const CHUNK_MS: usize = 20;

pub fn available() -> (bool, &'static str) {
    #[cfg(windows)]
    {
        (true, "Disponible")
    }
    #[cfg(not(windows))]
    {
        (false, "Solo disponible en Windows")
    }
}

pub fn list_sources() -> (Vec<String>, String) {
    let host = cpal::default_host();
    let default = host
        .default_output_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();
    let mut names = Vec::new();
    if let Ok(devs) = host.output_devices() {
        for d in devs {
            if let Ok(name) = d.name() {
                names.push(name);
            }
        }
    }
    (names, default)
}

struct Inner {
    emit: Emit,
    state: Mutex<String>,
    source: Mutex<String>,
    format_text: Mutex<String>,
    kbps_bits: AtomicU32,
    peak_bits: AtomicU32,
    bytes_tx: AtomicU64,
    bytes_t0: Mutex<Instant>,
    stop: AtomicBool,
    session_lock: Mutex<()>,
    current_session: Mutex<Option<Arc<SecureSocket>>>,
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
        (self.emit)(EngineEvent::SpkState {
            state: state.to_string(),
            detail: detail.to_string(),
        });
    }

    fn note(&self, peak: f32, nbytes: usize) {
        self.bytes_tx.fetch_add(nbytes as u64, Ordering::Relaxed);
        let mut cur = self.peak_bits.load(Ordering::Relaxed);
        loop {
            let cur_f = f32::from_bits(cur);
            if peak <= cur_f {
                break;
            }
            match self.peak_bits.compare_exchange_weak(
                cur,
                peak.to_bits(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(next) => cur = next,
            }
        }
    }
}

pub struct SpeakerEngine {
    inner: Arc<Inner>,
    listener: Mutex<Option<TcpChannelServer>>,
}

/// Lo que suena en una salida de Windows, en tramos de [`CHUNK_MS`] de PCM de 16 bits.
struct Capture {
    /// Mientras viva, sigue capturando.
    _stream: cpal::Stream,
    device: String,
    rate: u32,
    channels: usize,
    chunk_bytes: usize,
    shared: Arc<Captured>,
}

#[derive(Default)]
struct Captured {
    chunks: Mutex<VecDeque<Vec<u8>>>,
    arrived: Condvar,
    /// Por qué se cortó, por ejemplo al desconectar esa salida.
    lost: Mutex<Option<String>>,
}

/// Medio segundo: más atrás no sirve, el teléfono lo oiría tarde.
const MAX_CHUNKS: usize = 25;

impl Captured {
    fn push(&self, chunk: Vec<u8>) {
        if let Ok(mut chunks) = self.chunks.lock() {
            if chunks.len() >= MAX_CHUNKS {
                chunks.pop_front();
            }
            chunks.push_back(chunk);
            self.arrived.notify_one();
        }
    }

    /// `None` si en ese tiempo no sonó nada: Windows no manda silencio.
    fn next(&self, wait: Duration) -> Option<Vec<u8>> {
        let chunks = self.chunks.lock().unwrap();
        self.arrived.wait_timeout_while(chunks, wait, |c| c.is_empty()).unwrap().0.pop_front()
    }
}

impl Capture {
    fn start(dev: &cpal::Device, device: String) -> Result<Self, String> {
        let cfg = dev.default_output_config().map_err(|e| format!("Error al consultar formato loopback: {e}"))?;
        let (rate, in_ch, format) = (cfg.sample_rate().0, cfg.channels() as usize, cfg.sample_format());
        let channels = in_ch.min(2);
        let chunk_bytes = (rate as usize * CHUNK_MS / 1000).max(1) * channels * 2;
        let shared = Arc::new(Captured::default());
        let (cfg, layout) = (StreamConfig::from(cfg), Layout { in_ch, channels, chunk_bytes });
        let stream = match format {
            SampleFormat::F32 => listen(dev, &cfg, layout, &shared, |s: f32| (s * 32767.0).clamp(-32768.0, 32767.0) as i16),
            SampleFormat::I16 => listen(dev, &cfg, layout, &shared, |s: i16| s),
            SampleFormat::U16 => listen(dev, &cfg, layout, &shared, |s: u16| (i32::from(s) - 32768) as i16),
            _ => return Err("Formato de captura loopback no soportado".to_string()),
        }
        .map_err(|e| format!("No se pudo abrir loopback: {e}"))?;
        stream.play().map_err(|e| format!("No se pudo iniciar loopback: {e}"))?;
        Ok(Self { _stream: stream, device, rate, channels, chunk_bytes, shared })
    }

    fn header(&self) -> Vec<u8> {
        [&MAGIC[..], &self.rate.to_be_bytes(), &[self.channels as u8, 16]].concat()
    }

    fn describe(&self) -> String {
        format!("{} kHz · {}", self.rate / 1000, if self.channels == 2 { "estéreo" } else { "mono" })
    }
}

#[derive(Clone, Copy)]
struct Layout {
    in_ch: usize,
    channels: usize,
    chunk_bytes: usize,
}

fn listen<T: cpal::SizedSample>(
    dev: &cpal::Device,
    cfg: &StreamConfig,
    layout: Layout,
    shared: &Arc<Captured>,
    to_i16: impl Fn(T) -> i16 + Send + 'static,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let (heard, failed) = (shared.clone(), shared.clone());
    let mut pending = Vec::with_capacity(layout.chunk_bytes * 2);
    dev.build_input_stream(
        cfg,
        move |data: &[T], _| cut_chunks(data, layout, &to_i16, &mut pending, |chunk| heard.push(chunk)),
        move |e| {
            if let Ok(mut lost) = failed.lost.lock() {
                *lost = Some(e.to_string());
            }
        },
        None,
    )
}

/// Se queda con los primeros canales de cada muestra y corta en tramos parejos; lo que sobra espera al próximo aviso.
fn cut_chunks<T: Copy>(data: &[T], l: Layout, to_i16: impl Fn(T) -> i16, pending: &mut Vec<u8>, mut push: impl FnMut(Vec<u8>)) {
    for frame in data.chunks_exact(l.in_ch) {
        for &sample in &frame[..l.channels] {
            pending.extend_from_slice(&to_i16(sample).to_le_bytes());
        }
        if pending.len() >= l.chunk_bytes {
            push(std::mem::replace(pending, Vec::with_capacity(l.chunk_bytes)));
        }
    }
}

/// El pico de un tramo de PCM de 16 bits, de 0 a 1.
fn peak(pcm: &[u8]) -> f32 {
    let top = pcm.chunks_exact(2).map(|p| i16::from_le_bytes([p[0], p[1]]).unsigned_abs()).max();
    f32::from(top.unwrap_or(0)) / 32768.0
}

impl SpeakerEngine {
    pub fn new(emit: Emit) -> Self {
        Self {
            inner: Arc::new(Inner {
                emit,
                state: Mutex::new("stopped".to_string()),
                source: Mutex::new(String::new()),
                format_text: Mutex::new(String::new()),
                kbps_bits: AtomicU32::new(0.0f32.to_bits()),
                peak_bits: AtomicU32::new(0.0f32.to_bits()),
                bytes_tx: AtomicU64::new(0),
                bytes_t0: Mutex::new(Instant::now()),
                stop: AtomicBool::new(false),
                session_lock: Mutex::new(()),
                current_session: Mutex::new(None),
            }),
            listener: Mutex::new(None),
        }
    }

    pub fn set_source(&self, source: String) {
        *self.inner.source.lock().unwrap() = source;
    }

    pub fn state(&self) -> String {
        self.inner.state.lock().unwrap().clone()
    }

    pub fn format_text(&self) -> String {
        self.inner.format_text.lock().unwrap().clone()
    }

    pub fn kbps(&self) -> f32 {
        f32::from_bits(self.inner.kbps_bits.load(Ordering::Relaxed))
    }

    pub fn take_level(&self) -> f32 {
        {
            let mut t0 = self.inner.bytes_t0.lock().unwrap();
            let elapsed = t0.elapsed().as_secs_f32();
            if elapsed >= 1.0 {
                let bytes = self.inner.bytes_tx.swap(0, Ordering::Relaxed);
                let kbps = (bytes as f32) * 8.0 / 1000.0 / elapsed;
                self.inner.kbps_bits.store(kbps.to_bits(), Ordering::Relaxed);
                *t0 = Instant::now();
            }
        }
        let bits = self.inner.peak_bits.swap(0.0f32.to_bits(), Ordering::Relaxed);
        f32::from_bits(bits)
    }

    pub fn start(&self, port: u16) -> io::Result<u16> {
        let mut guard = self.listener.lock().unwrap();
        if let Some(srv) = guard.as_ref() {
            return Ok(srv.local_port);
        }
        let (ok, reason) = available();
        if !ok {
            return Err(io::Error::new(io::ErrorKind::Unsupported, reason));
        }

        self.inner.stop.store(false, Ordering::SeqCst);
        let inner_ok = self.inner.clone();
        let inner_fail = self.inner.clone();

        let srv = TcpChannelServer::bind_and_start(
            port,
            "spk",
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
        self.inner.log(
            "ok",
            format!("Parlante: esperando al teléfono en el puerto {actual_port}"),
        );
        Ok(actual_port)
    }

    pub fn stop(&self) {
        let srv = self.listener.lock().unwrap().take();
        if srv.is_none() {
            return;
        }
        self.inner.stop.store(true, Ordering::SeqCst);
        self.drop_sessions();
        drop(srv);
        self.inner.kbps_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.inner.set_state("stopped", "");
        self.inner.log("idle", "Parlante detenido");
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
            .name("spk-session".to_string())
            .spawn(move || Self::session_loop(inner_c, conn, addr));
    }

    fn find_loopback_device(wanted: &str) -> Result<(cpal::Device, String), String> {
        let host = cpal::default_host();
        if !wanted.is_empty() {
            let mut devs = host
                .output_devices()
                .map_err(|e| format!("Error al listar salidas: {e}"))?;
            if let Some(dev) = devs.find(|d| d.name().is_ok_and(|n| n == wanted)) {
                return Ok((dev, wanted.to_string()));
            }
        }
        // La elegida puede no estar más (monitor desconectado, driver nuevo): la predeterminada sirve igual
        let dev = host
            .default_output_device()
            .ok_or_else(|| "No encontré la salida predeterminada de Windows.".to_string())?;
        let name = dev.name().unwrap_or_else(|_| "Predeterminada".to_string());
        Ok((dev, name))
    }

    fn session_loop(inner: Arc<Inner>, conn: Arc<SecureSocket>, addr: SocketAddr) {
        let peer = addr.ip().to_string();
        let mut connected = false;
        let result = Self::open_session(&inner, &conn, &peer).and_then(|(capture, wanted)| {
            connected = true;
            Self::stream(&inner, &conn, &capture, &wanted)
        });
        let stopping = inner.stop.load(Ordering::SeqCst);
        if let (Err(err), false) = (result, stopping) {
            let (level, verb) = if connected { ("warn", "desconectado") } else { ("error", "no se pudo iniciar") };
            inner.log(level, format!("Parlante: {peer} {verb} ({err})"));
        }
        conn.shutdown();
        let was_current = inner.current_session.lock().unwrap().take_if(|c| Arc::ptr_eq(c, &conn)).is_some();
        if connected && was_current && !stopping {
            inner.set_state("listening", "");
        }
    }

    /// Empieza a capturar y le dice al teléfono qué formato le va a llegar. Devuelve también la salida pedida.
    fn open_session(inner: &Inner, conn: &SecureSocket, peer: &str) -> Result<(Capture, String), String> {
        let _ = conn.set_nodelay(true);
        let _ = conn.set_write_timeout(Some(Duration::from_secs(5)));
        let wanted = inner.source.lock().unwrap().clone();
        let (dev, name) = Self::find_loopback_device(&wanted)?;
        if !wanted.is_empty() && name != wanted {
            inner.log("warn", format!("Parlante: no está la salida «{wanted}»; uso la predeterminada, «{name}»"));
        }
        let capture = Capture::start(&dev, name)?;
        conn.send_all(&capture.header()).map_err(|e| e.to_string())?;
        let format = capture.describe();
        inner.log("ok", format!("{peer} conectado como parlante · {} · {format}", capture.device));
        *inner.format_text.lock().unwrap() = format;
        inner.set_state("connected", peer);
        Ok((capture, wanted))
    }

    /// Manda lo capturado hasta que se detenga o llegue otra sesión. Con error, el teléfono reconecta y se reabre.
    fn stream(inner: &Inner, conn: &Arc<SecureSocket>, capture: &Capture, wanted: &str) -> Result<(), String> {
        let silence = vec![0u8; capture.chunk_bytes];
        let mut checked = Instant::now();
        let is_current = || inner.current_session.lock().unwrap().as_ref().is_some_and(|c| Arc::ptr_eq(c, conn));
        while !inner.stop.load(Ordering::SeqCst) && is_current() {
            if let Some(e) = capture.shared.lost.lock().unwrap().take() {
                return Err(format!("se perdió la salida capturada: {e}"));
            }
            // La captura queda atada a la salida que había al empezar: si cambió la predeterminada, se reabre
            if capture.device != wanted && checked.elapsed() >= Duration::from_secs(2) {
                checked = Instant::now();
                let now = cpal::default_host().default_output_device().and_then(|d| d.name().ok());
                if now.is_some_and(|n| n != capture.device) {
                    return Err("cambió la salida de Windows".to_string());
                }
            }
            let chunk = capture.shared.next(Duration::from_millis(CHUNK_MS as u64 * 2));
            let out = chunk.as_ref().unwrap_or(&silence);
            conn.send_all(out).map_err(|e| e.to_string())?;
            inner.note(peak(out), out.len());
        }
        Ok(())
    }
}

impl Drop for SpeakerEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corta_el_sonido_en_tramos_parejos_sin_perder_muestras() {
        let layout = Layout { in_ch: 6, channels: 2, chunk_bytes: 40 };
        // Avisos de cualquier largo, como los manda Windows
        let (mut pending, mut chunks, mut frame) = (Vec::new(), Vec::new(), 0i16);
        for len in [1, 7, 0, 33, 10, 52] {
            let data: Vec<i16> = (0..len).flat_map(|_| { frame += 1; [frame, -frame, 9, 9, 9, 9] }).collect();
            cut_chunks(&data, layout, |s| s, &mut pending, |c| chunks.push(c));
        }
        assert!(chunks.iter().all(|c| c.len() == 40) && pending.len() < 40);
        let all: Vec<u8> = chunks.into_iter().flatten().chain(pending).collect();
        let expected: Vec<u8> = (1..=103i16).flat_map(|f| [f, -f]).flat_map(i16::to_le_bytes).collect();
        assert_eq!(all, expected);
    }

    #[test]
    fn si_el_telefono_se_atrasa_se_tira_lo_mas_viejo() {
        let captured = Captured::default();
        (0..30u8).for_each(|n| captured.push(vec![n]));
        let got: Vec<u8> = std::iter::from_fn(|| captured.next(Duration::from_millis(1))).flatten().collect();
        assert_eq!(got, (5..30).collect::<Vec<u8>>());
    }

    #[test]
    fn el_pico_cuenta_los_dos_signos() {
        assert_eq!(peak(&[]), 0.0);
        assert_eq!(peak(&[0, 0, 0, 0xC0]), 0.5);
        assert_eq!(peak(&i16::MIN.to_le_bytes()), 1.0);
    }
}
