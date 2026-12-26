//! Salida de audio: abre un dispositivo de Windows y lo llena con sonido mono, sea cual sea su formato.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample, Stream, StreamConfig, StreamError, SupportedStreamConfig};

pub fn default_config(dev: &cpal::Device) -> Result<SupportedStreamConfig, String> {
    dev.default_output_config().map_err(|e| format!("Configuración de audio inválida: {e}"))
}

/// Abre la salida y la deja sonando. `fill` escribe muestras de -1 a 1, y suenan iguales en todos los canales.
pub fn open_mono(
    dev: &cpal::Device,
    cfg: SupportedStreamConfig,
    fill: impl FnMut(&mut [f32]) + Send + 'static,
    on_error: impl FnMut(StreamError) + Send + 'static,
) -> Result<Stream, String> {
    let format = cfg.sample_format();
    let cfg = cfg.into();
    let stream = match format {
        SampleFormat::F32 => build(dev, &cfg, fill, on_error, |s| s),
        SampleFormat::I16 => build(dev, &cfg, fill, on_error, to_i16),
        SampleFormat::U16 => build(dev, &cfg, fill, on_error, to_u16),
        _ => return Err("Formato de muestra no soportado".to_string()),
    }
    .map_err(|e| format!("Error al abrir la salida de audio: {e}"))?;
    stream.play().map_err(|e| format!("Error al iniciar la reproducción: {e}"))?;
    Ok(stream)
}

/// Reproduce hasta que `next` no dé más muestras, o hasta el límite. Bloquea.
pub fn play(
    dev: &cpal::Device,
    cfg: SupportedStreamConfig,
    limit: Duration,
    mut next: impl FnMut() -> Option<f32> + Send + 'static,
) -> Result<(), String> {
    let done = Arc::new((Mutex::new(false), Condvar::new()));
    let done_c = done.clone();
    let fill = move |out: &mut [f32]| {
        for sample in out {
            *sample = next().unwrap_or_else(|| {
                *done_c.0.lock().unwrap() = true;
                done_c.1.notify_all();
                0.0
            });
        }
    };
    let _stream = open_mono(dev, cfg, fill, |_| {})?;
    let (finished, changed) = &*done;
    let _ = changed.wait_timeout_while(finished.lock().unwrap(), limit, |f| !*f);
    Ok(())
}

fn build<T: SizedSample + 'static>(
    dev: &cpal::Device,
    cfg: &StreamConfig,
    mut fill: impl FnMut(&mut [f32]) + Send + 'static,
    on_error: impl FnMut(StreamError) + Send + 'static,
    convert: fn(f32) -> T,
) -> Result<Stream, cpal::BuildStreamError> {
    let channels = usize::from(cfg.channels).max(1);
    let mut mono = Vec::new();
    dev.build_output_stream(cfg, move |out: &mut [T], _| spread(out, channels, &mut mono, &mut fill, convert), on_error, None)
}

fn spread<T: Copy>(out: &mut [T], channels: usize, mono: &mut Vec<f32>, fill: &mut impl FnMut(&mut [f32]), convert: fn(f32) -> T) {
    mono.resize(out.len() / channels, 0.0);
    fill(mono);
    for (frame, &sample) in out.chunks_exact_mut(channels).zip(mono.iter()) {
        frame.fill(convert(sample));
    }
}

fn to_i16(s: f32) -> i16 {
    (s * 32767.0) as i16
}

fn to_u16(s: f32) -> u16 {
    ((s * 0.5 + 0.5) * 65535.0) as u16
}

/// Pasa de la frecuencia del teléfono a la de la salida, uniendo las muestras con rectas.
pub struct Resampler {
    step: f64,
    /// Lugar de la próxima muestra dentro de `pending`.
    phase: f64,
    pending: Vec<i16>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self { step: f64::from(from) / f64::from(to), phase: 0.0, pending: Vec::with_capacity(4096) }
    }

    /// Llena `out` en la escala de 16 bits. `pull` agrega exactamente las muestras de entrada que se le piden.
    pub fn fill(&mut self, out: &mut [f32], pull: impl FnOnce(usize, &mut Vec<i16>)) {
        let needed = (self.phase + out.len() as f64 * self.step).ceil() as usize + 2;
        if let Some(missing) = needed.checked_sub(self.pending.len()).filter(|&n| n > 0) {
            pull(missing, &mut self.pending);
        }
        for sample in out {
            let at = self.phase as usize;
            let (a, b) = (f32::from(self.pending[at]), f32::from(self.pending[at + 1]));
            *sample = a + (b - a) * (self.phase - at as f64) as f32;
            self.phase += self.step;
        }
        let used = self.phase as usize;
        self.pending.drain(..used);
        self.phase -= used as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remuestrear_da_lo_mismo_sin_importar_como_pida_windows() {
        let signal: Vec<i16> = (0..6000).map(|i| ((i * 7919) % 60_000 - 30_000) as i16).collect();
        for (from, to) in [(48_000, 48_000), (44_100, 48_000), (48_000, 44_100), (8_000, 48_000), (96_000, 16_000)] {
            let (mut resampler, mut read, mut out) = (Resampler::new(from, to), 0, Vec::new());
            for block in [480, 1, 0, 37, 441, 3, 512].into_iter().cycle().take(14) {
                let mut part = vec![0.0; block];
                resampler.fill(&mut part, |n, pending| {
                    pending.extend((read..read + n).map(|i| signal.get(i).copied().unwrap_or(0)));
                    read += n;
                });
                out.extend(part);
            }
            let step = f64::from(from) / f64::from(to);
            for (i, &got) in out.iter().enumerate() {
                let at = i as f64 * step;
                let value = |n: usize| f64::from(signal.get(n).copied().unwrap_or(0));
                let expected = value(at as usize) + (value(at as usize + 1) - value(at as usize)) * at.fract();
                assert!((f64::from(got) - expected).abs() < 0.1, "{from}→{to}, muestra {i}: {got} y {expected}");
            }
            assert!(read as f64 - out.len() as f64 * step <= 3.0, "lee de más: atrasaría el sonido");
        }
    }

    #[test]
    fn cada_formato_repite_la_muestra_en_todos_los_canales() {
        let mut mono = Vec::new();
        let mut ramp = |out: &mut [f32]| out.copy_from_slice(&[-1.0, 0.0, 1.0]);
        let mut ints = [7i16; 6];
        spread(&mut ints, 2, &mut mono, &mut ramp, to_i16);
        assert_eq!(ints, [-32767, -32767, 0, 0, 32767, 32767]);
        let mut unsigned = [7u16; 9];
        spread(&mut unsigned, 3, &mut mono, &mut ramp, to_u16);
        assert_eq!(unsigned, [0, 0, 0, 32767, 32767, 32767, 65535, 65535, 65535]);
        assert_eq!((to_i16(5.0), to_i16(-5.0), to_u16(-5.0)), (i16::MAX, i16::MIN, 0), "lo que se pasa satura");
    }

    /// Con la salida de verdad de esta PC, pero en silencio: `cargo test -- --ignored salida_real`.
    #[test]
    #[ignore = "necesita una salida de audio"]
    fn salida_real_termina_cuando_se_acaba_el_sonido() {
        use cpal::traits::HostTrait;
        let dev = cpal::default_host().default_output_device().unwrap();
        let cfg = default_config(&dev).unwrap();
        println!("{cfg:?}");
        let mut silence = std::iter::repeat_n(0.0, cfg.sample_rate().0 as usize / 2);
        let start = std::time::Instant::now();
        play(&dev, cfg, Duration::from_secs(5), move || silence.next()).unwrap();
        let took = start.elapsed().as_secs_f32();
        assert!((0.3..2.0).contains(&took), "tardó {took} s");
    }
}
