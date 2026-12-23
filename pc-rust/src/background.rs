//! Fondo de la cámara: desenfocado, de un color o con una imagen propia.
//!
//! El modelo de MediaPipe (`assets/selfie_segmenter.onnx`) separa a la persona en 256x144 y corre con Windows ML, que
//! ya viene con Windows. Un filtro guiado por la imagen real lleva ese recorte a los bordes de verdad. El modelo va
//! en su propio hilo: si no llega a tiempo se usa el recorte anterior, así la cámara nunca lo espera de más.

use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::color::in_bands;

const MASK_W: usize = 256;
const MASK_H: usize = 144;
const MASK_LEN: usize = MASK_W * MASK_H;

/// Lo que se espera al recorte de este cuadro antes de seguir con el anterior.
const PATIENCE: Duration = Duration::from_millis(9);

/// Sin placa de video cada recorte ocupa a varios núcleos: alcanza con unos 20 por segundo.
const CPU_PACE: Duration = Duration::from_millis(45);

#[derive(Clone, Default)]
pub enum Backdrop {
    #[default]
    Original,
    Blur,
    Color([u8; 3]),
    Image(Arc<image::DynamicImage>),
}

/// Cómo está el recorte, para mostrarlo en pantalla.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    /// Con qué corre: «la placa de video» o «el procesador».
    Running(&'static str),
    /// Nunca anduvo en esta PC: se ve el fondo original.
    Failed(String),
    /// Anduvo y se cortó: queda todo tapado, porque mostrar de golpe la habitación sería peor.
    Stopped(String),
}

#[derive(Default)]
pub struct Background {
    backdrop: Backdrop,
    worker: Option<Worker>,
    small: Vec<f32>,
    luma: Vec<f32>,
    matte: Matte,
    blur: Blur,
    /// La imagen elegida, ya al tamaño de salida.
    picture: Option<((usize, usize), Vec<u8>)>,
}

impl Background {
    /// Con el fondo original se cierra el modelo: apagado no gasta nada.
    pub fn set(&mut self, backdrop: Backdrop) {
        self.picture = None;
        if matches!(backdrop, Backdrop::Original) {
            *self = Self::default();
        } else if self.worker.is_none() {
            self.worker = Some(Worker::start());
        }
        self.backdrop = backdrop;
    }

    pub fn status(&self) -> Option<Status> {
        self.worker.as_ref().map(|w| w.shared.0.lock().unwrap().status.clone())
    }

    pub fn apply(&mut self, canvas: &mut [u8], (w, h): (usize, usize)) {
        let Some(worker) = &self.worker else { return };
        if w < MASK_W || h < MASK_H || canvas.len() != w * h * 3 {
            return;
        }
        shrink(canvas, (w, h), &mut self.small);
        let Some(mask) = worker.mask(&self.small) else { return };
        self.luma.clear();
        self.luma.extend(self.small.chunks_exact(3).map(|p| 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]));
        self.matte.update(&mask, &self.luma);
        match &self.backdrop {
            Backdrop::Original => {}
            Backdrop::Blur => {
                self.blur.update(&self.small, &self.matte.soft);
                let blur = &self.blur;
                self.matte.compose(canvas, (w, h), || {
                    let mut wide = WideRows::new(w);
                    move |y, xs, line| blur.row(&mut wide, y, h, xs, line)
                });
            }
            Backdrop::Color(color) => self.matte.compose(canvas, (w, h), || {
                |_, _, line| line.chunks_exact_mut(3).for_each(|px| px.copy_from_slice(color))
            }),
            Backdrop::Image(img) => {
                if self.picture.as_ref().is_none_or(|(size, _)| *size != (w, h)) {
                    let fill = img.resize_to_fill(w as u32, h as u32, image::imageops::FilterType::Triangle);
                    self.picture = Some(((w, h), fill.to_rgb8().into_raw()));
                }
                let Some((_, picture)) = &self.picture else { return };
                self.matte.compose(canvas, (w, h), || {
                    |y, xs, line| line.copy_from_slice(&picture[(y * w + xs.start) * 3..][..line.len()])
                });
            }
        }
    }
}

/// La imagen a 256x144 en 0..1, promediando 16 puntos por píxel.
fn shrink(rgb: &[u8], (w, h): (usize, usize), out: &mut Vec<f32>) {
    out.clear();
    for my in 0..MASK_H {
        for mx in 0..MASK_W {
            let mut sum = [0u32; 3];
            for k in 0..16 {
                let x = (mx * 8 + (k % 4) * 2 + 1) * w / (MASK_W * 8);
                let y = (my * 8 + (k / 4) * 2 + 1) * h / (MASK_H * 8);
                let px = &rgb[(y * w + x) * 3..][..3];
                for (s, &c) in sum.iter_mut().zip(px) {
                    *s += u32::from(c);
                }
            }
            out.extend(sum.map(|s| s as f32 / (16.0 * 255.0)));
        }
    }
}

// --- Recorte ---

/// Lleva el recorte chico a los bordes de la imagen (filtro guiado: en cada zona, recorte = a·luz + b).
#[derive(Default)]
struct Matte {
    /// Recorte suavizado en el tiempo.
    soft: Vec<f32>,
    a: Vec<f32>,
    b: Vec<f32>,
    tmp: [Vec<f32>; 5],
}

impl Matte {
    const RADIUS: usize = 3;
    /// Cuánto contraste tiene que haber para tomarlo como borde.
    const EDGE: f32 = 0.0008;

    fn update(&mut self, mask: &[f32], luma: &[f32]) {
        if self.soft.len() == MASK_LEN {
            for (old, &new) in self.soft.iter_mut().zip(mask) {
                // Donde el modelo duda pesa más lo anterior: así el borde no titila. Lo seguro cambia ya
                let doubt = 1.0 - (2.0 * new - 1.0).abs();
                let change = (new - *old).abs();
                *old = new + (*old - new) * (0.75 * doubt * (1.0 - change)).clamp(0.0, 1.0);
            }
        } else {
            self.soft = mask.to_vec();
        }
        let [mean_i, mean_p, mean_ip, mean_ii, work] = &mut self.tmp;
        let soft = &self.soft;
        box_mean(luma.iter().copied(), Self::RADIUS, mean_i, work);
        box_mean(soft.iter().copied(), Self::RADIUS, mean_p, work);
        box_mean(luma.iter().zip(soft).map(|(i, p)| i * p), Self::RADIUS, mean_ip, work);
        box_mean(luma.iter().map(|i| i * i), Self::RADIUS, mean_ii, work);
        let (mut a, mut b) = (Vec::with_capacity(MASK_LEN), Vec::with_capacity(MASK_LEN));
        for k in 0..MASK_LEN {
            let slope = (mean_ip[k] - mean_i[k] * mean_p[k]) / (mean_ii[k] - mean_i[k] * mean_i[k] + Self::EDGE);
            a.push(slope);
            b.push(mean_p[k] - slope * mean_i[k]);
        }
        box_mean(a.into_iter(), Self::RADIUS, &mut self.a, work);
        box_mean(b.into_iter(), Self::RADIUS, &mut self.b, work);
    }

    /// Mezcla cada fila con el fondo. `backdrop` da, para cada hilo, lo que escribe el tramo que se le pide.
    fn compose<F: FnMut(usize, Range<usize>, &mut [u8])>(&self, canvas: &mut [u8], (w, h): (usize, usize), backdrop: impl Fn() -> F + Sync) {
        let sure: Vec<Sure> = self.a.iter().zip(&self.b).map(|(&a, &b)| Sure::of(a, b)).collect();
        in_bands(canvas, w * 3, |first, band| self.compose_band(band, first, (w, h), &sure, backdrop()));
    }

    fn compose_band(&self, band: &mut [u8], first: usize, (w, h): (usize, usize), sure: &[Sure], mut backdrop: impl FnMut(usize, Range<usize>, &mut [u8])) {
        let (mut alpha, mut behind) = (vec![0u16; w], vec![0u8; w * 3]);
        let (mut wide_a, mut wide_b) = (WideRows::new(w), WideRows::new(w));
        let mut runs: Vec<(Sure, Range<usize>)> = Vec::new();
        for (i, line) in band.chunks_exact_mut(w * 3).enumerate() {
            let y = first + i;
            let (row, _) = place(y, h, MASK_H);
            let (a0, a1, f) = wide_a.pair(&self.a, (MASK_W, MASK_H), 1, y, h);
            let (b0, b1, _) = wide_b.pair(&self.b, (MASK_W, MASK_H), 1, y, h);
            // Tramos seguidos de persona, de fondo o de borde
            runs.clear();
            let (top, bottom) = (&sure[row * MASK_W..][..MASK_W], &sure[(row + 1) * MASK_W..][..MASK_W]);
            let mut from = 0;
            for cell in 0..MASK_W - 1 {
                let to = if cell == MASK_W - 2 { w } else { cell_start(cell + 1, w) };
                let four = [top[cell], top[cell + 1], bottom[cell], bottom[cell + 1]];
                let kind = if four.iter().all(|k| *k == four[0]) { four[0] } else { Sure::No };
                match runs.last_mut() {
                    Some((last, xs)) if *last == kind => xs.end = to,
                    _ => runs.push((kind, from..to)),
                }
                from = to;
            }
            for (kind, xs) in runs.drain(..) {
                let bytes = xs.start * 3..xs.end * 3;
                let (front, back) = (&mut line[bytes.clone()], &mut behind[bytes]);
                match kind {
                    Sure::Person => {}
                    Sure::Backdrop => backdrop(y, xs, front),
                    Sure::No => {
                        for ((x, out), px) in xs.clone().zip(&mut alpha[xs.clone()]).zip(front.chunks_exact(3)) {
                            let luma = (0.299 * f32::from(px[0]) + 0.587 * f32::from(px[1]) + 0.114 * f32::from(px[2])) / 255.0;
                            let m = (a0[x] + (a1[x] - a0[x]) * f) * luma + b0[x] + (b1[x] - b0[x]) * f;
                            // Lo dudoso se decide: un borde demasiado blando se ve como un halo
                            let m = ((m - LOW) / (HIGH - LOW)).clamp(0.0, 1.0);
                            *out = (m * m * (3.0 - 2.0 * m) * 256.0) as u16;
                        }
                        backdrop(y, xs.clone(), back);
                        for ((px, back), &m) in front.chunks_exact_mut(3).zip(back.chunks_exact(3)).zip(&alpha[xs]) {
                            for (p, &q) in px.iter_mut().zip(back) {
                                *p = ((u16::from(*p) * m + u16::from(q) * (256 - m)) >> 8) as u8;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Hasta `LOW` es fondo y desde `HIGH` es persona.
const LOW: f32 = 0.3;
const HIGH: f32 = 0.75;

/// Lo que se sabe de un punto del recorte sin mirar la imagen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sure {
    Person,
    Backdrop,
    No,
}

impl Sure {
    /// `a·luz + b` con la luz en sus dos extremos.
    fn of(a: f32, b: f32) -> Self {
        if b.min(a + b) >= HIGH {
            Self::Person
        } else if b.max(a + b) <= LOW {
            Self::Backdrop
        } else {
            Self::No
        }
    }
}

/// Entre qué dos puntos de una fila de `size` cae el punto `d` de una salida de `out`, y el peso del segundo.
fn place(d: usize, out: usize, size: usize) -> (usize, f32) {
    let at = ((d as f32 + 0.5) * size as f32 / out as f32 - 0.5).clamp(0.0, (size - 1) as f32);
    let first = (at as usize).min(size - 2);
    (first, at - first as f32)
}

/// Primer punto de una fila de `w` que cae entre los puntos `cell` y `cell + 1` del recorte.
fn cell_start(cell: usize, w: usize) -> usize {
    ((2 * cell + 1) * w - MASK_W).div_ceil(2 * MASK_W)
}

/// Promedio de un cuadrado de lado `2 * radius + 1`, con los bordes repetidos.
fn box_mean(src: impl Iterator<Item = f32>, radius: usize, out: &mut Vec<f32>, work: &mut Vec<f32>) {
    work.clear();
    work.extend(src);
    out.clear();
    out.resize(MASK_LEN, 0.0);
    blur_axes::<1>(work, out, (MASK_W, MASK_H), radius);
}

/// Un promedio a lo ancho y otro a lo alto, con `N` valores por píxel. El resultado queda en `out`.
fn blur_axes<const N: usize>(work: &mut [f32], out: &mut [f32], (w, h): (usize, usize), radius: usize) {
    let (n, scale) = (N, 1.0 / (2 * radius + 1) as f32);
    for (src, dst) in work.chunks_exact(w * N).zip(out.chunks_exact_mut(w * N)) {
        let src = src.as_chunks::<N>().0;
        let mut sum = src[0].map(|v| v * radius as f32);
        for px in (0..=radius).map(|x| &src[x.min(w - 1)]) {
            (0..N).for_each(|c| sum[c] += px[c]);
        }
        for (x, px) in dst.as_chunks_mut::<N>().0.iter_mut().enumerate() {
            let (next, old) = (&src[(x + radius + 1).min(w - 1)], &src[x.saturating_sub(radius)]);
            for c in 0..N {
                px[c] = sum[c] * scale;
                sum[c] += next[c] - old[c];
            }
        }
    }
    work.copy_from_slice(out);
    let row = |y: usize| y.min(h - 1) * w * n..(y.min(h - 1) + 1) * w * n;
    let mut sum: Vec<f32> = work[row(0)].iter().map(|v| v * radius as f32).collect();
    for y in 0..=radius {
        sum.iter_mut().zip(&work[row(y)]).for_each(|(s, v)| *s += v);
    }
    for y in 0..h {
        out[row(y)].iter_mut().zip(&sum).for_each(|(o, s)| *o = s * scale);
        let (next, old) = (&work[row(y + radius + 1)], &work[row(y.saturating_sub(radius))]);
        for ((s, a), b) in sum.iter_mut().zip(next).zip(old) {
            *s += a - b;
        }
    }
}

/// Filas de una imagen chica agrandadas a lo ancho; la mezcla a lo alto la hace quien las usa.
struct WideRows {
    rows: [Vec<f32>; 2],
    ready: [usize; 2],
    across: Vec<(usize, f32)>,
}

impl WideRows {
    fn new(w: usize) -> Self {
        Self { rows: Default::default(), ready: [usize::MAX; 2], across: (0..w).map(|x| place(x, w, MASK_W)).collect() }
    }

    /// Las dos filas vecinas de la fila `y` de una salida de `h`, y el peso de la segunda.
    fn pair(&mut self, src: &[f32], (sw, sh): (usize, usize), n: usize, y: usize, h: usize) -> (&[f32], &[f32], f32) {
        let (first, f) = place(y, h, sh);
        for want in [first, first + 1] {
            if self.ready.contains(&want) {
                continue;
            }
            let keep = if want == first { first + 1 } else { first };
            let slot = usize::from(self.ready[0] == keep);
            let (row, line) = (&src[want * sw * n..][..sw * n], &mut self.rows[slot]);
            line.clear();
            for &(i, f) in &self.across {
                let i = i * n;
                line.extend((0..n).map(|c| row[i + c] + (row[i + n + c] - row[i + c]) * f));
            }
            self.ready[slot] = want;
        }
        let second = usize::from(self.ready[1] == first + 1);
        (&self.rows[1 - second], &self.rows[second], f)
    }
}

// --- Desenfoque ---

/// Fondo desenfocado sin que la persona manche alrededor: cada píxel pesa según cuánto es fondo.
#[derive(Default)]
struct Blur {
    small: Vec<f32>,
    work: Vec<f32>,
}

impl Blur {
    /// Parte de la misma imagen chica que ve el modelo.
    fn update(&mut self, image: &[f32], person: &[f32]) {
        self.small.clear();
        for (px, m) in image.chunks_exact(3).zip(person) {
            let weight = (1.0 - m * 1.6).max(0.002);
            self.small.extend([px[0] * weight, px[1] * weight, px[2] * weight, weight]);
        }
        self.work.resize(self.small.len(), 0.0);
        for radius in [6, 4] {
            blur_axes::<4>(&mut self.small, &mut self.work, (MASK_W, MASK_H), radius);
            std::mem::swap(&mut self.small, &mut self.work);
        }
        for px in self.small.chunks_exact_mut(4) {
            let k = 255.0 / px[3];
            px[..3].iter_mut().for_each(|c| *c *= k);
        }
    }

    fn row(&self, wide: &mut WideRows, y: usize, h: usize, xs: Range<usize>, line: &mut [u8]) {
        let (top, bottom, f) = wide.pair(&self.small, (MASK_W, MASK_H), 4, y, h);
        let xs = xs.start * 4..xs.end * 4;
        for ((px, a), b) in line.chunks_exact_mut(3).zip(top[xs.clone()].chunks_exact(4)).zip(bottom[xs].chunks_exact(4)) {
            for c in 0..3 {
                // Al sumar 2^23 el entero más cercano queda en los bits bajos: más rápido que convertir
                px[c] = (a[c] + (b[c] - a[c]) * f + 8_388_608.0).to_bits() as u8;
            }
        }
    }
}

// --- Modelo ---

struct Work {
    input: Option<Vec<f32>>,
    asked: u64,
    last: Option<Instant>,
    done: u64,
    mask: Option<Arc<Vec<f32>>>,
    status: Status,
    stop: bool,
}

type Shared = Arc<(Mutex<Work>, Condvar)>;

struct Worker {
    shared: Shared,
}

impl Worker {
    fn start() -> Self {
        let work = Work { input: None, asked: 0, last: None, done: 0, mask: None, status: Status::Loading, stop: false };
        let shared: Shared = Arc::new((Mutex::new(work), Condvar::new()));
        let theirs = shared.clone();
        let spawned = thread::Builder::new().name("cam-fondo".to_string()).spawn(move || run(&theirs));
        if let Err(e) = spawned {
            shared.0.lock().unwrap().status = Status::Failed(e.to_string());
        }
        Self { shared }
    }

    /// Pide el recorte de este cuadro y lo espera un rato; si no llega, da el último. None si no se puede recortar.
    /// Mientras carga devuelve un recorte vacío: mejor tapar todo que mostrar lo que se quería ocultar.
    fn mask(&self, small: &[f32]) -> Option<Arc<Vec<f32>>> {
        let (lock, bell) = &*self.shared;
        let mut work = lock.lock().unwrap();
        if matches!(work.status, Status::Failed(_)) {
            return None;
        }
        if matches!(work.status, Status::Stopped(_)) {
            return Some(Arc::new(vec![0.0; MASK_LEN]));
        }
        let rest = if work.status == Status::Running(CPU) { CPU_PACE } else { Duration::ZERO };
        if work.done == work.asked && work.last.is_none_or(|t| t.elapsed() >= rest) {
            work.last = Some(Instant::now());
            // Por canales, como los pide el modelo
            let mut input = Vec::with_capacity(MASK_LEN * 3);
            for c in 0..3 {
                input.extend(small.iter().skip(c).step_by(3));
            }
            work.input = Some(input);
            work.asked += 1;
            bell.notify_all();
        }
        if work.mask.is_some() {
            work = bell.wait_timeout_while(work, PATIENCE, |w| w.done != w.asked).unwrap().0;
        }
        Some(work.mask.clone().unwrap_or_else(|| Arc::new(vec![0.0; MASK_LEN])))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().stop = true;
        self.shared.1.notify_all();
    }
}

fn run(shared: &Shared) {
    let (lock, bell) = &**shared;
    let set = |status| lock.lock().unwrap().status = status;
    let mut model = match Model::open() {
        Ok(m) => m,
        Err(e) => return set(Status::Failed(e)),
    };
    set(Status::Running(model.device));
    loop {
        let input = {
            let work = lock.lock().unwrap();
            let mut work = bell.wait_while(work, |w| w.input.is_none() && !w.stop).unwrap();
            if work.stop {
                return;
            }
            work.input.take().unwrap_or_default()
        };
        let mut result = model.run(&input);
        if result.is_err() && model.device != CPU {
            // La placa puede fallar en cualquier momento (controlador, suspensión): se sigue con el procesador
            result = Model::open_on(false).and_then(|m| {
                model = m;
                set(Status::Running(model.device));
                model.run(&input)
            });
        }
        let mut work = lock.lock().unwrap();
        work.done = work.asked;
        match result {
            Ok(mask) => work.mask = Some(Arc::new(mask)),
            Err(e) => {
                work.status = Status::Stopped(e);
                bell.notify_all();
                return;
            }
        }
        bell.notify_all();
    }
}

const GPU: &str = "la placa de video";
const CPU: &str = "el procesador";

struct Model {
    device: &'static str,
    #[cfg(windows)]
    session: windows::AI::MachineLearning::LearningModelSession,
}

impl Model {
    /// Prueba la placa y, si no anda, el procesador.
    fn open() -> Result<Self, String> {
        Self::open_on(true).or_else(|_| Self::open_on(false))
    }

    fn open_on(gpu: bool) -> Result<Self, String> {
        let mut model = Self::load(gpu)?;
        // La primera vez arma los programas de la placa: que no le toque a un cuadro de verdad
        model.run(&vec![0.5; MASK_LEN * 3])?;
        Ok(model)
    }

    #[cfg(windows)]
    fn load(gpu: bool) -> Result<Self, String> {
        use windows::AI::MachineLearning as ml;
        use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let open = || -> windows::core::Result<_> {
            // SAFETY: solo prepara COM en este hilo, que es propio; repetirlo no molesta
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let stream = InMemoryRandomAccessStream::new()?;
            let writer = DataWriter::CreateDataWriter(&stream)?;
            writer.WriteBytes(include_bytes!("../assets/selfie_segmenter.onnx"))?;
            writer.StoreAsync()?.get()?;
            stream.Seek(0)?;
            let model = ml::LearningModel::LoadFromStream(&RandomAccessStreamReference::CreateFromStream(&stream)?)?;
            let kind = if gpu { ml::LearningModelDeviceKind::DirectXHighPerformance } else { ml::LearningModelDeviceKind::Cpu };
            ml::LearningModelSession::CreateFromModelOnDevice(&model, &ml::LearningModelDevice::Create(kind)?)
        };
        let session = open().map_err(|e| e.message())?;
        Ok(Self { device: if gpu { GPU } else { CPU }, session })
    }

    #[cfg(not(windows))]
    fn load(_gpu: bool) -> Result<Self, String> {
        Err("Solo funciona en Windows".to_string())
    }

    #[cfg(windows)]
    fn run(&mut self, input: &[f32]) -> Result<Vec<f32>, String> {
        use windows::core::{h, Interface, HSTRING};
        use windows::AI::MachineLearning as ml;
        let eval = || -> windows::core::Result<_> {
            let tensor = ml::TensorFloat::CreateFromShapeArrayAndDataArray(&[1, 3, MASK_H as i64, MASK_W as i64], input)?;
            let binding = ml::LearningModelBinding::CreateFromSession(&self.session)?;
            binding.Bind(h!("image"), &tensor)?;
            let result = self.session.Evaluate(&binding, &HSTRING::new())?;
            let view = result.Outputs()?.Lookup(h!("mask"))?.cast::<ml::TensorFloat>()?.GetAsVectorView()?;
            let mut mask = vec![0f32; MASK_LEN];
            let got = view.GetMany(0, &mut mask)?;
            Ok((mask, got as usize))
        };
        let (mask, got) = eval().map_err(|e| e.message())?;
        if got != MASK_LEN || mask.iter().any(|v| !v.is_finite()) {
            return Err("El modelo devolvió un recorte incompleto".to_string());
        }
        Ok(mask)
    }

    #[cfg(not(windows))]
    fn run(&mut self, _input: &[f32]) -> Result<Vec<f32>, String> {
        Err("Solo funciona en Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (usize, usize) = (640, 360);

    /// Un fondo con el recorte ya puesto, sin modelo.
    fn ready(backdrop: Backdrop, status: Status, mask: impl Fn(usize) -> f32) -> Background {
        let mask = (0..MASK_LEN).map(|i| mask(i % MASK_W)).collect();
        let work = Work { input: None, asked: 0, last: None, done: 0, mask: Some(Arc::new(mask)), status, stop: false };
        let worker = Worker { shared: Arc::new((Mutex::new(work), Condvar::new())) };
        Background { backdrop, worker: Some(worker), ..Background::default() }
    }

    fn picture() -> Vec<u8> {
        (0..SIZE.0 * SIZE.1).flat_map(|i| [(i % SIZE.0 / 3) as u8, 90, 60]).collect()
    }

    fn at(img: &[u8], x: usize) -> [u8; 3] {
        img[(180 * SIZE.0 + x) * 3..][..3].try_into().unwrap()
    }

    #[test]
    fn cambia_el_fondo_y_no_toca_a_la_persona() {
        let img = picture();
        // Persona a la izquierda, fondo a la derecha
        let half = |x: usize| f32::from(u8::from(x < MASK_W / 2));
        let green = [0, 177, 64];
        let mut out = img.clone();
        ready(Backdrop::Color(green), Status::Running(CPU), half).apply(&mut out, SIZE);
        assert_eq!(at(&out, 100), at(&img, 100));
        assert_eq!(at(&out, 600), green);

        let blue = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(30, 30, image::Rgb([5, 6, 200])));
        let mut out = img.clone();
        ready(Backdrop::Image(Arc::new(blue)), Status::Running(CPU), half).apply(&mut out, SIZE);
        assert_eq!((at(&out, 100), at(&out, 600)), (at(&img, 100), [5, 6, 200]));

        // El desenfoque de un degradado parejo da casi lo mismo, y la persona no mancha alrededor
        let mut out = img.clone();
        ready(Backdrop::Blur, Status::Running(CPU), half).apply(&mut out, SIZE);
        assert_eq!(at(&out, 100), at(&img, 100));
        assert!(at(&out, 500)[0].abs_diff(at(&img, 500)[0]) < 6, "{:?}", at(&out, 500));
    }

    #[test]
    fn los_tramos_coinciden_con_el_agrandado() {
        for w in [256, 640, 1080, 1280, 1920, 2560, 3840] {
            for cell in 1..MASK_W - 1 {
                let x = cell_start(cell, w);
                assert!(place(x, w, MASK_W).0 >= cell && place(x - 1, w, MASK_W).0 <= cell, "{w} {cell}");
                assert!(place(x + 1, w, MASK_W).0 <= cell + 1);
            }
        }
    }

    #[test]
    fn si_el_modelo_falla_queda_el_original() {
        let img = picture();
        let mut out = img.clone();
        ready(Backdrop::Blur, Status::Failed("x".to_string()), |_| 0.0).apply(&mut out, SIZE);
        assert_eq!(out, img);
        let mut bg = Background::default();
        bg.apply(&mut out, SIZE);
        assert_eq!((out == img, bg.status()), (true, None));
    }

    #[test]
    fn si_se_corta_en_plena_transmision_sigue_tapado() {
        let mut out = picture();
        ready(Backdrop::Color([1, 2, 3]), Status::Stopped("x".to_string()), |_| 1.0).apply(&mut out, SIZE);
        assert!(out.chunks_exact(3).all(|p| p == [1, 2, 3]));
    }

    #[test]
    fn mientras_carga_tapa_todo() {
        let mut bg = ready(Backdrop::Color([1, 2, 3]), Status::Loading, |_| 1.0);
        bg.worker.as_ref().unwrap().shared.0.lock().unwrap().mask = None;
        let mut out = picture();
        bg.apply(&mut out, SIZE);
        assert!(out.chunks_exact(3).all(|p| p == [1, 2, 3]));
    }

    #[test]
    fn el_borde_dudoso_no_titila_y_lo_seguro_cambia_ya() {
        let luma = vec![0.5; MASK_LEN];
        let mut m = Matte::default();
        m.update(&vec![0.4; MASK_LEN], &luma);
        m.update(&vec![0.6; MASK_LEN], &luma);
        assert!(m.soft[0] < 0.55, "{}", m.soft[0]);
        m.update(&vec![1.0; MASK_LEN], &luma);
        assert_eq!(m.soft[0], 1.0);
    }

    #[cfg(windows)]
    #[test]
    fn el_modelo_incluido_corre_en_el_procesador() {
        let mut model = Model::open_on(false).unwrap();
        let mask = model.run(&vec![0.5; MASK_LEN * 3]).unwrap();
        assert!(mask.iter().all(|v| (-0.01..=1.01).contains(v)));
        // Una pared gris no tiene a nadie
        assert!(mask.iter().sum::<f32>() / (MASK_LEN as f32) < 0.2);
    }

    /// `MICRELAY_FOTO=retrato.png MICRELAY_SALIDA=carpeta cargo test --release -- --ignored mide_fondo --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn mide_fondo() {
        let photo = std::env::var("MICRELAY_FOTO").expect("MICRELAY_FOTO con la ruta de una foto");
        let size = (1920usize, 1080usize);
        let photo = image::open(photo).unwrap().resize_to_fill(1920, 1080, image::imageops::FilterType::Triangle).to_rgb8().into_raw();
        for gpu in [true, false] {
            let t = Instant::now();
            let mut model = match Model::open_on(gpu) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("placa {gpu}: {e}");
                    continue;
                }
            };
            let opened = t.elapsed().as_millis();
            let mut small = Vec::new();
            shrink(&photo, size, &mut small);
            let input: Vec<f32> = (0..3).flat_map(|c| small.iter().skip(c).step_by(3).copied().collect::<Vec<_>>()).collect();
            let cpu0 = crate::mf_decoder::tests::cpu_ms();
            let mut ms: Vec<f64> = (0..200)
                .map(|_| {
                    let t = Instant::now();
                    model.run(&input).unwrap();
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            let cpu = (crate::mf_decoder::tests::cpu_ms() - cpu0) / 200.0;
            ms.sort_by(f64::total_cmp);
            eprintln!("modelo en {}: abre en {opened} ms, mediana {:.2} ms, p95 {:.2} ms, procesador {cpu:.2} ms por cuadro", model.device, ms[100], ms[190]);
        }
        let desk = Arc::new(image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(640, 360, |x, y| image::Rgb([(x / 4) as u8, (y / 2) as u8, 120]))));
        for (name, backdrop) in [("desenfocado", Backdrop::Blur), ("color", Backdrop::Color([0, 177, 64])), ("imagen", Backdrop::Image(desk))] {
            let mut bg = Background::default();
            bg.set(backdrop);
            while bg.status() == Some(Status::Loading) {
                thread::sleep(Duration::from_millis(20));
            }
            let mut out = photo.clone();
            let mut ms: Vec<f64> = (0..120)
                .map(|_| {
                    out.copy_from_slice(&photo);
                    let t = Instant::now();
                    bg.apply(&mut out, size);
                    let took = t.elapsed();
                    thread::sleep(Duration::from_millis(16).saturating_sub(took));
                    took.as_secs_f64() * 1e3
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            eprintln!("{name} 1080p, {:?}: mediana {:.2} ms, p95 {:.2} ms", bg.status().unwrap(), ms[60], ms[114]);
            image::save_buffer(format!("{}/fondo-{name}.png", std::env::var("MICRELAY_SALIDA").unwrap_or_else(|_| ".".to_string())), &out, 1920, 1080, image::ColorType::Rgb8).unwrap();
        }
    }
}
