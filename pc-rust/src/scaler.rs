//! Tamaño, giro y color de cada cuadro de la cámara.
//!
//! Escala con interpolación bilineal y, para achicar a la mitad o menos, promedia de a 2x2 antes: así no
//! aparecen dientes ni puntos que titilan. Cada plano se escala por separado y recién después se pasa a RGB.

use std::thread;

use crate::sharpen::{Sharpener, Strip, Tuning};
use crate::video::YuvFrame;

/// Matriz y rango con que el teléfono codificó el color (viene marcado en el video).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct YuvColor {
    pub bt709: bool,
    pub full_range: bool,
}

/// Encuadre pedido y tamaño de salida.
#[derive(Clone, Copy)]
pub struct Framing {
    pub angle_deg: i32,
    pub mirror: bool,
    pub zoom_pct: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub out: (usize, usize),
    /// 0 a 100, o `sharpen::AUTO`.
    pub sharpness: i32,
}

impl Framing {
    pub fn fit(out: (usize, usize)) -> Self {
        Self { angle_deg: 0, mirror: false, zoom_pct: 100.0, pan_x: 0.0, pan_y: 0.0, out, sharpness: 0 }
    }
}

/// Memoria de trabajo que se reusa entre cuadros.
#[derive(Default)]
pub struct Scaler {
    planes: [PlaneScaler; 3],
    rgb_split: [Vec<u8>; 3],
    bands: Vec<Band>,
    #[cfg(test)]
    single: bool,
    sharpener: Sharpener,
}

impl Scaler {
    pub fn yuv(&mut self, yf: &YuvFrame, fr: &Framing, canvas: &mut Vec<u8>) {
        let luma = Plane { data: &yf.y, w: yf.width, h: yf.height, stride: yf.y_stride };
        let chroma = |data| Plane { data, w: yf.width / 2, h: yf.height / 2, stride: yf.uv_stride };
        let k = Coefs::of(yf.color);
        // La crominancia está alineada con el primer píxel de cada par y centrada entre dos filas
        let half = [Map { scale: 0.5, shift: 0.0 }, Map { scale: 0.5, shift: -0.25 }];
        self.draw([(luma, SAME), (chroma(&yf.u), half), (chroma(&yf.v), half)], 1, fr, canvas, |dst, y, u, v| {
            for (((px, &y), &u), &v) in dst.chunks_exact_mut(3).zip(y).zip(u).zip(v) {
                let c = k.luma * (i32::from(y) - k.black) + 128;
                let (d, e) = (i32::from(u) - 128, i32::from(v) - 128);
                px[0] = ((c + k.rv * e) >> 8).clamp(0, 255) as u8;
                px[1] = ((c - k.gu * d - k.gv * e) >> 8).clamp(0, 255) as u8;
                px[2] = ((c + k.bu * d) >> 8).clamp(0, 255) as u8;
            }
        });
    }

    pub fn rgb(&mut self, src: &[u8], (w, h): (usize, usize), fr: &Framing, canvas: &mut Vec<u8>) {
        if src.len() < w * h * 3 {
            return black(canvas, fr.out);
        }
        if fr.angle_deg.rem_euclid(360) == 0 && !fr.mirror && fr.zoom_pct <= 100.5 && (w, h) == fr.out && fr.sharpness == 0 {
            canvas.clear();
            canvas.extend_from_slice(&src[..w * h * 3]);
            return;
        }
        let mut split = std::mem::take(&mut self.rgb_split);
        for (c, plane) in split.iter_mut().enumerate() {
            plane.clear();
            plane.extend(src[..w * h * 3].chunks_exact(3).map(|px| px[c]));
        }
        let [r, g, b] = split.each_ref().map(|data| (Plane { data: data.as_slice(), w, h, stride: w }, SAME));
        self.draw([r, g, b], 3, fr, canvas, |dst, r, g, b| {
            for (((px, &r), &g), &b) in dst.chunks_exact_mut(3).zip(r).zip(g).zip(b) {
                px.copy_from_slice(&[r, g, b]);
            }
        });
        self.rgb_split = split;
    }

    /// `sharp`: cuántos planos llevan detalle (en YUV, solo el primero).
    fn draw(
        &mut self,
        src: [(Plane, [Map; 2]); 3],
        sharp: usize,
        fr: &Framing,
        canvas: &mut Vec<u8>,
        convert: impl Fn(&mut [u8], &[u8], &[u8], &[u8]) + Sync,
    ) {
        let (ow, oh) = fr.out;
        if ow == 0 || oh == 0 || src.iter().any(|(p, _)| !p.is_valid()) {
            return black(canvas, fr.out);
        }
        let (cx, cy, cw, ch) = crop_window(src[0].0.w, src[0].0.h, fr.zoom_pct, fr.pan_x, fr.pan_y);
        let (angle, tw, th) = fit_dims(cw, ch, fr.angle_deg, ow, oh);
        if tw < ow || th < oh {
            black(canvas, fr.out);
        } else {
            canvas.resize(ow * oh * 3, 0);
        }
        let turned = angle == 90 || angle == 270;
        let (x, y) = (Span { start: cx, len: cw }, Span { start: cy, len: ch });
        let across = Axis { span: if turned { y } else { x }, out: tw, flip: matches!(angle, 90 | 180) != fr.mirror };
        let down = Axis { span: if turned { x } else { y }, out: th, flip: matches!(angle, 180 | 270) };

        let [a, b, c] = self.planes.each_mut().map(|plane| &mut *plane);
        let planes = [a.prepare(src[0], turned, across, down), b.prepare(src[1], turned, across, down), c.prepare(src[2], turned, across, down)];
        let tuning = self.sharpener.begin(fr.sharpness, self.bands.iter_mut().map(|band| &mut band.strip));

        let (x0, y0) = ((ow - tw) / 2, (oh - th) / 2);
        let used = &mut canvas[y0 * ow * 3..][..th * ow * 3];
        let count = if th < SMALL { 1 } else { thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, MAX_BANDS)) };
        #[cfg(test)]
        let count = if self.single { 1 } else { count };
        self.bands.resize_with(count.max(self.bands.len()), Band::default);
        let each = th.div_ceil(count);
        let work = |i: usize, band: &mut Band, lines: &mut [u8]| {
            let lines = lines.chunks_exact_mut(ow * 3).map(|line| &mut line[x0 * 3..(x0 + tw) * 3]);
            band.draw(&planes, tuning, sharp, (i * each, th), lines, &convert);
        };
        thread::scope(|scope| {
            let mut parts = self.bands.iter_mut().zip(used.chunks_mut(each * ow * 3)).enumerate();
            let mine = parts.next();
            for (i, (band, lines)) in parts {
                let work = &work;
                scope.spawn(move || work(i, band, lines));
            }
            if let Some((i, (band, lines))) = mine {
                work(i, band, lines);
            }
        });
    }
}

/// Hasta esta altura no vale la pena repartir.
const SMALL: usize = 360;
const MAX_BANDS: usize = 4;

/// Un tramo de filas de la salida, que dibuja un solo hilo.
#[derive(Default)]
struct Band {
    rows: [RowBuffer; 3],
    strip: Strip,
}

impl Band {
    /// `first` es la fila de salida donde empieza el tramo y `height` cuántas tiene la imagen entera.
    fn draw<'a>(
        &mut self,
        planes: &[Prepared; 3],
        tuning: Option<Tuning>,
        sharp: usize,
        (first, height): (usize, usize),
        lines: impl Iterator<Item = &'a mut [u8]>,
        convert: &impl Fn(&mut [u8], &[u8], &[u8], &[u8]),
    ) {
        let Self { rows: [a, b, c], strip } = self;
        let [pa, pb, pc] = planes;
        a.start(pa);
        b.start(pb);
        c.start(pc);
        for (dy, line) in (first..).zip(lines) {
            let Some(tuning) = tuning else {
                convert(line, a.row(pa, dy), b.row(pb, dy), c.row(pc, dy));
                continue;
            };
            for (i, (rows, plane)) in [(&mut *a, pa), (&mut *b, pb), (&mut *c, pc)].into_iter().enumerate().take(sharp) {
                strip.feed(tuning, i, (first, dy, height), |y, to| {
                    to.clear();
                    to.extend_from_slice(rows.row(plane, y));
                });
            }
            let [sa, sb, sc] = strip.rows();
            if sharp == 1 {
                convert(line, sa, b.row(pb, dy), c.row(pc, dy));
            } else {
                convert(line, sa, sb, sc);
            }
        }
    }
}

fn black(canvas: &mut Vec<u8>, (ow, oh): (usize, usize)) {
    canvas.clear();
    canvas.resize(ow * oh * 3, 0);
}

struct Coefs {
    black: i32,
    luma: i32,
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
}

impl Coefs {
    /// Punto fijo de 8 bits.
    fn of(color: YuvColor) -> Self {
        let (black, luma, [rv, gu, gv, bu]) = match (color.full_range, color.bt709) {
            (false, false) => (16, 298, [409, 100, 208, 516]),
            (false, true) => (16, 298, [459, 55, 136, 541]),
            (true, false) => (0, 256, [359, 88, 183, 454]),
            (true, true) => (0, 256, [403, 48, 120, 475]),
        };
        Self { black, luma, rv, gu, gv, bu }
    }
}

#[derive(Clone, Copy)]
struct Plane<'a> {
    data: &'a [u8],
    w: usize,
    h: usize,
    stride: usize,
}

impl<'a> Plane<'a> {
    fn is_valid(&self) -> bool {
        self.w >= 2 && self.h >= 2 && self.stride >= self.w && self.data.len() >= self.stride * (self.h - 1) + self.w
    }

    fn row(&self, y: usize) -> &'a [u8] {
        &self.data[y * self.stride..][..self.w]
    }
}

/// De coordenadas del cuadro entero a las de un plano.
#[derive(Clone, Copy)]
struct Map {
    scale: f32,
    shift: f32,
}

const SAME: [Map; 2] = [Map { scale: 1.0, shift: 0.0 }; 2];

impl Map {
    fn halved(self) -> Self {
        Self { scale: self.scale / 2.0, shift: (self.shift + 0.5) / 2.0 - 0.5 }
    }
}

#[derive(Clone, Copy)]
struct Span {
    start: usize,
    len: usize,
}

#[derive(Clone, Copy)]
struct Axis {
    span: Span,
    out: usize,
    flip: bool,
}

impl Axis {
    /// Píxeles del plano por píxel de salida.
    fn ratio(&self, map: Map) -> f32 {
        self.span.len as f32 / self.out as f32 * map.scale
    }

    /// Para cada píxel de salida, el primero de los dos vecinos y el peso del segundo (0 a 256).
    fn table(&self, map: Map, size: usize, table: &mut Vec<(u32, u32)>) {
        let step = self.span.len as f32 / self.out as f32;
        table.clear();
        table.extend((0..self.out).map(|d| {
            let d = if self.flip { self.out - 1 - d } else { d };
            let at = (self.span.start as f32 + (d as f32 + 0.5) * step - 0.5) * map.scale + map.shift;
            let at = at.clamp(0.0, (size - 1) as f32);
            let first = (at as usize).min(size - 2);
            (first as u32, ((at - first as f32) * 256.0).round() as u32)
        }));
    }
}

#[derive(Default)]
struct PlaneScaler {
    work: [Vec<u8>; 2],
    across: Vec<(u32, u32)>,
    down: Vec<(u32, u32)>,
}

impl PlaneScaler {
    fn prepare<'a>(
        &'a mut self,
        (mut src, [mut mx, mut my]): (Plane<'a>, [Map; 2]),
        turned: bool,
        across: Axis,
        down: Axis,
    ) -> Prepared<'a> {
        let (ax, ay) = if turned { (down, across) } else { (across, down) };
        let [front, back] = &mut self.work;
        let (mut front, mut back) = (front, back);
        let mut size = (src.w, src.h);
        let mut in_front = false;
        while ax.ratio(mx).min(ay.ratio(my)) > 1.99 && size.0 >= 4 && size.1 >= 4 {
            let from = if in_front { Plane { data: front, w: size.0, h: size.1, stride: size.0 } } else { src };
            halve(from, back);
            std::mem::swap(&mut front, &mut back);
            (in_front, size, mx, my) = (true, (size.0 / 2, size.1 / 2), mx.halved(), my.halved());
        }
        if turned {
            let from = if in_front { Plane { data: front, w: size.0, h: size.1, stride: size.0 } } else { src };
            transpose(from, back);
            std::mem::swap(&mut front, &mut back);
            (in_front, size) = (true, (size.1, size.0));
            std::mem::swap(&mut mx, &mut my);
        }
        if in_front {
            src = Plane { data: front, w: size.0, h: size.1, stride: size.0 };
        }
        across.table(mx, src.w, &mut self.across);
        down.table(my, src.h, &mut self.down);
        // Sin cambio de tamaño las filas salen tal cual, sin pasar por la tabla
        let plain = (src.w - 2) as u32;
        let as_is = across.out == src.w
            && self.across.iter().enumerate().all(|(d, &(i, f))| {
                let d = d as u32;
                (i, f) == if d > plain { (plain, 256) } else { (d, 0) }
            });
        Prepared { src, across: &self.across, down: &self.down, as_is }
    }
}

/// Un plano ya girado y achicado, con la cuenta de qué vecinos forman cada píxel de salida.
struct Prepared<'a> {
    src: Plane<'a>,
    across: &'a [(u32, u32)],
    down: &'a [(u32, u32)],
    as_is: bool,
}

/// Las filas a medio escalar de un plano.
#[derive(Default)]
struct RowBuffer {
    rows: [Vec<u8>; 2],
    mixed: Vec<u8>,
    /// Qué fila del plano tiene cada una de `rows`.
    ready: [usize; 2],
}

impl RowBuffer {
    fn start(&mut self, plane: &Prepared) {
        for row in self.rows.iter_mut().chain([&mut self.mixed]) {
            row.resize(plane.across.len(), 0);
        }
        self.ready = [usize::MAX; 2];
    }

    fn row<'a>(&'a mut self, plane: &Prepared<'a>, dy: usize) -> &'a [u8] {
        let (first, weight) = (plane.down[dy].0 as usize, plane.down[dy].1);
        if plane.as_is {
            return match weight {
                0 => plane.src.row(first),
                256 => plane.src.row(first + 1),
                _ => {
                    mix(plane.src.row(first), plane.src.row(first + 1), weight, &mut self.mixed);
                    &self.mixed
                }
            };
        }
        match weight {
            0 => {
                let slot = self.widen(plane, first, first + 1);
                &self.rows[slot]
            }
            256 => {
                let slot = self.widen(plane, first + 1, first);
                &self.rows[slot]
            }
            _ => {
                let (a, b) = (self.widen(plane, first, first + 1), self.widen(plane, first + 1, first));
                mix(&self.rows[a], &self.rows[b], weight, &mut self.mixed);
                &self.mixed
            }
        }
    }

    /// Deja la fila `y` escalada a lo ancho en uno de los dos lugares, sin pisar la fila `keep`.
    fn widen(&mut self, plane: &Prepared, y: usize, keep: usize) -> usize {
        if let Some(slot) = self.ready.iter().position(|&r| r == y) {
            return slot;
        }
        let slot = usize::from(self.ready[0] == keep);
        let src = plane.src.row(y);
        for (out, &(i, f)) in self.rows[slot].iter_mut().zip(plane.across) {
            let pair = &src[i as usize..i as usize + 2];
            *out = ((u32::from(pair[0]) * (256 - f) + u32::from(pair[1]) * f + 128) >> 8) as u8;
        }
        self.ready[slot] = y;
        slot
    }
}

fn mix(a: &[u8], b: &[u8], weight: u32, out: &mut [u8]) {
    let (wa, wb) = ((256 - weight) as u16, weight as u16);
    for ((out, &a), &b) in out.iter_mut().zip(a).zip(b) {
        *out = ((u16::from(a) * wa + u16::from(b) * wb + 128) >> 8) as u8;
    }
}

/// Mitad de ancho y de alto: cada píxel es el promedio de cuatro.
fn halve(src: Plane, out: &mut Vec<u8>) {
    let w = src.w / 2;
    out.resize(w * (src.h / 2), 0);
    for (y, line) in out.chunks_exact_mut(w).enumerate() {
        let (top, bottom) = (src.row(y * 2), src.row(y * 2 + 1));
        for ((out, a), b) in line.iter_mut().zip(top.chunks_exact(2)).zip(bottom.chunks_exact(2)) {
            *out = ((u16::from(a[0]) + u16::from(a[1]) + u16::from(b[0]) + u16::from(b[1]) + 2) >> 2) as u8;
        }
    }
}

/// Cambia filas por columnas, por bloques: saltar de fila en cada píxel es lo caro.
fn transpose(src: Plane, out: &mut Vec<u8>) {
    const BLOCK: usize = 16;
    out.resize(src.w * src.h, 0);
    for y0 in (0..src.h).step_by(BLOCK) {
        let rows = y0..(y0 + BLOCK).min(src.h);
        for x0 in (0..src.w).step_by(BLOCK) {
            let cols = x0..(x0 + BLOCK).min(src.w);
            #[cfg(target_arch = "x86_64")]
            if rows.len() == BLOCK && cols.len() == BLOCK {
                transpose_16x16(&src.data[y0 * src.stride + x0..], src.stride, &mut out[x0 * src.h + y0..], src.h);
                continue;
            }
            for y in rows.clone() {
                let line = &src.row(y)[cols.clone()];
                for (x, &v) in cols.clone().zip(line) {
                    out[x * src.h + y] = v;
                }
            }
        }
    }
}

/// Intercalar cada fila con la que está ocho más abajo, cuatro veces, da la matriz traspuesta.
#[cfg(target_arch = "x86_64")]
fn transpose_16x16(src: &[u8], src_stride: usize, dst: &mut [u8], dst_stride: usize) {
    use std::arch::x86_64::{_mm_loadu_si128, _mm_setzero_si128, _mm_storeu_si128, _mm_unpackhi_epi8, _mm_unpacklo_epi8};
    assert!(src.len() >= src_stride * 15 + 16 && dst.len() >= dst_stride * 15 + 16);
    // SAFETY: SSE2 está en todo x86-64 y los 16 bytes de cada fila entran en ambos lados (comprobado arriba)
    unsafe {
        let mut m = [_mm_setzero_si128(); 16];
        for (i, row) in m.iter_mut().enumerate() {
            *row = _mm_loadu_si128(src.as_ptr().add(i * src_stride).cast());
        }
        for _ in 0..4 {
            let mut next = m;
            for i in 0..8 {
                next[i * 2] = _mm_unpacklo_epi8(m[i], m[i + 8]);
                next[i * 2 + 1] = _mm_unpackhi_epi8(m[i], m[i + 8]);
            }
            m = next;
        }
        for (i, row) in m.iter().enumerate() {
            _mm_storeu_si128(dst.as_mut_ptr().add(i * dst_stride).cast(), *row);
        }
    }
}

fn crop_window(sw: usize, sh: usize, zoom_pct: f32, pan_x: f32, pan_y: f32) -> (usize, usize, usize, usize) {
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

/// RGB a NV12 en BT.709 de rango limitado: lo mismo que entrega OBS por su cámara virtual.
pub fn rgb_to_nv12(rgb: &[u8], w: usize, h: usize, nv12: &mut [u8]) {
    let (y_plane, uv_plane) = nv12.split_at_mut(w * h);
    for (y, px) in y_plane.iter_mut().zip(rgb.chunks_exact(3)) {
        *y = (((47 * u32::from(px[0]) + 157 * u32::from(px[1]) + 16 * u32::from(px[2]) + 128) >> 8) + 16) as u8;
    }
    for (uv, rows) in uv_plane.chunks_exact_mut(w).zip(rgb.chunks_exact(w * 6)) {
        let (top, bottom) = rows.split_at(w * 3);
        for ((uv, a), b) in uv.chunks_exact_mut(2).zip(top.chunks_exact(6)).zip(bottom.chunks_exact(6)) {
            let sum = |c: usize| i32::from(a[c]) + i32::from(a[c + 3]) + i32::from(b[c]) + i32::from(b[c + 3]);
            let (r, g, b) = (sum(0), sum(1), sum(2));
            uv[0] = (((-26 * r - 86 * g + 112 * b + 512) >> 10) + 128) as u8;
            uv[1] = (((112 * r - 102 * g - 10 * b + 512) >> 10) + 128) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: usize, h: usize, luma: impl Fn(usize, usize) -> u8, (u, v): (u8, u8)) -> YuvFrame {
        YuvFrame {
            width: w,
            height: h,
            y_stride: w,
            uv_stride: w / 2,
            y: (0..w * h).map(|i| luma(i % w, i / w)).collect(),
            u: vec![u; w / 2 * (h / 2)],
            v: vec![v; w / 2 * (h / 2)],
            ..Default::default()
        }
    }

    fn close(px: &[u8], want: [u8; 3], margin: u8) -> bool {
        px.iter().zip(want).all(|(&a, b)| a.abs_diff(b) <= margin)
    }

    /// Un rojo puro en cada una de las cuatro codificaciones tiene que volver rojo puro.
    #[test]
    fn cada_matriz_devuelve_el_mismo_rojo() {
        for (bt709, full_range, yuv) in [
            (false, false, (81, 90, 240)),
            (true, false, (63, 102, 240)),
            (false, true, (76, 85, 255)),
            (true, true, (54, 99, 255)),
        ] {
            let mut f = frame(32, 32, |_, _| yuv.0, (yuv.1, yuv.2));
            f.color = YuvColor { bt709, full_range };
            let mut canvas = Vec::new();
            Scaler::default().yuv(&f, &Framing::fit((32, 32)), &mut canvas);
            assert!(close(&canvas[..3], [255, 0, 0], 4), "{:?}: {:?}", f.color, &canvas[..3]);
        }
    }

    /// De ida (RGB a NV12 709) y vuelta, el color no se corre.
    #[test]
    fn el_color_de_la_camara_virtual_ida_y_vuelta() {
        for want in [[255u8, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255], [0, 0, 0], [200, 150, 120]] {
            let (w, h) = (16, 8);
            let rgb: Vec<u8> = want.iter().copied().cycle().take(w * h * 3).collect();
            let mut nv12 = vec![0; w * h * 3 / 2];
            rgb_to_nv12(&rgb, w, h, &mut nv12);
            let mut f = frame(w, h, |_, _| nv12[0], (nv12[w * h], nv12[w * h + 1]));
            f.color.bt709 = true;
            let mut canvas = Vec::new();
            Scaler::default().yuv(&f, &Framing::fit((w, h)), &mut canvas);
            assert!(close(&canvas[..3], want, 4), "{want:?} volvió {:?}", &canvas[..3]);
        }
    }

    /// Un cuadrante claro termina en la esquina que corresponde a cada giro y espejo.
    #[test]
    fn giros_y_espejo_llevan_cada_esquina_a_su_lugar() {
        let f = frame(320, 180, |x, y| if x < 160 && y < 90 { 235 } else { 16 }, (128, 128));
        let rgb: Vec<u8> = f.y.iter().flat_map(|&y| [if y == 235 { 255 } else { 0 }; 3]).collect();
        // (izquierda, arriba) de la mitad clara
        for (angle_deg, mirror, left, top) in [
            (0, false, true, true),
            (90, false, false, true),
            (180, false, false, false),
            (270, false, true, false),
            (0, true, false, true),
            (90, true, true, true),
            (180, true, true, false),
            (270, true, false, false),
        ] {
            for out in [(320, 180), (640, 360), (128, 72)] {
                let fr = Framing { angle_deg, mirror, ..Framing::fit(out) };
                let (mut a, mut b) = (Vec::new(), Vec::new());
                Scaler::default().yuv(&f, &fr, &mut a);
                Scaler::default().rgb(&rgb, (320, 180), &fr, &mut b);
                let turned = angle_deg % 180 != 0;
                let (ow, oh) = out;
                let shown = if turned { oh * 9 / 16 } else { ow };
                for (x_left, y_top) in [(true, true), (true, false), (false, true), (false, false)] {
                    let x = ow / 2 + shown / 4 - if x_left { shown / 2 } else { 0 };
                    let y = if y_top { oh / 4 } else { oh * 3 / 4 };
                    let want = if (x_left, y_top) == (left, top) { [255; 3] } else { [0; 3] };
                    let at = (y * ow + x) * 3;
                    assert!(close(&a[at..at + 3], want, 2), "yuv {angle_deg} {mirror} {out:?}: {:?}", &a[at..at + 3]);
                    assert!(close(&b[at..at + 3], want, 2), "rgb {angle_deg} {mirror} {out:?}: {:?}", &b[at..at + 3]);
                }
            }
        }
    }

    #[test]
    fn trasponer_mueve_cada_pixel_a_su_lugar() {
        let (w, h, stride) = (50, 35, 53);
        let data: Vec<u8> = (0..stride * h).map(|i| (i * 31 % 251) as u8).collect();
        let mut out = Vec::new();
        transpose(Plane { data: &data, w, h, stride }, &mut out);
        for y in 0..h {
            for x in 0..w {
                assert_eq!(out[x * h + y], data[y * stride + x], "{x},{y}");
            }
        }
    }

    /// Rayas de un píxel: al achicar tienen que dar gris, no franjas.
    #[test]
    fn achicar_promedia_en_vez_de_saltear() {
        let f = frame(1280, 720, |x, _| if x % 2 == 0 { 235 } else { 16 }, (128, 128));
        let mut canvas = Vec::new();
        Scaler::default().yuv(&f, &Framing::fit((640, 360)), &mut canvas);
        assert!(canvas.iter().all(|&v| (120..=136).contains(&v)));
    }

    #[test]
    fn sin_cambios_la_imagen_sale_igual() {
        let f = frame(64, 36, |x, y| 16 + ((x * 7 + y * 13) % 220) as u8, (128, 128));
        let mut canvas = Vec::new();
        Scaler::default().yuv(&f, &Framing::fit((64, 36)), &mut canvas);
        for (px, &y) in canvas.chunks_exact(3).zip(&f.y) {
            let want = ((298 * (i32::from(y) - 16) + 128) >> 8).clamp(0, 255) as u8;
            assert_eq!(px, [want; 3]);
        }
    }

    /// La misma imagen, partida en tramos y dibujada fila por fila por un solo hilo.
    #[test]
    fn repartir_entre_hilos_no_cambia_ningun_pixel() {
        let mut seed = 5u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 27) as u8
        };
        let mut yf = frame(640, 480, |x, y| ((x * 3 + y * 5) % 200) as u8 + 16, (100, 150));
        yf.y.iter_mut().for_each(|p| *p = p.saturating_add(noise()));
        for (angle_deg, mirror, zoom_pct, sharpness, out) in
            [(0, false, 100.0, 0, (640, 480)), (90, true, 130.0, 60, (960, 720)), (180, false, 100.0, -1, (1280, 960)), (270, false, 200.0, 100, (500, 374))]
        {
            let fr = Framing { angle_deg, mirror, zoom_pct, pan_x: 20.0, pan_y: -30.0, out, sharpness };
            let (mut many, mut one) = (Scaler::default(), Scaler { single: true, ..Scaler::default() });
            // Más de uno: el ruido medido en un cuadro cambia el siguiente
            for turn in 0..3 {
                let (mut a, mut b) = (Vec::new(), Vec::new());
                many.yuv(&yf, &fr, &mut a);
                one.yuv(&yf, &fr, &mut b);
                assert!(a == b, "vuelta {turn} girado {angle_deg}");
            }
            assert!(one.bands.len() == 1);
        }
    }

    #[test]
    fn cuadros_rotos_o_minimos_no_cierran_la_app() {
        let mut canvas = Vec::new();
        let mut s = Scaler::default();
        s.yuv(&YuvFrame::default(), &Framing::fit((64, 36)), &mut canvas);
        assert_eq!(canvas.len(), 64 * 36 * 3);
        let mut short = frame(64, 36, |_, _| 50, (128, 128));
        short.u.truncate(10);
        s.yuv(&short, &Framing::fit((64, 36)), &mut canvas);
        s.rgb(&[1, 2, 3], (64, 36), &Framing::fit((64, 36)), &mut canvas);
        for (w, h) in [(2, 2), (3, 5), (4, 4), (5, 4), (65, 37)] {
            for angle_deg in [-45, 0, 90, 180, 270, 65_535] {
                let fr = Framing { angle_deg, zoom_pct: 300.0, pan_x: 100.0, pan_y: -100.0, ..Framing::fit((64, 36)) };
                s.yuv(&frame(w, h, |_, _| 50, (128, 128)), &fr, &mut canvas);
                s.rgb(&vec![9; w * h * 3], (w, h), &fr, &mut canvas);
                assert_eq!(canvas.len(), 64 * 36 * 3);
            }
        }
    }
}
