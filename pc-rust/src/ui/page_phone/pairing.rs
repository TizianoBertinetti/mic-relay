//! Panel de emparejamiento: QR, túnel USB y renovación de clave.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Flex, Wrap};
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant};

use crate::ui::theme::UpliftoTokens;
use crate::ui::tour::{self, Target};
use crate::ui::{widgets, UiState};

use super::qr;

pub(super) fn panel(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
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

    let mut addr_children: Vec<BoxedWidget> = Vec::new();
    if st.confirm_new_key.get() {
        addr_children.push(confirm_new_key_box(st, t));
    }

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
    let st_guide = st.clone();
    let btn_guide = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Ver la visita guiada",
        ButtonState::Normal,
        move || tour::start(&st_guide),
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
            .child(tour::mark(st, Target::QrButton, Box::new(btn_qr)))
            .child(Box::new(btn_usb)),
    ));

    let (usb_level, usb_status) = st.usb_status.borrow().clone();
    if !usb_status.is_empty() {
        addr_children.push(widgets::status_text(&usb_level, &usb_status, t));
    }
    if let Some(row) = usb_pick_row(st) {
        addr_children.push(row);
    }

    if qr_vis {
        addr_children.push(Box::new(
            Flex::row().child(tour::mark(st, Target::Qr, qr(st, 190.0))),
        ));
        addr_children.push(widgets::note_text(
            "Lleva la clave de esta PC: se oculta al minuto o al conectarse. Si alguien lo vio, tocá «Clave nueva».",
            t,
        ));
    }

    widgets::section(
        "Emparejar",
        vec![Box::new(btn_guide), Box::new(btn_new_key)],
        addr_children,
        t,
    )
}

fn confirm_new_key_box(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let st_yes = st.clone();
    let st_no = st.clone();
    Box::new(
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
    )
}

fn usb_pick_row(st: &Rc<UiState>) -> Option<BoxedWidget> {
    let usb_pick = st.usb_pick.borrow().clone();
    if usb_pick.is_empty() {
        return None;
    }
    let mut row = Flex::row()
        .full_width()
        .min_width(0.0)
        .wrap(Wrap::Wrap)
        .gap(8.0);
    for dev in usb_pick {
        let st_dev = st.clone();
        // Con el número de serie: puede haber dos equipos del mismo modelo
        row = row.child(Box::new(Button::styled(
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            format!("{} ({})", dev.model, dev.serial),
            ButtonState::Normal,
            move || st_dev.open_usb_tunnel(dev.clone()),
        )));
    }
    Some(Box::new(row))
}
