//! Editor de voz (se abre en el lugar del visor): curva EQ, prueba de grabación 5 s, favoritos, navegador de preajustes y editor completo.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex, Wrap};
use creamui::widgets::raw::RawText;
use creamui::widgets::{
    Button, ButtonSize, ButtonState, ButtonVariant, NumberInput, SegmentedControl, Slider,
    TextInput,
};

use crate::mic;
use crate::ui::theme::UpliftoTokens;
use crate::ui::widgets;
use crate::ui::UiState;
use crate::voice_fx::{self, Voice, BAND_FREQS, BAND_NAMES, CUSTOM_ID, GAIN_LIMIT};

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
    let _ = new_id;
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

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    let s = st.settings.borrow().clone();
    let voice = st.active_voice();

    // --- Preajuste activo + Curva ---
    let st_en = st.clone();
    let chk_enabled = widgets::labeled_checkbox(
        "Efectos activados",
        s.voice_enabled,
        true,
        move |enabled| {
            st_en.settings.borrow_mut().voice_enabled = enabled;
            st_en.save_now();
            st_en.apply_voice();
        },
        t,
    );

    let active_panel = widgets::panel(
        "Preajuste activo",
        vec![],
        vec![
            Box::new(
                Flex::row()
                    .full_width()
                    .min_width(0.0)
                    .wrap(Wrap::Wrap)
                    .gap(12.0)
                    .align(Align::Center)
                    .child(Box::new(
                        RawText::new(&voice.name, t.ink, 16.0)
                            .bold(true)
                            .min_width(0.0)
                            .flex_shrink(1.0),
                    ))
                    .child(chk_enabled),
            ),
            widgets::eq_curve(&voice, s.voice_enabled, t),
        ],
        t,
    );

    // --- Probar (grabar 5 s + oír con/sin efectos) ---
    let is_rec = st.mic.is_recording();
    let has_rec = st.mic.recording().is_some();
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

    let test_panel = widgets::panel(
        "Probar",
        vec![],
        vec![
            Box::new(
                RawText::new(
                    "Graba 5 segundos de tu voz y los reproduce con y sin efectos, para comparar.",
                    t.ink,
                    12.5,
                )
                .width("100%")
                .min_width(0.0),
            ),
            Box::new(
                Flex::row()
                    .full_width()
                    .min_width(0.0)
                    .wrap(Wrap::Wrap)
                    .gap(8.0)
                    .child(Box::new(btn_rec))
                    .child(Box::new(btn_fx))
                    .child(Box::new(btn_raw)),
            ),
            chk_monitor,
            widgets::status_text(&rec_st, &rec_txt, t),
        ],
        t,
    );

    let top_row = widgets::columns(vec![active_panel], 3.0, vec![test_panel], 2.0, content_w);

    // --- Favoritos ---
    let all_voices = st.all_voices();
    let find_voice = |vid: &str| -> Voice {
        all_voices
            .iter()
            .find(|v| v.id == vid)
            .cloned()
            .unwrap_or_else(|| voice_fx::builtin_voices().into_iter().next().unwrap())
    };
    let fav_list: Vec<Voice> = s.voice_favorites.iter().map(|id| find_voice(id)).collect();
    let fav_title = format!("Favoritos ({}/{})", fav_list.len(), MAX_FAVORITES);
    let fav_content = if fav_list.is_empty() {
        vec![widgets::note_text(
            "Tocá la estrella ☆ de un preajuste para dejarlo acá.",
            t,
        )]
    } else {
        build_card_grid(st, &fav_list, &s.voice_preset, &s.voice_favorites, content_w, t)
    };
    let fav_panel = widgets::panel(&fav_title, vec![], fav_content, t);

    // --- Navegar ---
    let filter_idx = st.voice_filter.get();
    let st_flt = st.clone();
    let seg_filter = SegmentedControl::new(filter_idx, move |idx| {
        st_flt.voice_filter.set(idx);
    })
    .option("Todo")
    .option("Mic Relay")
    .option("Favoritos")
    .option("Mis preajustes");

    let search_input = TextInput::controlled(&st.voice_search)
        .placeholder("Búsqueda")
        .width("100%")
        .min_width(0.0)
        .flex_grow(1.0)
        .flex_shrink(1.0);

    let query = st.voice_search.value().trim().to_lowercase();
    let filtered: Vec<Voice> = all_voices
        .iter()
        .filter(|v| {
            if !query.is_empty() && !v.name.to_lowercase().contains(&query) {
                return false;
            }
            match filter_idx {
                1 => v.group == "builtin",
                2 => s.voice_favorites.contains(&v.id),
                3 => v.group == "user",
                _ => true,
            }
        })
        .cloned()
        .collect();

    let mut browse_children: Vec<BoxedWidget> = vec![Box::new(seg_filter), Box::new(search_input)];
    if filtered.is_empty() {
        browse_children.push(widgets::note_text("No hay preajustes para mostrar.", t));
    } else {
        browse_children.extend(build_card_grid(
            st,
            &filtered,
            &s.voice_preset,
            &s.voice_favorites,
            content_w,
            t,
        ));
    }
    let browse_panel = widgets::panel("Navegar", vec![], browse_children, t);

    // --- Editar ---
    let edit_panel = build_editor(st, &voice, t);

    Box::new(
        Flex::column()
            .full_width()
            .min_width(0.0)
            .gap(14.0)
            .child(top_row)
            .child(fav_panel)
            .child(browse_panel)
            .child(edit_panel),
    )
}

fn build_card_grid(
    st: &Rc<UiState>,
    list: &[Voice],
    active_id: &str,
    favs: &[String],
    content_w: f32,
    t: &UpliftoTokens,
) -> Vec<BoxedWidget> {
    let cols = if content_w < 640.0 { 2 } else { 3 };
    let mut rows = Vec::new();
    for chunk in list.chunks(cols) {
        let mut row = Flex::row().full_width().min_width(0.0).gap(8.0);
        for v in chunk {
            let st_sel = st.clone();
            let st_fav = st.clone();
            let card = widgets::preset_card(
                v,
                v.id == active_id,
                favs.contains(&v.id),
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
        rows.push(Box::new(row) as BoxedWidget);
    }
    rows
}

fn build_editor(st: &Rc<UiState>, voice: &Voice, t: &UpliftoTokens) -> BoxedWidget {
    let mut rows: Vec<BoxedWidget> = Vec::new();

    for i in 0..5 {
        let f0 = BAND_FREQS[i];
        let name = BAND_NAMES[i];
        let g = voice.gains[i];
        let norm = ((g + GAIN_LIMIT) / (2.0 * GAIN_LIMIT)).clamp(0.0, 1.0);
        let st_b = st.clone();
        let slider = Slider::new(norm, move |val| {
            let db = ((val * 2.0 * GAIN_LIMIT - GAIN_LIMIT) * 10.0).round() / 10.0;
            apply_voice_edit(&st_b, move |v| v.gains[i] = db);
        })
        .width("100%")
        .min_width(0.0)
        .flex_grow(1.0)
        .flex_shrink(1.0);

        let label = if f0 >= 1000.0 {
            format!("{name} ({} kHz)", f0 / 1000.0)
        } else {
            format!("{name} ({f0} Hz)")
        };
        let ctrl = Flex::row()
            .full_width()
            .min_width(0.0)
            .gap(10.0)
            .align(Align::Center)
            .child(Box::new(slider))
            .child(Box::new(
                RawText::new(format!("{g:+.1} dB"), t.ink_2, 12.0)
                    .width(62.0)
                    .flex_shrink(0.0),
            ));
        rows.push(widgets::form_row(&label, Box::new(ctrl), None, t));
    }

    rows.push(widgets::hrule(t));

    // Cortar graves (Highpass 0..600 Hz)
    let st_hp = st.clone();
    let num_hp = NumberInput::new(&st.hp_ctrl, voice.hp as f64, move |val| {
        let hz = (val.round() as f32).clamp(0.0, 600.0);
        apply_voice_edit(&st_hp, move |v| v.hp = hz);
    })
    .bounds(Some(0.0), Some(600.0))
    .step(10.0)
    .precision(0);
    let hp_txt = if voice.hp <= 0.0 {
        "Apagado".to_string()
    } else {
        format!("{} Hz", voice.hp.round() as i32)
    };
    let hp_row = Flex::row()
        .gap(10.0)
        .min_width(0.0)
        .align(Align::Center)
        .child(Box::new(num_hp))
        .child(Box::new(RawText::new(&hp_txt, t.ink_2, 12.0)));
    rows.push(widgets::form_row(
        "Cortar graves",
        Box::new(hp_row),
        Some("Quita rumor y golpes de la mesa por debajo de esta frecuencia."),
        t,
    ));

    // Reducción de ruido (0..40 dB)
    let st_nr = st.clone();
    let sl_nr = Slider::new((voice.nr / 40.0).clamp(0.0, 1.0), move |val| {
        let nr = (val * 40.0).round();
        apply_voice_edit(&st_nr, move |v| v.nr = nr);
    })
    .width("100%")
    .min_width(0.0)
    .flex_grow(1.0)
    .flex_shrink(1.0);
    let nr_lbl = if voice.nr <= 0.0 {
        "Apagada".to_string()
    } else {
        format!("{} dB", voice.nr.round() as i32)
    };
    rows.push(widgets::form_row(
        "Reducción de ruido",
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(10.0)
                .align(Align::Center)
                .child(Box::new(sl_nr))
                .child(Box::new(
                    RawText::new(&nr_lbl, t.ink_2, 12.0)
                        .width(62.0)
                        .flex_shrink(0.0),
                )),
        ),
        Some("Baja el ruido de fondo constante (ventilador, aire)."),
        t,
    ));

    // Puerta de ruido (0..70 -> 0 o -v dB)
    let gate_abs = if voice.gate_db < 0.0 {
        (-voice.gate_db).clamp(0.0, 70.0)
    } else {
        0.0
    };
    let st_gate = st.clone();
    let sl_gate = Slider::new((gate_abs / 70.0).clamp(0.0, 1.0), move |val| {
        let v = (val * 70.0).round();
        let gdb = if v <= 0.0 { 0.0 } else { -v };
        apply_voice_edit(&st_gate, move |vc| vc.gate_db = gdb);
    })
    .width("100%")
    .min_width(0.0)
    .flex_grow(1.0)
    .flex_shrink(1.0);
    let gate_lbl = if gate_abs <= 0.0 {
        "Apagada".to_string()
    } else {
        format!("-{} dB", gate_abs.round() as i32)
    };
    rows.push(widgets::form_row(
        "Puerta de ruido",
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(10.0)
                .align(Align::Center)
                .child(Box::new(sl_gate))
                .child(Box::new(
                    RawText::new(&gate_lbl, t.ink_2, 12.0)
                        .width(62.0)
                        .flex_shrink(0.0),
                )),
        ),
        Some("Silencia el micrófono cuando no hablás. Cuanto más cerca de 0 dB, más corta: -30 dB es más estricta que -60 dB."),
        t,
    ));

    // Compresor (0..10)
    let st_comp = st.clone();
    let sl_comp = Slider::new((voice.comp / 10.0).clamp(0.0, 1.0), move |val| {
        let c = (val * 10.0).round();
        apply_voice_edit(&st_comp, move |v| v.comp = c);
    })
    .width("100%")
    .min_width(0.0)
    .flex_grow(1.0)
    .flex_shrink(1.0);
    let comp_lbl = if voice.comp <= 0.0 {
        "Apagado".to_string()
    } else {
        format!("{}", voice.comp.round() as i32)
    };
    rows.push(widgets::form_row(
        "Compresor",
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(10.0)
                .align(Align::Center)
                .child(Box::new(sl_comp))
                .child(Box::new(
                    RawText::new(&comp_lbl, t.ink_2, 12.0)
                        .width(62.0)
                        .flex_shrink(0.0),
                )),
        ),
        Some("Parejo el volumen: sube lo suave y baja los gritos."),
        t,
    ));

    // Ganancia (-12..+12 dB)
    let st_gain = st.clone();
    let sl_gain = Slider::new(((voice.gain_db + 12.0) / 24.0).clamp(0.0, 1.0), move |val| {
        let g = ((val * 24.0 - 12.0) * 10.0).round() / 10.0;
        apply_voice_edit(&st_gain, move |v| v.gain_db = g);
    })
    .width("100%")
    .min_width(0.0)
    .flex_grow(1.0)
    .flex_shrink(1.0);
    rows.push(widgets::form_row(
        "Ganancia",
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(10.0)
                .align(Align::Center)
                .child(Box::new(sl_gain))
                .child(Box::new(
                    RawText::new(format!("{:+.1} dB", voice.gain_db), t.ink_2, 12.0)
                        .width(62.0)
                        .flex_shrink(0.0),
                )),
        ),
        None,
        t,
    ));

    let st_rnnoise = st.clone();
    rows.push(widgets::labeled_checkbox(
        "Supresión de ruido IA (RNNoise)",
        voice.rnnoise,
        true,
        move |on| {
            apply_voice_edit(&st_rnnoise, move |v| v.rnnoise = on);
        },
        t,
    ));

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
        "Al mover cualquier control, el preajuste activo se copia a «Custom» y se edita ahí. Con «Guardar como preajuste» lo conservás con tu nombre.",
        t,
    ));

    widgets::panel("Editar", vec![], rows, t)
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
    let vid = format!("user_{slug}");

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
            let _ = mic::play_pcm_default(pcm_arc, rate, stop_flag);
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
