//! Lo que se revisa varias veces por segundo: plazos, niveles, onda de voz y vista previa.

use std::cell::Cell;
use std::sync::atomic::Ordering;
use std::time::Instant;

use creamui::reactive::Signal;

use super::events::RECORDED;
use super::{page_voice, preview, Stage, UiState};
use crate::background::Status;

/// Si ese plazo venció, lo borra y avisa.
fn expired(deadline: &Cell<Option<Instant>>) -> bool {
    let due = deadline.get().is_some_and(|at| Instant::now() >= at);
    if due {
        deadline.set(None);
    }
    due
}

/// De un pico lineal a la altura del vúmetro: de -60 dB a 0 dB.
fn meter_height(peak: f32) -> f32 {
    if peak > 1e-5 { ((20.0 * peak.log10() + 60.0) / 60.0).clamp(0.0, 1.0) } else { 0.0 }
}

/// Sube de golpe y baja de a poco. Devuelve la altura nueva.
fn move_meter(peak: f32, held: &Cell<f32>, shown: Option<&Signal<f32>>) -> f32 {
    let level = meter_height(peak).max(held.get() - 0.05).max(0.0);
    held.set(level);
    if let Some(shown) = shown.filter(|s| (level - s.peek()).abs() > 0.005) {
        shown.set(level);
    }
    level
}

impl UiState {
    pub(super) fn on_tick(&self) {
        self.check_deadlines();

        // Minimizada a la barra de tareas tampoco se dibuja nada
        let on_main = self.window_visible.get() && !self.is_minimized();
        let on_stage = on_main && self.stage.peek() == Stage::Camera;
        let mic_on = self.mic.state() == "connected";
        let cam_on = self.video.state() == "connected";
        let connected = mic_on || cam_on || self.speaker.state() == "connected";

        let mic_level = move_meter(self.mic.take_level(), &self.raw_mic_level, on_stage.then_some(&self.mic_level));
        let spk_level = move_meter(self.speaker.take_level(), &self.raw_spk_level, on_stage.then_some(&self.spk_level));
        self.move_wave(on_main && self.stage.peek() == Stage::Voice, mic_on);

        // Los kbps se redibujan cada medio segundo, y solo con algo conectado
        let count = self.tick_count.get().wrapping_add(1);
        self.tick_count.set(count);
        if count.is_multiple_of(15) && on_main && connected {
            self.bump();
        }
        self.check_background();
        if cam_on {
            self.remember_fps();
        }
        self.refresh_preview(on_stage);

        let waiting = self.rec_deadline.get().is_some() || self.save_deadline.get().is_some();
        let fast = connected || waiting || mic_level.max(spk_level) > 0.001;
        self.fast_tick.store(fast, Ordering::Relaxed);
    }

    fn check_deadlines(&self) {
        if expired(&self.save_deadline) {
            self.save_now();
        }
        if expired(&self.qr_deadline) {
            self.show_qr(false);
        }
        if expired(&self.rec_deadline) && self.mic.is_recording() {
            self.mic.stop_record();
            self.on_record_done();
        }
        if expired(&self.msg_deadline) {
            self.status_msg.set(String::new());
        }
        // El hilo que reproduce la grabación la marca al terminar
        let played = self.playback_stop.borrow().as_ref().is_some_and(|f| f.load(Ordering::Relaxed));
        if played {
            *self.playback_stop.borrow_mut() = None;
            *self.rec_status.borrow_mut() = ("ok".to_string(), RECORDED.to_string());
            self.bump();
        }
    }

    /// La onda del editor de voz se mide solo mientras está a la vista.
    fn move_wave(&self, visible: bool, mic_on: bool) {
        self.mic.set_scope(visible && mic_on);
        if !visible {
            return;
        }
        let blocks = self.mic.take_scope();
        let changed = {
            let mut wave = self.wave.borrow_mut();
            let changed = if mic_on { !blocks.is_empty() } else { !std::mem::take(&mut *wave).is_empty() };
            blocks.into_iter().for_each(|block| wave.push_front(block));
            wave.truncate(page_voice::WAVE_BLOCKS);
            changed
        };
        if changed {
            self.wave_rev.set(self.wave_rev.peek().wrapping_add(1));
        }
    }

    fn check_background(&self) {
        let now = self.video.background_status();
        if *self.bg_seen.borrow() != now {
            if let Some(Status::Failed(e) | Status::Stopped(e)) = &now {
                self.add_log("error", &format!("Fondo de la cámara: {e}"));
            }
            *self.bg_seen.borrow_mut() = now;
            self.bump();
        }
    }

    /// En automático, la webcam arranca la próxima vez con los fps a los que llegó.
    fn remember_fps(&self) {
        let fps = self.video.out_fps();
        let changed = {
            let s = self.settings.borrow();
            s.cam_out_fps == 0 && s.cam_auto_fps != fps
        };
        if changed {
            self.settings.borrow_mut().cam_auto_fps = fps;
            self.schedule_save();
        }
    }

    fn refresh_preview(&self, on_stage: bool) {
        let (hidden, grid) = {
            let s = self.settings.borrow();
            (s.cam_hide_preview, s.cam_grid)
        };
        let visible = on_stage && !hidden;
        self.video.set_preview_on(visible);
        let id = self.video.frame_id();
        if !visible || id == self.preview_id.get() {
            return;
        }
        self.preview_id.set(id);
        match self.video.latest() {
            Some(frame) => {
                if let Some(image) = preview::image(&frame.rgb, frame.width, frame.height, grid) {
                    *self.cam_preview.borrow_mut() = Some((id, image));
                }
            }
            None => *self.cam_preview.borrow_mut() = None,
        }
        self.cam_frame_id.set(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_vumetro_sube_de_golpe_y_baja_de_a_poco() {
        assert_eq!((meter_height(0.0), meter_height(1.0), meter_height(9.0)), (0.0, 1.0, 1.0));
        assert!((meter_height(0.0316) - 0.5).abs() < 0.01, "-30 dB es la mitad");
        let held = Cell::new(0.0);
        assert_eq!(move_meter(1.0, &held, None), 1.0);
        assert!((move_meter(0.0, &held, None) - 0.95).abs() < 1e-6);
        for _ in 0..30 {
            move_meter(0.0, &held, None);
        }
        assert_eq!(held.get(), 0.0);
    }

    #[test]
    fn un_plazo_vence_una_sola_vez() {
        let deadline = Cell::new(Some(Instant::now()));
        assert!(expired(&deadline));
        assert!(!expired(&deadline));
        deadline.set(Some(Instant::now() + std::time::Duration::from_secs(60)));
        assert!(!expired(&deadline) && deadline.get().is_some());
    }
}
