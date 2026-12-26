//! Qué hace la ventana con cada aviso del micrófono, la cámara, el parlante y el teléfono.

use std::sync::atomic::Ordering;

use serde_json::Value;

use super::{phone, phone_update, ConnStatus, UiState};
use crate::net_common::EngineEvent;

pub(super) const RECORDED: &str = "○ Listo: oí la grabación con y sin efectos.";

impl UiState {
    pub(super) fn handle_engine_event(&self, ev: EngineEvent) {
        match ev {
            EngineEvent::Log { level, text } => self.add_log(&level, &text),
            EngineEvent::MicState { state, detail } => self.on_channel(|s| &mut s.mic_peer, &state, detail),
            EngineEvent::CamState { state, detail } => self.on_channel(|s| &mut s.cam_peer, &state, detail),
            EngineEvent::SpkState { state, detail } => self.on_channel(|s| &mut s.spk_peer, &state, detail),
            EngineEvent::ControlState { state, .. } => {
                if state != "connected" {
                    self.forget_phone();
                }
                self.refresh_tray();
                self.bump();
            }
            EngineEvent::ControlMics(mics) => {
                phone::on_mics(self, &mics);
                self.bump();
            }
            EngineEvent::ControlHello(data) => {
                if let Some(name) = data.get("name").and_then(|v| v.as_str()) {
                    let peer = self.control.peer();
                    if !peer.is_empty() {
                        self.record_paired_device(&peer, name);
                    }
                }
                phone::on_hello(self, data);
                phone_update::on_hello(self);
                self.bump();
            }
            EngineEvent::ControlPhoneState(data) => {
                phone::on_phone_state(self, data);
                self.bump();
            }
            EngineEvent::ControlResult { ok, msg } => {
                let st = if ok { "ok" } else { "error" };
                let prefix = if ok { "○ " } else { "× " };
                *self.ctl_result.borrow_mut() = (st.to_string(), format!("{prefix}{msg}"));
                self.show_message(st, &msg);
                self.bump();
            }
            EngineEvent::UpdateSent { sent, total } => phone_update::on_progress(self, sent, total),
            EngineEvent::UpdateFinished { error: None } => phone_update::on_ready(self),
            EngineEvent::UpdateFinished { error: Some(msg) } => phone_update::on_error(self, &msg),
            EngineEvent::SnapshotSaved(Ok(path)) => {
                self.add_log("ok", &format!("Foto guardada: {}", path.display()));
                self.show_message("ok", "Foto guardada en Imágenes/MicRelay");
            }
            EngineEvent::SnapshotSaved(Err(e)) => self.show_message("warn", &e),
            EngineEvent::CamCodecRejected { reason } => {
                self.show_message("warn", &reason);
                self.status.borrow_mut().cam_notice = reason;
                self.bump();
            }
            EngineEvent::Vcam { running: _, error } => {
                self.status.borrow_mut().vcam_error = error;
                self.bump();
            }
            EngineEvent::RecordDone => self.on_record_done(),
            EngineEvent::ToneDone { error } => {
                self.tone_busy.set(false);
                if !error.is_empty() {
                    self.add_log("error", &format!("Prueba de audio: no se pudo reproducir el tono ({error})"));
                    self.show_message("error", "No se pudo reproducir el tono de prueba. Verificá la salida elegida.");
                }
            }
        }
    }

    /// Se conectó o se fue el teléfono de uno de los tres canales: micrófono, cámara o parlante.
    fn on_channel(&self, peer: fn(&mut ConnStatus) -> &mut String, state: &str, detail: String) {
        let connected = state == "connected";
        if connected {
            self.fast_tick.store(true, Ordering::Relaxed);
            self.record_paired_device(&detail, "");
            self.show_qr(false);
        }
        *peer(&mut self.status.borrow_mut()) = if connected { detail } else { String::new() };
        self.sync_overlay();
        self.refresh_tray();
        self.bump();
    }

    /// Lo que se sabía del teléfono ya no vale: puede volver otro, con otras cámaras.
    fn forget_phone(&self) {
        *self.ctl_caps.borrow_mut() = Value::Null;
        *self.ctl_cfg.borrow_mut() = Value::Null;
        *self.ctl_phone_state.borrow_mut() = Value::Null;
        self.ctl_cameras.borrow_mut().clear();
        self.ctl_camera_id.borrow_mut().clear();
        self.ctl_black_screen.set(false);
        phone_update::on_disconnected(self);
    }

    pub(super) fn on_record_done(&self) {
        self.rec_deadline.set(None);
        let (level, text) = if self.mic.has_recording() { ("ok", RECORDED) } else { ("warn", "No se grabó audio.") };
        *self.rec_status.borrow_mut() = (level.to_string(), text.to_string());
        self.bump();
    }
}
