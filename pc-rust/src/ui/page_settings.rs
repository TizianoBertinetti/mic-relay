//! Sistema: tema, inicio con Windows y puertos. También los atajos del micrófono.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::RawText;
use creamui::widgets::{
    Button, ButtonSize, ButtonState, ButtonVariant, NumberInput, SegmentedControl,
};

use crate::phone_app;
use crate::settings;
use crate::ui::theme::UpliftoTokens;
use crate::ui::{widgets, Stage, UiState};
use crate::update_check::RELEASES_URL;

pub fn basic(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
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

    let st_upd = st.clone();
    let chk_updates = widgets::labeled_checkbox(
        "Avisar si hay una versión nueva (consulta GitHub al abrir)",
        s.check_updates,
        true,
        move |v| {
            st_upd.settings.borrow_mut().check_updates = v;
            st_upd.schedule_save();
            if v {
                st_upd.check_updates();
            }
            st_upd.bump();
        },
        t,
    );

    let viewing = st.stage.get() == Stage::Log;
    let st_log = st.clone();
    let btn_log = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        if viewing { "Cerrar registro" } else { "Ver registro" },
        ButtonState::Normal,
        move || st_log.show_stage(if viewing { Stage::Camera } else { Stage::Log }),
    );
    let mut rows = Vec::new();
    if let Some(version) = st.update_notice() {
        rows.push(update_section(st, version, t));
    }
    rows.extend([
        widgets::form_row("Tema", Box::new(seg_theme), None, t),
        chk_startup,
        chk_auto,
        chk_tray,
        widgets::note_text("El cambio de la bandeja se aplica al reiniciar Mic Relay.", t),
        chk_updates,
        widgets::note_text(concat!("Mic Relay ", env!("CARGO_PKG_VERSION")), t),
        Box::new(Flex::row().child(Box::new(btn_log))),
    ]);
    rows
}

/// Versión nueva: actualizar con un clic o ver antes qué trae.
fn update_section(st: &Rc<UiState>, version: String, t: &UpliftoTokens) -> BoxedWidget {
    let mut rows = vec![widgets::status_text("warn", &format!("△ Hay una versión nueva de Mic Relay: {version}."), t)];
    let error = st.update_error.borrow().clone();
    if !error.is_empty() {
        rows.push(widgets::status_text("error", &format!("× No se actualizó: {error}"), t));
    }
    if st.updating.get() {
        rows.push(widgets::status_text("idle", "Descargando y comprobando… Al terminar, la app se reabre sola.", t));
    } else {
        let (st_up, st_see) = (st.clone(), st.clone());
        let button = |variant, label, on_click: Box<dyn Fn()>| Box::new(Button::styled(variant, ButtonSize::Sm, label, ButtonState::Normal, on_click));
        let row = Flex::row()
            .full_width()
            .min_width(0.0)
            .gap(8.0)
            .child(button(ButtonVariant::Primary, "Actualizar y reiniciar", Box::new(move || st_up.update_and_restart(version.clone()))))
            .child(button(ButtonVariant::Secondary, "Ver qué trae", Box::new(move || st_see.open_url(RELEASES_URL))));
        rows.push(Box::new(row));
    }
    widgets::section("Actualización", vec![], rows, t)
}

/// La copia de la app de Android ocupa lugar y solo sirve para instalarla o actualizarla.
fn apk_row(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let Some(size) = phone_app::saved_size() else {
        return widgets::note_text("App de Android: sin copia guardada. Se descarga sola cuando haga falta instalarla.", t);
    };
    let st_del = st.clone();
    let delete = Button::styled(ButtonVariant::Secondary, ButtonSize::Sm, "Borrar la copia", ButtonState::Normal, move || {
        if let Err(e) = std::fs::remove_file(phone_app::local_apk()) {
            st_del.show_message("error", &format!("No se pudo borrar: {e}"));
        }
        st_del.bump();
    });
    let text = format!("App de Android guardada: {:.1} MB", size as f64 / 1e6).replace('.', ",");
    let row = Flex::row().full_width().min_width(0.0).gap(12.0).align(Align::Center).child(widgets::line(text, t.ink_2, 12.5)).child(Box::new(delete));
    Box::new(row)
}

/// Puertos y si la PC se anuncia en la red.
pub fn more(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let s = st.settings.borrow().clone();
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

    vec![chk_discovery, apk_row(st, t), build_ports(st, t)]
}

fn build_ports(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let s = st.settings.borrow().clone();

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

    widgets::section(
        "Puertos",
        vec![Box::new(btn_apply_ports)],
        vec![
            widgets::form_row(
                "Micrófono",
                Box::new(num_mic),
                Some("El mismo que en la app del celular. Por defecto 5005."),
                t,
            ),
            widgets::form_row("Cámara", Box::new(num_cam), Some("Por defecto 5006."), t),
            widgets::form_row("Enlace OBS", Box::new(num_obs), Some("Por defecto 5007."), t),
            widgets::form_row("Parlante", Box::new(num_spk), Some("Por defecto 5008."), t),
            widgets::form_row("Control", Box::new(num_ctl), Some("Por defecto 5009."), t),
        ],
        t,
    )
}

/// Atajos globales, push-to-talk e indicador flotante. Se muestra en el detalle de Micrófono.
pub fn shortcuts_panel(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let s = st.settings.borrow().clone();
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

    widgets::section(
        "Atajos e indicador",
        vec![],
        vec![
            chk_hk,
            widgets::form_row(
                "Tecla para hablar",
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
    )
}

fn apply_ports(st: &Rc<UiState>) {
    let parse_or = |ctrl: &creamui::widgets::TextController| ctrl.value().trim().parse::<u16>().ok().filter(|v| *v >= 1024);

    let cur = st.settings.borrow().clone();
    let Some(p_mic) = parse_or(&st.port_mic_ctrl) else {
        st.show_message("error", "Puerto de micrófono inválido (1024-65535)");
        return;
    };
    let Some(p_cam) = parse_or(&st.port_cam_ctrl) else {
        st.show_message("error", "Puerto de cámara inválido (1024-65535)");
        return;
    };
    let Some(p_spk) = parse_or(&st.port_spk_ctrl) else {
        st.show_message("error", "Puerto de parlante inválido (1024-65535)");
        return;
    };
    let Some(p_ctl) = parse_or(&st.port_ctl_ctrl) else {
        st.show_message("error", "Puerto de control inválido (1024-65535)");
        return;
    };
    let Some(p_obs) = parse_or(&st.port_obs_ctrl) else {
        st.show_message("error", "Puerto enlace OBS inválido (1024-65535)");
        return;
    };

    let mut ports = [p_mic, p_cam, p_spk, p_ctl, p_obs];
    ports.sort_unstable();
    if ports.windows(2).any(|w| w[0] == w[1]) {
        st.show_message("error", "Cada función necesita su propio puerto: hay dos iguales");
        return;
    }

    let mut problem = None;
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
            let error = format!("Control: no se pudo abrir el puerto {p_ctl} ({e})");
            st.add_log("error", &error);
            problem = Some(error);
        }
    }
    if obs_changed {
        let enabled = st.settings.borrow().obs_link_enabled;
        problem = st.video.set_http(enabled, p_obs).err().or(problem);
    }
    match problem {
        Some(e) => st.show_message("error", &e),
        None => st.show_message("ok", "Puertos actualizados"),
    }
    st.bump();
}
