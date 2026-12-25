//! Editor de voz (se abre en el lugar del visor): la onda antes y después de los efectos, la prueba de
//! grabación, los preajustes y los controles.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex, Justify, Wrap};
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, Slider, TextInput};

use crate::mic::{self, ScopeBlock};
use crate::ui::theme::UpliftoTokens;
use crate::ui::widgets;
use crate::ui::UiState;
use crate::voice_fx::{self, Voice, BAND_NAMES, CUSTOM_ID};

const MAX_FAVORITES: usize = 9;

fn apply_voice_edit<F>(st: &Rc<UiState>, edit_fn: F)
where
    F: FnOnce(&mut Voice),
{
    let active = st.active_voice();
    let new_id = if active.id != CUSTOM_ID && active.group != "user" {
        let mut copy = active.clone();
        copy.id = CUSTOM_ID.to_string();
        copy.name = "Custom".to_string();
        copy.group = "builtin".to_string();
        edit_fn(&mut copy);
        *st.custom_voice.borrow_mut() = copy.clone();
        st.settings.borrow_mut().voice_preset = CUSTOM_ID.to_string();
        st.settings.borrow_mut().voice_custom = copy.clone();
        st.mic.chain().set_voice(copy);
        CUSTOM_ID.to_string()
    } else if active.id == CUSTOM_ID {
        let mut custom = st.custom_voice.borrow_mut();
        edit_fn(&mut custom);
        let updated = custom.clone();
        drop(custom);
        st.settings.borrow_mut().voice_custom = updated.clone();
        st.mic.chain().set_voice(updated);
        CUSTOM_ID.to_string()
    } else {
        let mut users = st.user_voices.borrow_mut();
        if let Some(u) = users.iter_mut().find(|v| v.id == active.id) {
            edit_fn(u);
            let updated = u.clone();
            drop(users);
            st.settings.borrow_mut().voice_user = st.user_voices.borrow().clone();
            st.mic.chain().set_voice(updated);
        }
        active.id
    };
    // El desplegable de la fila Micrófono sigue al preajuste que quedó activo
    if let Some(idx) = st.all_voices().iter().position(|v| v.id == new_id) {
        st.voice_select.select(idx);
    }
    st.schedule_save();
    st.bump();
}

pub fn select_voice(st: &Rc<UiState>, vid: &str) {
    st.settings.borrow_mut().voice_preset = vid.to_string();
    st.save_now();
    st.apply_voice();
}

fn toggle_fav(st: &Rc<UiState>, vid: &str) {
    let mut favs = st.settings.borrow().voice_favorites.clone();
    if let Some(pos) = favs.iter().position(|f| f == vid) {
        favs.remove(pos);
    } else if favs.len() < MAX_FAVORITES {
        favs.push(vid.to_string());
    } else {
        st.show_message("warn", &format!("Ya tenés {MAX_FAVORITES} favoritos"));
        return;
    }
    st.settings.borrow_mut().voice_favorites = favs;
    st.save_now();
    st.bump();
}

/// Bloques de onda que se guardan: 6 s, más de lo que entra en la ventana más ancha.
pub const WAVE_BLOCKS: usize = 300;
/// Nivel al que apunta «Ajustar solo», en dB por debajo del máximo.
const TARGET_DB: f32 = -6.0;
/// Por debajo de este nivel, en una llamada cuesta escucharte.
const LOW_DB: f32 = -18.0;

fn to_db(level: f32) -> f32 {
    20.0 * level.max(1e-5).log10()
}

/// Lo que dice la onda: ruido de fondo antes y después, y a qué nivel sale la voz.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WaveStats {
    floor_in: f32,
    floor_out: f32,
    /// `None` si en ese rato no habló nadie.
    voice_out: Option<f32>,
}

/// `gain` es el volumen general, que se aplica después de los efectos.
fn wave_stats(blocks: &[ScopeBlock], gain: f32) -> Option<WaveStats> {
    // Con menos de dos segundos, el percentil salta de un lado a otro
    if blocks.len() < 100 {
        return None;
    }
    let at = |level: fn(&ScopeBlock) -> f32, part: f32| {
        let mut all: Vec<f32> = blocks.iter().map(level).collect();
        all.sort_by(f32::total_cmp);
        all[((all.len() - 1) as f32 * part).round() as usize]
    };
    let floor_in = to_db(at(|b| b.raw_rms, 0.1));
    let speaking = to_db(at(|b| b.raw_rms, 0.95)) > floor_in + 12.0;
    Some(WaveStats {
        floor_in,
        floor_out: to_db(at(|b| b.fx_rms, 0.1) * gain),
        voice_out: speaking.then(|| to_db(at(|b| b.fx_peak, 0.95) * gain)),
    })
}

/// Volumen (en %) que lleva la voz al nivel buscado, dentro de lo que permite el control.
fn suggested_gain(current_pct: i32, voice_out: f32) -> i32 {
    let pct = current_pct as f32 * 10f32.powf((TARGET_DB - voice_out) / 20.0);
    ((pct / 5.0).round() as i32 * 5).clamp(25, 300)
}

fn set_gain(st: &Rc<UiState>, pct: i32) {
    st.mic.set_gain(pct as f32 / 100.0);
    st.settings.borrow_mut().gain_pct = pct;
    st.schedule_save();
    st.bump();
}

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    let voice = st.active_voice();
    Box::new(
        Flex::column()
            .full_width()
            .min_width(0.0)
            .gap(14.0)
            .child(wave_panel(st, t))
            .child(presets_panel(st, &voice, t, content_w))
            .child(build_editor(st, &voice, t, content_w)),
    )
}

/// El recorrido del sonido: celular, efectos, PC. Abajo, cómo probarlo.
fn wave_panel(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    st.wave_rev.get();
    let s = st.settings.borrow().clone();
    let gain = if s.muted { 0.0 } else { s.gain_pct as f32 / 100.0 };
    let blocks: Vec<ScopeBlock> = st.wave.borrow().iter().copied().collect();
    let connected = st.mic.state() == "connected";
    let stats = if s.muted { None } else { wave_stats(&blocks, gain) };

    let (tone, text) = match stats {
        _ if !connected => ("idle", "Prendé el micrófono del celular para ver tu voz acá.".to_string()),
        _ if s.muted => ("warn", "El micrófono está silenciado.".to_string()),
        None => ("idle", "Midiendo…".to_string()),
        Some(w) => {
            let floor = format!("Ruido: de {:.0} a {:.0} dB.", w.floor_in, w.floor_out);
            match w.voice_out {
                Some(v) if v < LOW_DB => ("warn", format!("Se te escucha bajo ({v:.0} dB). {floor}")),
                Some(v) if v > -0.5 => ("warn", format!("El volumen está al tope y puede distorsionar. {floor}")),
                Some(v) => ("ok", format!("Tu voz sale a {v:.0} dB. {floor}")),
                None => ("idle", floor),
            }
        }
    };
    let voice_out = stats.and_then(|w| w.voice_out);
    let st_auto = st.clone();
    let current = s.gain_pct;
    let btn_auto = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "Ajustar volumen",
        ButtonState::Normal,
        move || {
            if let Some(v) = voice_out {
                let pct = suggested_gain(current, v);
                set_gain(&st_auto, pct);
                st_auto.show_message("ok", &format!("Volumen: {pct} %"));
            }
        },
    )
    .disabled(voice_out.is_none())
    .flex_shrink(0.0);

    let status = Flex::row()
        .full_width()
        .min_width(0.0)
        .min_height(36.0)
        .gap(12.0)
        .align(Align::Center)
        .child(Box::new(
            Flex::row()
                .grow(1.0)
                .basis(0.0)
                .min_width(0.0)
                .child(widgets::status_text(tone, &text, t)),
        ))
        .child(Box::new(btn_auto));

    widgets::panel(
        "Así entra y así sale",
        vec![effects_checkbox(st, s.voice_enabled, t)],
        vec![
            widgets::wave_strip(blocks, gain, t),
            Box::new(status),
            widgets::hrule(t),
            test_row(st, t),
        ],
        t,
    )
}

fn effects_checkbox(st: &Rc<UiState>, enabled: bool, t: &UpliftoTokens) -> BoxedWidget {
    let st_en = st.clone();
    widgets::labeled_checkbox(
        "Efectos activados",
        enabled,
        true,
        move |enabled| {
            st_en.settings.borrow_mut().voice_enabled = enabled;
            st_en.save_now();
            st_en.apply_voice();
        },
        t,
    )
}

/// Grabar 5 segundos y compararlos con y sin efectos, o escucharse en vivo.
fn test_row(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let is_rec = st.mic.is_recording();
    let has_rec = st.mic.has_recording();
    let (rec_st, rec_txt) = st.rec_status.borrow().clone();

    let st_rec = st.clone();
    let btn_rec = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Md,
        "Grabar 5 s",
        ButtonState::Normal,
        move || {
            if st_rec.mic.state() != "connected" {
                *st_rec.rec_status.borrow_mut() = (
                    "warn".to_string(),
                    "El teléfono no está enviando audio. Iniciá el micrófono en la app.".to_string(),
                );
                st_rec.bump();
                return;
            }
            if let Some(old_stop) = st_rec.playback_stop.borrow_mut().take() {
                old_stop.store(true, Ordering::Relaxed);
            }
            st_rec.mic.start_record(5.0);
            st_rec
                .rec_deadline
                .set(Some(Instant::now() + Duration::from_secs(7)));
            *st_rec.rec_status.borrow_mut() = (
                "warn".to_string(),
                "● Grabando 5 segundos… hablá ahora.".to_string(),
            );
            st_rec.bump();
        },
    )
    .disabled(is_rec);

    let st_play_fx = st.clone();
    let btn_fx = Button::styled(
        ButtonVariant::Primary,
        ButtonSize::Md,
        "Oír con efectos",
        ButtonState::Normal,
        move || play_recording(&st_play_fx, true),
    )
    .disabled(!has_rec || is_rec);

    let st_play_raw = st.clone();
    let btn_raw = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Md,
        "Oír sin efectos",
        ButtonState::Normal,
        move || play_recording(&st_play_raw, false),
    )
    .disabled(!has_rec || is_rec);

    let st_mon = st.clone();
    let chk_monitor = widgets::labeled_checkbox(
        "Escucharme en vivo (auriculares)",
        st.mic.is_monitoring(),
        true,
        move |mon| {
            st_mon.mic.set_monitor(mon);
            st_mon.bump();
        },
        t,
    );

    let buttons = Flex::row()
        .full_width()
        .min_width(0.0)
        .wrap(Wrap::Wrap)
        .gap(8.0)
        .align(Align::Center)
        .child(Box::new(btn_rec))
        .child(Box::new(btn_fx))
        .child(Box::new(btn_raw))
        .child(chk_monitor);
    widgets::stack(vec![Box::new(buttons), widgets::status_text(&rec_st, &rec_txt, t)], 8.0)
}

/// Los preajustes, con los favoritos primero.
fn presets_panel(st: &Rc<UiState>, voice: &Voice, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    let s = st.settings.borrow().clone();
    let mut voices = st.all_voices();
    voices.sort_by_key(|v| s.voice_favorites.iter().position(|f| f == &v.id).unwrap_or(usize::MAX));

    let cols = match content_w {
        w if w < 520.0 => 2,
        w if w < 860.0 => 3,
        w if w < 1080.0 => 4,
        _ => 5,
    };
    let mut rows: Vec<BoxedWidget> = Vec::new();
    for chunk in voices.chunks(cols) {
        let mut row = Flex::row().full_width().min_width(0.0).gap(8.0);
        for v in chunk {
            let st_sel = st.clone();
            let st_fav = st.clone();
            let card = widgets::preset_card(
                v,
                v.id == voice.id,
                s.voice_favorites.contains(&v.id),
                move |id| select_voice(&st_sel, &id),
                move |id| toggle_fav(&st_fav, &id),
                t,
            );
            row = row.child(Box::new(
                Flex::column().grow(1.0).basis(0.0).min_width(0.0).child(card),
            ));
        }
        for _ in chunk.len()..cols {
            row = row.child(Box::new(Flex::column().grow(1.0).basis(0.0).min_width(0.0)));
        }
        rows.push(Box::new(row));
    }
    let active: BoxedWidget = Box::new(RawText::new(format!("Activo: {}", voice.name), t.ink_2, 12.5));
    widgets::panel("Preajustes", vec![active], rows, t)
}

/// Control con su nombre y su valor arriba, y abajo una línea que dice para qué sirve.
fn knob(
    label: &str,
    value: String,
    norm: f32,
    hint: &str,
    on_change: impl Fn(f32) + 'static,
    t: &UpliftoTokens,
) -> BoxedWidget {
    Box::new(
        Flex::column()
            .grow(1.0)
            .basis(0.0)
            .min_width(0.0)
            .gap(6.0)
            .child(Box::new(
                Flex::row()
                    .full_width()
                    .min_width(0.0)
                    .gap(8.0)
                    .justify(Justify::Between)
                    .child(Box::new(
                        RawText::new(label, t.ink, 13.0).min_width(0.0).flex_shrink(1.0),
                    ))
                    .child(Box::new(RawText::new(value, t.ink_2, 12.5).flex_shrink(0.0))),
            ))
            .child(Box::new(
                Slider::new(norm.clamp(0.0, 1.0), on_change).width("100%").min_width(0.0),
            ))
            .child(Box::new(
                RawText::new(hint, t.ink_3, 11.5).width("100%").min_width(0.0),
            )),
    )
}

fn db_text(db: f32) -> String {
    if db.abs() < 0.05 {
        "0 dB".to_string()
    } else {
        format!("{db:+.1} dB")
    }
}

fn or_off(on: bool, text: String, off: &str) -> String {
    if on {
        text
    } else {
        off.to_string()
    }
}

fn knobs(st: &Rc<UiState>, voice: &Voice, t: &UpliftoTokens) -> BoxedWidget {
    let gain_pct = st.settings.borrow().gain_pct;
    let gate = (-voice.gate_db).clamp(0.0, 70.0);
    let edit = |change: fn(&mut Voice, f32)| {
        let st = st.clone();
        move |val: f32| apply_voice_edit(&st, move |v| change(v, val))
    };
    let st_vol = st.clone();
    let pairs = [
        [
            knob(
                "Volumen",
                format!("{gain_pct} %"),
                gain_pct as f32 / 300.0,
                "Cuánto se te escucha en la PC. Vale para todos los preajustes.",
                move |val| set_gain(&st_vol, (val * 300.0).round() as i32),
                t,
            ),
            knob(
                "Compresor",
                or_off(voice.comp > 0.0, format!("{:.0}", voice.comp), "Apagado"),
                voice.comp / 10.0,
                "Empareja el volumen: sube lo suave y baja los gritos.",
                edit(|v, val| v.comp = (val * 10.0).round()),
                t,
            ),
        ],
        [
            knob(
                "Reducción de ruido",
                or_off(voice.nr > 0.0, format!("{:.0} dB", voice.nr), "Apagada"),
                voice.nr / 40.0,
                "Baja el ruido constante, como un ventilador.",
                edit(|v, val| v.nr = (val * 40.0).round()),
                t,
            ),
            knob(
                "Puerta de ruido",
                or_off(gate > 0.0, format!("-{gate:.0} dB"), "Apagada"),
                gate / 70.0,
                "Silencia cuando no hablás. Más cerca de 0 dB, más estricta.",
                edit(|v, val| {
                    let db = (val * 70.0).round();
                    v.gate_db = if db <= 0.0 { 0.0 } else { -db };
                }),
                t,
            ),
        ],
        [
            knob(
                "Cortar graves",
                or_off(voice.hp > 0.0, format!("{:.0} Hz", voice.hp), "Apagado"),
                voice.hp / 600.0,
                "Quita el rumor y los golpes en la mesa.",
                edit(|v, val| v.hp = (val * 60.0).round() * 10.0),
                t,
            ),
            knob(
                "Ganancia del preajuste",
                db_text(voice.gain_db),
                (voice.gain_db + 12.0) / 24.0,
                "Compensa un preajuste que suena más bajo o más alto que el resto.",
                edit(|v, val| v.gain_db = ((val * 24.0 - 12.0) * 10.0).round() / 10.0),
                t,
            ),
        ],
    ];
    let st_rn = st.clone();
    let mut col = Flex::column().full_width().min_width(0.0).gap(16.0);
    for [a, b] in pairs {
        col = col.child(Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(24.0)
                .align(Align::Start)
                .child(a)
                .child(b),
        ));
    }
    Box::new(col.child(widgets::labeled_checkbox(
        "Quitar ruido con IA (RNNoise)",
        voice.rnnoise,
        true,
        move |on| apply_voice_edit(&st_rn, move |v| v.rnnoise = on),
        t,
    )))
}

fn equalizer(st: &Rc<UiState>, voice: &Voice, t: &UpliftoTokens) -> BoxedWidget {
    let enabled = st.settings.borrow().voice_enabled;
    let st_eq = st.clone();
    let curve = widgets::eq_curve(
        voice,
        enabled,
        st.eq_drag.clone(),
        move |band, db| {
            if st_eq.active_voice().gains[band] != db {
                apply_voice_edit(&st_eq, move |v| v.gains[band] = db);
            }
        },
        t,
    );
    let mut bands = Flex::row().full_width().min_width(0.0).gap(4.0);
    for (i, name) in BAND_NAMES.iter().enumerate() {
        let st_band = st.clone();
        bands = bands.child(Box::new(
            Flex::column()
                .grow(1.0)
                .basis(0.0)
                .min_width(0.0)
                .align(Align::Center)
                .gap(2.0)
                .child(Box::new(RawText::new(*name, t.ink_2, 11.5)))
                .child(widgets::bar_button(
                    "",
                    &db_text(voice.gains[i]),
                    move || apply_voice_edit(&st_band, move |v| v.gains[i] = 0.0),
                    t,
                )),
        ));
    }
    widgets::stack(
        vec![
            Box::new(
                RawText::new("Ecualizador", t.ink, 13.0),
            ),
            Box::new(
                RawText::new("Arrastrá los puntos. Tocá un número para volverlo a 0.", t.ink_3, 11.5)
                    .width("100%")
                    .min_width(0.0),
            ),
            curve,
            Box::new(bands),
        ],
        8.0,
    )
}

fn build_editor(st: &Rc<UiState>, voice: &Voice, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    // El panel deja 16 px a cada lado
    let inner = content_w - 34.0;
    let mut rows: Vec<BoxedWidget> = vec![widgets::columns(
        vec![equalizer(st, voice, t)],
        1.0,
        vec![knobs(st, voice, t)],
        1.1,
        inner,
    )];
    rows.push(widgets::hrule(t));

    // Botones de guardar / eliminar / restablecer
    let st_save_open = st.clone();
    let active_name = voice.name.clone();
    let can_save = !voice.is_flat() || voice.id == CUSTOM_ID;
    let btn_save = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Md,
        "Guardar como preajuste…",
        ButtonState::Normal,
        move || {
            st_save_open.voice_save_name.set_value(active_name.clone());
            st_save_open.save_preset_open.set(true);
        },
    )
    .disabled(!can_save);

    let st_del_open = st.clone();
    let is_user = voice.group == "user";
    let btn_delete = Button::styled(
        ButtonVariant::Destructive,
        ButtonSize::Md,
        "Eliminar",
        ButtonState::Normal,
        move || st_del_open.confirm_delete_preset.set(true),
    )
    .disabled(!is_user);

    let st_reset = st.clone();
    let btn_reset = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Md,
        "Restablecer Custom",
        ButtonState::Normal,
        move || {
            let def = voice_fx::custom_default();
            *st_reset.custom_voice.borrow_mut() = def.clone();
            {
                let mut s = st_reset.settings.borrow_mut();
                s.voice_custom = def;
                s.voice_preset = CUSTOM_ID.to_string();
            }
            st_reset.save_now();
            st_reset.apply_voice();
        },
    );

    rows.push(Box::new(
        Flex::row()
            .full_width()
            .min_width(0.0)
            .wrap(Wrap::Wrap)
            .gap(8.0)
            .child(Box::new(btn_save))
            .child(Box::new(btn_delete))
            .child(Box::new(btn_reset)),
    ));

    // Diálogo inline para guardar nombre del preajuste
    if st.save_preset_open.get() {
        let st_ok = st.clone();
        let st_cancel = st.clone();
        rows.push(Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(8.0)
                .padding_xy(10.0, 8.0)
                .background(t.panel_head)
                .border(t.line_strong, 1.0)
                .corner_radius(3.0)
                .align(Align::Center)
                .child(Box::new(RawText::new("Nombre:", t.ink, 12.5).flex_shrink(0.0)))
                .child(Box::new(
                    TextInput::controlled(&st.voice_save_name)
                        .placeholder("Mi preajuste")
                        .width("100%")
                        .min_width(0.0)
                        .flex_grow(1.0)
                        .flex_shrink(1.0),
                ))
                .child(Box::new(Button::styled(
                    ButtonVariant::Primary,
                    ButtonSize::Sm,
                    "Guardar",
                    ButtonState::Normal,
                    move || save_user_preset(&st_ok),
                )))
                .child(Box::new(Button::styled(
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    "Cancelar",
                    ButtonState::Normal,
                    move || st_cancel.save_preset_open.set(false),
                ))),
        ));
    }

    // Confirmación inline para eliminar preajuste
    if st.confirm_delete_preset.get() && is_user {
        let st_yes = st.clone();
        let st_no = st.clone();
        rows.push(Box::new(
            Flex::row()
                .full_width()
                .gap(10.0)
                .padding_xy(10.0, 8.0)
                .background(t.err_bg)
                .border(t.err_dot, 1.0)
                .corner_radius(3.0)
                .align(Align::Center)
                .child(Box::new(
                    RawText::new(format!("¿Querés eliminar el preajuste «{}»?", voice.name), t.err_ink, 12.5)
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width(0.0),
                ))
                .child(Box::new(Button::styled(
                    ButtonVariant::Destructive,
                    ButtonSize::Sm,
                    "Eliminar",
                    ButtonState::Normal,
                    move || delete_active_preset(&st_yes),
                )))
                .child(Box::new(Button::styled(
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    "Cancelar",
                    ButtonState::Normal,
                    move || st_no.confirm_delete_preset.set(false),
                ))),
        ));
    }

    rows.push(widgets::note_text(
        "Al mover un control de un preajuste incluido, se copia a «Custom» y se edita ahí. Los tuyos se cambian directamente. Con «Guardar como preajuste» lo conservás con tu nombre.",
        t,
    ));

    widgets::panel("Ajustes", vec![], rows, t)
}

fn save_user_preset(st: &Rc<UiState>) {
    let raw_name = st.voice_save_name.value();
    let clean_name: String = raw_name.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean_name.is_empty() {
        return;
    }
    let slug: String = clean_name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    // «Voz 1» y «Voz-1» dan el mismo identificador: el que ya existe con otro nombre no se pisa
    let vid = {
        let users = st.user_voices.borrow();
        let base = format!("user_{slug}");
        let same = clean_name.to_lowercase();
        (1..)
            .map(|n| if n == 1 { base.clone() } else { format!("{base}_{n}") })
            .find(|id| users.iter().find(|v| v.id == *id).is_none_or(|v| v.name.to_lowercase() == same))
            .unwrap_or(base)
    };

    let mut voice = st.active_voice();
    voice.id = vid.clone();
    voice.name = clean_name.clone();
    voice.group = "user".to_string();

    {
        let mut users = st.user_voices.borrow_mut();
        if let Some(slot) = users.iter_mut().find(|v| v.id == vid) {
            *slot = voice;
        } else {
            users.push(voice);
        }
    }
    {
        let mut s = st.settings.borrow_mut();
        s.voice_user = st.user_voices.borrow().clone();
        s.voice_preset = vid;
    }
    st.save_preset_open.set(false);
    st.save_now();
    st.apply_voice();
    st.show_message("ok", &format!("Preajuste «{clean_name}» guardado"));
}

fn delete_active_preset(st: &Rc<UiState>) {
    let active = st.active_voice();
    if active.group != "user" {
        return;
    }
    st.user_voices.borrow_mut().retain(|v| v.id != active.id);
    {
        let mut s = st.settings.borrow_mut();
        s.voice_user = st.user_voices.borrow().clone();
        s.voice_favorites.retain(|f| f != &active.id);
        s.voice_preset = "flat".to_string();
    }
    st.confirm_delete_preset.set(false);
    st.save_now();
    st.apply_voice();
}

fn play_recording(st: &Rc<UiState>, with_effects: bool) {
    let Some((raw, fx, rate)) = st.mic.recording() else {
        return;
    };
    let samples = if with_effects { fx } else { raw };
    if samples.is_empty() {
        return;
    }
    if let Some(old_stop) = st.playback_stop.borrow_mut().take() {
        old_stop.store(true, Ordering::Relaxed);
    }
    let stop_flag = Arc::new(AtomicBool::new(false));
    *st.playback_stop.borrow_mut() = Some(stop_flag.clone());

    let pcm_arc = Arc::new(samples);
    thread::Builder::new()
        .name("voice-test-play".to_string())
        .spawn(move || {
            let _ = mic::play_pcm_default(pcm_arc, rate, stop_flag.clone());
            stop_flag.store(true, Ordering::Relaxed);
        })
        .ok();

    *st.rec_status.borrow_mut() = (
        "ok".to_string(),
        format!(
            "▶ Reproduciendo {}.",
            if with_effects { "con efectos" } else { "sin efectos" }
        ),
    );
    st.bump();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(raw: f32, fx: f32) -> ScopeBlock {
        ScopeBlock { raw_peak: raw, raw_rms: raw, fx_peak: fx, fx_rms: fx }
    }

    #[test]
    fn la_onda_separa_el_ruido_de_la_voz() {
        let mut blocks = vec![block(0.01, 0.001); 80];
        assert_eq!(wave_stats(&blocks, 1.0), None);
        blocks.extend(vec![block(0.1, 0.1); 40]);
        let w = wave_stats(&blocks, 1.0).unwrap();
        assert!((w.floor_in + 40.0).abs() < 0.1 && (w.floor_out + 60.0).abs() < 0.1);
        assert!((w.voice_out.unwrap() + 20.0).abs() < 0.1);
        // El volumen general mueve la salida, no la entrada
        let loud = wave_stats(&blocks, 2.0).unwrap();
        assert!((loud.voice_out.unwrap() + 14.0).abs() < 0.1 && loud.floor_in == w.floor_in);
        // Solo ruido parejo: no hay voz que ajustar
        assert_eq!(wave_stats(&[block(0.01, 0.01); 120], 1.0).unwrap().voice_out, None);
    }

    #[test]
    fn ajustar_volumen_llega_al_nivel_y_no_se_pasa() {
        assert_eq!(suggested_gain(100, -12.0), 200);
        assert_eq!(suggested_gain(200, 0.0), 100);
        assert_eq!(suggested_gain(100, -40.0), 300);
    }
}
