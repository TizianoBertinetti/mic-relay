//! Página `00 Conexión` (pestañas "Receptor" y "Cómo conectar").

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, SegmentedControl, Slider};

use crate::auth;
use crate::net_common;
use crate::ui::theme::UpliftoTokens;
use crate::ui::widgets;
use crate::ui::UiState;

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    let tab_idx = st.conn_tab.get();
    let st_tab = st.clone();
    let seg = SegmentedControl::new(tab_idx, move |idx| {
        st_tab.conn_tab.set(idx);
    })
    .option("Receptor")
    .option("Cómo conectar");

    let content = if tab_idx == 0 {
        build_receiver_tab(st, t, content_w)
    } else {
        build_howto_tab(t)
    };

    Box::new(
        Flex::column()
            .full_width()
            .min_width(0.0)
            .gap(14.0)
            .child(Box::new(seg))
            .child(content),
    )
}

fn build_receiver_tab(st: &Rc<UiState>, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    let s = st.settings.borrow().clone();
    let conn = st.status.borrow();

    // --- Panel Receptor ---
    let running = st.is_running();
    let btn_variant = if running {
        ButtonVariant::Destructive
    } else {
        ButtonVariant::Primary
    };
    let btn_label = if running {
        "Detener receptor"
    } else {
        "Iniciar receptor"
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
    let paired_ident = if !phone_name.is_empty() {
        phone_name
    } else if let Some(first) = peers.first() {
        first.split(':').next().unwrap_or("").to_string()
    } else {
        String::new()
    };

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

    let (sev, phone_lines) =
        if running || !conn.mic_error.is_empty() || !conn.cam_error.is_empty() || !conn.spk_error.is_empty() {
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
            ("idle", "El receptor está detenido.".to_string())
        };

    drop(conn);

    let mut rec_children: Vec<BoxedWidget> = vec![Box::new(btn_toggle)];
    if !paired_ident.is_empty() {
        rec_children.push(Box::new(
            RawText::new(format!("Emparejado con {paired_ident}"), t.ink_2, 12.5)
                .width("100%")
                .min_width(0.0),
        ));
    }
    rec_children.push(widgets::status_text(sev, &phone_lines, t));
    let panel_receiver = widgets::panel("Receptor", vec![], rec_children, t);

    // --- Panel Dirección para la app ---
    let st_newk = st.clone();
    let btn_new_key = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Clave nueva",
        ButtonState::Normal,
        move || {
            st_newk.confirm_new_key.update(|v| *v = !*v);
        },
    );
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

    let mut addr_children: Vec<BoxedWidget> = Vec::new();
    if st.confirm_new_key.get() {
        let st_yes = st.clone();
        let st_no = st.clone();
        addr_children.push(Box::new(
            Flex::column()
                .full_width()
                .min_width(0.0)
                .gap(8.0)
                .padding_xy(10.0, 8.0)
                .background(t.warn_bg)
                .border(t.warn_dot, 1.0)
                .corner_radius(3.0)
                .child(Box::new(
                    RawText::new(
                        "Los teléfonos emparejados dejan de poder conectarse hasta que vuelvan a escanear el QR. ¿Seguir?",
                        t.warn_ink,
                        12.0,
                    )
                    .width("100%")
                    .min_width(0.0),
                ))
                .child(Box::new(
                    Flex::row()
                        .gap(8.0)
                        .child(Box::new(Button::styled(
                            ButtonVariant::Destructive,
                            ButtonSize::Sm,
                            "Sí, generar clave",
                            ButtonState::Normal,
                            move || st_yes.generate_new_key(),
                        )))
                        .child(Box::new(Button::styled(
                            ButtonVariant::Secondary,
                            ButtonSize::Sm,
                            "Cancelar",
                            ButtonState::Normal,
                            move || st_no.confirm_new_key.set(false),
                        ))),
                )),
        ));
    }

    let ips = st.local_ips.borrow().clone();
    if ips.is_empty() {
        addr_children.push(widgets::status_text(
            "warn",
            "△ No encontré una IP de red. ¿Estás conectado al WiFi?",
            t,
        ));
    } else {
        for ip in &ips {
            let st_cp = st.clone();
            addr_children.push(widgets::copy_field(
                ip,
                move |txt| st_cp.copy_to_clipboard(&txt, "IP copiada al portapapeles"),
                t,
            ));
        }
    }

    let fp = auth::fingerprint(&s.pair_key);
    let fp_short: String = fp.chars().take(8).collect();
    addr_children.push(Box::new(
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

    let qr_vis = st.qr_visible.get();
    let st_qr = st.clone();
    let btn_qr = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Md,
        if qr_vis {
            "Ocultar QR"
        } else {
            "Mostrar QR para emparejar"
        },
        ButtonState::Normal,
        move || {
            st_qr.show_qr(!qr_vis);
        },
    );
    let st_usb = st.clone();
    let btn_usb = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Md,
        "Activar túnel USB",
        ButtonState::Normal,
        move || {
            st_usb.activate_usb_tunnel();
        },
    );
    addr_children.push(Box::new(
        Flex::row()
            .full_width()
            .min_width(0.0)
            .gap(8.0)
            .child(Box::new(btn_qr))
            .child(Box::new(btn_usb)),
    ));

    let (usb_level, usb_status) = st.usb_status.borrow().clone();
    if !usb_status.is_empty() {
        addr_children.push(widgets::status_text(&usb_level, &usb_status, t));
    }

    if qr_vis {
        let uri = net_common::pairing_uri(
            &net_common::primary_ip(),
            &net_common::hostname(),
            s.port,
            s.cam_port,
            s.speaker_port,
            s.control_port,
            &s.pair_key,
        );
        addr_children.push(widgets::qr_canvas(&uri, 190.0));
    }

    addr_children.push(widgets::note_text(
        "Escaneá el QR una vez desde la app («Escanear QR de la PC») o con la cámara del teléfono. \
         Lleva la clave de emparejamiento: se oculta solo al minuto o cuando el teléfono se conecta. \
         Si alguien lo vio (por ejemplo en el stream), tocá «Clave nueva».",
        t,
    ));
    addr_children.push(widgets::note_text(
        "Las dos tienen que estar en la misma red WiFi. El audio y el video viajan cifrados.",
        t,
    ));

    let panel_address = widgets::panel(
        "Dirección para la app",
        vec![Box::new(btn_new_key), Box::new(btn_refresh)],
        addr_children,
        t,
    );

    // --- Panel Nivel del micrófono ---
    let lvl = st.mic_level.get();
    let mode = st.mic.mode_name();
    let audio_info = if mic_s == "connected" && !mode.is_empty() {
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
    };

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

    let st_mute = st.clone();
    let chk_mute = widgets::labeled_checkbox(
        "Silenciar el micrófono",
        s.muted,
        true,
        move |muted| {
            st_mute.mic.set_muted(muted);
            st_mute.settings.borrow_mut().muted = muted;
            st_mute.sync_overlay();
            st_mute.refresh_tray();
            st_mute.schedule_save();
            st_mute.bump();
        },
        t,
    );

    let panel_level = widgets::panel(
        "Nivel del micrófono",
        vec![],
        vec![
            widgets::form_row("Entrada", widgets::meter_bar(lvl, t), None, t),
            widgets::form_row(
                "Enlace",
                Box::new(RawText::new(&audio_info, t.ink_2, 12.5).width("100%").min_width(0.0)),
                None,
                t,
            ),
            widgets::form_row("Volumen", Box::new(gain_row), None, t),
            chk_mute,
            widgets::note_text("Hablá cerca del celular: las barras tienen que moverse sin llegar al rojo.", t),
        ],
        t,
    );

    // --- Panel Dispositivos y diagnóstico ---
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
    let mut diag_children: Vec<BoxedWidget> = vec![
        Box::new(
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
        ),
    ];

    if s.paired_devices.is_empty() {
        diag_children.push(widgets::note_text(
            "Todavía no hay teléfonos registrados. Se guardan automáticamente al conectar.",
            t,
        ));
    } else {
        for dev in &s.paired_devices {
            let title = if dev.name.is_empty() {
                dev.ip.clone()
            } else {
                format!("{} ({})", dev.name, dev.ip)
            };
            diag_children.push(Box::new(
                Flex::column()
                    .full_width()
                    .min_width(0.0)
                    .gap(2.0)
                    .padding_xy(8.0, 6.0)
                    .background(t.field_ro)
                    .border(t.line, 1.0)
                    .corner_radius(3.0)
                    .child(Box::new(RawText::new(title, t.ink, 12.5).width("100%").min_width(0.0)))
                    .child(Box::new(
                        RawText::new(format!("Última vez · {}", dev.last_seen), t.ink_3, 11.5)
                            .width("100%")
                            .min_width(0.0),
                    )),
            ));
        }

        let st_ask = st.clone();
        diag_children.push(Box::new(Button::styled(
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            "Revocar teléfonos",
            ButtonState::Normal,
            move || st_ask.confirm_revoke.update(|v| *v = !*v),
        )));
        if st.confirm_revoke.get() {
            let st_yes = st.clone();
            let st_no = st.clone();
            diag_children.push(widgets::note_text(
                "Revocar genera una clave nueva: todos los teléfonos tienen que volver a escanear el QR.",
                t,
            ));
            diag_children.push(Box::new(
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
    }

    let panel_diag = widgets::panel(
        "Dispositivos y diagnóstico",
        vec![Box::new(btn_diag)],
        diag_children,
        t,
    );

    widgets::columns(
        vec![panel_receiver, panel_address],
        1.0,
        vec![panel_level, panel_diag],
        1.0,
        content_w,
    )
}

fn build_howto_tab(t: &UpliftoTokens) -> BoxedWidget {
    let step_row = |num: &str, txt: &str| -> BoxedWidget {
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(10.0)
                .align(Align::Start)
                .child(Box::new(
                    RawText::new(num, t.shu_text, 13.0)
                        .bold(true)
                        .width(22.0)
                        .flex_shrink(0.0),
                ))
                .child(Box::new(
                    RawText::new(txt, t.ink, 13.0)
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .min_width(0.0),
                )),
        )
    };

    let pc_panel = widgets::panel(
        "En la PC",
        vec![],
        vec![
            step_row("①", "Para el micrófono, instalá VB-Cable (gratis, una sola vez) y reiniciá la PC. Crea la salida CABLE Input y el micrófono CABLE Output."),
            step_row("②", "Para la cámara como webcam, instalá OBS Studio: trae la «OBS Virtual Camera». Activala en la sección Cámara."),
            step_row("③", "Dejá Mic Relay abierto con el receptor iniciado. Si Windows pregunta por el Firewall, permití redes privadas."),
            step_row("④", "En Discord, juegos, etc. elegí CABLE Output como micrófono y OBS Virtual Camera como cámara. En OBS podés usar el enlace de la sección Cámara."),
        ],
        t,
    );

    let phone_panel = widgets::panel(
        "En el celular",
        vec![],
        vec![
            step_row("①", "Abrí la app Mic Relay y escaneá el QR de la pestaña Receptor."),
            step_row("②", "Tocá Iniciar micrófono y/o Iniciar cámara: cada uno funciona por separado. Aparece una notificación fija mientras transmite."),
            step_row("③", "Para sesiones largas, tocá «Evitar que Android corte la transmisión» y permití la excepción de batería."),
            widgets::note_text("Si se corta el WiFi, la app reconecta sola apenas vuelve la señal. No hay límite de tiempo.", t),
        ],
        t,
    );

    Box::new(
        Flex::column()
            .full_width()
            .gap(14.0)
            .child(pc_panel)
            .child(phone_panel),
    )
}
