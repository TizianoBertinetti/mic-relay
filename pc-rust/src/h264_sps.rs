//! Quita la espera del decodificador de Windows con teléfonos que no declaran el orden de los cuadros.
//!
//! H.264 permite cuadros desordenados. Si la cabecera (SPS) no dice cuántos puede haber, el decodificador
//! supone el peor caso y retiene hasta 16 cuadros: medio segundo de demora a 30 fps. El teléfono codifica en
//! vivo, sin cuadros B, así que acá se completa la cabecera con «ninguno desordenado».

/// Completa el SPS de un paquete Annex B. `None` si no hay nada que cambiar o no se entiende.
pub fn declare_no_reordering(packet: &[u8]) -> Option<Vec<u8>> {
    let mut start = 0;
    loop {
        let nal = start + packet[start..].windows(3).position(|w| w == [0, 0, 1])? + 3;
        let kind = packet.get(nal)? & 0x1F;
        // Las cabeceras van antes de la imagen: no hace falta recorrer el cuadro entero
        if (1..=5).contains(&kind) {
            return None;
        }
        let rest = &packet[nal..];
        if kind == 7 {
            let len = rest.windows(3).position(|w| w[..2] == [0, 0] && w[2] <= 1).unwrap_or(rest.len());
            let sps = patch(&rest[..len])?;
            return Some([&packet[..nal], &sps, &rest[len..]].concat());
        }
        start = nal;
    }
}

struct Bits {
    data: Vec<bool>,
    at: usize,
}

impl Bits {
    fn bit(&mut self) -> Option<bool> {
        let bit = *self.data.get(self.at)?;
        self.at += 1;
        Some(bit)
    }

    fn bits(&mut self, n: usize) -> Option<u32> {
        (0..n).try_fold(0u32, |v, _| Some(v << 1 | u32::from(self.bit()?)))
    }

    /// Exp-Golomb sin signo. Con signo ocupa los mismos bits.
    fn golomb(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.bit()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some(((1u64 << zeros) - 1) as u32 + self.bits(zeros)?)
    }

    fn skip_golomb(&mut self, n: u32) -> Option<()> {
        (0..n).try_for_each(|_| self.golomb().map(drop))
    }

    fn put_golomb(&mut self, v: u32) {
        let len = (v + 1).ilog2() as usize;
        self.data.extend(std::iter::repeat_n(false, len));
        self.data.extend((0..=len).rev().map(|i| (v + 1) >> i & 1 == 1));
    }
}

fn patch(nal: &[u8]) -> Option<Vec<u8>> {
    let mut data = Vec::with_capacity(nal.len() * 8);
    let mut zeros = 0;
    for &byte in &nal[1..] {
        // 00 00 03: el 03 es de relleno
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        data.extend((0..8).rev().map(|i| byte >> i & 1 == 1));
    }
    let mut b = Bits { data, at: 0 };

    let profile = b.bits(8)?;
    b.bits(16)?;
    b.golomb()?;
    if matches!(profile, 100 | 110 | 122 | 244) {
        if b.golomb()? == 3 {
            b.bit()?;
        }
        b.skip_golomb(2)?;
        b.bit()?;
        if b.bit()? {
            return None; // matrices de escala propias: ningún teléfono las usa
        }
    } else if !matches!(profile, 66 | 77 | 88) {
        return None;
    }
    b.golomb()?;
    match b.golomb()? {
        0 => drop(b.golomb()?),
        _ => return None, // el 2 ya implica que no hay desorden; el 1 no lo usa ningún teléfono
    }
    let ref_frames = b.golomb()?;
    b.bit()?;
    b.skip_golomb(2)?;
    if !b.bit()? {
        b.bit()?;
    }
    b.bit()?;
    if b.bit()? {
        b.skip_golomb(4)?;
    }

    let vui_at = b.at;
    if b.bit()? {
        skip_vui(&mut b)?;
        if b.bit()? {
            return None; // ya lo declara
        }
        b.data.truncate(b.at - 1);
    } else {
        b.data.truncate(vui_at);
        // VUI presente, con sus ocho marcas anteriores apagadas
        b.data.push(true);
        b.data.extend([false; 8]);
    }
    b.data.push(true); // bitstream_restriction_flag
    b.data.push(true); // vectores fuera de los bordes: lo que vale si no se declara
    for v in [2, 1, 16, 16, 0, ref_frames] {
        b.put_golomb(v);
    }
    b.data.push(true);
    b.data.resize(b.data.len().next_multiple_of(8), false);

    let mut out = vec![nal[0]];
    let mut zeros = 0;
    for bits in b.data.chunks_exact(8) {
        let byte = bits.iter().fold(0u8, |v, &bit| v << 1 | u8::from(bit));
        if zeros >= 2 && byte <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    Some(out)
}

/// Avanza hasta `bitstream_restriction_flag`.
fn skip_vui(b: &mut Bits) -> Option<()> {
    if b.bit()? && b.bits(8)? == 255 {
        b.bits(32)?;
    }
    if b.bit()? {
        b.bit()?;
    }
    if b.bit()? {
        b.bits(4)?;
        if b.bit()? {
            b.bits(24)?;
        }
    }
    if b.bit()? {
        b.skip_golomb(2)?;
    }
    if b.bit()? {
        b.bits(32)?;
        b.bits(32)?;
        b.bit()?;
    }
    let mut hrd = false;
    for _ in 0..2 {
        if b.bit()? {
            hrd = true;
            let count = b.golomb()?;
            b.bits(8)?;
            for _ in 0..=count.min(31) {
                b.skip_golomb(2)?;
                b.bit()?;
            }
            b.bits(20)?;
        }
    }
    if hrd {
        b.bit()?;
    }
    b.bit().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un segundo de video con perfil High, varios cuadros de referencia y sin VUI, como lo mandan algunos teléfonos.
    #[cfg(windows)]
    #[test]
    fn el_primer_cuadro_sale_sin_esperar_a_los_siguientes() {
        use crate::mf_decoder::{MfCodec, MfVideoDecoder};
        use crate::video::YuvFrame;
        let stream = include_bytes!("../testdata/sin_vui.h264");
        let mut at: Vec<usize> =
            stream.windows(5).enumerate().filter(|(_, w)| *w == [0, 0, 0, 1, 9]).map(|(i, _)| i).collect();
        at.push(stream.len());
        let decoded = |fix: bool| {
            let mut dec = MfVideoDecoder::open(MfCodec::H264, false).unwrap();
            let mut out = YuvFrame::default();
            at.windows(2)
                .filter(|p| {
                    let unit = &stream[p[0]..p[1]];
                    let fixed = if fix { declare_no_reordering(unit) } else { None };
                    dec.decode(fixed.as_deref().unwrap_or(unit), &mut out).unwrap()
                })
                .count()
        };
        let total = at.len() - 1;
        // Con la PC muy cargada, Windows puede entregar un cuadro suelto junto con el siguiente
        let fixed = decoded(true);
        assert!(fixed + 1 >= total, "salieron {fixed} de {total}");
        let untouched = decoded(false);
        assert!(untouched + 2 < total, "la muestra ya no reproduce la espera: salieron {untouched} de {total}");
    }

    /// Bits escritos como texto: una segunda implementación, a propósito distinta de la de arriba.
    fn ue(v: u32) -> String {
        let code = format!("{:b}", v + 1);
        "0".repeat(code.len() - 1) + &code
    }

    fn nal(bits: &str) -> Vec<u8> {
        let mut bits = bits.to_string() + "1";
        while bits.len() % 8 != 0 {
            bits.push('0');
        }
        let mut out = vec![0x67];
        for i in (0..bits.len()).step_by(8) {
            let byte = u8::from_str_radix(&bits[i..i + 8], 2).unwrap();
            if out.len() > 2 && out.ends_with(&[0, 0]) && byte <= 3 {
                out.push(3);
            }
            out.push(byte);
        }
        out
    }

    struct Made {
        /// Hasta la marca de VUI, sin incluirla.
        head: String,
        /// La VUI sin su última marca, si la tiene.
        vui: Option<String>,
        ref_frames: u32,
    }

    /// Una cabecera válida con todo lo opcional al azar.
    fn made(rng: &mut rand::rngs::StdRng, order_type: u32) -> Made {
        use rand::Rng;
        let ref_frames = rng.gen_range(0..17);
        let flag = |r: &mut rand::rngs::StdRng| r.gen_bool(0.5);
        let raw = |r: &mut rand::rngs::StdRng, n: usize| (0..n).map(|_| if r.gen_bool(0.3) { '1' } else { '0' }).collect::<String>();
        let any = |r: &mut rand::rngs::StdRng| ue(if r.gen_bool(0.1) { r.gen_range(0..1 << 31) } else { r.gen_range(0..300) });
        let profile = [66u8, 77, 88, 100, 110, 122, 244][rng.gen_range(0..7)];
        let mut head = format!("{profile:08b}{}{}", raw(rng, 16), any(rng));
        if profile >= 100 {
            let chroma = rng.gen_range(0..4);
            head += &ue(chroma);
            if chroma == 3 {
                head += &raw(rng, 1);
            }
            head += &format!("{}{}{}0", any(rng), any(rng), raw(rng, 1));
        }
        head += &format!("{}{}", any(rng), ue(order_type));
        if order_type == 0 {
            head += &any(rng);
        }
        head += &format!("{}{}{}{}", ue(ref_frames), raw(rng, 1), any(rng), any(rng));
        head += &if flag(rng) { "1".to_string() } else { "0".to_string() + &raw(rng, 1) };
        head += &raw(rng, 1);
        head += &if flag(rng) { format!("1{}{}{}{}", any(rng), any(rng), any(rng), any(rng)) } else { "0".to_string() };
        let vui = flag(rng).then(|| {
            let mut v = String::new();
            v += &match rng.gen_range(0..3) {
                0 => "0".to_string(),
                1 => format!("1{:08b}", rng.gen_range(0..255u8)),
                _ => format!("111111111{}", raw(rng, 32)),
            };
            v += &if flag(rng) { "1".to_string() + &raw(rng, 1) } else { "0".to_string() };
            v += &match rng.gen_range(0..3) {
                0 => "0".to_string(),
                1 => format!("1{}0", raw(rng, 4)),
                _ => format!("1{}1{}", raw(rng, 4), raw(rng, 24)),
            };
            v += &if flag(rng) { format!("1{}{}", any(rng), any(rng)) } else { "0".to_string() };
            v += &if flag(rng) { "1".to_string() + &raw(rng, 65) } else { "0".to_string() };
            let mut timing = false;
            for _ in 0..2 {
                if flag(rng) {
                    timing = true;
                    let count = rng.gen_range(0..32);
                    v += &format!("1{}{}", ue(count), raw(rng, 8));
                    for _ in 0..=count {
                        v += &format!("{}{}{}", any(rng), any(rng), raw(rng, 1));
                    }
                    v += &raw(rng, 20);
                } else {
                    v.push('0');
                }
            }
            v + &raw(rng, if timing { 2 } else { 1 })
        });
        Made { head, vui, ref_frames }
    }

    #[test]
    fn a_cualquier_cabecera_valida_le_agrega_solo_lo_que_falta() {
        use rand::{Rng, SeedableRng};
        let mut rng = rand::rngs::StdRng::seed_from_u64(264);
        for case in 0..4_000 {
            let Made { head, vui, ref_frames } = made(&mut rng, 0);
            let before = format!("{head}{}", vui.as_ref().map_or("0".to_string(), |v| format!("1{v}0")));
            let limits: String = [2, 1, 16, 16, 0, ref_frames].map(ue).concat();
            let after = format!("{head}1{}11{limits}", vui.clone().unwrap_or_else(|| "0".repeat(8)));
            // Alrededor hay otros bloques, que tienen que quedar iguales
            let (start, end) = (&[0u8, 0, 0, 1, 9, 0x10, 0, 0, 0, 1][..], &[0u8, 0, 1, 0x68, 0xCE, 0, 0, 1, 0x65, 7][..]);
            let packet = |bits: &str| [start, &nal(bits), end].concat();
            let done = declare_no_reordering(&packet(&before)).unwrap_or_else(|| panic!("caso {case}: no la entendió"));
            assert!(done == packet(&after), "caso {case}:\n{before}\n{after}");
            assert!(declare_no_reordering(&done).is_none(), "caso {case}: ya estaba completa");
            // Cortada en cualquier lado no puede romper nada
            let whole = nal(&before);
            let cut = rng.gen_range(0..whole.len());
            let _ = declare_no_reordering(&[&[0, 0, 1], &whole[..cut]].concat());
        }
    }

    #[test]
    fn lo_que_no_corresponde_tocar_queda_igual() {
        use rand::SeedableRng;
        let mut rng = rand::rngs::StdRng::seed_from_u64(9);
        let Made { head, .. } = made(&mut rng, 0);
        let sps = |bits: &str| [&[0u8, 0, 1][..], &nal(bits)].concat();
        assert!(declare_no_reordering(&sps(&format!("{head}0"))).is_some());
        let other = format!("{:08b}{}", 118, &head[8..]);
        assert!(declare_no_reordering(&sps(&format!("{other}0"))).is_none(), "un perfil desconocido");
        for order_type in [1, 2, 3] {
            let Made { head, .. } = made(&mut rng, order_type);
            assert!(declare_no_reordering(&sps(&format!("{head}0"))).is_none(), "tipo de orden {order_type}");
        }
        // Una cabecera después de la imagen es de otro cuadro
        let late = [&[0, 0, 1, 0x65, 9][..], &sps(&format!("{head}0"))].concat();
        assert!(declare_no_reordering(&late).is_none());
    }

    #[test]
    fn no_toca_lo_que_ya_esta_bien_ni_lo_que_no_entiende() {
        assert!(declare_no_reordering(include_bytes!("../testdata/rojo_320x180.h264")).is_none());
        assert!(declare_no_reordering(&[]).is_none());
        assert!(declare_no_reordering(&[0, 0, 1]).is_none());
        for len in 0..12 {
            let cut: Vec<u8> = [0, 0, 1, 0x67, 100, 0, 31, 0xAC, 0xD9, 0x40, 0x50, 5].into_iter().take(len).collect();
            let _ = declare_no_reordering(&cut);
        }
        let _ = declare_no_reordering(&[0, 0, 1, 0x67, 66, 0, 31, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    /// Lo ya completado queda igual al pasarlo de nuevo, y el resto del paquete no cambia.
    #[test]
    fn solo_cambia_la_cabecera() {
        let stream = include_bytes!("../testdata/sin_vui.h264");
        let once = declare_no_reordering(stream).expect("falta completar");
        assert!(declare_no_reordering(&once).is_none());
        assert_eq!(once[once.len() - 500..], stream[stream.len() - 500..]);
    }
}
