//! Teléfono: emparejamiento, control desde la PC, recepción y red.

use std::rc::Rc;

use creamui::core::BoxedWidget;

use crate::net_common;
use crate::ui::theme::UpliftoTokens;
use crate::ui::{phone, phone_update, widgets, UiState};

mod network;
mod pairing;

/// QR con la dirección y la clave de esta PC.
pub fn qr(st: &UiState, size: f32) -> BoxedWidget {
    let s = st.settings.borrow();
    let uri = net_common::pairing_uri(
        &net_common::primary_ip(),
        &net_common::hostname(),
        s.port,
        s.cam_port,
        s.speaker_port,
        s.control_port,
        &s.pair_key,
    );
    widgets::qr_canvas(&uri, size)
}

/// Primero lo de todos los días (control y emparejar) y aparte la recepción y la red.
pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, more: bool) -> Vec<BoxedWidget> {
    if more {
        let s = st.settings.borrow().clone();
        network::panels(st, &s, t)
    } else {
        let mut out = vec![pairing::panel(st, t), phone::build_panel(st, t)];
        // Si hay una versión nueva, va primero
        let at = if phone_update::available(st) { 0 } else { out.len() };
        out.insert(at, phone_update::section(st, t));
        out
    }
}
