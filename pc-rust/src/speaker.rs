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

fn push_loopback_sample(
    sample: i16,
    acc: &mut Vec<u8>,
    chunk_bytes: usize,
    queue: &Arc<(Mutex<VecDeque<Vec<u8>>>, Condvar)>,
) {
    acc.extend_from_slice(&sample.to_le_bytes());
    if acc.len() >= chunk_bytes {
        let pkt: Vec<u8> = acc.drain(..chunk_bytes).collect();
        let (lk, cv) = &**queue;
        if let Ok(mut g) = lk.lock() {
            if g.len() >= 25 {
                g.pop_front();
            }
            g.push_back(pkt);
            cv.notify_one();
        }
    }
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
        let session_done = Arc::new(AtomicBool::new(false));

        let res = (|| -> Result<(), String> {
            let _ = conn.set_nodelay(true);
            let _ = conn.set_write_timeout(Some(Duration::from_secs(5)));

            let wanted = inner.source.lock().unwrap().clone();
            let (dev, dev_name) = Self::find_loopback_device(&wanted)?;
            if !wanted.is_empty() && dev_name != wanted {
                inner.log(
                    "warn",
                    format!("Parlante: no está la salida «{wanted}»; uso la predeterminada, «{dev_name}»"),
                );
            }
            let cfg = dev
                .default_output_config()
                .map_err(|e| format!("Error al consultar formato loopback: {e}"))?;
            let rate = cfg.sample_rate().0;
            let in_ch = cfg.channels() as usize;
            let out_ch = in_ch.min(2);
            let fmt = cfg.sample_format();
            let stream_cfg: StreamConfig = cfg.into();

            let frames_per_chunk = (rate as usize * CHUNK_MS / 1000).max(1);
            let chunk_bytes = frames_per_chunk * out_ch * 2;
            let queue = Arc::new((Mutex::new(VecDeque::<Vec<u8>>::with_capacity(25)), Condvar::new()));

            let q_f32 = queue.clone();
            let q_i16 = queue.clone();
            let q_u16 = queue.clone();

            // Si se desconecta la salida capturada se corta la sesión: el teléfono reconecta y se reabre
            let lost = Arc::new(Mutex::new(None::<String>));
            let on_error = || {
                let lost = lost.clone();
                move |e: cpal::StreamError| {
                    if let Ok(mut g) = lost.lock() {
                        *g = Some(e.to_string());
                    }
                }
            };

            let stream = match fmt {
                SampleFormat::F32 => {
                    let mut acc = Vec::<u8>::with_capacity(chunk_bytes * 2);
                    dev.build_input_stream(
                        &stream_cfg,
                        move |data: &[f32], _| {
                            for frame in data.chunks_exact(in_ch) {
                                for &s in frame.iter().take(out_ch) {
                                    let sample = (s * 32767.0).clamp(-32768.0, 32767.0) as i16;
                                    push_loopback_sample(sample, &mut acc, chunk_bytes, &q_f32);
                                }
                            }
                        },
                        on_error(),
                        None,
                    )
                }
                SampleFormat::I16 => {
                    let mut acc = Vec::<u8>::with_capacity(chunk_bytes * 2);
                    dev.build_input_stream(
                        &stream_cfg,
                        move |data: &[i16], _| {
                            for frame in data.chunks_exact(in_ch) {
                                for &s in frame.iter().take(out_ch) {
                                    push_loopback_sample(s, &mut acc, chunk_bytes, &q_i16);
                                }
                            }
                        },
                        on_error(),
                        None,
                    )
                }
                SampleFormat::U16 => {
                    let mut acc = Vec::<u8>::with_capacity(chunk_bytes * 2);
                    dev.build_input_stream(
                        &stream_cfg,
                        move |data: &[u16], _| {
                            for frame in data.chunks_exact(in_ch) {
                                for &s in frame.iter().take(out_ch) {
                                    let sample = (s as i32 - 32768) as i16;
                                    push_loopback_sample(sample, &mut acc, chunk_bytes, &q_u16);
                                }
                            }
                        },
                        on_error(),
                        None,
                    )
                }
                _ => return Err("Formato de captura loopback no soportado".to_string()),
            }
            .map_err(|e| format!("No se pudo abrir loopback: {e}"))?;

            stream
                .play()
                .map_err(|e| format!("No se pudo iniciar loopback: {e}"))?;

            let mut header = Vec::with_capacity(10);
            header.extend_from_slice(MAGIC);
            header.extend_from_slice(&rate.to_be_bytes());
            header.push(out_ch as u8);
            header.push(16u8);
            conn.send_all(&header).map_err(|e| e.to_string())?;

            connected = true;
            let fmt_text = format!(
                "{} kHz · {}",
                rate / 1000,
                if out_ch == 2 { "estéreo" } else { "mono" }
            );
            *inner.format_text.lock().unwrap() = fmt_text.clone();
            inner.set_state("connected", &peer);
            inner.log(
                "ok",
                format!("{peer} conectado como parlante · {dev_name} · {fmt_text}"),
            );

            let silence = vec![0u8; chunk_bytes];
            let wait_dur = Duration::from_millis((CHUNK_MS as u64) * 2);
            let mut checked = Instant::now();

            while !inner.stop.load(Ordering::SeqCst) && !session_done.load(Ordering::SeqCst) {
                // Comprobar si esta sesión sigue siendo la activa
                if !inner
                    .current_session
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|c| Arc::ptr_eq(c, &conn))
                {
                    break;
                }

                if let Some(e) = lost.lock().ok().and_then(|mut g| g.take()) {
                    return Err(format!("se perdió la salida capturada: {e}"));
                }
                // La captura queda atada a la salida que había al empezar: si cambió la predeterminada, se reabre
                if dev_name != wanted && checked.elapsed() >= Duration::from_secs(2) {
                    checked = Instant::now();
                    let now = cpal::default_host().default_output_device().and_then(|d| d.name().ok());
                    if now.is_some_and(|n| n != dev_name) {
                        return Err("cambió la salida de Windows".to_string());
                    }
                }

                let chunk = {
                    let (lk, cv) = &*queue;
                    let mut g = lk.lock().unwrap();
                    if g.is_empty() {
                        let (g2, _) = cv.wait_timeout(g, wait_dur).unwrap();
                        g = g2;
                    }
                    g.pop_front()
                };

                let (out, peak) = match chunk {
                    Some(bytes) => {
                        let mut max_abs = 0i32;
                        for pair in bytes.chunks_exact(2) {
                            let v = (i16::from_le_bytes([pair[0], pair[1]]) as i32).abs();
                            if v > max_abs {
                                max_abs = v;
                            }
                        }
                        let pk = max_abs as f32 / 32768.0;
                        (bytes, pk)
                    }
                    None => (silence.clone(), 0.0),
                };

                conn.send_all(&out).map_err(|e| e.to_string())?;
                inner.note(peak, out.len());
            }

            drop(stream);
            Ok(())
        })();

        if let Err(err) = res {
            if !inner.stop.load(Ordering::SeqCst) {
                let level = if connected { "warn" } else { "error" };
                let verb = if connected {
                    "desconectado"
                } else {
                    "no se pudo iniciar"
                };
                inner.log(level, format!("Parlante: {peer} {verb} ({err})"));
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
            inner.set_state("listening", "");
        }
    }
}

impl Drop for SpeakerEngine {
    fn drop(&mut self) {
        self.stop();
    }
}
