//! Parlante: el teléfono como parlante de la PC (loopback WASAPI).

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::Flex;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, Select};

use crate::speaker;
use crate::ui::phone;
use crate::ui::theme::UpliftoTokens;
use crate::ui::widgets;
use crate::ui::UiState;

pub fn basic(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let s = st.settings.borrow().clone();
    let (avail, reason) = speaker::available();
    let (names, default_name) = st.spk_sources.borrow().clone();

    let mut labels = Vec::new();
    let mut keys = Vec::new();
    labels.push(if default_name.is_empty() {
        "Salida predeterminada de Windows".to_string()
    } else {
        format!("Salida predeterminada de Windows ({default_name})")
    });
    keys.push(String::new());
    for n in &names {
        labels.push(n.clone());
        keys.push(n.clone());
    }
    let opt_refs: Vec<&str> = labels.iter().map(|l| l.as_str()).collect();
    let keys_c = keys.clone();

    let st_chk = st.clone();
    let chk_spk = widgets::labeled_checkbox(
        "Enviar el audio de la PC al teléfono",
        s.speaker_enabled && avail,
        avail,
        move |enabled| {
            st_chk.settings.borrow_mut().speaker_enabled = enabled;
            st_chk.schedule_save();
            if enabled {
                if st_chk.is_running() && st_chk.speaker.state() == "stopped" {
                    st_chk.status.borrow_mut().spk_error.clear();
                    st_chk.start_speaker();
                }
            } else {
                st_chk.speaker.stop();
                if phone::is_connected(&st_chk) {
                    phone::stop(&st_chk, "speaker");
                }
            }
            st_chk.refresh_tray();
            st_chk.bump();
        },
        t,
    );

    let st_sel = st.clone();
    let combo_spk = Select::controlled(&opt_refs, st.spk_select.clone())
        .on_select(move |idx| {
            let src = keys_c.get(idx).cloned().unwrap_or_default();
            st_sel.settings.borrow_mut().speaker_source = src.clone();
            st_sel.schedule_save();
            st_sel.speaker.set_source(src);
            if st_sel.speaker.state() != "stopped" {
                st_sel.speaker.stop();
                st_sel.status.borrow_mut().spk_error.clear();
                st_sel.start_speaker();
            }
            st_sel.bump();
        })
        .width("100%")
        .min_width(0.0)
        .flex_grow(1.0)
        .flex_shrink(1.0);

    let st_ref = st.clone();
    let btn_ref = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Actualizar lista",
        ButtonState::Normal,
        move || st_ref.refresh_spk_sources(),
    );

    let mut children: Vec<BoxedWidget> = vec![
        widgets::form_row("Origen", Box::new(combo_spk), None, t),
        chk_spk,
    ];
    if !avail {
        children.push(widgets::status_text("warn", &format!("△ {reason}"), t));
    }

    children.push(widgets::note_text(
        "La PC sigue sonando y en el celular llega ~100 ms después. Para escuchar solo en el celular, bajá el volumen de la PC.",
        t,
    ));
    children.push(Box::new(Flex::row().child(Box::new(btn_ref))));
    children
}
