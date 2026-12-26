//! Micrófono: volumen, efectos, entrada del teléfono, salida hacia VB-Cable, latencia y atajos.

use std::rc::Rc;
use std::thread;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex, Wrap};
use creamui::widgets::raw::RawText;
use creamui::widgets::{
    Button, ButtonSize, ButtonState, ButtonVariant, NumberInput, Select, Slider,
};

use crate::mic::{self, OutputDevice};
use crate::net_common::EngineEvent;
use crate::settings::Settings;
use crate::ui::theme::UpliftoTokens;
use crate::ui::{page_settings, page_voice, phone, widgets, Stage, UiMsg, UiState, VBCABLE_URL};

/// Lo que más se toca: volumen, efecto de voz y cuándo se escucha.
pub fn basic(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let s = st.settings.borrow().clone();
    let mut cols: Vec<BoxedWidget> = Vec::new();
    if s.device.is_empty() && mic::find_cable(&st.devices.borrow()).is_none() {
        cols.push(get_cable(st, t));
    }
    cols.extend([gain_row(st, &s, t), voice_row(st, &s, t), when_heard_row(st, &s, t)]);
    if phone::is_connected(st) {
        cols.push(phone::mic_input_row(st, t));
    }
    cols
}

fn get_cable(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let st_open = st.clone();
    let btn_vb = Button::styled(
        ButtonVariant::Primary,
        ButtonSize::Md,
        "Abrir página de VB-Cable",
        ButtonState::Normal,
        move || st_open.open_url(VBCABLE_URL),
    );
    widgets::section(
        "¿No tenés cable virtual?",
        vec![],
        vec![
            Box::new(
                RawText::new(
                    "Windows necesita un driver de audio virtual para mostrar un micrófono nuevo. VB-Cable es gratuito y se instala una sola vez.",
                    t.ink,
                    13.0,
                )
                .width("100%")
                .min_width(0.0),
            ),
            Box::new(btn_vb),
        ],
        t,
    )
}

fn gain_row(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let st_gain = st.clone();
    let gain_slider = Slider::new((s.gain_pct as f32 / 300.0).clamp(0.0, 1.0), move |val| {
        let pct = (val * 300.0).round() as i32;
        st_gain.mic.set_gain(pct as f32 / 100.0);
        st_gain.settings.borrow_mut().gain_pct = pct;
        st_gain.schedule_save();
        st_gain.bump();
    })
    .width("100%")
    .min_width(0.0)
    .flex_grow(1.0)
    .flex_shrink(1.0);

    let gain_row = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(10.0)
        .align(Align::Center)
        .child(Box::new(gain_slider))
        .child(Box::new(
            RawText::new(format!("{} %", s.gain_pct), t.ink_2, 12.5)
                .width(48.0)
                .flex_shrink(0.0),
        ));

    widgets::form_row("Volumen", Box::new(gain_row), None, t)
}

fn voice_row(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let voices = st.all_voices();
    let names: Vec<&str> = voices.iter().map(|v| v.name.as_str()).collect();
    let ids: Vec<String> = voices.iter().map(|v| v.id.clone()).collect();
    let st_voice = st.clone();
    let sel_voice = Select::controlled(&names, st.voice_select.clone())
        .on_select(move |idx| {
            if let Some(id) = ids.get(idx) {
                page_voice::select_voice(&st_voice, id);
            }
        })
        .width("100%")
        .min_width(0.0)
        .flex_grow(1.0)
        .flex_shrink(1.0);
    let editing = st.stage.get() == Stage::Voice;
    let st_edit = st.clone();
    let btn_edit = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        if editing { "Cerrar editor" } else { "Editar" },
        ButtonState::Normal,
        move || st_edit.show_stage(if editing { Stage::Camera } else { Stage::Voice }),
    )
    .flex_shrink(0.0);
    widgets::form_row(
        "Efecto de voz",
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(8.0)
                .align(Align::Center)
                .child(Box::new(sel_voice))
                .child(Box::new(btn_edit)),
        ),
        (!s.voice_enabled).then_some("Los efectos están apagados: se prenden en el editor."),
        t,
    )
}

/// Siempre, o solo con una tecla apretada.
fn when_heard_row(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let st_ptt = st.clone();
    let with_key = format!("Con la tecla {}", s.ptt_key);
    widgets::form_row(
        "Se escucha",
        widgets::choices(
            &["Siempre", &with_key],
            Some(usize::from(s.ptt_enabled)),
            move |idx| {
                let on = idx == 1;
                if st_ptt.settings.borrow().ptt_enabled == on {
                    return;
                }
                st_ptt.settings.borrow_mut().ptt_enabled = on;
                st_ptt.apply_hotkeys_config();
                if !on {
                    // El push-to-talk lo dejaba silenciado entre pulsaciones
                    st_ptt.mic.set_muted(false);
                    st_ptt.settings.borrow_mut().muted = false;
                    st_ptt.sync_overlay();
                }
                st_ptt.refresh_tray();
                st_ptt.schedule_save();
                st_ptt.bump();
            },
            t,
        ),
        None,
        t,
    )
}

pub fn more(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let s = st.settings.borrow().clone();
    vec![output_section(st, &s, t), delay_section(st, &s, t), page_settings::shortcuts_panel(st, t)]
}

fn output_section(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let devices = st.devices.borrow().clone();
    let cable = mic::find_cable(&devices);
    let st_ref = st.clone();
    let btn_refresh = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Actualizar lista",
        ButtonState::Normal,
        move || {
            st_ref.refresh_devices();
        },
    );

    let cable_badge = match &cable {
        Some(_) => widgets::status_badge("VB-Cable detectado", "ok", t),
        None => widgets::status_badge("VB-Cable no detectado", "warn", t),
    };

    let cable_row = Flex::row()
        .full_width()
        .min_width(0.0)
        .wrap(Wrap::Wrap)
        .gap(10.0)
        .align(Align::Center)
        .child(cable_badge)
        .child(tone_button(st));

    widgets::section(
        "Salida de audio",
        vec![Box::new(btn_refresh)],
        vec![
            widgets::form_row("Salida", device_select(st, s, &devices, cable.is_some()), None, t),
            widgets::form_row("Cable virtual", Box::new(cable_row), None, t),
            widgets::note_text(
                "Elegí «CABLE Input»: lo que llegue ahí sale como micrófono en «CABLE Output». «Automático» lo busca solo.",
                t,
            ),
        ],
        t,
    )
}

fn device_select(st: &Rc<UiState>, s: &Settings, devices: &[OutputDevice], has_cable: bool) -> BoxedWidget {
    let mut labels: Vec<String> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    labels.push(if has_cable { "Automático (VB-Cable)" } else { "Automático (sin CABLE Input)" }.to_string());
    keys.push(String::new());
    for d in devices {
        labels.push(d.label());
        keys.push(d.key());
    }
    if !s.device.is_empty() && !devices.iter().any(|d| d.key() == s.device) {
        let short = s.device.split('|').next().unwrap_or(&s.device);
        labels.push(format!("{short} (no disponible)"));
        keys.push(s.device.clone());
    }

    let opt_refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
    let st_sel = st.clone();
    let select = Select::controlled(&opt_refs, st.device_select.clone())
        .on_select(move |idx| {
            let key = keys.get(idx).cloned().unwrap_or_default();
            st_sel.settings.borrow_mut().device = key;
            st_sel.schedule_save();
            st_sel.restart_mic();
            st_sel.bump();
        })
        .width("100%")
        .min_width(0.0)
        .flex_grow(1.0)
        .flex_shrink(1.0);
    Box::new(select)
}

fn tone_button(st: &Rc<UiState>) -> BoxedWidget {
    let tone_busy = st.tone_busy.get();
    let st_tone = st.clone();
    let button = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Md,
        "Probar tono",
        ButtonState::Normal,
        move || {
        let devs = st_tone.devices.borrow().clone();
        let key = st_tone.settings.borrow().device.clone();
        let Some(dev) = mic::resolve_device(&key, &devs) else {
            st_tone.show_message("error", "No hay salida elegida");
            return;
        };
        st_tone.tone_busy.set(true);
        st_tone.show_message("ok", &format!("Tono enviado a {}", dev.name));
        let st_msg = st_tone.clone();
        if let Some(app) = st_tone.app.borrow().as_ref() {
            app.spawn_background(
                move || mic::play_test_tone(&dev, 1.5),
                move |res| {
                    let err = res.err().unwrap_or_default();
                    st_msg.handle_msg(UiMsg::Engine(EngineEvent::ToneDone { error: err }));
                },
            );
        } else {
            thread::spawn(move || {
                let _ = mic::play_test_tone(&dev, 1.5);
            });
        }
    })
    .disabled(tone_busy);
    Box::new(button)
}

/// Cómo está llegando el sonido ahora.
fn link_info(st: &UiState) -> String {
    let mode = st.mic.mode_name();
    if st.mic.state() == "connected" && !mode.is_empty() {
        let lost = st.mic.lost();
        let lost_txt = if lost > 0 {
            format!(" · perdidos {lost}")
        } else {
            String::new()
        };
        format!(
            "{mode} · {:.0} kbps · búfer {} ms{lost_txt}",
            st.mic.kbps(),
            st.mic.buffer_ms()
        )
    } else {
        "Sin audio".to_string()
    }
}

fn delay_section(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let st_lat = st.clone();
    let num_lat = NumberInput::new(&st.latency_ctrl, s.latency_ms as f64, move |val| {
        let ms = (val.round() as u32).clamp(20, 500);
        st_lat.mic.set_latency_ms(ms);
        st_lat.settings.borrow_mut().latency_ms = ms;
        st_lat.schedule_save();
    })
    .bounds(Some(20.0), Some(500.0))
    .step(10.0)
    .precision(0);

    let lat_row = Flex::row()
        .gap(8.0)
        .align(Align::Center)
        .child(Box::new(num_lat))
        .child(Box::new(RawText::new("ms", t.ink_2, 12.5)));

    let st_adapt = st.clone();
    let chk_adaptive = widgets::labeled_checkbox(
        "Búfer adaptativo",
        s.jitter_adaptive,
        true,
        move |enabled| {
            st_adapt.mic.set_adaptive(enabled);
            st_adapt.settings.borrow_mut().jitter_adaptive = enabled;
            st_adapt.schedule_save();
            st_adapt.bump();
        },
        t,
    );

    let mut latency: Vec<BoxedWidget> = Vec::new();
    if phone::is_connected(st) {
        latency.push(phone::mic_mode_row(st, t));
    }
    latency.push(widgets::form_row(
        "Enlace",
        Box::new(RawText::new(link_info(st), t.ink_2, 12.5).width("100%").min_width(0.0)),
        None,
        t,
    ));
    latency.extend([
            widgets::form_row(
                "Búfer mínimo",
                Box::new(lat_row),
                Some("Menos ms = menos demora, pero puede entrecortarse si el WiFi es inestable. Se aplica en la próxima conexión."),
                t,
            ),
            chk_adaptive,
            widgets::note_text(
                "Adaptativo: el búfer sube solo cuando la red falla y vuelve a bajar cuando se estabiliza.",
                t,
            ),
    ]);
    widgets::section("Envío y demora", vec![], latency, t)
}
