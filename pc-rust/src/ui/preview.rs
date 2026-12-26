//! La imagen del visor: el cuadro de la cámara, a la mitad si es grande y con la grilla de tercios.

use creamui::image::ImageData;

/// Desde este ancho alcanza con la mitad: el visor nunca es más grande.
const HALVE_ABOVE: usize = 960;

pub fn image(rgb: &[u8], width: u32, height: u32, grid: bool) -> Option<ImageData> {
    let (w, h) = (width as usize, height as usize);
    let (w, h, mut rgba) = if w > HALVE_ABOVE && h >= 2 { (w / 2, h / 2, halve(rgb, w, h)) } else { (w, h, opaque(rgb)) };
    if grid && w >= 12 && h >= 12 {
        draw_thirds(&mut rgba, w, h);
    }
    ImageData::from_premultiplied_rgba(w as u32, h as u32, rgba).ok()
}

fn opaque(rgb: &[u8]) -> Vec<u8> {
    rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()
}

/// Promedio de 2x2: quedarse con un píxel de cada cuatro deja los bordes dentados.
fn halve(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut rgba = Vec::with_capacity((w / 2) * (h / 2) * 4);
    for rows in rgb.chunks_exact(w * 6).take(h / 2) {
        let (top, bottom) = rows.split_at(w * 3);
        for (a, b) in top.chunks_exact(6).zip(bottom.chunks_exact(6)) {
            let avg = |c: usize| ((u16::from(a[c]) + u16::from(a[c + 3]) + u16::from(b[c]) + u16::from(b[c + 3]) + 2) / 4) as u8;
            rgba.extend_from_slice(&[avg(0), avg(1), avg(2), 255]);
        }
    }
    rgba
}

fn draw_thirds(rgba: &mut [u8], w: usize, h: usize) {
    let mut lighten = |x: usize, y: usize| {
        for c in &mut rgba[(y * w + x) * 4..][..3] {
            *c = c.saturating_add(70);
        }
    };
    for x in [w / 3, w * 2 / 3] {
        (0..h).for_each(|y| lighten(x, y));
    }
    for y in [h / 3, h * 2 / 3] {
        (0..w).for_each(|x| lighten(x, y));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_la_mitad_cada_pixel_es_el_promedio_de_cuatro() {
        for (w, h) in [(4, 2), (7, 5), (10, 6)] {
            let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i * 37 % 256) as u8).collect();
            let out = halve(&rgb, w, h);
            assert_eq!(out.len(), (w / 2) * (h / 2) * 4);
            for (i, px) in out.chunks_exact(4).enumerate() {
                let (x, y) = (i % (w / 2) * 2, i / (w / 2) * 2);
                for c in 0..3 {
                    let at = |dx: usize, dy: usize| u32::from(rgb[((y + dy) * w + x + dx) * 3 + c]);
                    assert_eq!(u32::from(px[c]), (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4);
                }
                assert_eq!(px[3], 255);
            }
        }
    }

    #[test]
    fn la_grilla_aclara_solo_los_tercios() {
        let (w, h) = (12, 15);
        let mut rgba = opaque(&vec![200; w * h * 3]);
        draw_thirds(&mut rgba, w, h);
        for (i, px) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = (i % w, i / w);
            let on_line = [4, 8].contains(&x) || [5, 10].contains(&y);
            assert_eq!(px, if on_line { [255, 255, 255, 255] } else { [200, 200, 200, 255] });
        }
    }
}
