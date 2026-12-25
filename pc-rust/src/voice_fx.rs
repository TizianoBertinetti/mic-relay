//! Efectos de voz para el micrófono (sin interfaz): ecualizador de 5 bandas, filtros, reducción
//! de ruido, puerta de ruido y compresor, con preajustes tipo "Sonar".
//!
//! Implementado 100% en DSP nativo de Rust (cero FFmpeg).

use std::collections::VecDeque;
use std::f64::consts::{PI, SQRT_2};
use std::sync::Mutex;

use nnnoiseless::DenoiseState;
use serde::{Deserialize, Deserializer, Serialize};

pub const BAND_FREQS: [f32; 5] = [80.0, 250.0, 1000.0, 3500.0, 8000.0];
pub const BAND_Q: [f32; 5] = [0.8, 1.0, 1.0, 1.0, 0.8];
pub const BAND_NAMES: [&str; 5] = ["Graves", "Cuerpo", "Medios", "Presencia", "Brillo"];
pub const GAIN_LIMIT: f32 = 12.0;
/// Piso de ruido con el que se arranca: -45 dB.
const NR_FLOOR_START: f64 = 0.005_623;
/// El nivel típico de un ruido parejo está un poco arriba de su mínimo.
const NR_FLOOR_BIAS: f64 = 1.25;
pub const CUSTOM_ID: &str = "custom";

fn default_id() -> String {
    CUSTOM_ID.to_string()
}

fn default_name() -> String {
    "Custom".to_string()
}

fn default_group() -> String {
    "builtin".to_string()
}

fn default_gains() -> [f32; 5] {
    [0.0; 5]
}

fn deserialize_gains<'de, D>(deserializer: D) -> Result<[f32; 5], D::Error>
where
    D: Deserializer<'de>,
{
    let vec: Vec<f32> = Vec::deserialize(deserializer)?;
    let mut out = [0.0f32; 5];
    for (dst, src) in out.iter_mut().zip(vec) {
        *dst = src;
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    #[serde(default = "default_id")]
    pub id: String,
    #[serde(default = "default_name")]
    pub name: String,
    #[serde(default = "default_group")]
    pub group: String,
    #[serde(default = "default_gains", deserialize_with = "deserialize_gains")]
    pub gains: [f32; 5],
    #[serde(default)]
    pub hp: f32,
    #[serde(default)]
    pub lp: f32,
    #[serde(default)]
    pub nr: f32,
    #[serde(default)]
    pub gate_db: f32,
    #[serde(default)]
    pub comp: f32,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub rnnoise: bool,
}

impl Default for Voice {
    fn default() -> Self {
        custom_default()
    }
}

impl Voice {
    pub fn is_flat(&self) -> bool {
        !self.gains.iter().any(|g| g.abs() > 0.05)
            && self.hp == 0.0
            && self.lp == 0.0
            && self.nr == 0.0
            && !self.rnnoise
            && self.gate_db == 0.0
            && self.comp == 0.0
            && self.gain_db.abs() < 0.05
    }
}

pub fn custom_default() -> Voice {
    Voice {
        id: CUSTOM_ID.to_string(),
        name: "Custom".to_string(),
        group: "builtin".to_string(),
        gains: [0.0; 5],
        hp: 0.0,
        lp: 0.0,
        nr: 0.0,
        gate_db: 0.0,
        comp: 0.0,
        gain_db: 0.0,
        rnnoise: false,
    }
}

#[allow(clippy::too_many_arguments)]
const fn v(
    gains: [f32; 5],
    hp: f32,
    lp: f32,
    nr: f32,
    gate_db: f32,
    comp: f32,
    gain_db: f32,
) -> (VoiceTemplate, f32, f32, f32, f32, f32, f32) {
    (VoiceTemplate(gains), hp, lp, nr, gate_db, comp, gain_db)
}

struct VoiceTemplate([f32; 5]);

pub fn builtin_voices() -> Vec<Voice> {
    let specs = [
        ("flat", "Flat", v([0.0, 0.0, 0.0, 0.0, 0.0], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)),
        ("balanced", "Balanced", v([-2.0, -1.0, 0.0, 2.0, 1.5], 70.0, 0.0, 0.0, 0.0, 2.0, 0.0)),
        ("clarity_high", "Clarity High Pitch", v([-6.0, -3.0, 0.0, 4.0, 3.0], 100.0, 0.0, 6.0, 0.0, 3.0, 0.0)),
        ("clarity_low", "Clarity Low Pitch", v([1.0, 1.0, 0.0, 3.0, 2.0], 70.0, 0.0, 6.0, 0.0, 3.0, 0.0)),
        ("broadcast_high", "Broadcast High Pitch", v([-4.0, 2.0, -2.0, 3.0, 2.0], 90.0, 0.0, 8.0, -50.0, 5.0, 0.0)),
        ("broadcast_low", "Broadcast Low Pitch", v([4.0, 1.0, -2.0, 3.0, 1.0], 60.0, 0.0, 8.0, -50.0, 5.0, 0.0)),
        ("deep", "Deep Voice", v([6.0, 4.0, 0.0, -2.0, -4.0], 40.0, 0.0, 0.0, 0.0, 3.0, 0.0)),
        ("less_nasal", "Less Nasal", v([0.0, 0.0, -5.0, 1.0, 1.0], 80.0, 0.0, 0.0, 0.0, 2.0, 0.0)),
        ("walkie", "Walkie Talkie", v([-12.0, -6.0, 4.0, 2.0, -12.0], 350.0, 3200.0, 0.0, 0.0, 6.0, 0.0)),
        ("denoise", "Solo reducir ruido", v([0.0, 0.0, 0.0, 0.0, 0.0], 80.0, 0.0, 14.0, -45.0, 0.0, 0.0)),
    ];
    specs
        .into_iter()
        .map(|(id, name, (VoiceTemplate(gains), hp, lp, nr, gate_db, comp, gain_db))| Voice {
            id: id.to_string(),
            name: name.to_string(),
            group: "builtin".to_string(),
            gains,
            hp,
            lp,
            nr,
            gate_db,
            comp,
            gain_db,
            rnnoise: id == "denoise",
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Respuesta en frecuencia (para dibujar la curva EqCurve)
// ---------------------------------------------------------------------------

fn peaking_db(f0: f64, gain_db: f64, q: f64, f: f64, rate: f64) -> f64 {
    let a = 10f64.powf(gain_db / 40.0);
    let w0 = 2.0 * PI * f0 / rate;
    let alpha = w0.sin() / (2.0 * q);
    let cos_w0 = w0.cos();

    let b0 = 1.0 + alpha * a;
    let b1 = -2.0 * cos_w0;
    let b2 = 1.0 - alpha * a;
    let d0 = 1.0 + alpha / a;
    let d1 = -2.0 * cos_w0;
    let d2 = 1.0 - alpha / a;

    let w = 2.0 * PI * f / rate;
    let zr = w.cos();
    let zi = -w.sin();
    let z2r = (2.0 * w).cos();
    let z2i = -(2.0 * w).sin();

    let num_r = b0 + b1 * zr + b2 * z2r;
    let num_i = b1 * zi + b2 * z2i;
    let den_r = d0 + d1 * zr + d2 * z2r;
    let den_i = d1 * zi + d2 * z2i;

    let mag_sq = (num_r * num_r + num_i * num_i) / (den_r * den_r + den_i * den_i).max(1e-30);
    10.0 * mag_sq.max(1e-30).log10()
}

/// Respuesta aproximada del ecualizador + filtros (dB) en `freqs`.
pub fn response_db(voice: &Voice, freqs: &[f64]) -> Vec<f64> {
    let rate = 48_000.0;
    freqs
        .iter()
        .map(|&f| {
            let mut out = 0.0;
            for ((&f0, &g), &q) in BAND_FREQS
                .iter()
                .zip(voice.gains.iter())
                .zip(BAND_Q.iter())
            {
                if g.abs() > 0.01 {
                    out += peaking_db(f0 as f64, g as f64, q as f64, f, rate);
                }
            }
            if voice.hp > 0.0 {
                out += -10.0 * (1.0 + (voice.hp as f64 / f).powi(4)).log10();
            }
            if voice.lp > 0.0 {
                out += -10.0 * (1.0 + (f / voice.lp as f64).powi(4)).log10();
            }
            out + voice.gain_db as f64 + voice.comp as f64 * 0.8
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Procesamiento DSP en tiempo real
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn from_coeffs(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn highpass(f0: f64, rate: f64) -> Option<Self> {
        if f0 <= 0.0 || f0 >= rate * 0.49 {
            return None;
        }
        let w0 = 2.0 * PI * f0 / rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / SQRT_2; // Q = 1/sqrt(2) Butterworth
        Some(Self::from_coeffs(
            (1.0 + cos_w0) * 0.5,
            -(1.0 + cos_w0),
            (1.0 + cos_w0) * 0.5,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ))
    }

    fn lowpass(f0: f64, rate: f64) -> Option<Self> {
        if f0 <= 0.0 || f0 >= rate * 0.49 {
            return None;
        }
        let w0 = 2.0 * PI * f0 / rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / SQRT_2;
        Some(Self::from_coeffs(
            (1.0 - cos_w0) * 0.5,
            1.0 - cos_w0,
            (1.0 - cos_w0) * 0.5,
            1.0 + alpha,
            -2.0 * cos_w0,
            1.0 - alpha,
        ))
    }

    fn peaking(f0: f64, gain_db: f64, q: f64, rate: f64) -> Option<Self> {
        if f0 <= 0.0 || f0 >= rate * 0.49 || gain_db.abs() <= 0.05 {
            return None;
        }
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * f0 / rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        Some(Self::from_coeffs(
            1.0 + alpha * a,
            -2.0 * cos_w0,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos_w0,
            1.0 - alpha / a,
        ))
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

struct DspState {
    rate: u32,
    filters: Vec<Biquad>,
    // Supresión de ruido neuronal (RNNoise a 48 kHz en bloques de 480 muestras = 10 ms)
    rn_state: Option<Box<DenoiseState<'static>>>,
    rn_in: Vec<f32>,
    rn_out: VecDeque<f32>,
    // Reducción de ruido adaptativa
    nr_enabled: bool,
    nr_max_atten: f64,
    nr_env: f64,
    nr_floor: f64,
    nr_low: f64,
    nr_low_prev: f64,
    nr_count: u32,
    nr_gain: f64,
    nr_attack: f64,
    nr_release: f64,
    // Puerta de ruido
    gate_enabled: bool,
    gate_thresh: f64,
    gate_env: f64,
    gate_gain: f64,
    gate_attack: f64,
    gate_release: f64,
    // Compresor
    comp_enabled: bool,
    comp_thresh_db: f64,
    comp_thresh_lin: f64,
    comp_ratio: f64,
    comp_makeup: f64,
    comp_env: f64,
    comp_attack: f64,
    comp_release: f64,
    // Ganancia
    gain_linear: f64,
}

impl DspState {
    fn coeff(ms: f64, rate: f64) -> f64 {
        (-1.0 / ((ms * 0.001) * rate).max(1.0)).exp()
    }

    fn build(voice: &Voice, rate: u32) -> Self {
        let r = rate.max(8000) as f64;
        let mut filters = Vec::new();
        if let Some(hp) = Biquad::highpass(voice.hp as f64, r) {
            filters.push(hp);
        }
        if let Some(lp) = Biquad::lowpass(voice.lp as f64, r) {
            filters.push(lp);
        }
        for ((&f0, &g), &q) in BAND_FREQS
            .iter()
            .zip(voice.gains.iter())
            .zip(BAND_Q.iter())
        {
            if let Some(eq) = Biquad::peaking(f0 as f64, g as f64, q as f64, r) {
                filters.push(eq);
            }
        }

        let rn_state = if voice.rnnoise && rate == 48_000 {
            Some(DenoiseState::new())
        } else {
            None
        };
        let nr_enabled = voice.nr > 0.0 && rn_state.is_none();
        let nr_max_atten = 10f64.powf(-(voice.nr.clamp(0.0, 40.0) as f64) / 20.0);

        let gate_enabled = voice.gate_db < 0.0;
        let gate_thresh = 10f64.powf(voice.gate_db as f64 / 20.0);

        let comp_enabled = voice.comp > 0.0;
        let s = voice.comp.max(0.0) as f64;
        let comp_thresh_db = -12.0 - s * 1.5;
        let comp_thresh_lin = 10f64.powf(comp_thresh_db / 20.0);
        let comp_ratio = 1.5 + s * 0.5;
        let comp_makeup = 10f64.powf((s * 0.8) / 20.0);

        let gain_linear = 10f64.powf(voice.gain_db as f64 / 20.0);

        Self {
            rate,
            filters,
            rn_state,
            rn_in: Vec::with_capacity(DenoiseState::FRAME_SIZE),
            rn_out: VecDeque::with_capacity(DenoiseState::FRAME_SIZE * 2),
            nr_enabled,
            nr_max_atten,
            nr_env: NR_FLOOR_START,
            nr_floor: NR_FLOOR_START,
            nr_low: NR_FLOOR_START,
            nr_low_prev: NR_FLOOR_START,
            nr_count: 0,
            nr_gain: 1.0,
            nr_attack: Self::coeff(5.0, r),
            nr_release: Self::coeff(80.0, r),
            gate_enabled,
            gate_thresh,
            gate_env: 0.0,
            gate_gain: 1.0,
            gate_attack: Self::coeff(5.0, r),
            gate_release: Self::coeff(150.0, r),
            comp_enabled,
            comp_thresh_db,
            comp_thresh_lin,
            comp_ratio,
            comp_makeup,
            comp_env: 0.0,
            comp_attack: Self::coeff(10.0, r),
            comp_release: Self::coeff(120.0, r),
            gain_linear,
        }
    }

    /// Mover un control rearma la cadena con el audio andando: lo que ya venía midiendo sigue, así no se oye un salto.
    fn continue_from(&mut self, old: DspState) {
        if self.filters.len() == old.filters.len() {
            for (new, old) in self.filters.iter_mut().zip(&old.filters) {
                (new.z1, new.z2) = (old.z1, old.z2);
            }
        }
        if self.rn_state.is_some() && old.rn_state.is_some() {
            (self.rn_state, self.rn_in, self.rn_out) = (old.rn_state, old.rn_in, old.rn_out);
        }
        (self.nr_env, self.nr_floor, self.nr_gain) = (old.nr_env, old.nr_floor, old.nr_gain);
        (self.nr_low, self.nr_low_prev, self.nr_count) = (old.nr_low, old.nr_low_prev, old.nr_count);
        (self.gate_env, self.gate_gain, self.comp_env) = (old.gate_env, old.gate_gain, old.comp_env);
    }

    #[inline]
    fn process_sample(&mut self, sample: i16) -> i16 {
        let mut x = sample as f64 / 32768.0;

        for flt in &mut self.filters {
            x = flt.process(x);
        }

        if self.nr_enabled {
            let abs_x = x.abs();
            let c = if abs_x > self.nr_env {
                self.nr_attack
            } else {
                self.nr_release
            };
            self.nr_env = c * self.nr_env + (1.0 - c) * abs_x;
            // El piso es lo más bajo que se oyó en los últimos 2 a 4 s: una vocal larga no cuenta como ruido
            self.nr_low = self.nr_low.min(self.nr_env);
            self.nr_count += 1;
            if self.nr_count >= self.rate * 2 {
                self.nr_low_prev = self.nr_low;
                self.nr_low = self.nr_env;
                self.nr_count = 0;
            }
            let lowest = self.nr_low.min(self.nr_low_prev) * NR_FLOOR_BIAS;
            self.nr_floor = 0.999 * self.nr_floor + 0.001 * lowest.clamp(1e-4, 0.05);
            let snr = (self.nr_env / self.nr_floor.max(1e-5)).clamp(0.0, 10.0);
            let target_g = if snr <= 1.2 {
                self.nr_max_atten
            } else if snr >= 3.5 {
                1.0
            } else {
                let t = (snr - 1.2) / 2.3;
                self.nr_max_atten + (1.0 - self.nr_max_atten) * t
            };
            self.nr_gain = 0.99 * self.nr_gain + 0.01 * target_g;
            x *= self.nr_gain;
        }

        if self.gate_enabled {
            let abs_x = x.abs();
            let c = if abs_x > self.gate_env {
                self.gate_attack
            } else {
                self.gate_release
            };
            self.gate_env = c * self.gate_env + (1.0 - c) * abs_x;
            let target_g = if self.gate_env >= self.gate_thresh {
                1.0
            } else {
                // ratio 2:1 downward expander
                (self.gate_env / self.gate_thresh.max(1e-6)).clamp(0.0, 1.0)
            };
            let gc = if target_g > self.gate_gain {
                self.gate_attack
            } else {
                self.gate_release
            };
            self.gate_gain = gc * self.gate_gain + (1.0 - gc) * target_g;
            x *= self.gate_gain;
        }

        if self.comp_enabled {
            let abs_x = x.abs();
            let c = if abs_x > self.comp_env {
                self.comp_attack
            } else {
                self.comp_release
            };
            self.comp_env = c * self.comp_env + (1.0 - c) * abs_x;
            let gain = if self.comp_env > self.comp_thresh_lin {
                let env_db = 20.0 * self.comp_env.log10();
                let over = env_db - self.comp_thresh_db;
                let reduced = over / self.comp_ratio;
                10f64.powf((reduced - over) / 20.0)
            } else {
                1.0
            };
            x *= gain * self.comp_makeup;
        }

        x *= self.gain_linear;

        // Limitador suave en 0.95
        const LIMIT: f64 = 0.95;
        let abs_x = x.abs();
        if abs_x > LIMIT {
            let excess = abs_x - LIMIT;
            let limited = LIMIT + (1.0 - LIMIT) * (excess / (excess + (1.0 - LIMIT)));
            x = limited.copysign(x);
        }

        (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16
    }
}

struct ChainInner {
    enabled: bool,
    voice: Voice,
    dsp: Option<DspState>,
    /// La cadena de antes del último cambio, hasta que llegue audio.
    previous: Option<DspState>,
}

/// Aplica una `Voice` a bloques de PCM 16-bit mono. Seguro entre hilos.
pub struct VoiceChain {
    inner: Mutex<ChainInner>,
}

impl Default for VoiceChain {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceChain {
    pub fn new() -> Self {
        let default = builtin_voices().into_iter().next().unwrap();
        Self {
            inner: Mutex::new(ChainInner {
                enabled: true,
                voice: default,
                dsp: None,
                previous: None,
            }),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.enabled = enabled;
        }
    }

    pub fn set_voice(&self, voice: Voice) {
        if let Ok(mut g) = self.inner.lock() {
            g.voice = voice;
            if let Some(old) = g.dsp.take() {
                g.previous = Some(old);
            }
        }
    }

    pub fn process_i16_in_place(&self, pcm: &mut [i16], rate: u32) {
        if pcm.is_empty() {
            return;
        }
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        if !g.enabled || g.voice.is_flat() {
            return;
        }
        let needs_rebuild = match &g.dsp {
            Some(dsp) => dsp.rate != rate,
            None => true,
        };
        if needs_rebuild {
            let mut dsp = DspState::build(&g.voice, rate);
            if let Some(old) = g.previous.take().filter(|old| old.rate == rate) {
                dsp.continue_from(old);
            }
            g.dsp = Some(dsp);
        }
        let dsp = g.dsp.as_mut().unwrap();
        if let Some(rn) = dsp.rn_state.as_mut() {
            const N: usize = DenoiseState::FRAME_SIZE;
            let mut tmp_out = [0.0f32; N];
            for &s in pcm.iter() {
                dsp.rn_in.push(s as f32);
                if dsp.rn_in.len() == N {
                    rn.process_frame(&mut tmp_out, &dsp.rn_in);
                    dsp.rn_out.extend(tmp_out.iter().copied());
                    dsp.rn_in.clear();
                }
            }
            for s in pcm.iter_mut() {
                let sample = dsp
                    .rn_out
                    .pop_front()
                    .map(|v| v.round().clamp(-32768.0, 32767.0) as i16)
                    .unwrap_or(0);
                *s = dsp.process_sample(sample);
            }
        } else {
            for s in pcm.iter_mut() {
                *s = dsp.process_sample(*s);
            }
        }
    }

    pub fn process_i16(&self, pcm: &[i16], rate: u32) -> Vec<i16> {
        let mut out = pcm.to_vec();
        self.process_i16_in_place(&mut out, rate);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const RATE: u32 = 48_000;

    fn by_id(id: &str) -> Voice {
        builtin_voices().into_iter().find(|v| v.id == id).unwrap()
    }

    fn tone(freq: f64, seconds: f64, amp: f64) -> Vec<i16> {
        let n = (RATE as f64 * seconds) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                (amp * 32767.0 * (2.0 * PI * freq * t).sin()) as i16
            })
            .collect()
    }

    fn rms(samples: &[i16]) -> f64 {
        let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
        (sum_sq / samples.len().max(1) as f64).sqrt()
    }

    #[test]
    fn test_builtin_ids_unique_and_flat_first() {
        let list = builtin_voices();
        let ids: HashSet<_> = list.iter().map(|v| v.id.clone()).collect();
        assert_eq!(ids.len(), list.len());
        assert_eq!(list[0].id, "flat");
        assert!(list[0].is_flat());
        assert!(!ids.contains(CUSTOM_ID));
        assert!(custom_default().is_flat());
        assert!(list.iter().all(|v| v.gains.len() == BAND_FREQS.len()));
    }

    #[test]
    fn test_serde_ignores_unknown_and_pads_gains() {
        let json = r#"{"id":"x","name":"X","gains":[3,2],"hp":80,"extra":1}"#;
        let v: Voice = serde_json::from_str(json).unwrap();
        assert_eq!(v.gains, [3.0, 2.0, 0.0, 0.0, 0.0]);
        assert_eq!(v.hp, 80.0);

        let partial: Voice = serde_json::from_str(r#"{"hp":80}"#).unwrap();
        assert_eq!(partial.id, CUSTOM_ID);
        assert_eq!(partial.hp, 80.0);

        let b = by_id("broadcast_low");
        let s = serde_json::to_string(&b).unwrap();
        let b2: Voice = serde_json::from_str(&s).unwrap();
        assert_eq!(b, b2);
    }

    #[test]
    fn test_response_flat_and_peaks() {
        let freqs: Vec<f64> = (0..64)
            .map(|i| 20.0 * (1000.0f64).powf(i as f64 / 63.0))
            .collect();
        let flat_resp = response_db(&by_id("flat"), &freqs);
        assert!(flat_resp.iter().all(|x| x.abs() < 1e-6));

        let mut v = custom_default();
        v.gains = [0.0, 0.0, 9.0, 0.0, 0.0];
        let resp = response_db(&v, &[100.0, 1000.0, 10_000.0]);
        assert!((resp[1] - 9.0).abs() < 0.3);
        assert!(resp[0].abs() < 1.0 && resp[2].abs() < 1.0);

        let mut v_hp = custom_default();
        v_hp.hp = 300.0;
        let hp_resp = response_db(&v_hp, &[50.0, 5000.0]);
        assert!(hp_resp[0] < -20.0 && hp_resp[1].abs() < 0.1);
    }

    /// Cuánto baja o sube la cadena una señal, en dB, entre dos momentos en segundos.
    fn change_db(voice: Voice, input: &[i16], from: f64, to: f64) -> f64 {
        let chain = VoiceChain::new();
        chain.set_voice(voice);
        let out = chain.process_i16(input, RATE);
        let part = (from * RATE as f64) as usize..(to * RATE as f64) as usize;
        20.0 * (rms(&out[part.clone()]) / rms(&input[part])).log10()
    }

    #[test]
    fn la_reduccion_baja_el_ruido_y_no_la_voz_sostenida() {
        let mut voice = custom_default();
        voice.nr = 8.0;
        let mut seed = 1u32;
        let noise: Vec<i16> = (0..RATE * 8)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((seed >> 16) as f64 / 65536.0 * 600.0 - 300.0) as i16
            })
            .collect();
        let quieter = change_db(voice.clone(), &noise, 6.0, 8.0);
        assert!(quieter < -5.0, "el ruido parejo tiene que bajar: {quieter:.1} dB");

        // Un segundo de ruido y dos de una nota: la nota sale entera
        let mut held = noise[..RATE as usize].to_vec();
        held.extend(tone(220.0, 2.0, 0.03));
        let kept = change_db(voice, &held, 1.5, 3.0);
        assert!(kept > -1.0, "la voz sostenida no puede bajar: {kept:.1} dB");
    }

    #[test]
    fn test_chain_passthrough_and_filters() {
        let chain = VoiceChain::new();
        let pcm = tone(440.0, 0.1, 0.3);
        assert_eq!(chain.process_i16(&pcm, RATE), pcm);

        chain.set_voice(by_id("walkie"));
        chain.set_enabled(false);
        assert_eq!(chain.process_i16(&pcm, RATE), pcm);

        chain.set_enabled(true);
        let mut hp_voice = custom_default();
        hp_voice.hp = 1000.0;
        chain.set_voice(hp_voice.clone());
        let low = chain.process_i16(&tone(60.0, 0.5, 0.3), RATE);
        chain.set_voice(hp_voice);
        let high = chain.process_i16(&tone(5000.0, 0.5, 0.3), RATE);
        // Ignore initial transient (first 50ms)
        assert!(rms(&low[2400..]) < rms(&high[2400..]) / 10.0);

        let mut gain_voice = custom_default();
        gain_voice.gain_db = 6.0;
        chain.set_voice(gain_voice);
        let base = tone(440.0, 0.2, 0.1);
        let boosted = chain.process_i16(&base, RATE);
        let ratio = rms(&boosted) / rms(&base);
        assert!((ratio - 2.0).abs() < 0.2);
    }
}
