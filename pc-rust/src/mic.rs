//! Motor del receptor de audio de Mic Relay (sin interfaz).
//!
//! Entradas aceptadas:
//! - TCP `"MIC1"`: cabecera de 10 bytes (`>4sIBB`: magic, rate, canales, bits) y PCM 16-bit LE mono.
//! - TCP `"MIC2"`: igual + 1 byte de códec (`0 = PCM`, `1 = Opus`, `2 = Opus por UDP`).
//! - UDP: datagramas cifrados `b"MU" + seq(u16 BE) + paquete Opus` (48 kHz mono).

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::io::{self, ErrorKind};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use audiopus::coder::Decoder as OpusLibDecoder;
use audiopus::{Channels as OpusChannels, SampleRate as OpusSampleRate};
use cpal::traits::{DeviceTrait, HostTrait};

use crate::audio_recovery::{self, StreamEvent, StreamSignal};
use crate::auth::{self, ReplayWindow, SecureSocket};
use crate::net_common::{Emit, EngineEvent, TcpChannelServer, AUTH_FAIL, DEAD_PEER_TIMEOUT};
use crate::output::{self, Resampler};
use crate::voice_fx::VoiceChain;

pub const MAGIC_V1: &[u8; 4] = b"MIC1";
pub const MAGIC_V2: &[u8; 4] = b"MIC2";
pub const CODEC_PCM: u8 = 0;
pub const CODEC_OPUS: u8 = 1;
pub const CODEC_OPUS_UDP: u8 = 2;
pub const UDP_MAGIC: &[u8; 2] = b"MU";
pub const DEFAULT_PORT: u16 = 5005;
pub const UDP_IDLE_TIMEOUT: Duration = Duration::from_secs(3);
pub const OPUS_RATE: u32 = 48_000;
const REOPEN_PAUSE: Duration = Duration::from_secs(1);
const VALID_RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;

// ---------------------------------------------------------------------------
// Dispositivos
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDevice {
    pub index: usize,
    pub name: String,
    pub api: String,
}

impl OutputDevice {
    pub fn key(&self) -> String {
        format!("{}|{}", self.name, self.api)
    }

    pub fn label(&self) -> String {
        format!("{}  [{}]", self.name, self.api.replace("Windows ", ""))
    }

    pub fn is_cable(&self) -> bool {
        self.name.to_lowercase().contains("cable input")
    }
}

pub fn list_outputs() -> Vec<OutputDevice> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    for host_id in cpal::ALL_HOSTS {
        let Ok(host) = cpal::host_from_id(*host_id) else {
            continue;
        };
        let api_name = host_id.name().to_string();
        if api_name.contains("WDM-KS") {
            continue;
        }
        let Ok(devices) = host.output_devices() else {
            continue;
        };
        for dev in devices {
            if let Ok(name) = dev.name() {
                let api_display = if api_name == "WASAPI" {
                    "Windows WASAPI".to_string()
                } else {
                    api_name.clone()
                };
                out.push(OutputDevice {
                    index: idx,
                    name,
                    api: api_display,
                });
                idx += 1;
            }
        }
    }
    out
}

pub fn find_cable(devices: &[OutputDevice]) -> Option<OutputDevice> {
    let mut cables: Vec<&OutputDevice> = devices.iter().filter(|d| d.is_cable()).collect();
    cables.sort_by_key(|d| if d.api == "MME" { 0 } else { 1 });
    cables.first().map(|d| (*d).clone())
}

pub fn resolve_device(key: &str, devices: &[OutputDevice]) -> Option<OutputDevice> {
    if !key.is_empty() {
        if let Some(d) = devices.iter().find(|d| d.key() == key) {
            return Some(d.clone());
        }
        let name = key.split('|').next().unwrap_or("");
        return devices.iter().find(|d| d.name == name).cloned();
    }
    find_cable(devices)
}

fn find_cpal_output_device(target: &OutputDevice) -> Option<cpal::Device> {
    for host_id in cpal::ALL_HOSTS {
        let Ok(host) = cpal::host_from_id(*host_id) else {
            continue;
        };
        let Ok(devices) = host.output_devices() else {
            continue;
        };
        for dev in devices {
            if let Ok(name) = dev.name() {
                if name == target.name {
                    return Some(dev);
                }
            }
        }
    }
    None
}

/// Tono suave de 440 Hz durante `seconds` por la salida elegida (bloqueante).
pub fn play_test_tone(device: &OutputDevice, seconds: f32) -> Result<(), String> {
    let dev = find_cpal_output_device(device).ok_or_else(|| format!("No se encontró {}", device.name))?;
    let cfg = output::default_config(&dev)?;
    let rate = cfg.sample_rate().0 as f32;
    let mut tone = (0..(rate * seconds) as usize).map(move |i| {
        let t = i as f32 / rate;
        let envelope = (t * 20.0).min((seconds - t) * 20.0).clamp(0.0, 1.0);
        0.25 * (2.0 * PI * 440.0 * t).sin() * envelope
    });
    output::play(&dev, cfg, Duration::from_secs_f32(seconds + 0.5), move || tone.next())
}

/// Reproduce una grabación mono `i16` por la salida predeterminada de Windows.
pub fn play_pcm_default(samples: Arc<Vec<i16>>, in_rate: u32, stop_flag: Arc<AtomicBool>) -> Result<(), String> {
    let dev = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| "No hay dispositivo de salida predeterminado".to_string())?;
    let cfg = output::default_config(&dev)?;
    let step = f64::from(in_rate) / f64::from(cfg.sample_rate().0);
    let limit = Duration::from_secs_f64(samples.len() as f64 / f64::from(in_rate.max(1)) + 1.0);
    let mut at = 0.0f64;
    output::play(&dev, cfg, limit, move || {
        if stop_flag.load(Ordering::Relaxed) {
            return None;
        }
        let i = at as usize;
        let a = f32::from(*samples.get(i)?);
        let b = samples.get(i + 1).map_or(a, |&s| f32::from(s));
        let sample = a + (b - a) * (at - i as f64) as f32;
        at += step;
        Some(sample / 32768.0)
    })
}

// ---------------------------------------------------------------------------
// Búfer de jitter adaptativo
// ---------------------------------------------------------------------------

pub struct JitterBuffer {
    pub rate: u32,
    pub min_ms: u32,
    pub max_ms: u32,
    pub adaptive: bool,
    pub target_ms: u32,
    /// Veces que faltó audio; lo miran las pruebas del búfer.
    #[cfg_attr(not(test), allow(dead_code))]
    underruns: u64,
    buf: VecDeque<u8>,
    primed: bool,
    last_event: Instant,
}

impl JitterBuffer {
    pub fn new(rate: u32, min_ms: u32, max_ms: u32, adaptive: bool) -> Self {
        Self {
            rate,
            min_ms,
            max_ms: max_ms.max(min_ms),
            adaptive,
            target_ms: min_ms,
            underruns: 0,
            buf: VecDeque::new(),
            primed: false,
            last_event: Instant::now(),
        }
    }

    pub fn bytes_for_ms(&self, ms: u32) -> usize {
        let n = (self.rate as usize * 2 * ms as usize) / 1000;
        n - (n % 2)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    fn trim_overflow(&mut self) {
        let target = self.bytes_for_ms(self.target_ms);
        let limit = (target * 3).max(self.bytes_for_ms(80));
        if self.buf.len() > limit {
            let drop_n = self.buf.len() - target;
            self.buf.drain(..drop_n);
        }
    }

    pub fn push_i16(&mut self, samples: &[i16]) {
        for &s in samples {
            self.buf.extend(s.to_le_bytes());
        }
        self.trim_overflow();
    }

    pub fn pull_into(&mut self, samples: usize, out: &mut Vec<i16>) {
        if samples == 0 {
            return;
        }
        let nbytes = samples * 2;
        let now = Instant::now();
        if !self.primed {
            if self.buf.len() < self.bytes_for_ms(self.target_ms) {
                out.resize(out.len() + samples, 0);
                return;
            }
            self.primed = true;
        }
        if self.buf.len() < nbytes {
            let mut written = 0usize;
            while self.buf.len() >= 2 && written < samples {
                let b0 = self.buf.pop_front().unwrap();
                let b1 = self.buf.pop_front().unwrap();
                out.push(i16::from_le_bytes([b0, b1]));
                written += 1;
            }
            self.buf.clear();
            if written < samples {
                out.resize(out.len() + (samples - written), 0);
            }
            self.primed = false;
            self.underruns += 1;
            if self.adaptive {
                self.target_ms = self
                    .max_ms
                    .min(((self.target_ms as f64 * 1.4) as u32) + 10);
            }
            self.last_event = now;
            return;
        }
        if self.adaptive
            && self.target_ms > self.min_ms
            && now.duration_since(self.last_event) > Duration::from_secs(4)
        {
            self.target_ms = self.min_ms.max(self.target_ms.saturating_sub(5));
            self.last_event = now;
        }
        out.reserve(samples);
        for _ in 0..samples {
            let b0 = self.buf.pop_front().unwrap();
            let b1 = self.buf.pop_front().unwrap();
            out.push(i16::from_le_bytes([b0, b1]));
        }
    }
}

// ---------------------------------------------------------------------------
// Decodificador Opus
// ---------------------------------------------------------------------------

struct OpusDecoder {
    dec: OpusLibDecoder,
    last: Vec<i16>,
}

impl OpusDecoder {
    fn new() -> Result<Self, String> {
        let dec = OpusLibDecoder::new(OpusSampleRate::Hz48000, OpusChannels::Mono)
            .map_err(|e| format!("Opus init: {e:?}"))?;
        Ok(Self {
            dec,
            last: Vec::new(),
        })
    }

    fn decode(&mut self, payload: &[u8]) -> Result<Vec<i16>, String> {
        if payload.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = vec![0i16; 5760];
        let n = self
            .dec
            .decode(Some(payload), &mut out[..], false)
            .map_err(|e| format!("Opus decode: {e:?}"))?;
        out.truncate(n);
        if !out.is_empty() {
            self.last = out.clone();
        }
        Ok(out)
    }

    fn conceal(&self, lost: usize) -> Vec<i16> {
        let mut out = Vec::new();
        for i in 0..lost.min(3) {
            let factor = 0.6f32.powi((i + 1) as i32);
            for &s in &self.last {
                out.push((s as f32 * factor) as i16);
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Reproducción en vivo (CPAL o mock para tests)
// ---------------------------------------------------------------------------

pub trait PlaybackBackend: Send + Sync {
    fn push_pcm_bytes(&self, pcm_bytes: &[u8]);
    fn target_ms(&self) -> u32;
    fn close(&self);
}

struct CpalPlayback {
    buf: Arc<Mutex<JitterBuffer>>,
    engine: Arc<MicEngineInner>,
    rate: u32,
    signal: Arc<StreamSignal>,
    holder: Mutex<Option<JoinHandle<()>>>,
}

impl CpalPlayback {
    fn open(engine: Arc<MicEngineInner>, device: &OutputDevice, in_rate: u32) -> Result<Self, String> {
        let Some(cpal_dev) = find_cpal_output_device(device) else {
            return Err(format!("Dispositivo no disponible: {}", device.name));
        };
        Self::open_cpal_device(engine, cpal_dev, in_rate, false)
    }

    fn open_default_monitor(engine: Arc<MicEngineInner>, in_rate: u32) -> Result<Self, String> {
        let host = cpal::default_host();
        let cpal_dev = host
            .default_output_device()
            .ok_or_else(|| "No hay salida predeterminada para monitorear".to_string())?;
        Self::open_cpal_device(engine, cpal_dev, in_rate, true)
    }

    fn open_cpal_device(
        engine: Arc<MicEngineInner>,
        cpal_dev: cpal::Device,
        in_rate: u32,
        is_monitor: bool,
    ) -> Result<Self, String> {
        let buf = Arc::new(Mutex::new(JitterBuffer::new(
            in_rate,
            engine.latency_ms.load(Ordering::Relaxed),
            300,
            engine.adaptive.load(Ordering::Relaxed),
        )));
        let signal = Arc::new(StreamSignal::default());

        let (tx_ready, rx_ready) = std::sync::mpsc::channel::<Result<(), String>>();
        let buf_c = buf.clone();
        let eng_c = engine.clone();
        let signal_c = signal.clone();

        let holder = thread::Builder::new()
            .name(if is_monitor { "mic-monitor" } else { "mic-playback" }.to_string())
            .spawn(move || {
                Self::run_stream(cpal_dev, in_rate, buf_c, eng_c, signal_c, is_monitor, tx_ready);
            })
            .map_err(|e| format!("thread spawn: {e}"))?;

        match rx_ready.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let _ = holder.join();
                return Err(e);
            }
            Err(_) => {
                let _ = holder.join();
                return Err("No se pudo iniciar la salida de audio".to_string());
            }
        }

        Ok(Self {
            buf,
            engine,
            rate: in_rate,
            signal,
            holder: Mutex::new(Some(holder)),
        })
    }

    /// Dueño del stream: lo abre, y si el dispositivo se cae lo reabre hasta que vuelva o se cierre.
    fn run_stream(
        cpal_dev: cpal::Device,
        in_rate: u32,
        buf: Arc<Mutex<JitterBuffer>>,
        engine: Arc<MicEngineInner>,
        signal: Arc<StreamSignal>,
        is_monitor: bool,
        tx_ready: std::sync::mpsc::Sender<Result<(), String>>,
    ) {
        let name = cpal_dev.name().unwrap_or_default();
        let first = match Self::build_stream(&cpal_dev, in_rate, &buf, &engine, &signal, is_monitor) {
            Ok(stream) => stream,
            Err(msg) => {
                let _ = tx_ready.send(Err(msg));
                return;
            }
        };
        let _ = tx_ready.send(Ok(()));

        let reopen = || {
            let device = if is_monitor {
                cpal::default_host().default_output_device()
            } else {
                find_cpal_output_device(&OutputDevice {
                    index: 0,
                    name: name.clone(),
                    api: String::new(),
                })
            };
            let device = device.ok_or_else(|| "dispositivo no disponible".to_string())?;
            Self::build_stream(&device, in_rate, &buf, &engine, &signal, is_monitor)
        };
        audio_recovery::supervise(&signal, first, REOPEN_PAUSE, reopen, |event| match event {
            StreamEvent::Lost(e) => engine.log("error", format!("Se perdió la salida de audio «{name}» ({e}); reintentando")),
            StreamEvent::Recovered => engine.log("ok", "Salida de audio recuperada"),
        });
    }

    fn build_stream(
        cpal_dev: &cpal::Device,
        in_rate: u32,
        buf: &Arc<Mutex<JitterBuffer>>,
        engine: &Arc<MicEngineInner>,
        signal: &Arc<StreamSignal>,
        is_monitor: bool,
    ) -> Result<cpal::Stream, String> {
        let cfg = output::default_config(cpal_dev)?;
        let mut resampler = Resampler::new(in_rate, cfg.sample_rate().0);
        let (buf, engine, signal) = (buf.clone(), engine.clone(), signal.clone());
        let fill = move |out: &mut [f32]| {
            resampler.fill(out, |n, pending| match buf.lock() {
                Ok(mut jitter) => jitter.pull_into(n, pending),
                Err(_) => pending.resize(pending.len() + n, 0),
            });
            let muted = engine.muted.load(Ordering::Relaxed);
            let gain = if muted { 0.0 } else { f32::from_bits(engine.gain_bits.load(Ordering::Relaxed)) / 32768.0 };
            let mut peak = 0.0f32;
            for sample in out {
                *sample = (*sample * gain).clamp(-1.0, 1.0);
                peak = peak.max(sample.abs());
            }
            if !is_monitor {
                engine.note_peak(peak);
            }
        };
        output::open_mono(cpal_dev, cfg, fill, move |e| signal.fail(e.to_string()))
    }
}

/// Cada cuánto se vuelve a probar la salida para escucharse.
const MONITOR_RETRY: Duration = Duration::from_secs(3);

impl CpalPlayback {
    fn push_i16_slice(&self, samples: &mut Vec<i16>) {
        if samples.is_empty() {
            return;
        }
        let scope_raw = self.engine.scope_on.load(Ordering::Relaxed).then(|| samples.clone());
        let rec_active = self.engine.rec.lock().map(|r| r.active).unwrap_or(false);
        if rec_active {
            let fx = self.engine.chain.process_i16(samples, self.rate);
            self.engine.maybe_record(samples, &fx, self.rate);
            *samples = fx;
        } else {
            self.engine.chain.process_i16_in_place(samples, self.rate);
        }
        if let Some(raw) = scope_raw {
            if let Ok(mut scope) = self.engine.scope.lock() {
                scope.push(&raw, samples, self.rate);
            }
        }
        if let Ok(mut jb) = self.buf.lock() {
            jb.push_i16(samples);
        }
        if self.engine.monitor_enabled.load(Ordering::Relaxed) {
            let mut guard = self.engine.monitor_pb.lock().unwrap();
            let need_open = match guard.as_ref() {
                Some(m) => m.rate != self.rate,
                None => true,
            };
            let mut failed = self.engine.monitor_failed.lock().unwrap();
            // Abrir la salida tarda: si falló, no se insiste con cada paquete porque entrecorta el sonido
            if need_open && failed.is_none_or(|at| at.elapsed() >= MONITOR_RETRY) {
                if let Some(old) = guard.take() {
                    old.close();
                }
                *failed = Some(Instant::now());
                if let Ok(pb) = CpalPlayback::open_default_monitor(self.engine.clone(), self.rate) {
                    *guard = Some(Arc::new(pb));
                    *failed = None;
                }
            }
            if let Some(mon) = guard.as_ref() {
                if let Ok(mut jb) = mon.buf.lock() {
                    jb.push_i16(samples);
                }
            }
        }
    }
}

impl PlaybackBackend for CpalPlayback {
    fn push_pcm_bytes(&self, pcm_bytes: &[u8]) {
        if pcm_bytes.is_empty() {
            return;
        }
        let mut samples: Vec<i16> = pcm_bytes
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        self.push_i16_slice(&mut samples);
    }

    fn target_ms(&self) -> u32 {
        self.buf.lock().map(|b| b.target_ms).unwrap_or(0)
    }

    
    fn close(&self) {
        self.signal.close();
        if let Some(h) = self.holder.lock().unwrap().take() {
            let _ = h.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Motor principal del micrófono
// ---------------------------------------------------------------------------

struct UdpBinding {
    key: [u8; 32],
    ip: std::net::IpAddr,
    window: Mutex<ReplayWindow>,
    last_rx: Mutex<Instant>,
}

struct RecordingState {
    active: bool,
    until: Instant,
    raw: Vec<i16>,
    fx: Vec<i16>,
    rate: u32,
}

/// Nivel de 20 ms de audio antes y después de los efectos, para dibujar la onda.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScopeBlock {
    pub raw_peak: f32,
    pub raw_rms: f32,
    pub fx_peak: f32,
    pub fx_rms: f32,
}

/// Arma bloques parejos de 20 ms aunque los paquetes lleguen de otro tamaño.
#[derive(Default)]
struct Scope {
    count: usize,
    raw_peak: f32,
    raw_sum: f32,
    fx_peak: f32,
    fx_sum: f32,
    ready: Vec<ScopeBlock>,
}

/// Si la ventana deja de pedirlos, no se acumulan más que estos (4 s).
const SCOPE_PENDING: usize = 200;

impl Scope {
    fn push(&mut self, raw: &[i16], fx: &[i16], rate: u32) {
        let size = (rate as usize / 50).max(1);
        for (&r, &f) in raw.iter().zip(fx) {
            let (r, f) = (f32::from(r) / 32768.0, f32::from(f) / 32768.0);
            self.raw_peak = self.raw_peak.max(r.abs());
            self.fx_peak = self.fx_peak.max(f.abs());
            self.raw_sum += r * r;
            self.fx_sum += f * f;
            self.count += 1;
            if self.count >= size {
                let n = self.count as f32;
                let block = ScopeBlock {
                    raw_peak: self.raw_peak,
                    raw_rms: (self.raw_sum / n).sqrt(),
                    fx_peak: self.fx_peak,
                    fx_rms: (self.fx_sum / n).sqrt(),
                };
                let mut ready = std::mem::take(&mut self.ready);
                if ready.len() >= SCOPE_PENDING {
                    ready.remove(0);
                }
                ready.push(block);
                *self = Scope { ready, ..Scope::default() };
            }
        }
    }
}

type PlaybackFactory =
    Arc<dyn Fn(Arc<MicEngineInner>, &OutputDevice, u32) -> Result<Arc<dyn PlaybackBackend>, String> + Send + Sync>;

pub struct MicEngineInner {
    emit: Emit,
    pub gain_bits: AtomicU32,
    pub muted: AtomicBool,
    pub latency_ms: AtomicU32,
    pub adaptive: AtomicBool,
    pub chain: Arc<VoiceChain>,
    stop: AtomicBool,
    monitor_enabled: AtomicBool,
    monitor_pb: Mutex<Option<Arc<CpalPlayback>>>,
    monitor_failed: Mutex<Option<Instant>>,
    peak_bits: AtomicU32,
    bytes_rx: AtomicU64,
    bytes_t0: Mutex<Instant>,
    kbps_bits: AtomicU32,
    lost: AtomicU64,
    state: Mutex<String>,
    mode_name: Mutex<String>,
    device: Mutex<Option<OutputDevice>>,
    playback: Mutex<Option<Arc<dyn PlaybackBackend>>>,
    session_lock: Mutex<()>,
    current_session: Mutex<Option<Arc<SecureSocket>>>,
    udp_bind: Mutex<Option<Arc<UdpBinding>>>,
    rec: Mutex<RecordingState>,
    scope_on: AtomicBool,
    scope: Mutex<Scope>,
    playback_factory: PlaybackFactory,
}

impl MicEngineInner {
    fn log(&self, level: &str, text: impl Into<String>) {
        (self.emit)(EngineEvent::Log {
            level: level.to_string(),
            text: text.into(),
        });
    }

    fn set_state(&self, state: &str, detail: &str) {
        *self.state.lock().unwrap() = state.to_string();
        (self.emit)(EngineEvent::MicState {
            state: state.to_string(),
            detail: detail.to_string(),
        });
    }

    fn note_peak(&self, peak: f32) {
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

    fn maybe_record(&self, raw: &[i16], fx: &[i16], rate: u32) {
        let emit_done = {
            let mut r = self.rec.lock().unwrap();
            if !r.active {
                return;
            }
            r.rate = rate;
            r.raw.extend_from_slice(raw);
            r.fx.extend_from_slice(fx);
            if Instant::now() >= r.until {
                r.active = false;
                true
            } else {
                false
            }
        };
        if emit_done {
            (self.emit)(EngineEvent::RecordDone);
        }
    }
}

pub struct MicEngine {
    inner: Arc<MicEngineInner>,
    tcp_server: Mutex<Option<TcpChannelServer>>,
    udp_thread: Mutex<Option<JoinHandle<()>>>,
}

impl MicEngine {
    pub fn new(emit: Emit) -> Self {
        let factory: PlaybackFactory = Arc::new(|eng, dev, rate| {
            Ok(Arc::new(CpalPlayback::open(eng, dev, rate)?))
        });
        Self::with_factory(emit, factory)
    }

    fn with_factory(emit: Emit, playback_factory: PlaybackFactory) -> Self {
        Self {
            inner: Arc::new(MicEngineInner {
                emit,
                gain_bits: AtomicU32::new(1.0f32.to_bits()),
                muted: AtomicBool::new(false),
                latency_ms: AtomicU32::new(40),
                adaptive: AtomicBool::new(true),
                chain: Arc::new(VoiceChain::new()),
                stop: AtomicBool::new(false),
                monitor_enabled: AtomicBool::new(false),
                monitor_pb: Mutex::new(None),
                monitor_failed: Mutex::new(None),
                peak_bits: AtomicU32::new(0.0f32.to_bits()),
                bytes_rx: AtomicU64::new(0),
                bytes_t0: Mutex::new(Instant::now()),
                kbps_bits: AtomicU32::new(0.0f32.to_bits()),
                lost: AtomicU64::new(0),
                state: Mutex::new("stopped".to_string()),
                mode_name: Mutex::new(String::new()),
                device: Mutex::new(None),
                playback: Mutex::new(None),
                session_lock: Mutex::new(()),
                current_session: Mutex::new(None),
                udp_bind: Mutex::new(None),
                rec: Mutex::new(RecordingState {
                    active: false,
                    until: Instant::now(),
                    raw: Vec::new(),
                    fx: Vec::new(),
                    rate: OPUS_RATE,
                }),
                scope_on: AtomicBool::new(false),
                scope: Mutex::new(Scope::default()),
                playback_factory,
            }),
            tcp_server: Mutex::new(None),
            udp_thread: Mutex::new(None),
        }
    }

    pub fn chain(&self) -> Arc<VoiceChain> {
        self.inner.chain.clone()
    }

    pub fn set_gain(&self, gain: f32) {
        self.inner.gain_bits.store(gain.to_bits(), Ordering::Relaxed);
    }

    pub fn set_muted(&self, muted: bool) {
        self.inner.muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_monitor(&self, enabled: bool) {
        self.inner.monitor_enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            if let Some(mon) = self.inner.monitor_pb.lock().unwrap().take() {
                mon.close();
            }
        }
    }

    pub fn is_monitoring(&self) -> bool {
        self.inner.monitor_enabled.load(Ordering::Relaxed)
    }

    pub fn set_latency_ms(&self, ms: u32) {
        self.inner.latency_ms.store(ms, Ordering::Relaxed);
    }

    pub fn set_adaptive(&self, adaptive: bool) {
        self.inner.adaptive.store(adaptive, Ordering::Relaxed);
    }

    pub fn state(&self) -> String {
        self.inner.state.lock().unwrap().clone()
    }

    pub fn mode_name(&self) -> String {
        self.inner.mode_name.lock().unwrap().clone()
    }

    pub fn kbps(&self) -> f32 {
        f32::from_bits(self.inner.kbps_bits.load(Ordering::Relaxed))
    }

    pub fn lost(&self) -> u64 {
        self.inner.lost.load(Ordering::Relaxed)
    }

    pub fn buffer_ms(&self) -> u32 {
        self.inner
            .playback
            .lock()
            .unwrap()
            .as_ref()
            .map(|p| p.target_ms())
            .unwrap_or(0)
    }

    /// La onda del editor de voz: solo se mide mientras se está mirando.
    pub fn set_scope(&self, on: bool) {
        if self.inner.scope_on.swap(on, Ordering::Relaxed) != on {
            *self.inner.scope.lock().unwrap() = Scope::default();
        }
    }

    pub fn take_scope(&self) -> Vec<ScopeBlock> {
        std::mem::take(&mut self.inner.scope.lock().unwrap().ready)
    }

    pub fn start_record(&self, seconds: f32) {
        let mut r = self.inner.rec.lock().unwrap();
        r.raw.clear();
        r.fx.clear();
        r.until = Instant::now() + Duration::from_secs_f32(seconds.max(0.0));
        r.active = true;
    }

    pub fn is_recording(&self) -> bool {
        self.inner.rec.lock().unwrap().active
    }

    pub fn stop_record(&self) {
        let mut r = self.inner.rec.lock().unwrap();
        r.active = false;
    }

    pub fn has_recording(&self) -> bool {
        let r = self.inner.rec.lock().unwrap();
        !r.active && !r.raw.is_empty()
    }

    pub fn recording(&self) -> Option<(Vec<i16>, Vec<i16>, u32)> {
        let r = self.inner.rec.lock().unwrap();
        if r.active || r.raw.is_empty() {
            return None;
        }
        Some((r.raw.clone(), r.fx.clone(), r.rate))
    }

    pub fn take_level(&self) -> f32 {
        {
            let mut t0 = self.inner.bytes_t0.lock().unwrap();
            let elapsed = t0.elapsed().as_secs_f32();
            if elapsed >= 1.0 {
                let bytes = self.inner.bytes_rx.swap(0, Ordering::Relaxed);
                let kbps = (bytes as f32) * 8.0 / 1000.0 / elapsed;
                self.inner.kbps_bits.store(kbps.to_bits(), Ordering::Relaxed);
                *t0 = Instant::now();
            }
        }
        let bits = self.inner.peak_bits.swap(0.0f32.to_bits(), Ordering::Relaxed);
        f32::from_bits(bits)
    }

    pub fn start(&self, port: u16, device: Option<OutputDevice>) -> io::Result<u16> {
        let mut tcp_guard = self.tcp_server.lock().unwrap();
        if let Some(srv) = tcp_guard.as_ref() {
            return Ok(srv.local_port);
        }
        let Some(dev) = device else {
            return Err(io::Error::new(
                ErrorKind::NotFound,
                "No hay salida de audio elegida (instalá VB-Cable o elegí una en Micrófono).",
            ));
        };

        self.inner.stop.store(false, Ordering::SeqCst);
        self.inner.lost.store(0, Ordering::Relaxed);
        *self.inner.device.lock().unwrap() = Some(dev.clone());

        let inner_ok = self.inner.clone();
        let dev_ok = dev.clone();
        let inner_fail = self.inner.clone();

        let srv = TcpChannelServer::bind_and_start(
            port,
            "mic",
            move |conn, addr| {
                Self::start_session(&inner_ok, conn, addr, dev_ok.clone());
            },
            move |peer| {
                inner_fail.log("warn", format!("{peer}: {AUTH_FAIL}"));
            },
        )?;
        let actual_port = srv.local_port;

        // Abrir socket UDP en el mismo puerto
        let udp_sock = match UdpSocket::bind(("0.0.0.0", actual_port)) {
            Ok(s) => {
                let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
                Some(s)
            }
            Err(e) => {
                self.inner.log(
                    "warn",
                    format!("UDP no disponible en el puerto {actual_port} ({e})"),
                );
                None
            }
        };

        *tcp_guard = Some(srv);
        drop(tcp_guard);

        if let Some(udp) = udp_sock {
            let inner_u = self.inner.clone();
            let dev_u = dev.clone();
            let handle = thread::Builder::new()
                .name("mic-udp".to_string())
                .spawn(move || Self::udp_loop(inner_u, udp, dev_u))
                .ok();
            *self.udp_thread.lock().unwrap() = handle;
        }

        self.inner.set_state("listening", &format!("puerto {actual_port}"));
        self.inner.log(
            "ok",
            format!(
                "Escuchando en el puerto {actual_port} (TCP y UDP) · salida: {}",
                dev.name
            ),
        );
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
        if let Some(h) = self.udp_thread.lock().unwrap().take() {
            let _ = h.join();
        }
        if let Some(pb) = self.inner.playback.lock().unwrap().take() {
            pb.close();
        }
        if let Some(mon) = self.inner.monitor_pb.lock().unwrap().take() {
            mon.close();
        }
        *self.inner.mode_name.lock().unwrap() = String::new();
        self.inner.kbps_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.inner.set_state("stopped", "");
        self.inner.log("idle", "Receptor detenido");
    }

    pub fn drop_sessions(&self) {
        let _guard = self.inner.session_lock.lock().unwrap();
        *self.inner.udp_bind.lock().unwrap() = None;
        if let Some(sess) = self.inner.current_session.lock().unwrap().take() {
            sess.shutdown();
        }
    }

    fn start_session(
        inner: &Arc<MicEngineInner>,
        conn: Arc<SecureSocket>,
        addr: SocketAddr,
        device: OutputDevice,
    ) {
        let _guard = inner.session_lock.lock().unwrap();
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
            .name("mic-session".to_string())
            .spawn(move || Self::session_loop(inner_c, conn, addr, device));
    }

    fn session_loop(inner: Arc<MicEngineInner>, conn: Arc<SecureSocket>, addr: SocketAddr, device: OutputDevice) {
        let peer = addr.ip().to_string();
        let mut connected = false;
        let result = Self::read_format(&inner, &conn, &peer).and_then(|format| match format {
            None => Ok(()),
            Some((_, CODEC_OPUS_UDP)) => {
                connected = true;
                Self::hold_udp(&inner, &conn, addr);
                Ok(())
            }
            Some((rate, codec)) => {
                let live = LivePlayback::open(&inner, &device, rate)?;
                connected = true;
                let mode = if codec == CODEC_OPUS { "Opus · TCP" } else { "PCM · TCP" };
                *inner.mode_name.lock().unwrap() = mode.to_string();
                inner.set_state("connected", &peer);
                inner.log("ok", format!("{peer} conectado ({rate} Hz, {mode})"));
                if codec == CODEC_OPUS {
                    Self::stream_opus(&inner, &conn, &live.playback)
                } else {
                    Self::stream_pcm(&inner, &conn, &live.playback)
                }
            }
        });
        let stopping = inner.stop.load(Ordering::SeqCst);
        if let (Err(err), false) = (result, stopping) {
            inner.log("warn", format!("{peer} desconectado ({err})"));
        }
        conn.shutdown();
        let was_current = inner.current_session.lock().unwrap().take_if(|c| Arc::ptr_eq(c, &conn)).is_some();
        if connected && was_current && !stopping {
            inner.set_state("listening", "");
        }
    }

    /// Frecuencia y códec de la cabecera. `None` si no es audio que se pueda reproducir.
    fn read_format(inner: &MicEngineInner, conn: &SecureSocket, peer: &str) -> Result<Option<(u32, u8)>, String> {
        let _ = conn.set_nodelay(true);
        let _ = conn.set_read_timeout(Some(DEAD_PEER_TIMEOUT));
        let mut head = [0u8; 10];
        conn.read_exact(&mut head).map_err(|e| e.to_string())?;
        let mut codec = [CODEC_PCM];
        if head.starts_with(MAGIC_V2) {
            conn.read_exact(&mut codec).map_err(|e| e.to_string())?;
        } else if !head.starts_with(MAGIC_V1) {
            inner.log("warn", format!("{peer}: cabecera no válida, descartado"));
            return Ok(None);
        }
        let rate = u32::from_be_bytes([head[4], head[5], head[6], head[7]]);
        let known = matches!(codec[0], CODEC_PCM | CODEC_OPUS | CODEC_OPUS_UDP);
        if known && VALID_RATES.contains(&rate) && head[8..] == [1, 16] {
            return Ok(Some((rate, codec[0])));
        }
        inner.log("warn", format!("{peer}: formato de audio no soportado, descartado"));
        Ok(None)
    }

    fn hold_udp(inner: &Arc<MicEngineInner>, conn: &Arc<SecureSocket>, addr: SocketAddr) {
        let peer = addr.ip().to_string();
        let bind = Arc::new(UdpBinding {
            key: conn.udp_key,
            ip: addr.ip(),
            window: Mutex::new(ReplayWindow::new(256)),
            last_rx: Mutex::new(Instant::now()),
        });
        *inner.mode_name.lock().unwrap() = "Opus · UDP".to_string();
        *inner.udp_bind.lock().unwrap() = Some(bind.clone());
        inner.set_state("connected", &peer);
        inner.log("ok", format!("{peer} conectado (Opus por UDP)"));

        let _ = conn.set_read_timeout(Some(Duration::from_secs(1)));
        let mut buf = [0u8; 64];
        while !inner.stop.load(Ordering::SeqCst) {
            match conn.recv(&mut buf) {
                Ok(0) => {
                    if !inner.stop.load(Ordering::SeqCst) {
                        inner.log("warn", format!("{peer} desconectado (el teléfono cerró la conexión)"));
                    }
                    break;
                }
                Ok(_) => {}
                Err(e)
                    if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut =>
                {
                    let last = *bind.last_rx.lock().unwrap();
                    if last.elapsed() > DEAD_PEER_TIMEOUT {
                        if !inner.stop.load(Ordering::SeqCst) {
                            inner.log("warn", format!("{peer} desconectado (dejó de enviar audio por UDP)"));
                        }
                        break;
                    }
                }
                Err(e) => {
                    if !inner.stop.load(Ordering::SeqCst) {
                        inner.log("warn", format!("{peer} desconectado ({e})"));
                    }
                    break;
                }
            }
        }

        let mut ub = inner.udp_bind.lock().unwrap();
        if ub.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, &bind)) {
            *ub = None;
        }
    }

    fn stream_pcm(
        inner: &Arc<MicEngineInner>,
        conn: &Arc<SecureSocket>,
        pb: &Arc<dyn PlaybackBackend>,
    ) -> Result<(), String> {
        let mut carry: Option<u8> = None;
        let mut buf = [0u8; 4096];
        let mut data = Vec::with_capacity(4097);
        loop {
            let n = conn.recv(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("el teléfono cerró la conexión".to_string());
            }
            inner.bytes_rx.fetch_add(n as u64, Ordering::Relaxed);
            data.clear();
            if let Some(b) = carry.take() {
                data.push(b);
            }
            data.extend_from_slice(&buf[..n]);
            let even = data.len() - (data.len() % 2);
            if even < data.len() {
                carry = Some(data[even]);
            }
            if even > 0 {
                pb.push_pcm_bytes(&data[..even]);
            }
        }
    }

    fn stream_opus(
        inner: &Arc<MicEngineInner>,
        conn: &Arc<SecureSocket>,
        pb: &Arc<dyn PlaybackBackend>,
    ) -> Result<(), String> {
        let mut dec = OpusDecoder::new()?;
        let mut len_buf = [0u8; 2];
        let mut payload = Vec::with_capacity(512);
        let mut pcm_bytes = Vec::with_capacity(1920);
        loop {
            conn.read_exact(&mut len_buf).map_err(|e| e.to_string())?;
            let length = u16::from_be_bytes(len_buf) as usize;
            payload.resize(length, 0);
            conn.read_exact(&mut payload).map_err(|e| e.to_string())?;
            inner
                .bytes_rx
                .fetch_add((length + 2) as u64, Ordering::Relaxed);
            if let Ok(samples) = dec.decode(&payload) {
                pcm_bytes.clear();
                for s in samples {
                    pcm_bytes.extend_from_slice(&s.to_le_bytes());
                }
                pb.push_pcm_bytes(&pcm_bytes);
            }
        }
    }

    fn udp_loop(inner: Arc<MicEngineInner>, sock: UdpSocket, device: OutputDevice) {
        let mut session: Option<UdpSession> = None;
        let mut buf = [0u8; 4096];
        while !inner.stop.load(Ordering::SeqCst) {
            let (n, addr) = match sock.recv_from(&mut buf) {
                Ok(received) => received,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    let bind = inner.udp_bind.lock().unwrap().clone();
                    if session.as_ref().is_some_and(|s| !s.is_alive(bind.as_ref())) {
                        session = None;
                    }
                    continue;
                }
                // Un datagrama más grande que el búfer (WSAEMSGSIZE), de cualquier equipo, no puede cortar el audio
                Err(e) if e.raw_os_error() == Some(10040) => continue,
                Err(_) => {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
            };
            let Some(bind) = inner.udp_bind.lock().unwrap().clone().filter(|b| b.ip == addr.ip()) else {
                continue;
            };
            let Some(plain) = bind.open(&buf[..n]) else {
                continue;
            };
            // Llegan datos aunque la salida no abra: si no, a los 10 s se cortaba el control y el celular reconectaba sin fin
            *bind.last_rx.lock().unwrap() = Instant::now();
            if !session.as_ref().is_some_and(|s| Arc::ptr_eq(&s.bind, &bind)) {
                // La anterior suelta la salida antes de abrir la nueva
                session = None;
                match UdpSession::open(&inner, &device, bind) {
                    Ok(opened) => session = Some(opened),
                    Err(e) => {
                        inner.log("error", format!("Error de audio: {e}"));
                        thread::sleep(Duration::from_secs(1));
                    }
                }
            }
            if let Some(session) = &mut session {
                inner.bytes_rx.fetch_add(plain.len() as u64, Ordering::Relaxed);
                session.play(&plain);
            }
        }
    }
}

impl UdpBinding {
    /// El contenido de un datagrama del teléfono, si es auténtico, nuevo y de audio.
    fn open(&self, datagram: &[u8]) -> Option<Vec<u8>> {
        let (counter, plain) = auth::udp_open(datagram, &self.key)?;
        let fresh = self.window.lock().unwrap().accept(counter);
        (fresh && plain.len() >= 5 && plain.starts_with(UDP_MAGIC)).then_some(plain)
    }
}

/// La salida que está sonando. Al soltarla se cierra.
struct LivePlayback {
    inner: Arc<MicEngineInner>,
    playback: Arc<dyn PlaybackBackend>,
}

impl LivePlayback {
    fn open(inner: &Arc<MicEngineInner>, device: &OutputDevice, rate: u32) -> Result<Self, String> {
        let playback = (inner.playback_factory)(inner.clone(), device, rate)?;
        *inner.playback.lock().unwrap() = Some(playback.clone());
        Ok(Self { inner: inner.clone(), playback })
    }
}

impl Drop for LivePlayback {
    fn drop(&mut self) {
        self.playback.close();
        self.inner.playback.lock().unwrap().take_if(|p| Arc::ptr_eq(p, &self.playback));
    }
}

/// El audio por UDP de una conexión, con su salida abierta.
struct UdpSession {
    bind: Arc<UdpBinding>,
    live: LivePlayback,
    decoder: OpusDecoder,
    last_seq: Option<u16>,
}

impl UdpSession {
    fn open(inner: &Arc<MicEngineInner>, device: &OutputDevice, bind: Arc<UdpBinding>) -> Result<Self, String> {
        let decoder = OpusDecoder::new()?;
        let live = LivePlayback::open(inner, device, OPUS_RATE)?;
        Ok(Self { bind, live, decoder, last_seq: None })
    }

    fn is_alive(&self, current: Option<&Arc<UdpBinding>>) -> bool {
        current.is_some_and(|b| Arc::ptr_eq(b, &self.bind))
            && self.bind.last_rx.lock().unwrap().elapsed() <= UDP_IDLE_TIMEOUT
    }

    /// Descarta los que llegan tarde y disimula los que faltan.
    fn play(&mut self, plain: &[u8]) {
        let seq = u16::from_be_bytes([plain[2], plain[3]]);
        let gap = self.last_seq.map_or(0, |last| seq.wrapping_sub(last).wrapping_sub(1));
        if gap >= 0x8000 {
            return;
        }
        self.last_seq = Some(seq);
        let mut samples = Vec::new();
        if gap > 0 {
            self.live.inner.lost.fetch_add(u64::from(gap), Ordering::Relaxed);
            samples.extend(self.decoder.conceal(usize::from(gap)));
        }
        if let Ok(decoded) = self.decoder.decode(&plain[4..]) {
            samples.extend(decoded);
        }
        let bytes: Vec<u8> = samples.into_iter().flat_map(i16::to_le_bytes).collect();
        self.live.playback.push_pcm_bytes(&bytes);
    }
}

impl Drop for MicEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net_common::noop_emit;

    #[test]
    fn scope_agrupa_en_bloques_de_20_ms() {
        let mut scope = Scope::default();
        // Paquetes de 10 ms: recién con dos se completa un bloque
        scope.push(&[16384; 480], &[8192; 480], 48_000);
        assert!(scope.ready.is_empty());
        scope.push(&[-16384; 480], &[0; 480], 48_000);
        assert_eq!(scope.ready.len(), 1);
        let block = scope.ready[0];
        assert_eq!((block.raw_peak, block.fx_peak), (0.5, 0.25));
        assert!((block.raw_rms - 0.5).abs() < 1e-3);
        assert!(block.fx_rms < 0.25);

        scope.push(&vec![0; 960 * 500], &vec![0; 960 * 500], 48_000);
        assert_eq!(scope.ready.len(), SCOPE_PENDING);
    }

    const RATE: u32 = 48_000;

    #[test]
    fn test_devices_find_and_resolve() {
        let speakers = OutputDevice {
            index: 0,
            name: "Speakers (Realtek)".to_string(),
            api: "Windows WASAPI".to_string(),
        };
        let cable_wasapi = OutputDevice {
            index: 1,
            name: "CABLE Input (VB-Audio Virtual Cable)".to_string(),
            api: "Windows WASAPI".to_string(),
        };
        let cable_mme = OutputDevice {
            index: 2,
            name: "CABLE Input (VB-Audio Virtual C".to_string(),
            api: "MME".to_string(),
        };
        let devices = vec![speakers.clone(), cable_wasapi.clone(), cable_mme.clone()];

        assert_eq!(
            cable_wasapi.key(),
            "CABLE Input (VB-Audio Virtual Cable)|Windows WASAPI"
        );
        assert!(cable_wasapi.label().ends_with("[WASAPI]"));
        assert!(cable_mme.is_cable());
        assert!(!speakers.is_cable());
        assert_eq!(find_cable(&devices), Some(cable_mme.clone()));
        assert_eq!(find_cable(std::slice::from_ref(&speakers)), None);
        assert_eq!(resolve_device(&speakers.key(), &devices), Some(speakers.clone()));
        assert_eq!(
            resolve_device("Speakers (Realtek)|MME", &devices),
            Some(speakers)
        );
        assert_eq!(resolve_device("Auriculares|MME", &devices), None);
        assert_eq!(resolve_device("", &devices), Some(cable_mme));
    }

    #[test]
    fn test_jitter_buffer_behavior() {
        let ms = |n: u32| (RATE / 1000 * n) as usize;
        let pull = |b: &mut JitterBuffer, n: usize| {
            let mut out = Vec::new();
            b.pull_into(n, &mut out);
            assert_eq!(out.len(), n);
            out
        };

        // Hasta juntar el colchón, silencio
        let mut buf = JitterBuffer::new(RATE, 40, 300, true);
        buf.push_i16(&vec![1; ms(10)]);
        assert_eq!(pull(&mut buf, 2), [0, 0]);

        let mut buf = JitterBuffer::new(RATE, 20, 300, false);
        let data: Vec<i16> = (0..ms(40) as i16).collect();
        buf.push_i16(&data);
        assert_eq!(pull(&mut buf, 50), data[..50]);
        assert_eq!(pull(&mut buf, 50), data[50..100]);

        // Si falta audio: lo que había, silencio, y un colchón más grande solo si es adaptativo
        for adaptive in [true, false] {
            let mut buf = JitterBuffer::new(RATE, 20, 300, adaptive);
            buf.push_i16(&vec![7; ms(20)]);
            let out = pull(&mut buf, ms(30));
            assert!(out[..ms(20)].iter().all(|&v| v == 7) && out[ms(20)..].iter().all(|&v| v == 0));
            assert_eq!((buf.underruns, buf.target_ms > 20), (1, adaptive));
        }

        let mut buf = JitterBuffer::new(RATE, 20, 50, true);
        for _ in 0..20 {
            buf.push_i16(&vec![0; ms(buf.target_ms)]);
            pull(&mut buf, 5_000);
        }
        assert_eq!(buf.target_ms, 50);

        // Demasiado audio junto: se descarta para no acumular demora
        let mut buf = JitterBuffer::new(RATE, 40, 300, false);
        buf.push_i16(&vec![0; ms(500)]);
        assert_eq!(buf.len(), ms(40) * 2);

        assert_eq!(JitterBuffer::new(44_100, 7, 300, true).bytes_for_ms(7) % 2, 0);
    }

    #[test]
    fn test_recording_keeps_raw_and_fx() {
        let eng = MicEngine::new(noop_emit());
        eng.start_record(0.0);
        eng.inner.maybe_record(&[1, 2, 3], &[4, 5, 6], 48_000);
        assert_eq!(
            eng.recording(),
            Some((vec![1, 2, 3], vec![4, 5, 6], 48_000))
        );
    }

    struct FakePlayback {
        data: Mutex<Vec<u8>>,
        closed: AtomicBool,
    }

    impl PlaybackBackend for FakePlayback {
        fn push_pcm_bytes(&self, pcm_bytes: &[u8]) {
            self.data.lock().unwrap().extend_from_slice(pcm_bytes);
        }
        fn target_ms(&self) -> u32 {
            40
        }
                fn close(&self) {
            self.closed.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn test_invalid_rate_is_rejected_before_opening_audio() {
        let _guard = auth::test_global_key_guard();
        let key_str = auth::new_key();
        auth::set_key(&key_str);
        let key = auth::decode_key(&key_str).unwrap();

        let opened = Arc::new(AtomicBool::new(false));
        let opened_c = opened.clone();
        let eng = MicEngine::with_factory(
            noop_emit(),
            Arc::new(move |_, _, _| {
                opened_c.store(true, Ordering::SeqCst);
                Err("no debería abrirse".to_string())
            }),
        );
        let dev = OutputDevice {
            index: 0,
            name: "CABLE Input".to_string(),
            api: "MME".to_string(),
        };
        let port = eng.start(0, Some(dev)).unwrap();

        for rate in [0u32, 7_999, 192_001, u32::MAX] {
            let sock = auth::client_handshake(
                std::net::TcpStream::connect(("127.0.0.1", port)).unwrap(),
                "mic",
                &key,
            )
            .unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut hdr = MAGIC_V1.to_vec();
            hdr.extend_from_slice(&rate.to_be_bytes());
            hdr.extend_from_slice(&[1, 16]);
            sock.send_all(&hdr).unwrap();
            // La PC corta la conexión (cierre limpio o reset)
            assert!(matches!(sock.recv(&mut [0u8; 1]), Ok(0) | Err(_)), "rate={rate}");
        }
        assert!(!opened.load(Ordering::SeqCst));
        eng.stop();
    }

    /// Un paquete perdido, uno repetido y basura de otro equipo no cortan el audio por UDP.
    #[test]
    fn el_audio_por_udp_aguanta_una_red_con_problemas() {
        let _guard = auth::test_global_key_guard();
        let key_str = auth::new_key();
        auth::set_key(&key_str);
        let key = auth::decode_key(&key_str).unwrap();
        let heard = Arc::new(FakePlayback { data: Mutex::new(Vec::new()), closed: AtomicBool::new(false) });
        let output = heard.clone();
        let eng = MicEngine::with_factory(noop_emit(), Arc::new(move |_, _, _| Ok(output.clone())));
        let dev = OutputDevice { index: 0, name: "CABLE Input".to_string(), api: "MME".to_string() };
        let port = eng.start(0, Some(dev)).unwrap();
        let conn = auth::client_handshake(std::net::TcpStream::connect(("127.0.0.1", port)).unwrap(), "mic", &key).unwrap();
        let mut hdr = MAGIC_V2.to_vec();
        hdr.extend_from_slice(&48_000u32.to_be_bytes());
        hdr.extend_from_slice(&[1, 16, 2]);
        conn.send_all(&hdr).unwrap();
        let wait = |cond: &dyn Fn() -> bool| {
            let t0 = Instant::now();
            while !cond() && t0.elapsed() < Duration::from_secs(3) {
                thread::sleep(Duration::from_millis(10));
            }
            cond()
        };
        assert!(wait(&|| eng.mode_name() == "Opus · UDP"));

        let encoder = audiopus::coder::Encoder::new(OpusSampleRate::Hz48000, OpusChannels::Mono, audiopus::Application::Voip).unwrap();
        let mut opus = [0u8; 512];
        let n = encoder.encode(&[1000i16; 960], &mut opus).unwrap();
        let packet = |seq: u16| {
            let mut plain = UDP_MAGIC.to_vec();
            plain.extend_from_slice(&seq.to_be_bytes());
            plain.extend_from_slice(&opus[..n]);
            auth::udp_seal(&plain, &conn.udp_key, u64::from(seq))
        };
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let send = |data: &[u8]| {
            udp.send_to(data, ("127.0.0.1", port)).unwrap();
        };
        let frames = |count: usize| heard.data.lock().unwrap().len() == count * 960 * 2;
        send(&packet(1));
        assert!(wait(&|| frames(1)));
        send(&[0u8; 6000]);
        send(b"basura");
        send(&packet(2));
        send(&packet(2));
        // Falta el 3: se rellena
        send(&packet(4));
        assert!(wait(&|| frames(4)), "llegaron {} bytes", heard.data.lock().unwrap().len());
        thread::sleep(Duration::from_millis(50));
        assert!(frames(4), "el repetido no se puede oír dos veces");
        conn.shutdown();
        eng.stop();
    }

    #[test]
    fn test_tcp_pcm_v1_end_to_end() {
        let _guard = auth::test_global_key_guard();
        let key_str = auth::new_key();
        auth::set_key(&key_str);
        let key = auth::decode_key(&key_str).unwrap();

        let fake_holder: Arc<Mutex<Option<Arc<FakePlayback>>>> = Arc::new(Mutex::new(None));
        let fh_c = fake_holder.clone();

        let eng = MicEngine::with_factory(
            noop_emit(),
            Arc::new(move |_, _, _| {
                let pb = Arc::new(FakePlayback {
                    data: Mutex::new(Vec::new()),
                    closed: AtomicBool::new(false),
                });
                *fh_c.lock().unwrap() = Some(pb.clone());
                Ok(pb)
            }),
        );

        let dev = OutputDevice {
            index: 0,
            name: "CABLE Input".to_string(),
            api: "MME".to_string(),
        };
        let port = eng.start(0, Some(dev)).unwrap();
        let sock = auth::client_handshake(
            std::net::TcpStream::connect(("127.0.0.1", port)).unwrap(),
            "mic",
            &key,
        )
        .unwrap();

        let mut hdr = Vec::new();
        hdr.extend_from_slice(MAGIC_V1);
        hdr.extend_from_slice(&48_000u32.to_be_bytes());
        hdr.push(1);
        hdr.push(16);
        sock.send_all(&hdr).unwrap();

        let pcm: Vec<u8> = (-2000i16..2000i16)
            .flat_map(|s| s.to_le_bytes())
            .collect();
        sock.send_all(&pcm[..1001]).unwrap();
        sock.send_all(&pcm[1001..]).unwrap();

        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(3) {
            let len = fake_holder
                .lock()
                .unwrap()
                .as_ref()
                .map(|p| p.data.lock().unwrap().len())
                .unwrap_or(0);
            if len == pcm.len() {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }

        let pb = fake_holder.lock().unwrap().clone().unwrap();
        assert_eq!(*pb.data.lock().unwrap(), pcm);
        assert_eq!(eng.state(), "connected");
        assert_eq!(eng.mode_name(), "PCM · TCP");
        sock.shutdown();
        eng.stop();
    }
}
