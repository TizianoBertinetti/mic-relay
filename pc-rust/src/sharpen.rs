//! Nitidez de la imagen: realza el detalle a lo ancho y a lo alto por igual, sin tocar el color.
//!
//! El umbral sale del ruido que se mide en la propia imagen, para no afilar el grano, y el resultado casi no se
//! sale de los valores de alrededor, para no dibujar halos en los bordes.

/// Valor de «Nitidez» que deja elegir la fuerza según el ruido.
pub const AUTO: i32 = -1;

/// Fuerza al máximo (8 = suma una vez el detalle).
const TOP_GAIN: i32 = 24;
const AUTO_GAIN: f32 = 11.0;

/// Cómo afilar el cuadro en curso.
#[derive(Clone, Copy)]
pub struct Tuning {
    gain: i16,
    threshold: i16,
    /// Cuánto puede salirse del mínimo y el máximo de sus vecinos.
    margin: i16,
    /// Si en este cuadro también se mide el ruido.
    measure: bool,
}

#[derive(Default)]
pub struct Sharpener {
    noise: Option<f32>,
    frame: u32,
}

impl Sharpener {
    /// Prepara un cuadro nuevo con el ruido que `strips` midió en el anterior. `None` si no hay nada que hacer.
    pub fn begin<'a>(&mut self, amount: i32, strips: impl Iterator<Item = &'a mut Strip>) -> Option<Tuning> {
        if amount == 0 {
            return None;
        }
        self.settle(strips);
        let noise = self.noise.unwrap_or(2.0);
        let gain = match amount {
            // Con mucho ruido afila menos
            AUTO => (AUTO_GAIN * (1.2 - noise / 10.0).clamp(0.0, 1.0)).round() as i32,
            n => (TOP_GAIN * n.clamp(1, 100) + 50) / 100,
        };
        self.frame = self.frame.wrapping_add(1);
        Some(Tuning {
            gain: gain.max(1) as i16,
            threshold: (noise * 2.4).clamp(2.0, 60.0) as i16,
            margin: (gain / 2) as i16,
            // Alcanza con una muestra cada tanto
            measure: self.frame % 16 == 1,
        })
    }

    /// Pasa la muestra del cuadro anterior a una medida de ruido, suavizada para que no se note.
    fn settle<'a>(&mut self, strips: impl Iterator<Item = &'a mut Strip>) {
        let mut samples = [0u32; 256];
        for strip in strips {
            strip.samples.drain(..).zip(&mut samples).for_each(|(n, sum)| *sum += n);
        }
        let total: u32 = samples.iter().sum();
        if total > 0 {
            let mut seen = 0;
            let median = samples.iter().position(|n| {
                seen += n;
                seen * 2 >= total
            });
            let now = median.unwrap_or(0) as f32;
            self.noise = Some(self.noise.map_or(now, |old| old + (now - old) * 0.25));
        }
    }
}

/// Lo que necesita cada hilo para afilar su tramo de la imagen.
#[derive(Default)]
pub struct Strip {
    /// Últimas tres filas de cada plano: la de arriba, la actual y la de abajo.
    rows: [[Vec<u8>; 3]; 3],
    out: [Vec<u8>; 3],
    samples: Vec<u32>,
}

impl Strip {
    /// Afila la fila `y` de un plano, que queda en [`Self::rows`]. Las filas van en orden desde `first`, la primera
    /// del tramo; `row` da las originales, también en orden.
    pub fn feed(
        &mut self,
        tuning: Tuning,
        plane: usize,
        (first, y, height): (usize, usize, usize),
        mut row: impl FnMut(usize, &mut Vec<u8>),
    ) {
        let rows = &mut self.rows[plane];
        let (up, down) = (y.saturating_sub(1), (y + 1).min(height - 1));
        for near in if y == first { up..down + 1 } else { y + 1..down + 1 } {
            row(near, &mut rows[near % 3]);
        }
        let (top, mid, bottom) = (&rows[up % 3], &rows[y % 3], &rows[down % 3]);
        let out = &mut self.out[plane];
        out.resize(mid.len(), 0);
        sharpen_row(top, mid, bottom, tuning, out);
        if tuning.measure && plane == 0 && y % 8 == 4 {
            self.samples.resize(256, 0);
            sample_noise(top, mid, bottom, &mut self.samples);
        }
    }

    /// La última fila afilada de cada plano.
    pub fn rows(&self) -> [&[u8]; 3] {
        self.out.each_ref().map(Vec::as_slice)
    }
}

/// Cuatro veces la diferencia con el promedio pesado de los vecinos.
#[inline(always)]
fn detail(around: i16, c: i16) -> i16 {
    (12 * c - around) >> 2
}

fn sharpen_row(top: &[u8], mid: &[u8], bottom: &[u8], k: Tuning, out: &mut [u8]) {
    let w = mid.len();
    if w < 3 || top.len() != w || bottom.len() != w {
        return out.copy_from_slice(mid);
    }
    (out[0], out[w - 1]) = (mid[0], mid[w - 1]);
    let n = w - 2;
    let (t0, t1, t2) = (&top[..n], &top[1..=n], &top[2..]);
    let (m0, m1, m2) = (&mid[..n], &mid[1..=n], &mid[2..]);
    let (b0, b1, b2) = (&bottom[..n], &bottom[1..=n], &bottom[2..]);
    let out = &mut out[1..=n];
    for x in 0..n {
        let c = i16::from(m1[x]);
        let around = i16::from(t0[x]) + i16::from(t2[x]) + i16::from(b0[x]) + i16::from(b2[x])
            + 2 * (i16::from(t1[x]) + i16::from(b1[x]) + i16::from(m0[x]) + i16::from(m2[x]));
        let d = detail(around, c);
        let kept = (d - k.threshold).max(0) + (d + k.threshold).min(0);
        let low = t0[x].min(t1[x]).min(t2[x]).min(m0[x]).min(m1[x]).min(m2[x]).min(b0[x]).min(b1[x]).min(b2[x]);
        let high = t0[x].max(t1[x]).max(t2[x]).max(m0[x]).max(m1[x]).max(m2[x]).max(b0[x]).max(b1[x]).max(b2[x]);
        let v = c + ((kept * k.gain + 16) >> 5);
        out[x] = v.max(i16::from(low) - k.margin).min(i16::from(high) + k.margin).clamp(0, 255) as u8;
    }
}

fn sample_noise(top: &[u8], mid: &[u8], bottom: &[u8], samples: &mut [u32]) {
    for x in (1..mid.len().saturating_sub(1)).step_by(4) {
        let at = |row: &[u8], x: usize| i16::from(row[x]);
        // Lo quemado y lo negro no tienen grano: contarlos escondería el del resto
        if !(20..=232).contains(&mid[x]) {
            continue;
        }
        let around = at(top, x - 1) + at(top, x + 1) + at(bottom, x - 1) + at(bottom, x + 1)
            + 2 * (at(top, x) + at(bottom, x) + at(mid, x - 1) + at(mid, x + 1));
        samples[detail(around, at(mid, x)).unsigned_abs().min(255) as usize] += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_ruido_se_mide_contra_los_ocho_vecinos() {
        let row = |seed: u32| -> Vec<u8> {
            (0..64u32).scan(seed, |s, _| { *s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345); Some((*s >> 16) as u8) }).collect()
        };
        let (mut got, mut expected) = (vec![0u32; 256], vec![0u32; 256]);
        for seed in 0..40 {
            let rows = [row(seed * 3), row(seed * 3 + 1), row(seed * 3 + 2)];
            sample_noise(&rows[0], &rows[1], &rows[2], &mut got);
            for x in (1..63).step_by(4).filter(|&x| (20..=232).contains(&rows[1][x])) {
                let weights = [[1, 2, 1], [2, 0, 2], [1, 2, 1]];
                let around: i32 = (0..9).map(|i| weights[i / 3][i % 3] * i32::from(rows[i / 3][x + i % 3 - 1])).sum();
                let away = f64::from(12 * i32::from(rows[1][x]) - around) / 4.0;
                expected[away.floor().abs().min(255.0) as usize] += 1;
            }
        }
        assert_eq!(got, expected);
    }

    fn run(img: &[u8], w: usize, amount: i32, times: usize) -> Vec<u8> {
        let (h, mut s, mut strip, mut out) = (img.len() / w, Sharpener::default(), Strip::default(), Vec::new());
        // Varias pasadas: el ruido se mide en un cuadro y se usa en el siguiente
        for _ in 0..times {
            let tuning = s.begin(amount, [&mut strip].into_iter()).unwrap();
            out.clear();
            for y in 0..h {
                strip.feed(tuning, 0, (0, y, h), |y, to| {
                    to.clear();
                    to.extend_from_slice(&img[y * w..][..w]);
                });
                out.extend_from_slice(strip.rows()[0]);
            }
        }
        out
    }

    fn noise(seed: &mut u32) -> f32 {
        let mut one = || {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (*seed >> 16) as f32 / 65536.0
        };
        (0..12).map(|_| one()).sum::<f32>() - 6.0
    }

    /// La cuenta escrita de la forma más directa, con los nueve vecinos en una lista.
    #[test]
    fn cada_pixel_sale_de_sus_nueve_vecinos() {
        let (w, h, mut seed) = (23usize, 17usize, 3);
        let img: Vec<u8> = (0..w * h).map(|i| ((i * 37 % 256) as f32 * 0.6 + 40.0 + 9.0 * noise(&mut seed)).clamp(0.0, 255.0) as u8).collect();
        for amount in [1, 40, 100] {
            // Sin medir todavía, el ruido supuesto es 2
            let gain = f64::from((24 * amount + 50) / 100).max(1.0);
            let (threshold, margin) = (4, (24 * amount + 50) / 100 / 2);
            let out = run(&img, w, amount, 1);
            for y in 0..h {
                for x in 0..w {
                    let here = i32::from(img[y * w + x]);
                    if x == 0 || x == w - 1 {
                        assert_eq!(i32::from(out[y * w + x]), here, "el borde queda igual");
                        continue;
                    }
                    let near: Vec<(i32, i32)> = (0..9usize)
                        .map(|i| {
                            let row = (y + i / 3).saturating_sub(1).min(h - 1);
                            (i32::from(img[row * w + x + i % 3 - 1]), [1, 2, 1, 2, 0, 2, 1, 2, 1][i])
                        })
                        .collect();
                    let d = (12 * here - near.iter().map(|(v, weight)| v * weight).sum::<i32>()).div_euclid(4);
                    let kept = d.signum() * (d.abs() - threshold).max(0);
                    let v = here + ((f64::from(kept) * gain + 16.0) / 32.0).floor() as i32;
                    let (low, high) = (near.iter().map(|n| n.0).min().unwrap(), near.iter().map(|n| n.0).max().unwrap());
                    let expected = v.max(low - margin).min(high + margin).clamp(0, 255);
                    assert_eq!(i32::from(out[y * w + x]), expected, "fuerza {amount} en {x},{y}");
                }
            }
        }
    }

    #[test]
    fn afila_igual_a_lo_ancho_y_a_lo_alto() {
        let n = 48;
        let ramp = |i: usize| (60 + (i as i32 - 22).clamp(0, 4) * 25) as u8;
        let tall: Vec<u8> = (0..n * n).map(|i| ramp(i % n)).collect();
        let wide: Vec<u8> = (0..n * n).map(|i| ramp(i / n)).collect();
        let (a, b) = (run(&tall, n, 60, 1), run(&wide, n, 60, 1));
        for y in 1..n - 1 {
            for x in 1..n - 1 {
                assert_eq!(a[y * n + x], b[x * n + y]);
            }
        }
        assert_ne!(a, tall);
        // Sin halos: apenas se sale de lo que había
        assert!(*a.iter().min().unwrap() >= 60 - 8 && *a.iter().max().unwrap() <= 160 + 8);
    }

    #[test]
    fn no_agranda_el_grano_de_una_pared_lisa() {
        let (w, h, mut seed) = (256, 256, 7);
        let img: Vec<u8> = (0..w * h).map(|_| (120.0 + 4.0 * noise(&mut seed)).round() as u8).collect();
        let spread = |v: &[u8]| {
            let mean = v.iter().map(|&p| f64::from(p)).sum::<f64>() / v.len() as f64;
            (v.iter().map(|&p| (f64::from(p) - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
        };
        let (before, after) = (spread(&img), spread(&run(&img, w, AUTO, 20)));
        assert!(after < before * 1.12, "{before:.2} -> {after:.2}");
    }

    #[test]
    fn apagada_no_hace_nada_y_los_bordes_no_rompen() {
        assert!(Sharpener::default().begin(0, [].into_iter()).is_none());
        assert_eq!(run(&[10, 200], 2, 100, 1), [10, 200]);
        assert_eq!(run(&[10, 200, 10], 3, 100, 1).len(), 3);
        assert_eq!(run(&[90; 64], 8, 100, 3), [90; 64]);
    }
}
