//! Color de la imagen en la PC, todo en una pasada.
//!
//! Exposición y balance de blancos multiplican la luz (en escala lineal, como la cámara). Brillo, sombras, luces y
//! contraste son curvas que dejan el negro y el blanco donde estaban. Todo eso cabe en una tabla por canal, así que
//! sumar controles no suma costo; la saturación va después porque mezcla los tres canales.

use std::thread;

use serde::{Deserialize, Serialize};

/// Todos van de -100 a 100, con 0 como «sin cambios», salvo `exposure`, en décimos de EV (-20 a 20).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub exposure: i32,
    pub brightness: i32,
    pub contrast: i32,
    pub highlights: i32,
    pub shadows: i32,
    pub saturation: i32,
    pub temp: i32,
    pub tint: i32,
}

/// Fracción de paso que conserva la tabla: 16 por cada nivel de los 256.
const STEPS: i32 = 16;

/// Tramado de 4x4: reparte lo que se pierde al redondear, para que no se vean escalones.
const DITHER: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

#[derive(Default)]
pub struct Grader {
    look: Look,
    lut: Vec<[u16; 3]>,
}

impl Grader {
    pub fn apply(&mut self, canvas: &mut [u8], width: usize, look: Look) {
        if look == Look::default() || width == 0 {
            return;
        }
        if self.lut.is_empty() || look != self.look {
            self.look = look;
            self.lut = table(look);
        }
        let Ok(lut) = <&[[u16; 3]; 256]>::try_from(self.lut.as_slice()) else { return };
        // Al subir, lo ya vivo sube menos; al bajar, todo por igual (con -100 queda en grises)
        let k = look.saturation.clamp(-100, 100) as f32 / 100.0;
        let per_level = k.max(0.0) / 4096.0;
        in_bands(canvas, width * 3, |first, band| grade(band, first, width, lut, k, per_level));
    }
}

/// Reparte las filas entre tres hilos. Le pasa a `work` el número de la primera de cada tramo.
pub fn in_bands(canvas: &mut [u8], row_bytes: usize, work: impl Fn(usize, &mut [u8]) + Sync) {
    let rows = canvas.len() / row_bytes;
    if rows < 360 {
        return work(0, canvas);
    }
    let each = rows.div_ceil(3);
    thread::scope(|s| {
        let mut bands = canvas.chunks_mut(each * row_bytes).enumerate();
        let last = bands.next_back();
        for (i, band) in bands {
            let work = &work;
            s.spawn(move || work(i * each, band));
        }
        if let Some((i, band)) = last {
            work(i * each, band);
        }
    });
}

fn grade(band: &mut [u8], first: usize, width: usize, lut: &[[u16; 3]; 256], k: f32, per_level: f32) {
    // Fila en curso: un canal en cada una, y el tramado
    let [mut reds, mut greens, mut blues, mut grain]: [Vec<f32>; 4] = Default::default();
    for (y, line) in band.chunks_exact_mut(width * 3).enumerate() {
        let dither = &DITHER[(first + y) % 4];
        if k == 0.0 {
            for (x, px) in line.chunks_exact_mut(3).enumerate() {
                for (c, p) in px.iter_mut().enumerate() {
                    *p = ((i32::from(lut[*p as usize][c]) + dither[x % 4]) >> 4).min(255) as u8;
                }
            }
            continue;
        }
        // Por canales separados, el compilador hace varios píxeles a la vez
        for row in [&mut reds, &mut greens, &mut blues] {
            row.resize(width, 0.0);
        }
        grain.clear();
        // El -0,5 vuelve piso al redondeo de abajo
        grain.extend((0..width).map(|x| dither[x % 4] as f32 / 16.0 - 0.5));
        for (((px, r), g), b) in line.chunks_exact(3).zip(&mut reds).zip(&mut greens).zip(&mut blues) {
            *r = f32::from(lut[px[0] as usize][0]);
            *g = f32::from(lut[px[1] as usize][1]);
            *b = f32::from(lut[px[2] as usize][2]);
        }
        for (((r, g), b), &d) in reds.iter_mut().zip(&mut greens).zip(&mut blues).zip(&grain) {
            let luma = 0.2126 * *r + 0.7152 * *g + 0.0722 * *b;
            let (top, low) = (if *r > *g { *r } else { *g }, if *r < *g { *r } else { *g });
            let vivid = (if top > *b { top } else { *b }) - (if low < *b { low } else { *b }); // 0 a 4080
            let f = 1.0 + k - per_level * vivid;
            *r = to_byte((luma + (*r - luma) * f) / 16.0 + d);
            *g = to_byte((luma + (*g - luma) * f) / 16.0 + d);
            *b = to_byte((luma + (*b - luma) * f) / 16.0 + d);
        }
        for (((px, r), g), b) in line.chunks_exact_mut(3).zip(&reds).zip(&greens).zip(&blues) {
            px.copy_from_slice(&[r.to_bits() as u8, g.to_bits() as u8, b.to_bits() as u8]);
        }
    }
}

/// Recorta a 0..255 y deja el entero más cercano en los bits bajos del número: convertir así es varias veces más rápido.
#[inline(always)]
fn to_byte(v: f32) -> f32 {
    let v = if v > 0.0 { v } else { 0.0 };
    (if v < 255.0 { v } else { 255.0 }) + 8_388_608.0
}

fn table(look: Look) -> Vec<[u16; 3]> {
    let part = |v: i32| v.clamp(-100, 100) as f32 / 100.0;
    let gain = 2f32.powf(look.exposure.clamp(-20, 20) as f32 / 10.0);
    // Ganancias de cámara: cálido sube el rojo y baja el azul; tinte positivo va al magenta. Los grises no cambian de luz
    let (t, m) = (part(look.temp), part(look.tint));
    let wb = [2f32.powf(0.6 * t), 2f32.powf(-0.35 * m), 2f32.powf(-0.6 * t)];
    let luma = 0.2126 * wb[0] + 0.7152 * wb[1] + 0.0722 * wb[2];
    let channel = |x: f32, c: usize| {
        let v = expose(to_linear(x) * wb[c] / luma, gain, wb[c] / luma);
        let v = from_linear(v);
        // Cada curva es creciente y deja 0 en 0 y 1 en 1
        let v = v + 0.8 * part(look.brightness) * v * (1.0 - v);
        let v = v + 0.9 * part(look.shadows) * v * (1.0 - v).powi(3);
        let v = v + 0.9 * part(look.highlights) * v.powi(3) * (1.0 - v);
        v + part(look.contrast) * (v * v * (3.0 - 2.0 * v) - v)
    };
    (0..256)
        .map(|i| [0, 1, 2].map(|c| (channel(i as f32 / 255.0, c) * (255 * STEPS) as f32).round() as u16))
        .collect()
}

/// Multiplica la luz. Al subir, lo más claro se comprime en vez de quemarse; `top` es adonde llega el blanco.
fn expose(x: f32, gain: f32, top: f32) -> f32 {
    const KNEE: f32 = 0.6;
    let v = x * gain;
    let top = (top * gain).max(1.0);
    if v <= KNEE || top <= 1.0 {
        return v.min(1.0);
    }
    let slope = (top - KNEE) / (1.0 - KNEE);
    let t = (v - KNEE) / (top - KNEE);
    KNEE + (1.0 - KNEE) * slope * t / (1.0 + (slope - 1.0) * t)
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Pasa los valores de la escala anterior (-50 a 50) a la que más se le parece en los tonos medios.
pub fn from_old_scale(brightness: i32, contrast: i32, saturation: i32, temp: i32) -> Look {
    let scaled = |v: i32, by: f32| (v as f32 * by).round().clamp(-100.0, 100.0) as i32;
    Look {
        brightness: scaled(brightness, 3.9),
        contrast: scaled(contrast, 2.0),
        saturation: scaled(saturation, 2.0),
        temp: scaled(temp, 3.0),
        ..Look::default()
    }
}

/// Qué parte de la imagen (0 a 100) llegó al tope y perdió el detalle. Mira uno de cada 61 píxeles.
pub fn clipped_pct(rgb: &[u8]) -> u32 {
    let (mut burnt, mut seen) = (0u32, 0u32);
    for px in rgb.chunks_exact(3).step_by(61) {
        seen += 1;
        burnt += u32::from(px.iter().all(|&c| c >= 253));
    }
    burnt * 100 / seen.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(look: Look) -> Vec<[f32; 3]> {
        // Cada gris ocupa 16 píxeles, para promediar el tramado
        (0..=255u8)
            .map(|v| {
                let mut img = [v; 16 * 3];
                let mut g = Grader::default();
                for y in 0..4 {
                    g.apply(&mut img[y * 12..][..12], 4, look);
                }
                [0, 1, 2].map(|c| img.chunks_exact(3).map(|p| f32::from(p[c])).sum::<f32>() / 16.0)
            })
            .collect()
    }

    fn each_tone() -> Vec<Look> {
        let l = Look::default();
        [-100, -30, 30, 100]
            .into_iter()
            .flat_map(|v| {
                [
                    Look { brightness: v, ..l },
                    Look { contrast: v, ..l },
                    Look { highlights: v, ..l },
                    Look { shadows: v, ..l },
                    Look { exposure: v / 5, ..l },
                ]
            })
            .collect()
    }

    #[test]
    fn las_curvas_conservan_las_puntas_y_no_dan_vuelta_atras() {
        for look in each_tone() {
            let r = ramp(look);
            assert_eq!(r[0], [0.0; 3], "{look:?}");
            if look.exposure >= 0 {
                assert_eq!(r[255], [255.0; 3], "{look:?}");
            }
            for (i, p) in r.windows(2).enumerate() {
                assert!(p[1][0] >= p[0][0] - 0.8, "{look:?} en {i}: {p:?}");
                assert!(p[1][0] - p[0][0] <= 6.5 || look.exposure > 0 && i < 8, "{look:?} salta en {i}: {p:?}");
            }
        }
    }

    #[test]
    fn los_grises_siguen_grises_y_la_temperatura_no_tine_el_negro() {
        for look in each_tone() {
            for p in ramp(Look { saturation: 100, ..look }) {
                assert!((p[0] - p[1]).abs() < 0.6 && (p[2] - p[1]).abs() < 0.6, "{look:?} {p:?}");
            }
        }
        let r = ramp(Look { temp: 100, ..Look::default() });
        assert_eq!(r[0], [0.0; 3]);
        assert!(r[10][0] - r[10][2] < 10.0, "{:?}", r[10]);
        assert!(r[128][0] - r[128][2] > 25.0, "{:?}", r[128]);
        // La luz del gris medio queda donde estaba
        let light = |p: [f32; 3]| 0.2126 * to_linear(p[0] / 255.0) + 0.7152 * to_linear(p[1] / 255.0) + 0.0722 * to_linear(p[2] / 255.0);
        for look in [Look { temp: 100, ..Look::default() }, Look { temp: -100, ..Look::default() }, Look { tint: 100, ..Look::default() }] {
            let now = from_linear(light(ramp(look)[128])) * 255.0;
            assert!((now - 128.0).abs() < 1.5, "{look:?}: {now}");
        }
    }

    #[test]
    fn la_saturacion_cuida_lo_que_ya_es_vivo() {
        let shift = |px: [u8; 3]| {
            let mut img = px;
            Grader::default().apply(&mut img, 1, Look { saturation: 100, ..Look::default() });
            let span = |p: [u8; 3]| f32::from(*p.iter().max().unwrap() - *p.iter().min().unwrap());
            span(img) / span(px)
        };
        let (dull, skin, vivid) = (shift([130, 120, 115]), shift([200, 150, 125]), shift([240, 60, 40]));
        assert!(dull > 1.7 && skin < dull && vivid < 1.25, "{dull} {skin} {vivid}");
        let mut gray = [200, 30, 90];
        Grader::default().apply(&mut gray, 1, Look { saturation: -100, ..Look::default() });
        assert!(gray[0].abs_diff(gray[1]) <= 1 && gray[1].abs_diff(gray[2]) <= 1);
    }

    #[test]
    fn un_paso_chico_se_nota_poco() {
        let l = Look::default();
        for look in [Look { brightness: 1, ..l }, Look { contrast: 1, ..l }, Look { temp: 1, ..l }, Look { shadows: 1, ..l }] {
            for (v, p) in ramp(look).iter().enumerate() {
                assert!(p.iter().all(|c| (c - v as f32).abs() <= 1.1), "{look:?} en {v}: {p:?}");
            }
        }
    }

    #[test]
    fn la_escala_anterior_se_parece_en_los_medios() {
        // Antes: brillo 10 sumaba 20 a todo; contraste 20 era pendiente 1,2; temperatura 10 corría 7 el rojo y el azul
        let at = |look: Look, v: usize| ramp(look)[v];
        assert!((at(from_old_scale(10, 0, 0, 0), 128)[0] - 148.0).abs() < 3.0);
        let c = from_old_scale(0, 20, 0, 0);
        assert!((at(c, 148)[0] - at(c, 108)[0] - 48.0).abs() < 3.0);
        let t = at(from_old_scale(0, 0, 0, 10), 128);
        assert!((t[0] - 135.0).abs() < 3.0 && (t[2] - 121.0).abs() < 4.0, "{t:?}");
        assert_eq!(from_old_scale(0, 0, 0, 0), Look::default());
    }

    /// Píxel por píxel y con cuentas dobles: lento, pero se ve que está bien.
    #[test]
    fn la_pasada_rapida_da_lo_mismo_que_la_simple() {
        use rand::{Rng, SeedableRng};
        let mut rng = rand::rngs::StdRng::seed_from_u64(5);
        // 363 filas van en tres hilos y cada tramo empieza en otra fila del tramado
        for (width, height) in [(7usize, 5usize), (9, 363)] {
            for saturation in [0, -100, -40, 35, 100] {
                let look = Look { saturation, contrast: 20, temp: -30, exposure: 4, ..Look::default() };
                let before: Vec<u8> = (0..width * height * 3).map(|_| rng.gen()).collect();
                let mut after = before.clone();
                Grader::default().apply(&mut after, width, look);
                let lut = table(look);
                let k = f64::from(saturation) / 100.0;
                for (i, (old, new)) in before.chunks(3).zip(after.chunks(3)).enumerate() {
                    let (x, y) = (i % width, i / width);
                    let v = [0, 1, 2].map(|c| f64::from(lut[old[c] as usize][c]) / 16.0);
                    let luma = 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
                    let vivid = v.iter().cloned().fold(0.0, f64::max) - v.iter().cloned().fold(255.0, f64::min);
                    let f = 1.0 + k - k.max(0.0) * vivid / 256.0;
                    for c in 0..3 {
                        let exact = luma + (v[c] - luma) * f + f64::from(DITHER[y % 4][x % 4]) / 16.0;
                        let near = [exact - 1e-3, exact + 1e-3].map(|e| e.floor().clamp(0.0, 255.0) as u8);
                        assert!(near.contains(&new[c]), "{look:?} en {x},{y}: {old:?} dio {new:?}, canal {c} era {exact}");
                    }
                }
            }
        }
    }

    #[test]
    fn avisa_cuanto_se_quemo() {
        let mut img = vec![200u8; 61 * 100 * 3];
        assert_eq!(clipped_pct(&img), 0);
        img[..61 * 25 * 3].fill(253);
        assert_eq!(clipped_pct(&img), 25);
        assert_eq!(clipped_pct(&[]), 0);
    }
}
