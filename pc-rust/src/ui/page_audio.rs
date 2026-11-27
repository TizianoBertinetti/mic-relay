//! Página `01 Audio`: salida hacia VB-Cable, tono de prueba y latencia.

use std::rc::Rc;
use std::thread;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex, Wrap};
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, NumberInput, Select};

use crate::mic;
use crate::net_common::EngineEvent;
use crate::ui::theme::UpliftoTokens;
use crate::ui::widgets;
use crate::ui::{UiMsg, UiState, VBCABLE_URL};

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, _content_w: f32) -> BoxedWidget {
    let s = st.settings.borrow().clone();
    let devices = st.devices.borrow().clone();
    let cable = mic::find_cable(&devices);

    let mut cols: Vec<BoxedWidget> = Vec::new();

    if cable.is_none() {
        let st_open = st.clone();
        let btn_vb = Button::styled(
            ButtonVariant::Primary,
            ButtonSize::Md,
            "Abrir página de VB-Cable",
            ButtonState::Normal,
            move || st_open.open_url(VBCABLE_URL),
        );
        cols.push(widgets::panel(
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
        ));
    }

    // Opciones del combo de salidas
    let mut labels: Vec<String> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    labels.push(match &cable {
        Some(c) => format!("Automático ({})", c.name),
        None => "Automático (sin CABLE Input)".to_string(),
    });
    keys.push(String::new());
    for d in &devices {
        labels.push(d.label());
        keys.push(d.key());
    }
    if !s.device.is_empty() && !devices.iter().any(|d| d.key() == s.device) {
        let short = s.device.split('|').next().unwrap_or(&s.device);
        labels.push(format!("{short} (no disponible)"));
        keys.push(s.device.clone());
    }

    let opt_refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
    let keys_c = keys.clone();
    let st_sel = st.clone();
    let select_dev = Select::controlled(&opt_refs, st.device_select.clone())
        .on_select(move |idx| {
            let key = keys_c.get(idx).cloned().unwrap_or_default();
            st_sel.settings.borrow_mut().device = key;
            st_sel.schedule_save();
            st_sel.restart_if_running();
            st_sel.bump();
        })
        .width("100%")
        .min_width(0.0)
        .flex_grow(1.0)
        .flex_shrink(1.0);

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

    let tone_busy = st.tone_busy.get();
    let st_tone = st.clone();
    let btn_tone = Button::styled(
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

    let cable_row = Flex::row()
        .full_width()
        .min_width(0.0)
        .wrap(Wrap::Wrap)
        .gap(10.0)
        .align(Align::Center)
        .child(cable_badge)
        .child(Box::new(btn_tone));

    cols.push(widgets::panel(
        "Salida de audio",
        vec![Box::new(btn_refresh)],
        vec![
            widgets::form_row("Salida", Box::new(select_dev), None, t),
            widgets::form_row("Cable virtual", Box::new(cable_row), None, t),
            widgets::note_text(
                "Elegí «CABLE Input»: lo que llegue ahí sale como micrófono en «CABLE Output». «Automático» lo busca solo.",
                t,
            ),
        ],
        t,
    ));

    // Latencia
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

    cols.push(widgets::panel(
        "Latencia",
        vec![],
        vec![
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
        ],
        t,
    ));

    Box::new(
        Flex::column()
            .full_width()
            .gap(14.0)
            .with_children(cols),
    )
}
