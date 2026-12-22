//! Guía de primer uso: instalar la app del celular, emparejar el teléfono, ver qué falta en Windows y elegir los dispositivos.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant};

use crate::mic;
use crate::ui::theme::UpliftoTokens;
use crate::ui::{page_phone, phone_update, widgets, UiState, View, OBS_URL, VBCABLE_URL};
use crate::update_check::RELEASES_URL;
use crate::video;

fn text(txt: &str, t: &UpliftoTokens) -> BoxedWidget {
    Box::new(RawText::new(txt, t.ink, 13.0).width("100%").min_width(0.0))
}

/// Fila con nombre, para qué sirve y estado; ofrece instalarlo si falta.
fn requirement(
    name: &str,
    purpose: &str,
    present: bool,
    on_install: impl Fn() + 'static,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let row = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(10.0)
        .align(Align::Center)
        .child(Box::new(
            Flex::column()
                .grow(1.0)
                .basis(0.0)
                .min_width(0.0)
                .gap(1.0)
                .child(Box::new(
                    RawText::new(name, t.ink, 13.0).bold(true).width("100%").min_width(0.0),
                ))
                .child(Box::new(
                    RawText::new(purpose, t.ink_2, 12.0).width("100%").min_width(0.0),
                )),
        ));
    Box::new(if present {
        row.child(widgets::status_badge("Instalado", "ok", t))
    } else {
        row.child(Box::new(Button::styled(
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            "Instalar",
            ButtonState::Normal,
            on_install,
        )))
    })
}

/// Cómo conseguir la app sin compilar: descarga desde el teléfono o instalación por USB.
fn phone_app_steps(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let show = st.app_qr.get();
    let (st_qr, st_open) = (st.clone(), st.clone());
    let mut steps = vec![
        text(
            "Escaneá este código con la cámara del celular, descargá el archivo MicRelay-….apk y abrilo. \
             Android te va a pedir permitir apps de origen desconocido para tu navegador.",
            t,
        ),
        Box::new(
            Flex::row()
                .gap(8.0)
                .child(Box::new(Button::styled(
                    ButtonVariant::Secondary,
                    ButtonSize::Md,
                    if show { "Ocultar QR" } else { "QR de descarga" },
                    ButtonState::Normal,
                    move || {
                        st_qr.show_qr(false);
                        st_qr.app_qr.set(!show);
                        st_qr.bump();
                    },
                )))
                .child(Box::new(Button::styled(
                    ButtonVariant::Tertiary,
                    ButtonSize::Sm,
                    "Abrir la página en la PC",
                    ButtonState::Normal,
                    move || st_open.open_url(RELEASES_URL),
                ))),
        ) as BoxedWidget,
    ];
    if show {
        steps.push(widgets::qr_canvas(RELEASES_URL, 210.0));
    }
    if let Some(usb) = phone_update::section(st, t) {
        steps.push(widgets::note_text(
            "También se puede por cable: activá la depuración USB en el celular. Hace falta adb \
             (Android Platform Tools) en la PC.",
            t,
        ));
        steps.push(usb);
    }
    steps
}

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    let qr_vis = st.qr_visible.get();
    let st_qr = st.clone();
    let mut pair = vec![
        text("Abrí Mic Relay en el celular, tocá «Escanear QR de la PC» y apuntá a este código.", t),
        Box::new(Flex::row().child(Box::new(Button::styled(
            if qr_vis { ButtonVariant::Secondary } else { ButtonVariant::Primary },
            ButtonSize::Md,
            if qr_vis { "Ocultar QR" } else { "Mostrar QR" },
            ButtonState::Normal,
            move || st_qr.show_qr(!qr_vis),
        )))) as BoxedWidget,
    ];
    if qr_vis {
        pair.push(page_phone::qr(st, 210.0));
    }
    pair.push(widgets::note_text(
        "Se oculta solo al minuto. Lleva la clave de esta PC: no lo muestres en un directo.",
        t,
    ));
    pair.push(widgets::note_text(
        "Los dos tienen que estar en la misma red WiFi. Si Windows pregunta por el Firewall, permití las redes privadas.",
        t,
    ));

    let st_ref = st.clone();
    let st_vb = st.clone();
    let st_obs = st.clone();
    let windows = widgets::panel(
        "3. Lo que necesita Windows",
        vec![Box::new(Button::styled(
            ButtonVariant::Tertiary,
            ButtonSize::Sm,
            "Volver a revisar",
            ButtonState::Normal,
            move || st_ref.refresh_devices(),
        ))],
        vec![
            requirement(
                "VB-Cable",
                "Para usar el teléfono como micrófono. Después de instalarlo, reiniciá la PC.",
                mic::find_cable(&st.devices.borrow()).is_some(),
                move || st_vb.open_url(VBCABLE_URL),
                t,
            ),
            requirement(
                "OBS Studio",
                "Para usar el teléfono como webcam. No hace falta abrirlo.",
                video::vcam_available().0,
                move || st_obs.open_url(OBS_URL),
                t,
            ),
        ],
        t,
    );

    let name = |txt: &str| -> BoxedWidget {
        Box::new(RawText::new(txt, t.ink, 13.0).bold(true).flex_shrink(0.0))
    };
    let choose = widgets::panel(
        "4. Elegilos en tus programas",
        vec![],
        vec![
            text("En Discord, Meet o tus juegos:", t),
            widgets::form_row("Micrófono", name("CABLE Output"), None, t),
            widgets::form_row("Cámara", name("OBS Virtual Camera"), None, t),
            widgets::note_text(
                "Para sesiones largas, en el celular tocá «Evitar que Android corte la transmisión». \
                 Si se corta el WiFi, la app reconecta sola.",
                t,
            ),
        ],
        t,
    );

    let st_done = st.clone();
    Box::new(
        Flex::column()
            .full_width()
            .min_width(0.0)
            .gap(14.0)
            .child(widgets::columns(
                vec![
                    widgets::panel("1. Instalá la app en el celular", vec![], phone_app_steps(st, t), t),
                    widgets::panel("2. Emparejá el teléfono", vec![], pair, t),
                ],
                1.0,
                vec![windows, choose],
                1.0,
                content_w,
            ))
            .child(Box::new(Flex::row().child(Box::new(Button::styled(
                ButtonVariant::Secondary,
                ButtonSize::Md,
                "Listo",
                ButtonState::Normal,
                move || st_done.go(View::Main),
            ))))),
    )
}
