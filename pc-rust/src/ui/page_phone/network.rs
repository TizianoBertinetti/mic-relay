//! Paneles de red, recepción en la PC y teléfonos conocidos.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant};

use crate::auth;
use crate::settings::Settings;
use crate::ui::theme::UpliftoTokens;
use crate::ui::{widgets, UiState};

pub(super) fn panels(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    vec![
        manual_panel(st, s, t),
        receiver_panel(st, s, t),
        diag_panel(st, s, t),
    ]
}

fn manual_panel(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let st_ref = st.clone();
    let btn_refresh = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Actualizar",
        ButtonState::Normal,
        move || {
            st_ref.refresh_ips();
        },
    );

    let mut manual: Vec<BoxedWidget> = Vec::new();
    let ips = st.local_ips.borrow().clone();
    if ips.is_empty() {
        manual.push(widgets::status_text(
            "warn",
            "△ No encontré una IP de red. ¿Estás conectado al WiFi?",
            t,
        ));
    } else {
        for ip in &ips {
            let st_cp = st.clone();
            manual.push(widgets::copy_field(
                ip,
                move |txt| st_cp.copy_to_clipboard(&txt, "IP copiada al portapapeles"),
                t,
            ));
        }
    }

    let fp = auth::fingerprint(&s.pair_key);
    let fp_short: String = fp.chars().take(8).collect();
    manual.push(Box::new(
        RawText::new(
            format!(
                "Puertos: micrófono {} · cámara {} · parlante {} · control {} · huella {}",
                s.port, s.cam_port, s.speaker_port, s.control_port, fp_short
            ),
            t.ink_2,
            12.0,
        )
        .width("100%")
        .min_width(0.0),
    ));
    manual.push(widgets::note_text(
        "Para conectar a mano: los dos en la misma red WiFi. El audio y el video viajan cifrados.",
        t,
    ));

    widgets::section(
        "Dirección de esta PC",
        vec![Box::new(btn_refresh)],
        manual,
        t,
    )
}

fn receiver_panel(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let running = st.is_running();
    let btn_variant = if running {
        ButtonVariant::Secondary
    } else {
        ButtonVariant::Primary
    };
    let btn_label = if running {
        "Dejar de recibir"
    } else {
        "Empezar a recibir"
    };
    let st_toggle = st.clone();
    let btn_toggle = Button::styled(
        btn_variant,
        ButtonSize::Md,
        btn_label,
        ButtonState::Normal,
        move || {
            st_toggle.toggle_receiver();
        },
    )
    .min_width(170.0);

    let paired_ident = paired_identity(st);
    let (sev, phone_lines) = receiver_status(st, s, running);

    let mut rec_children: Vec<BoxedWidget> = vec![Box::new(Flex::row().child(Box::new(btn_toggle)))];
    if !paired_ident.is_empty() {
        rec_children.push(Box::new(
            RawText::new(format!("Emparejado con {paired_ident}"), t.ink_2, 12.5)
                .width("100%")
                .min_width(0.0),
        ));
    }
    rec_children.push(widgets::status_text(sev, &phone_lines, t));
    widgets::section("Recepción en esta PC", vec![], rec_children, t)
}

fn paired_identity(st: &UiState) -> String {
    let conn = st.status.borrow();
    let peers: Vec<String> = [
        &conn.mic_peer,
        &conn.cam_peer,
        &conn.spk_peer,
        &st.control.peer(),
    ]
    .into_iter()
    .filter(|p| !p.is_empty())
    .cloned()
    .collect();
    let phone_name = st
        .control
        .hello()
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if !phone_name.is_empty() {
        phone_name
    } else if let Some(first) = peers.first() {
        first.split(':').next().unwrap_or("").to_string()
    } else {
        String::new()
    }
}

fn receiver_status(st: &UiState, s: &Settings, running: bool) -> (&'static str, String) {
    let conn = st.status.borrow();
    let mic_s = st.mic.state();
    let cam_s = st.video.state();
    let spk_s = st.speaker.state();

    let status_line = |name: &str, state: &str, peer: &str, err: &str, verb: &str| -> String {
        if state == "connected" {
            format!("○ {name}: {verb} {peer}.")
        } else if state == "listening" {
            format!("△ {name}: esperando al teléfono…")
        } else if !err.is_empty() {
            format!("× {name}: {err}")
        } else {
            format!("{name}: detenido.")
        }
    };

    if running
        || !conn.mic_error.is_empty()
        || !conn.cam_error.is_empty()
        || !conn.spk_error.is_empty()
    {
        let mut lines = vec![
            status_line("Micrófono", &mic_s, &conn.mic_peer, &conn.mic_error, "recibiendo de"),
            status_line("Cámara", &cam_s, &conn.cam_peer, &conn.cam_error, "recibiendo de"),
        ];
        if s.speaker_enabled || spk_s != "stopped" || !conn.spk_error.is_empty() {
            lines.push(status_line(
                "Parlante",
                &spk_s,
                &conn.spk_peer,
                &conn.spk_error,
                "enviando a",
            ));
        }
        let connected_any = mic_s == "connected" || cam_s == "connected" || spk_s == "connected";
        let sev = if connected_any {
            "ok"
        } else if running {
            "warn"
        } else {
            "error"
        };
        (sev, lines.join("\n"))
    } else {
        ("idle", "Esta PC no está recibiendo.".to_string())
    }
}

fn diag_panel(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let diag = st.net_diag.borrow().clone();
    let st_diag = st.clone();
    let btn_diag = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Revisar red",
        ButtonState::Normal,
        move || {
            st_diag.refresh_net_diag();
        },
    );
    let mut diag_children: Vec<BoxedWidget> = vec![Box::new(
        Flex::row()
            .full_width()
            .min_width(0.0)
            .gap(8.0)
            .align(Align::Center)
            .child(widgets::status_badge(
                &diag.profile,
                if diag.is_public { "warn" } else { "ok" },
                t,
            ))
            .child(Box::new(
                RawText::new(&diag.detail, t.ink_2, 12.0)
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .min_width(0.0),
            )),
    )];

    diag_children.extend(paired_devices_rows(st, s, t));
    diag_children.extend(revoke_rows(st, t));

    widgets::section(
        "Red y teléfonos conocidos",
        vec![Box::new(btn_diag)],
        diag_children,
        t,
    )
}

fn paired_devices_rows(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    if s.paired_devices.is_empty() {
        return vec![widgets::note_text(
            "Todavía no hay teléfonos registrados. Se guardan automáticamente al conectar.",
            t,
        )];
    }

    let mut rows: Vec<BoxedWidget> = Vec::new();
    for dev in &s.paired_devices {
        let title = if dev.name.is_empty() {
            dev.ip.clone()
        } else {
            format!("{} ({})", dev.name, dev.ip)
        };
        rows.push(Box::new(
            Flex::column()
                .full_width()
                .min_width(0.0)
                .gap(2.0)
                .padding_xy(8.0, 6.0)
                .background(t.field_ro)
                .border(t.line, 1.0)
                .corner_radius(3.0)
                .child(Box::new(
                    RawText::new(title, t.ink, 12.5)
                        .width("100%")
                        .min_width(0.0),
                ))
                .child(Box::new(
                    RawText::new(format!("Última vez · {}", dev.last_seen), t.ink_3, 11.5)
                        .width("100%")
                        .min_width(0.0),
                )),
        ));
    }

    let st_forget = st.clone();
    rows.push(Box::new(Flex::row().child(Box::new(Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "Borrar esta lista",
        ButtonState::Normal,
        move || st_forget.forget_phones(),
    )))));
    rows.push(widgets::note_text(
        "Borrar la lista quita nombre, IP y última conexión guardados en esta PC; los teléfonos siguen \
         emparejados y se vuelven a anotar al conectarse.",
        t,
    ));
    rows
}

fn revoke_rows(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    // Aunque la lista esté vacía: los teléfonos siguen teniendo la clave
    let st_ask = st.clone();
    let mut rows: Vec<BoxedWidget> = vec![Box::new(Flex::row().child(Box::new(Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "Revocar teléfonos",
        ButtonState::Normal,
        move || st_ask.confirm_revoke.update(|v| *v = !*v),
    ))))];
    if st.confirm_revoke.get() {
        let st_yes = st.clone();
        let st_no = st.clone();
        rows.push(widgets::note_text(
            "Revocar genera una clave nueva: todos los teléfonos tienen que volver a escanear el QR.",
            t,
        ));
        rows.push(Box::new(
            Flex::row()
                .gap(8.0)
                .child(Box::new(Button::styled(
                    ButtonVariant::Destructive,
                    ButtonSize::Sm,
                    "Sí, revocar",
                    ButtonState::Normal,
                    move || st_yes.generate_new_key(),
                )))
                .child(Box::new(Button::styled(
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    "Cancelar",
                    ButtonState::Normal,
                    move || st_no.confirm_revoke.set(false),
                ))),
        ));
    }
    rows
}
