//! Página `07 Ajustes`: tema claro/oscuro, puertos, descubrimiento, bandeja e inicio con Windows.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::RawText;
use creamui::widgets::{
    Button, ButtonSize, ButtonState, ButtonVariant, NumberInput, SegmentedControl,
};

use crate::settings;
use crate::ui::theme::UpliftoTokens;
use crate::ui::widgets;
use crate::ui::UiState;

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    let s = st.settings.borrow().clone();

    // --- Apariencia ---
    let theme_idx = if s.theme == "dark" { 1 } else { 0 };
    let st_th = st.clone();
    let seg_theme = SegmentedControl::new(theme_idx, move |idx| {
        let mode = if idx == 1 { "dark" } else { "light" };
        st_th.set_theme_mode(mode);
    })
    .option("Claro")
    .option("Oscuro");

    let appearance_panel = widgets::panel(
        "Apariencia",
        vec![],
        vec![widgets::form_row("Tema", Box::new(seg_theme), None, t)],
        t,
    );

    // --- Puertos y comportamiento ---
    let num_mic = NumberInput::new(&st.port_mic_ctrl, s.port as f64, |_| {})
        .bounds(Some(1024.0), Some(65535.0))
        .step(1.0)
        .precision(0);
    let num_cam = NumberInput::new(&st.port_cam_ctrl, s.cam_port as f64, |_| {})
        .bounds(Some(1024.0), Some(65535.0))
        .step(1.0)
        .precision(0);
    let num_spk = NumberInput::new(&st.port_spk_ctrl, s.speaker_port as f64, |_| {})
        .bounds(Some(1024.0), Some(65535.0))
        .step(1.0)
        .precision(0);
    let num_ctl = NumberInput::new(&st.port_ctl_ctrl, s.control_port as f64, |_| {})
        .bounds(Some(1024.0), Some(65535.0))
        .step(1.0)
        .precision(0);
    let num_obs = NumberInput::new(&st.port_obs_ctrl, s.obs_link_port as f64, |_| {})
        .bounds(Some(1024.0), Some(65535.0))
        .step(1.0)
        .precision(0);

    let parse_port = |txt: &str| -> Option<u16> {
        let v = txt.trim().parse::<u16>().ok()?;
        (1024..=65535).contains(&v).then_some(v)
    };
    let dirty_ports = parse_port(&st.port_mic_ctrl.value()) != Some(s.port)
        || parse_port(&st.port_cam_ctrl.value()) != Some(s.cam_port)
        || parse_port(&st.port_spk_ctrl.value()) != Some(s.speaker_port)
        || parse_port(&st.port_ctl_ctrl.value()) != Some(s.control_port)
        || parse_port(&st.port_obs_ctrl.value()) != Some(s.obs_link_port);

    let st_apply = st.clone();
    let btn_apply_ports = Button::styled(
        ButtonVariant::Primary,
        ButtonSize::Sm,
        "Aplicar puertos",
        ButtonState::Normal,
        move || apply_ports(&st_apply),
    )
    .disabled(!dirty_ports);

    let st_auto = st.clone();
    let chk_auto = widgets::labeled_checkbox(
        "Empezar a escuchar al abrir la aplicación",
        s.auto_listen,
        true,
        move |v| {
            st_auto.settings.borrow_mut().auto_listen = v;
            st_auto.schedule_save();
            st_auto.bump();
        },
        t,
    );

    let st_disc = st.clone();
    let chk_discovery = widgets::labeled_checkbox(
        "Permitir que el celular encuentre esta PC en la red",
        s.discovery_enabled,
        true,
        move |v| {
            st_disc.settings.borrow_mut().discovery_enabled = v;
            if v {
                st_disc.beacon.borrow_mut().start();
            } else {
                st_disc.beacon.borrow_mut().stop();
            }
            st_disc.schedule_save();
            st_disc.bump();
        },
        t,
    );

    let st_tray = st.clone();
    let chk_tray = widgets::labeled_checkbox(
        "Al cerrar la ventana, seguir funcionando en la bandeja",
        s.close_to_tray,
        true,
        move |v| {
            st_tray.settings.borrow_mut().close_to_tray = v;
            st_tray.schedule_save();
            st_tray.bump();
        },
        t,
    );

    let st_startup = st.clone();
    let chk_startup = widgets::labeled_checkbox(
        "Iniciar con Windows (minimizada en la bandeja)",
        s.windows_startup,
        true,
        move |v| match settings::set_windows_startup(v) {
            Ok(()) => {
                st_startup.settings.borrow_mut().windows_startup = v;
                st_startup.schedule_save();
                st_startup.bump();
            }
            Err(e) => {
                st_startup.add_log(
                    "error",
                    &format!("Inicio con Windows: no se pudo actualizar el registro ({e})"),
                );
                st_startup.show_message(
                    "error",
                    "No se pudo cambiar el inicio con Windows. Revisá los permisos de usuario.",
                );
            }
        },
        t,
    );

    let startup_panel = widgets::panel(
        "Receptor e inicio",
        vec![Box::new(btn_apply_ports)],
        vec![
            widgets::form_row(
                "Puerto del micrófono",
                Box::new(num_mic),
                Some("El mismo que en la app del celular. Por defecto 5005."),
                t,
            ),
            widgets::form_row(
                "Puerto de la cámara",
                Box::new(num_cam),
                Some("Por defecto 5006."),
                t,
            ),
            widgets::form_row(
                "Puerto del parlante",
                Box::new(num_spk),
                Some("Por defecto 5008."),
                t,
            ),
            widgets::form_row(
                "Puerto de control",
                Box::new(num_ctl),
                Some("Por defecto 5009."),
                t,
            ),
            widgets::form_row(
                "Puerto enlace OBS",
                Box::new(num_obs),
                Some("Por defecto 5007."),
                t,
            ),
            widgets::hrule(t),
            chk_auto,
            chk_discovery,
            chk_tray,
            chk_startup,
            Box::new(
                RawText::new(
                    "Si cambiás «Seguir funcionando en la bandeja», se aplicará al cerrar/reiniciar.",
                    t.ink_3,
                    11.5,
                )
                .width("100%")
                .min_width(0.0),
            ),
        ],
        t,
    );

    // --- Atajos e indicador ---
    let st_hk = st.clone();
    let chk_hk = widgets::labeled_checkbox(
        "Atajos globales (Ctrl+Shift+M silenciar, Ctrl+Shift+P preset)",
        s.hotkey_mute_enabled,
        true,
        move |v| {
            st_hk.settings.borrow_mut().hotkey_mute_enabled = v;
            st_hk.apply_hotkeys_config();
            st_hk.schedule_save();
            st_hk.bump();
        },
        t,
    );

    let st_ptt = st.clone();
    let chk_ptt = widgets::labeled_checkbox(
        "Push-to-Talk (mantener tecla para hablar)",
        s.ptt_enabled,
        true,
        move |v| {
            st_ptt.settings.borrow_mut().ptt_enabled = v;
            st_ptt.apply_hotkeys_config();
            st_ptt.schedule_save();
            st_ptt.bump();
        },
        t,
    );

    let capturing = st.ptt_capturing.get();
    let st_cap = st.clone();
    let btn_ptt_key = Button::styled(
        if capturing {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        },
        ButtonSize::Sm,
        if capturing {
            "Presioná una tecla… (Esc cancela)"
        } else {
            "Grabar tecla…"
        },
        ButtonState::Normal,
        move || {
            let next = !st_cap.ptt_capturing.get();
            st_cap.ptt_capturing.set(next);
            if next {
                st_cap.hotkeys.borrow().start_ptt_capture();
            } else {
                st_cap.hotkeys.borrow().cancel_ptt_capture();
            }
            st_cap.bump();
        },
    );

    let ptt_key_row = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(8.0)
        .align(Align::Center)
        .child(Box::new(
            Flex::row()
                .padding_xy(10.0, 5.0)
                .background(t.field_ro)
                .border(t.line_strong, 1.0)
                .corner_radius(3.0)
                .child(Box::new(
                    RawText::new(&s.ptt_key, t.ink, 12.5)
                        .font_family("Consolas")
                        .bold(true),
                )),
        ))
        .child(Box::new(btn_ptt_key));

    let st_ov = st.clone();
    let chk_overlay = widgets::labeled_checkbox(
        "Indicador flotante siempre visible",
        s.overlay_enabled,
        true,
        move |v| {
            st_ov.settings.borrow_mut().overlay_enabled = v;
            st_ov.apply_hotkeys_config();
            st_ov.schedule_save();
            st_ov.bump();
        },
        t,
    );

    let hotkeys_panel = widgets::panel(
        "Atajos e indicador",
        vec![],
        vec![
            chk_hk,
            chk_ptt,
            widgets::form_row(
                "Tecla Push-to-Talk",
                Box::new(ptt_key_row),
                Some("Acepta cualquier tecla del teclado o botones laterales del mouse (Mouse4 / Mouse5)."),
                t,
            ),
            chk_overlay,
            widgets::note_text(
                "El indicador flotante se puede arrastrar a cualquier esquina de la pantalla.",
                t,
            ),
        ],
        t,
    );

    widgets::columns(
        vec![appearance_panel, hotkeys_panel],
        1.0,
        vec![startup_panel],
        2.0,
        content_w,
    )
}

fn apply_ports(st: &Rc<UiState>) {
    let parse_or = |ctrl: &creamui::widgets::TextController, fallback: u16| -> Option<u16> {
        let v = ctrl.value().trim().parse::<u16>().ok()?;
        if (1024..=65535).contains(&v) {
            Some(v)
        } else {
            let _ = fallback;
            None
        }
    };

    let cur = st.settings.borrow().clone();
    let Some(p_mic) = parse_or(&st.port_mic_ctrl, cur.port) else {
        st.show_message("error", "Puerto de micrófono inválido (1024-65535)");
        return;
    };
    let Some(p_cam) = parse_or(&st.port_cam_ctrl, cur.cam_port) else {
        st.show_message("error", "Puerto de cámara inválido (1024-65535)");
        return;
    };
    let Some(p_spk) = parse_or(&st.port_spk_ctrl, cur.speaker_port) else {
        st.show_message("error", "Puerto de parlante inválido (1024-65535)");
        return;
    };
    let Some(p_ctl) = parse_or(&st.port_ctl_ctrl, cur.control_port) else {
        st.show_message("error", "Puerto de control inválido (1024-65535)");
        return;
    };
    let Some(p_obs) = parse_or(&st.port_obs_ctrl, cur.obs_link_port) else {
        st.show_message("error", "Puerto enlace OBS inválido (1024-65535)");
        return;
    };

    let ctl_changed = p_ctl != cur.control_port;
    let obs_changed = p_obs != cur.obs_link_port;

    {
        let mut s = st.settings.borrow_mut();
        s.port = p_mic;
        s.cam_port = p_cam;
        s.speaker_port = p_spk;
        s.control_port = p_ctl;
        s.obs_link_port = p_obs;
    }
    st.save_now();
    st.restart_if_running();

    if ctl_changed {
        st.control.stop();
        if let Err(e) = st.control.start(p_ctl) {
            st.add_log(
                "error",
                &format!("Control: no se pudo abrir el puerto {p_ctl} ({e})"),
            );
        }
    }
    if obs_changed {
        let enabled = st.settings.borrow().obs_link_enabled;
        st.video.set_http(enabled, p_obs);
    }
    st.show_message("ok", "Puertos actualizados");
    st.bump();
}
