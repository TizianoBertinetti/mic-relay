//! Sección «Pro» de la cámara: exposición, blancos y foco del teléfono, y el color en la PC.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, SegmentedControl, Slider};
use serde_json::Value;

use crate::color::Look;
use crate::ui::theme::UpliftoTokens;
use crate::ui::{phone, widgets, UiState};
use crate::settings::{PhonePro, ProPreset};
use crate::sharpen;

/// Lo que la cámara está usando de verdad, según el teléfono.
#[derive(Clone, Copy)]
pub struct Live {
    iso: i32,
    shutter_us: i64,
    pub focus: f32,
}

pub fn live(st: &UiState) -> Option<Live> {
    let state = st.ctl_phone_state.borrow();
    let v = state.get("cam_live")?;
    Some(Live {
        iso: v.get("iso")?.as_i64()? as i32,
        shutter_us: v.get("shutter_us")?.as_i64()?,
        focus: v.get("focus").and_then(Value::as_f64).unwrap_or(0.0) as f32,
    })
}

/// «1/120 s», o «0,5 s» si dura más.
fn shutter_text(us: i64) -> String {
    if us <= 0 {
        "Auto".to_string()
    } else if us > 400_000 {
        format!("{:.1} s", us as f64 / 1e6).replace('.', ",")
    } else {
        format!("1/{:.0} s", 1e6 / us as f64)
    }
}

/// «+0,7 EV».
fn ev_text(index: i32, step: f64) -> String {
    let ev = f64::from(index) * step;
    if ev.abs() < 0.05 { "0 EV".to_string() } else { format!("{ev:+.1} EV").replace('.', ",") }
}

fn signed(v: i32) -> String {
    if v == 0 { "0".to_string() } else { format!("{v:+}") }
}

/// Distancia de enfoque aproximada: `v` va de 0 (lejos) a 1, donde `min_dist` son las dioptrías más cercanas.
pub fn focus_text(v: f32, min_dist: f64) -> String {
    let d = f64::from(v) * min_dist;
    if d < 0.2 { "Lejos".to_string() } else { format!("≈ {:.0} cm", 100.0 / d) }
}

/// Recorrido parejo para valores que se perciben por duplicación (ISO, velocidad).
fn log_place(v: f64, (low, high): (f64, f64)) -> f32 {
    if high <= low { 0.0 } else { ((v.clamp(low, high) / low).ln() / (high / low).ln()) as f32 }
}

fn log_value(at: f32, (low, high): (f64, f64)) -> f64 {
    low * (high / low).powf(f64::from(at.clamp(0.0, 1.0)))
}

/// Deslizador con su valor al lado y, si no está en cero, un botón para volverlo.
fn slider_row(
    label: &str,
    at: f32,
    text: String,
    reset: Option<Box<dyn Fn()>>,
    hint: Option<&str>,
    on_change: impl Fn(f32) + 'static,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let slider = Slider::new(at.clamp(0.0, 1.0), on_change).width("100%").min_width(0.0).flex_grow(1.0).flex_shrink(1.0);
    let mut row = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(8.0)
        .align(Align::Center)
        .child(Box::new(slider))
        .child(Box::new(RawText::new(text, t.ink_2, 12.0).width(58.0).flex_shrink(0.0)));
    let back: BoxedWidget = match reset {
        Some(back) => Box::new(Button::styled(ButtonVariant::Tertiary, ButtonSize::Sm, "×", ButtonState::Normal, back)),
        None => Box::new(RawText::new("", t.ink_3, 12.0)),
    };
    row = row.child(Box::new(Flex::row().width(30.0).height(28.0).align(Align::Center).shrink(0.0).child(back)));
    widgets::form_row(label, Box::new(row), hint, t)
}

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let mut out = Vec::new();
    if phone::is_connected(st) {
        out.push(widgets::section("En el teléfono", vec![], on_phone(st, t), t));
    }
    out.push(on_pc(st, t));
    out
}

type Range = (f64, f64);

fn cap_range(caps: &Value, key: &str) -> Option<Range> {
    let r = caps.get(key)?.as_array()?;
    Some((r.first()?.as_f64()?, r.get(1)?.as_f64()?))
}

fn on_phone(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let caps = phone::active_camera_caps(st);
    let number = |key: &str| caps.get(key).and_then(Value::as_f64);
    let positive = |key: &str| cap_range(&caps, key).filter(|(a, b)| *a > 0.0 && b > a);
    let now = live(st);
    let mut rows = Vec::new();

    if let Some(l) = now {
        let mut txt = format!("Ahora: ISO {} · {}", l.iso, shutter_text(l.shutter_us));
        if let Some(min) = number("min_focus_dist").filter(|d| *d > 0.0) {
            txt.push_str(&format!(" · foco {}", focus_text(l.focus, min)));
        }
        rows.push(widgets::line(txt, t.ink, 12.5));
    }

    let isos = positive("iso_range").unwrap_or((100.0, 3200.0));
    // La exposición no puede durar más que un cuadro
    let fps = f64::from(st.video.fps()).clamp(24.0, 60.0);
    let shutters = positive("shutter_range_us").map(|(a, b)| (a, b.min(1e6 / fps)));
    let by_hand = st.ctl_iso.get() > 0 || st.ctl_shutter_us.get() > 0;
    let st_mode = st.clone();
    let mode = SegmentedControl::new(usize::from(by_hand), move |idx| {
        let (iso, us) = match (idx, now) {
            (0, _) => (0, 0),
            // Se arranca de lo que la cámara tenía: la imagen no salta
            (_, Some(l)) => (l.iso, l.shutter_us),
            _ => (400, 0),
        };
        st_mode.ctl_iso.set(iso);
        st_mode.ctl_shutter_us.set(if shutters.is_some() { us } else { 0 });
        phone::send_cam_adv(&st_mode);
        st_mode.bump();
    })
    .option("Automática")
    .option("Manual");
    rows.push(widgets::form_row("Exposición", Box::new(mode), None, t));

    if by_hand {
        manual_exposure(&mut rows, st, now, isos, shutters, t);
    } else {
        let step = number("ev_step").filter(|s| *s > 0.0).unwrap_or(1.0 / 6.0);
        auto_exposure(&mut rows, st, cap_range(&caps, "ev_range").unwrap_or((-12.0, 12.0)), step, t);
    }
    white_balance(&mut rows, st, caps.get("wb_manual").and_then(Value::as_bool).unwrap_or(false), t);
    let r = phone::camera_rows(st, t);
    rows.extend([r.antibanding, r.noise, r.stabilization]);
    rows
}

fn manual_exposure(
    rows: &mut Vec<BoxedWidget>,
    st: &Rc<UiState>,
    now: Option<Live>,
    isos: Range,
    shutters: Option<Range>,
    t: &UpliftoTokens,
) {
    let (iso, shutter) = (st.ctl_iso.get(), st.ctl_shutter_us.get());
    let shown = if iso > 0 { iso } else { now.map_or(0, |l| l.iso) };
    let st_iso = st.clone();
    rows.push(slider_row(
        "ISO",
        log_place(f64::from(shown), isos),
        if shown > 0 { shown.to_string() } else { "Auto".to_string() },
        None,
        Some("Más ISO aclara y suma grano."),
        move |v| {
            st_iso.ctl_iso.set((log_value(v, isos) / 10.0).round() as i32 * 10);
            phone::send_cam_adv(&st_iso);
            st_iso.bump();
        },
        t,
    ));
    if let Some(range) = shutters {
        let shown = if shutter > 0 { shutter } else { now.map_or(0, |l| l.shutter_us) };
        let st_sh = st.clone();
        rows.push(slider_row(
            "Velocidad",
            1.0 - log_place(shown as f64, range),
            shutter_text(shown),
            None,
            Some("Más rápida congela el movimiento y oscurece."),
            move |v| {
                st_sh.ctl_shutter_us.set(log_value(1.0 - v, range).round() as i64);
                phone::send_cam_adv(&st_sh);
                st_sh.bump();
            },
            t,
        ));
    }
}

fn auto_exposure(rows: &mut Vec<BoxedWidget>, st: &Rc<UiState>, (low, high): Range, step: f64, t: &UpliftoTokens) {
    // Más de 3 EV no sirve para nada y vuelve brusco el recorrido
    let top = (3.0 / step).round() as i32;
    let (low, high) = ((low as i32).max(-top), (high as i32).min(top));
    if high > low {
        let ev = st.ctl_ev.get().clamp(low, high);
        let (st_ev, st_zero) = (st.clone(), st.clone());
        let set = |st: &Rc<UiState>, v: i32| {
            st.ctl_ev.set(v);
            phone::send_cam_adv(st);
            st.bump();
        };
        rows.push(slider_row(
            "Compensación",
            (ev - low) as f32 / (high - low) as f32,
            ev_text(ev, step),
            (ev != 0).then(|| Box::new(move || set(&st_zero, 0)) as Box<dyn Fn()>),
            None,
            move |v| set(&st_ev, low + (v * (high - low) as f32).round() as i32),
            t,
        ));
    }
    let st_ae = st.clone();
    rows.push(widgets::labeled_checkbox(
        "Bloquear exposición",
        st.ctl_ae_lock.get(),
        true,
        move |on| {
            st_ae.ctl_ae_lock.set(on);
            phone::send_cam_adv(&st_ae);
            st_ae.bump();
        },
        t,
    ));
}

fn white_balance(rows: &mut Vec<BoxedWidget>, st: &Rc<UiState>, can_mix: bool, t: &UpliftoTokens) {
    rows.push(phone::white_balance_row(st, can_mix, t));
    if can_mix && *st.ctl_wb.borrow() == "manual" {
        mixed_white(rows, st, t);
    } else if st.ctl_cfg.borrow().get("awb_lock").is_some() {
        let st_awb = st.clone();
        rows.push(widgets::labeled_checkbox(
            "Bloquear balance de blancos",
            st.ctl_awb_lock.get(),
            true,
            move |on| {
                st_awb.ctl_awb_lock.set(on);
                phone::send_cam_adv(&st_awb);
                st_awb.bump();
            },
            t,
        ));
    }
}

/// Temperatura y tinte elegidos a mano.
fn mixed_white(rows: &mut Vec<BoxedWidget>, st: &Rc<UiState>, t: &UpliftoTokens) {
    let (st_k, st_tint, st_tint0) = (st.clone(), st.clone(), st.clone());
    let (k, tint) = (st.ctl_wb_k.get(), st.ctl_wb_tint.get());
    const KELVIN: (f64, f64) = (2500.0, 9000.0);
    // Se percibe por la inversa: así el recorrido es parejo entre cálido y frío
    let mired = |k: f64| 1.0 / k;
    let (warm, cold) = (mired(KELVIN.0), mired(KELVIN.1));
    rows.push(slider_row(
        "Temperatura",
        ((warm - mired(f64::from(k))) / (warm - cold)) as f32,
        format!("{k} K"),
        None,
        Some("La de la luz del lugar: 2700 lámpara, 5500 sol."),
        move |v| {
            let k = 1.0 / (warm - f64::from(v) * (warm - cold));
            st_k.ctl_wb_k.set((k / 50.0).round() as i32 * 50);
            phone::send_cam_adv(&st_k);
            st_k.bump();
        },
        t,
    ));
    let set = |st: &Rc<UiState>, v: i32| {
        st.ctl_wb_tint.set(v);
        phone::send_cam_adv(st);
        st.bump();
    };
    rows.push(slider_row(
        "Tinte",
        (tint + 100) as f32 / 200.0,
        signed(tint),
        (tint != 0).then(|| Box::new(move || set(&st_tint0, 0)) as Box<dyn Fn()>),
        None,
        move |v| set(&st_tint, (v * 200.0 - 100.0).round() as i32),
        t,
    ));
}

/// Un control del color en la PC: nombre, dónde se guarda y su tope.
type Tone = (&'static str, fn(&mut Look) -> &mut i32, i32);

const TONES: [Tone; 8] = [
    ("Exposición", |l| &mut l.exposure, 20),
    ("Brillo", |l| &mut l.brightness, 100),
    ("Contraste", |l| &mut l.contrast, 100),
    ("Luces", |l| &mut l.highlights, 100),
    ("Sombras", |l| &mut l.shadows, 100),
    ("Saturación", |l| &mut l.saturation, 100),
    ("Temperatura", |l| &mut l.temp, 100),
    ("Tinte", |l| &mut l.tint, 100),
];

fn on_pc(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let s = st.settings.borrow().clone();
    let mut look = s.cam_look;
    let mut rows = Vec::new();
    let burnt = st.video.clipped_pct();
    if burnt >= 3 {
        rows.push(widgets::status_text(
            "warn",
            &format!("△ {burnt} % de la imagen está quemada: bajá la exposición en el teléfono."),
            t,
        ));
    }
    for (name, field, top) in TONES {
        let v = *field(&mut look);
        let set = move |st: &Rc<UiState>, v: i32| {
            *field(&mut st.settings.borrow_mut().cam_look) = v;
            apply(st);
        };
        let (st_set, st_zero) = (st.clone(), st.clone());
        let text = if top == 20 { ev_text(v, 0.1) } else { signed(v) };
        rows.push(slider_row(
            name,
            (v + top) as f32 / (2 * top) as f32,
            text,
            (v != 0).then(|| Box::new(move || set(&st_zero, 0)) as Box<dyn Fn()>),
            None,
            move |at| set(&st_set, (at * (2 * top) as f32).round() as i32 - top),
            t,
        ));
    }
    let set = |st: &Rc<UiState>, v: i32| {
        st.settings.borrow_mut().cam_sharpness = v;
        apply(st);
    };
    let (st_set, st_auto) = (st.clone(), st.clone());
    let auto = s.cam_sharpness == sharpen::AUTO;
    rows.push(slider_row(
        "Nitidez",
        // En automático el tirador queda donde suele andar
        if auto { 0.4 } else { s.cam_sharpness as f32 / 100.0 },
        if auto { "Auto".to_string() } else { format!("{} %", s.cam_sharpness) },
        (!auto).then(|| Box::new(move || set(&st_auto, sharpen::AUTO)) as Box<dyn Fn()>),
        auto.then_some("Automática: afila menos cuando hay grano."),
        move |v| set(&st_set, (v * 100.0).round() as i32),
        t,
    ));

    let st_all = st.clone();
    let reset = Button::styled(ButtonVariant::Tertiary, ButtonSize::Sm, "Restablecer", ButtonState::Normal, move || {
        {
            let mut s = st_all.settings.borrow_mut();
            (s.cam_look, s.cam_sharpness) = (Look::default(), sharpen::AUTO);
        }
        apply(&st_all);
    });
    widgets::section("En la PC", vec![Box::new(reset)], rows, t)
}

pub fn apply(st: &Rc<UiState>) {
    {
        let s = st.settings.borrow();
        st.video.set_look(s.cam_look, s.cam_sharpness);
    }
    st.schedule_save();
    st.bump();
}

/// Lo que guarda un perfil además del encuadre.
pub fn to_preset(st: &UiState) -> ProPreset {
    let s = st.settings.borrow();
    ProPreset {
        look: s.cam_look,
        sharpness: s.cam_sharpness,
        phone: phone::is_connected(st).then(|| PhonePro {
            ev: st.ctl_ev.get(),
            iso: st.ctl_iso.get(),
            shutter_us: st.ctl_shutter_us.get(),
            wb: st.ctl_wb.borrow().clone(),
            wb_k: st.ctl_wb_k.get(),
            wb_tint: st.ctl_wb_tint.get(),
        }),
    }
}

pub fn use_preset(st: &Rc<UiState>, pro: &ProPreset) {
    {
        let mut s = st.settings.borrow_mut();
        (s.cam_look, s.cam_sharpness) = (pro.look, pro.sharpness);
    }
    if let Some(p) = pro.phone.as_ref().filter(|_| phone::is_connected(st)) {
        st.ctl_ev.set(p.ev);
        st.ctl_iso.set(p.iso);
        st.ctl_shutter_us.set(p.shutter_us);
        *st.ctl_wb.borrow_mut() = if p.wb.is_empty() { "auto".to_string() } else { p.wb.clone() };
        st.ctl_wb_k.set(p.wb_k.clamp(2000, 10000));
        st.ctl_wb_tint.set(p.wb_tint);
        phone::send_cam_adv(st);
    }
    apply(st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_valores_se_leen_como_en_una_camara() {
        assert_eq!(shutter_text(8333), "1/120 s");
        assert_eq!(shutter_text(500_000), "0,5 s");
        assert_eq!(shutter_text(0), "Auto");
        assert_eq!(ev_text(4, 1.0 / 6.0), "+0,7 EV");
        assert_eq!(ev_text(-12, 1.0 / 6.0), "-2,0 EV");
        assert_eq!(ev_text(0, 0.5), "0 EV");
        assert_eq!(focus_text(0.0, 10.0), "Lejos");
        assert_eq!(focus_text(0.5, 10.0), "≈ 20 cm");
    }

    #[test]
    fn el_recorrido_es_parejo_por_duplicacion() {
        let iso = (100.0, 1600.0);
        for (v, at) in [(100.0, 0.0), (200.0, 0.25), (400.0, 0.5), (1600.0, 1.0)] {
            assert!((log_place(v, iso) - at).abs() < 1e-5);
            assert!((log_value(at, iso) - v).abs() < 0.01);
        }
        assert_eq!(log_place(5.0, (7.0, 7.0)), 0.0);
    }
}
