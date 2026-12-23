//! Los tres dispositivos de Mic Relay (cámara, micrófono y parlante): en qué estado está cada uno
//! y cómo se inicia o se detiene, combinando el motor de la PC con lo que informa el teléfono.

use std::rc::Rc;

use crate::ui::{phone, UiState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Camera,
    Mic,
    Speaker,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceState {
    /// `ok`, `warn`, `error` o `idle` (ver `UpliftoTokens::state_colors`).
    pub level: &'static str,
    pub label: &'static str,
    /// `true` si el botón tiene que ofrecer «Detener».
    pub running: bool,
}

/// `phase` es `None` cuando el teléfono no está conectado al control.
fn derive(engine: &str, phase: Option<&str>, has_error: bool, held: Option<&'static str>) -> DeviceState {
    let st = |level, label, running| DeviceState { level, label, running };
    if engine == "connected" {
        return match held {
            Some(label) => st("warn", label, true),
            None => st("ok", "En vivo", true),
        };
    }
    if has_error {
        return st("error", "Con error", false);
    }
    match (engine, phase) {
        ("listening", Some("CONNECTING" | "STREAMING")) => st("warn", "Conectando", true),
        ("listening", Some("RETRYING")) => st("error", "Sin conexión", true),
        ("listening", Some(_)) => st("idle", "Detenido", false),
        // La PC escucha desde que se abre: eso no es algo iniciado que haya que detener
        ("listening", None) => st("warn", "Esperando al teléfono", false),
        _ => st("idle", "Detenido", false),
    }
}

impl Device {
    pub fn title(self) -> &'static str {
        match self {
            Device::Camera => "Cámara",
            Device::Mic => "Micrófono",
            Device::Speaker => "Parlante",
        }
    }

    fn channel(self) -> &'static str {
        match self {
            Device::Camera => "cam",
            Device::Mic => "mic",
            Device::Speaker => "spk",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Device::Camera => "camera",
            Device::Mic => "mic",
            Device::Speaker => "speaker",
        }
    }

    pub fn engine_state(self, st: &UiState) -> String {
        match self {
            Device::Camera => st.video.state(),
            Device::Mic => st.mic.state(),
            Device::Speaker => st.speaker.state(),
        }
    }

    pub fn error(self, st: &UiState) -> String {
        let s = st.status.borrow();
        match self {
            Device::Camera => s.cam_error.clone(),
            Device::Mic => s.mic_error.clone(),
            Device::Speaker => s.spk_error.clone(),
        }
    }

    pub fn state(self, st: &UiState) -> DeviceState {
        let held = match self {
            Device::Camera if st.video.is_paused() => Some("En pausa"),
            Device::Camera if st.video.is_frozen() => Some("Congelada"),
            Device::Mic if st.settings.borrow().muted => Some("Silenciado"),
            _ => None,
        };
        let phase = phone::channel_phase(st, self.channel());
        derive(
            &self.engine_state(st),
            phase.as_deref(),
            !self.error(st).is_empty(),
            held,
        )
    }

    /// Abre la recepción en la PC y, si el teléfono está conectado al control, lo hace transmitir.
    pub fn start(self, st: &Rc<UiState>) {
        if self == Device::Camera {
            st.status.borrow_mut().cam_notice.clear();
        }
        let ok = match self {
            Device::Camera => st.start_camera_engine(),
            Device::Mic => st.start_mic_engine(),
            Device::Speaker => {
                st.settings.borrow_mut().speaker_enabled = true;
                st.schedule_save();
                st.start_speaker()
            }
        };
        if ok && phone::is_connected(st) {
            match self {
                Device::Camera => phone::start_camera(st),
                Device::Mic => phone::start_mic(st),
                Device::Speaker => phone::start_speaker(st),
            }
        } else if ok {
            st.show_message("warn", &format!("{}: inicialo desde la app del teléfono", self.title()));
        } else {
            st.show_message("error", &self.error(st));
        }
        st.refresh_tray();
        st.bump();
    }

    /// Con control, frena la transmisión en el teléfono y la PC queda lista para volver a recibir.
    /// Sin control, lo único que se puede hacer es dejar de recibir en la PC (para dejar de escuchar sin
    /// nada en vivo está «Dejar de recibir», en Teléfono).
    pub fn stop(self, st: &Rc<UiState>) {
        if phone::is_connected(st) {
            phone::stop(st, self.command());
        } else {
            match self {
                Device::Camera => st.video.stop(),
                Device::Mic => st.mic.stop(),
                Device::Speaker => {
                    st.settings.borrow_mut().speaker_enabled = false;
                    st.schedule_save();
                    st.speaker.stop();
                }
            }
        }
        st.refresh_tray();
        st.bump();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn en_vivo_manda_sobre_lo_que_diga_el_telefono() {
        for phase in [None, Some("IDLE"), Some("RETRYING")] {
            let s = derive("connected", phase, false, None);
            assert_eq!((s.level, s.running), ("ok", true));
        }
    }

    #[test]
    fn silenciado_o_en_pausa_no_figura_en_vivo() {
        let s = derive("connected", None, false, Some("Silenciado"));
        assert_eq!((s.level, s.label, s.running), ("warn", "Silenciado", true));
        // Sin señal, el silencio no cambia el estado
        assert_eq!(derive("listening", Some("IDLE"), false, Some("Silenciado")).label, "Detenido");
    }

    #[test]
    fn sin_control_se_espera_al_telefono() {
        let s = derive("listening", None, false, None);
        assert_eq!((s.level, s.running), ("warn", false), "no hay nada que detener");
    }

    #[test]
    fn con_control_y_canal_quieto_se_puede_iniciar() {
        let s = derive("listening", Some("IDLE"), false, None);
        assert_eq!((s.level, s.running), ("idle", false));
    }

    #[test]
    fn reintentando_se_puede_detener() {
        let s = derive("listening", Some("RETRYING"), false, None);
        assert_eq!((s.level, s.running), ("error", true));
    }

    #[test]
    fn un_error_del_motor_permite_volver_a_iniciar() {
        let s = derive("stopped", Some("IDLE"), true, None);
        assert_eq!((s.level, s.running), ("error", false));
    }
}
