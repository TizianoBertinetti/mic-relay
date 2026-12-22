//! «App del celular»: qué versión tiene el teléfono, y actualizarla por WiFi o instalarla por USB.

use std::rc::Rc;

use creamui::core::BoxedWidget;
use creamui::widgets::layout::{Flex, Wrap};
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant};
use serde_json::Value;

use crate::phone_app::{self, AdbDevice, BUNDLED};
use crate::ui::theme::UpliftoTokens;
use crate::ui::{phone, widgets, UiState};

/// En qué anda la instalación.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Progress {
    #[default]
    Idle,
    /// Buscando equipos o instalando por USB.
    Busy(String),
    /// Mandando el APK por el control, en porcentaje.
    Sending(u8),
    /// Ya está en el teléfono: falta que la persona confirme.
    Confirm,
    /// Hay que elegir en qué equipo de adb instalar.
    Pick(Vec<AdbDevice>),
    Done(String),
    Failed(String),
}

/// Lo que se puede decir comparando la versión del teléfono con la que trae esta PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Unknown,
    /// Anterior a la 1.1: no informa su versión ni sabe actualizarse por WiFi.
    TooOld,
    Outdated,
    Current,
    /// El teléfono tiene una más nueva que la que trae esta PC.
    Ahead,
}

fn compare(hello: &Value, bundled: u32) -> Status {
    if !hello.is_object() {
        return Status::Unknown;
    }
    match hello.get("version_code").and_then(|v| v.as_u64()) {
        None => Status::TooOld,
        Some(v) if v < u64::from(bundled) => Status::Outdated,
        Some(v) if v == u64::from(bundled) => Status::Current,
        Some(_) => Status::Ahead,
    }
}

fn status(st: &UiState) -> Status {
    BUNDLED.map_or(Status::Unknown, |apk| compare(&st.control.hello(), apk.version_code))
}

/// `true` si conviene avisar en la fila Teléfono aunque esté cerrada.
pub fn available(st: &UiState) -> bool {
    matches!(status(st), Status::TooOld | Status::Outdated)
}

fn set(st: &UiState, progress: Progress) {
    *st.phone_update.borrow_mut() = progress;
    st.bump();
}

pub fn on_progress(st: &UiState, sent: usize, total: usize) {
    let pct = (sent * 100 / total.max(1)).min(100) as u8;
    if *st.phone_update.borrow() != Progress::Sending(pct) {
        set(st, Progress::Sending(pct));
    }
}

pub fn on_ready(st: &UiState) {
    set(st, Progress::Confirm);
    st.show_message("ok", "Confirmá la actualización en el teléfono");
}

pub fn on_error(st: &UiState, msg: &str) {
    st.add_log("warn", &format!("App del celular: {msg}"));
    set(st, Progress::Failed(msg.to_string()));
}

/// El teléfono se conectó: si venía de actualizarse, ya informa la versión nueva.
pub fn on_hello(st: &UiState) {
    let updating = !matches!(
        *st.phone_update.borrow(),
        Progress::Idle | Progress::Failed(_) | Progress::Done(_)
    );
    if updating && status(st) == Status::Current {
        st.add_log("ok", "App del celular actualizada");
        set(st, Progress::Done("La app del celular quedó actualizada.".to_string()));
    }
}

/// Se cortó el control: lo que se estaba mandando ya no llega.
pub fn on_disconnected(st: &UiState) {
    if matches!(*st.phone_update.borrow(), Progress::Sending(_)) {
        set(st, Progress::Failed("Se cortó la conexión con el teléfono.".to_string()));
    }
}

fn send_by_wifi(st: &UiState) {
    let Some(apk) = BUNDLED else { return };
    if st.control.offer_update(apk) {
        set(st, Progress::Sending(0));
    } else {
        set(st, Progress::Failed("No hay un teléfono conectado al control.".to_string()));
    }
}

fn find_devices(st: &Rc<UiState>) {
    let Some(app) = st.app.borrow().clone() else { return };
    set(st, Progress::Busy("Buscando equipos por USB…".to_string()));
    let st_c = st.clone();
    app.spawn_background(phone_app::adb_devices, move |res| match res {
        // Siempre se elige a mano: puede haber una tablet u otro equipo enchufado
        Ok(list) => set(&st_c, Progress::Pick(list)),
        Err(e) => set(&st_c, Progress::Failed(e)),
    });
}

fn install_by_usb(st: &Rc<UiState>, dev: AdbDevice) {
    let (Some(app), Some(apk)) = (st.app.borrow().clone(), BUNDLED) else { return };
    set(
        st,
        Progress::Busy(format!("Instalando en {}… Si el teléfono pregunta, aceptá.", dev.model)),
    );
    let st_c = st.clone();
    app.spawn_background(
        move || phone_app::adb_install(&dev.serial, &apk).map(|()| dev.model),
        move |res| match res {
            Ok(model) => {
                let msg = format!("Mic Relay {} instalado en {model}.", apk.version);
                st_c.add_log("ok", &msg);
                set(&st_c, Progress::Done(msg));
            }
            Err(e) => on_error(&st_c, &e),
        },
    );
}

/// Sección con la versión y los botones; `None` si esta PC se compiló sin la app de Android.
pub fn section(st: &Rc<UiState>, t: &UpliftoTokens) -> Option<BoxedWidget> {
    let apk = BUNDLED?;
    let status = status(st);
    let progress = st.phone_update.borrow().clone();
    let phone_version = st
        .control
        .hello()
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let (level, text) = match status {
        Status::Unknown => ("idle", format!("Esta PC trae la versión {}.", apk.version)),
        Status::TooOld => (
            "warn",
            format!(
                "△ Hay una versión nueva ({}). Esta primera vez se instala por USB; las próximas, por WiFi.",
                apk.version
            ),
        ),
        Status::Outdated => (
            "warn",
            format!("△ El teléfono tiene la {phone_version} y hay una nueva: {}.", apk.version),
        ),
        Status::Current => ("ok", format!("○ Actualizada (versión {phone_version}).")),
        Status::Ahead => (
            "idle",
            format!("El teléfono tiene la {phone_version}, más nueva que la de esta PC ({}).", apk.version),
        ),
    };
    let mut rows = vec![widgets::status_text(level, &text, t)];

    match &progress {
        Progress::Idle => {}
        Progress::Busy(msg) => rows.push(widgets::status_text("idle", msg, t)),
        Progress::Sending(pct) => {
            rows.push(widgets::status_text("idle", &format!("Mandando al teléfono… {pct} %"), t));
        }
        Progress::Confirm => rows.push(widgets::status_text(
            "warn",
            "△ Ya está en el teléfono: tocá «Actualizar» en su pantalla y, al terminar, abrí la app.",
            t,
        )),
        Progress::Pick(_) => rows.push(widgets::status_text("idle", "¿En cuál la instalo?", t)),
        Progress::Done(msg) => rows.push(widgets::status_text("ok", &format!("○ {msg}"), t)),
        Progress::Failed(msg) => rows.push(widgets::status_text("error", &format!("× {msg}"), t)),
    }

    let mut buttons = Flex::row().full_width().min_width(0.0).wrap(Wrap::Wrap).gap(8.0);
    let button = |variant, label: String, on_click: Box<dyn Fn()>| -> BoxedWidget {
        Box::new(Button::styled(variant, ButtonSize::Sm, label, ButtonState::Normal, on_click))
    };
    let busy = matches!(progress, Progress::Busy(_) | Progress::Sending(_));
    if let Progress::Pick(list) = &progress {
        for dev in list {
            let (st_c, dev_c) = (st.clone(), dev.clone());
            buttons = buttons.child(button(
                ButtonVariant::Secondary,
                format!("Instalar en {}", dev.model),
                Box::new(move || install_by_usb(&st_c, dev_c.clone())),
            ));
        }
        let st_c = st.clone();
        buttons = buttons.child(button(
            ButtonVariant::Tertiary,
            "Cancelar".to_string(),
            Box::new(move || set(&st_c, Progress::Idle)),
        ));
    } else if !busy {
        if status == Status::Outdated && phone::is_connected(st) {
            let st_c = st.clone();
            buttons = buttons.child(button(
                ButtonVariant::Primary,
                format!("Actualizar a la {}", apk.version),
                Box::new(move || send_by_wifi(&st_c)),
            ));
        }
        if matches!(status, Status::Unknown | Status::TooOld | Status::Outdated) {
            let st_c = st.clone();
            buttons = buttons.child(button(
                if status == Status::TooOld { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                "Instalar por USB".to_string(),
                Box::new(move || find_devices(&st_c)),
            ));
        }
    }
    rows.push(Box::new(buttons));
    Some(widgets::section("App del celular", vec![], rows, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compara_la_version_del_telefono() {
        assert_eq!(compare(&Value::Null, 3), Status::Unknown);
        assert_eq!(compare(&json!({"name": "x"}), 3), Status::TooOld);
        assert_eq!(compare(&json!({"version_code": 2}), 3), Status::Outdated);
        assert_eq!(compare(&json!({"version_code": 3}), 3), Status::Current);
        assert_eq!(compare(&json!({"version_code": 4}), 3), Status::Ahead);
    }
}
