//! Interfaz gráfica principal de Mic Relay sobre `sammwyy/creamui` con estética Uplifto.

pub mod device;
mod events;
pub mod page_camera;
pub mod page_pro;
pub mod page_home;
pub mod page_log;
pub mod page_mic;
pub mod page_phone;
pub mod page_settings;
pub mod page_speaker;
pub mod page_voice;
pub mod phone;
pub mod phone_update;
mod preview;
mod start;
pub mod theme;
mod ticks;
pub mod tour;
pub mod widgets;

pub use start::run_gui;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use creamui::core::layout::Style;
use creamui::core::{BoxedWidget, Size, Styled};
use creamui::image::ImageData;
use creamui::reactive::Signal;
use creamui::render::{AppHandle, WindowHandle};
use creamui::widgets::layout::{Align, Flex, Justify};
use creamui::widgets::raw::{RawText, RawView};
use creamui::widgets::{ScrollController, ScrollView, SelectController, TextController};
use serde_json::Value;

use crate::auth;
use crate::background::Status;
use crate::control::ControlServer;
use crate::discovery::Beacon;
use crate::hotkeys::{HotkeyEvent, HotkeyManager};
use crate::mic::{self, MicEngine, OutputDevice};
use crate::net_common::{self, EngineEvent, NetDiagnostic};
use crate::settings::{PairedDevice, Settings};
use crate::phone_app::{self, AdbDevice};
use crate::speaker::{self, SpeakerEngine};
use crate::tray::{AppTray, TrayCmd};
use crate::update_check;
use crate::updater;
use crate::ui::page_home::Row;
use crate::ui::theme::{uplifto_theme, UpliftoTokens};
use crate::video::VideoEngine;
use crate::voice_fx::{self, Voice};

pub const VBCABLE_URL: &str = "https://vb-audio.com/Cable/";
pub const OBS_URL: &str = "https://obsproject.com/download";
pub const MAX_LOG_LINES: usize = 500;

/// Qué ocupa el lugar grande de la pantalla principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Camera,
    Voice,
    Log,
}

pub enum UiMsg {
    Engine(EngineEvent),
    Tray(TrayCmd),
    Hotkey(HotkeyEvent),
    Tick,
}

#[derive(Default)]
pub struct ConnStatus {
    pub mic_peer: String,
    pub cam_peer: String,
    pub spk_peer: String,
    pub mic_error: String,
    pub cam_error: String,
    pub spk_error: String,
    pub vcam_error: String,
    /// Por qué el teléfono manda un códec distinto del elegido.
    pub cam_notice: String,
}

pub struct UiState {
    pub settings: RefCell<Settings>,
    pub mic: Arc<MicEngine>,
    pub video: Arc<VideoEngine>,
    pub speaker: Arc<SpeakerEngine>,
    pub control: Arc<ControlServer>,
    pub beacon: RefCell<Beacon>,
    pub beacon_settings: Arc<std::sync::Mutex<Settings>>,
    pub tray: RefCell<Option<AppTray>>,
    pub hotkeys: RefCell<HotkeyManager>,
    pub window: RefCell<Option<WindowHandle>>,
    pub app: RefCell<Option<AppHandle>>,
    pub start_minimized: bool,
    pub applied_initial_hide: Cell<bool>,

    // Diagnóstico de red y USB
    pub usb_status: RefCell<(String, String)>,
    usb_busy: Cell<bool>,
    /// Hay más de un equipo por USB: falta elegir para cuál es el túnel.
    pub usb_pick: RefCell<Vec<AdbDevice>>,
    pub net_diag: RefCell<NetDiagnostic>,
    pub cam_idle_path_ctrl: TextController,
    pub cam_bg_path_ctrl: TextController,
    /// Para redibujar cuando el recorte del fondo termina de cargar o falla.
    bg_seen: RefCell<Option<Status>>,
    pub ctl_zoom: Cell<f32>,
    pub ctl_torch: Cell<bool>,
    pub ctl_ae_lock: Cell<bool>,
    pub ctl_ev: Cell<i32>,
    pub ctl_wb: RefCell<String>,
    pub ctl_stab: Cell<bool>,
    pub ctl_bitrate_profile: RefCell<String>,
    pub ctl_black_screen: Cell<bool>,
    pub ctl_cameras: RefCell<Vec<Value>>,
    pub ctl_cam_ctrl: SelectController,
    pub ctl_camera_id: RefCell<String>,
    pub ctl_aspect: RefCell<String>,
    pub ctl_focus_mode: RefCell<String>,
    pub ctl_focus_dist: Cell<f32>,
    pub ctl_antibanding: RefCell<String>,
    pub ctl_nr_mode: RefCell<String>,
    pub ctl_iso: Cell<i32>,
    pub ctl_shutter_us: Cell<i64>,
    pub ctl_awb_lock: Cell<bool>,
    pub ctl_wb_k: Cell<i32>,
    pub ctl_wb_tint: Cell<i32>,
    pub ptt_capturing: Cell<bool>,
    pub window_visible: Cell<bool>,
    /// Ventana de Windows, para saber si está minimizada (0 hasta encontrarla).
    pub hwnd: Cell<isize>,

    // Señales reactivas de CreamUI
    /// Paso de la visita guiada, si está en marcha.
    pub tour: Signal<Option<tour::Step>>,
    pub stage: Signal<Stage>,
    pub open_row: Signal<Option<Row>>,
    /// «Más ajustes» de la fila abierta.
    pub more_open: Signal<bool>,
    /// «Pro» de la cámara.
    pub pro_open: Signal<bool>,
    pub cam_tab: Signal<usize>,
    pub theme_mode: Signal<String>,
    pub rev: Signal<u64>,
    pub mic_level: Signal<f32>,
    pub spk_level: Signal<f32>,
    pub cam_frame_id: Signal<u64>,
    pub qr_visible: Signal<bool>,
    pub tour_state: RefCell<tour::TourState>,
    pub tour_view_h: Cell<f32>,
    pub tone_busy: Signal<bool>,
    /// Cambia cada vez que llega un tramo nuevo de onda.
    pub wave_rev: Signal<u32>,
    pub save_preset_open: Signal<bool>,
    pub confirm_new_key: Signal<bool>,
    pub confirm_revoke: Signal<bool>,
    pub confirm_delete_preset: Signal<bool>,
    pub status_msg: Signal<String>,

    // Estado interno no-Send
    pub status: RefCell<ConnStatus>,
    pub phone_update: RefCell<phone_update::Progress>,
    /// Versión publicada en GitHub, si es posterior a esta.
    pub new_version: RefCell<Option<String>>,
    /// Se está bajando la versión nueva.
    pub updating: Cell<bool>,
    pub update_error: RefCell<String>,
    pub local_ips: RefCell<Vec<String>>,
    pub devices: RefCell<Vec<OutputDevice>>,
    pub spk_sources: RefCell<(Vec<String>, String)>,
    pub logs: RefCell<VecDeque<String>>,
    pub cam_preview: RefCell<Option<(u64, ImageData)>>,
    pub preview_id: Cell<u64>,
    pub raw_mic_level: Cell<f32>,
    /// Últimos bloques de audio, del más nuevo al más viejo, para la onda del editor de voz.
    pub wave: RefCell<VecDeque<mic::ScopeBlock>>,
    /// Banda del ecualizador que se está arrastrando.
    pub eq_drag: Rc<Cell<Option<usize>>>,
    pub raw_spk_level: Cell<f32>,
    pub tick_count: Cell<u32>,
    pub rec_status: RefCell<(String, String)>,
    pub playback_stop: RefCell<Option<Arc<AtomicBool>>>,
    pub fast_tick: Arc<AtomicBool>,

    // Voz
    pub custom_voice: RefCell<Voice>,
    pub user_voices: RefCell<Vec<Voice>>,

    // Control remoto
    pub ctl_caps: RefCell<Value>,
    pub ctl_cfg: RefCell<Value>,
    pub ctl_phone_state: RefCell<Value>,
    pub ctl_result: RefCell<(String, String)>,
    pub ctl_lens_front: Cell<bool>,
    pub ctl_codec: RefCell<String>,
    pub ctl_audio_mode: RefCell<String>,
    pub ctl_res_ctrl: SelectController,
    pub ctl_res_heights: RefCell<Vec<u32>>,
    pub ctl_fps_ctrl: SelectController,
    pub ctl_fps_vals: RefCell<Vec<u32>>,
    pub ctl_mic_ctrl: SelectController,
    pub ctl_mic_keys: RefCell<Vec<String>>,

    // Controladores persistentes
    pub page_scroll: ScrollController,
    pub log_scroll: ScrollController,
    pub device_select: SelectController,
    pub spk_select: SelectController,
    pub voice_select: SelectController,
    pub stage_scroll: ScrollController,
    pub voice_save_name: TextController,
    pub latency_ctrl: TextController,
    pub port_mic_ctrl: TextController,
    pub port_cam_ctrl: TextController,
    pub port_spk_ctrl: TextController,
    pub port_ctl_ctrl: TextController,
    pub port_obs_ctrl: TextController,

    // Timers por deadline
    pub save_deadline: Cell<Option<Instant>>,
    pub qr_deadline: Cell<Option<Instant>>,
    pub rec_deadline: Cell<Option<Instant>>,
    pub msg_deadline: Cell<Option<Instant>>,
}

impl UiState {
    pub fn bump(&self) {
        self.rev.update(|v| *v = v.wrapping_add(1));
    }

    pub fn show_stage(&self, stage: Stage) {
        self.preview_id.set(0);
        self.stage.set(stage);
        self.stage_scroll.set(0.0);
        // En ventanas angostas el visor está arriba de las filas
        self.page_scroll.set(0.0);
    }

    pub fn toggle_row(&self, row: Row) {
        let next = (self.open_row.peek() != Some(row)).then_some(row);
        self.open_row.set(next);
        self.more_open.set(false);
        self.pro_open.set(false);
    }

    /// `true` si llega o sale señal por algún canal, aunque el control no esté conectado.
    pub fn any_peer(&self) -> bool {
        let c = self.status.borrow();
        !(c.mic_peer.is_empty() && c.cam_peer.is_empty() && c.spk_peer.is_empty())
    }

    pub fn tokens(&self) -> UpliftoTokens {
        UpliftoTokens::from_mode(&self.theme_mode.peek())
    }

    pub fn set_theme_mode(&self, mode: &str) {
        let mode = if mode == "dark" { "dark" } else { "light" };
        if self.settings.borrow().theme == mode {
            return;
        }
        self.settings.borrow_mut().theme = mode.to_string();
        self.theme_mode.set(mode.to_string());
        let (new_theme, _) = uplifto_theme(mode);
        if let Some(win) = self.window.borrow().as_ref() {
            win.set_theme(new_theme);
        }
        self.schedule_save();
        self.bump();
    }

    pub fn schedule_save(&self) {
        self.save_deadline
            .set(Some(Instant::now() + Duration::from_millis(500)));
    }

    pub fn save_now(&self) {
        self.save_deadline.set(None);
        let s = self.settings.borrow().clone();
        if let Ok(mut bs) = self.beacon_settings.lock() {
            *bs = s.clone();
        }
        if let Err(e) = s.save() {
            self.show_message("error", &format!("No se pudieron guardar los ajustes: {e}"));
        }
    }

    pub fn show_message(&self, level: &str, text: &str) {
        let prefix = match level {
            "ok" => "○ ",
            "error" => "× ",
            "warn" => "△ ",
            _ => "",
        };
        self.status_msg.set(format!("{prefix}{text}"));
        self.msg_deadline
            .set(Some(Instant::now() + Duration::from_secs(4)));
    }

    pub fn add_log(&self, level: &str, text: &str) {
        let mark = match level {
            "ok" => "○",
            "warn" => "△",
            "error" => "×",
            _ => "-",
        };
        let now = local_hms();
        let line = format!("{now}  {mark} {text}");
        {
            let mut logs = self.logs.borrow_mut();
            if logs.len() >= MAX_LOG_LINES {
                logs.pop_front();
            }
            logs.push_back(line);
        }
        self.bump();
    }

    pub fn copy_to_clipboard(&self, text: &str, ok_msg: &str) {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if cb.set_text(text.to_string()).is_ok() {
                self.show_message("ok", ok_msg);
                return;
            }
        }
        self.show_message("error", "No se pudo copiar al portapapeles");
    }

    pub fn open_url(&self, url: &str) {
        let _ = std::process::Command::new(crate::updater::system32("rundll32.exe"))
            .args(["url.dll,FileProtocolHandler", url])
            .spawn();
    }

    pub fn is_running(&self) -> bool {
        self.mic.state() != "stopped"
            || self.video.state() != "stopped"
            || self.speaker.state() != "stopped"
    }

    pub fn toggle_receiver(&self) {
        if self.is_running() {
            self.mic.stop();
            self.video.stop();
            self.speaker.stop();
            // Si el teléfono sigue pidiendo el parlante, al reconectar lo volvía a prender en la PC
            if phone::is_connected(self) {
                phone::stop(self, "speaker");
            }
            self.refresh_tray();
            self.bump();
        } else {
            self.start_receiver();
        }
    }

    pub fn start_receiver(&self) {
        let mic_ok = self.start_mic_engine();
        let cam_ok = self.start_camera_engine();
        if self.settings.borrow().speaker_enabled {
            self.start_speaker();
        }
        if !mic_ok && !cam_ok {
            self.show_message("error", "No se pudo empezar a recibir");
        } else if !mic_ok {
            self.show_message("warn", "El micrófono no se pudo iniciar; la cámara sí");
        }
        self.refresh_tray();
        self.bump();
    }

    /// Abre la recepción del micrófono. Si falla, deja el motivo en `status` y devuelve `false`.
    pub fn start_mic_engine(&self) -> bool {
        let (key, port) = {
            let s = self.settings.borrow();
            (s.device.clone(), s.port)
        };
        let dev = mic::resolve_device(&key, &self.devices.borrow());
        let err = match dev {
            Some(d) => match self.mic.start(port, Some(d)) {
                Ok(_) => String::new(),
                Err(e) => {
                    self.add_log("error", &format!("Micrófono: no se pudo abrir el puerto {port} ({e})"));
                    net_common::port_busy_error("micrófono", port, &e)
                }
            },
            None => {
                let msg = if key.is_empty() {
                    "No encontré CABLE Input (VB-Cable)."
                } else {
                    "La salida de audio elegida no está disponible."
                };
                self.add_log("error", msg);
                msg.to_string()
            }
        };
        let ok = err.is_empty();
        self.status.borrow_mut().mic_error = err;
        ok
    }

    pub fn start_camera_engine(&self) -> bool {
        let port = self.settings.borrow().cam_port;
        let err = match self.video.start(port) {
            Ok(_) => String::new(),
            Err(e) => {
                self.add_log("error", &format!("Cámara: no se pudo abrir el puerto {port} ({e})"));
                net_common::port_busy_error("cámara", port, &e)
            }
        };
        let ok = err.is_empty();
        self.status.borrow_mut().cam_error = err;
        ok
    }

    pub fn start_speaker(&self) -> bool {
        let port = self.settings.borrow().speaker_port;
        let err = match self.speaker.start(port) {
            Ok(_) => String::new(),
            Err(e) => {
                self.add_log("error", &format!("Parlante: no se pudo abrir el puerto {port} ({e})"));
                net_common::port_busy_error("parlante", port, &e)
            }
        };
        let ok = err.is_empty();
        self.status.borrow_mut().spk_error = err;
        ok
    }

    /// Reabre la salida de audio elegida sin cortar la cámara ni el parlante. También saca del
    /// error de «sin salida» al elegir una que funciona.
    pub fn restart_mic(&self) {
        let failed = !self.status.borrow().mic_error.is_empty();
        if self.mic.state() != "stopped" || failed {
            self.mic.stop();
            self.start_mic_engine();
            self.refresh_tray();
            self.bump();
        }
    }

    /// Reabre solo lo que estaba recibiendo (por ejemplo, al cambiar los puertos).
    pub fn restart_if_running(&self) {
        let (mic_on, cam_on, spk_on) = {
            let st = self.status.borrow();
            (
                self.mic.state() != "stopped" || !st.mic_error.is_empty(),
                self.video.state() != "stopped" || !st.cam_error.is_empty(),
                self.speaker.state() != "stopped" || !st.spk_error.is_empty(),
            )
        };
        self.mic.stop();
        self.video.stop();
        self.speaker.stop();
        if mic_on {
            self.start_mic_engine();
        }
        if cam_on {
            self.start_camera_engine();
        }
        if spk_on {
            self.start_speaker();
        }
        self.refresh_tray();
        self.bump();
    }

    pub fn enable_vcam(&self, enabled: bool) {
        self.settings.borrow_mut().vcam_enabled = enabled;
        self.schedule_save();
        self.video.set_vcam(enabled);
        if !enabled {
            self.status.borrow_mut().vcam_error.clear();
        }
        self.bump();
    }

    pub fn refresh_devices(&self) {
        let devs = mic::list_outputs();
        let saved_key = self.settings.borrow().device.clone();
        let mut selected_idx = 0usize;
        if !saved_key.is_empty() {
            if let Some(pos) = devs.iter().position(|d| d.key() == saved_key) {
                selected_idx = pos + 1;
            } else {
                selected_idx = devs.len() + 1;
            }
        }
        *self.devices.borrow_mut() = devs;
        self.device_select.select(selected_idx);
        self.bump();
    }

    pub fn refresh_spk_sources(&self) {
        let (names, default_name) = speaker::list_sources();
        let saved = self.settings.borrow().speaker_source.clone();
        let mut idx = 0usize;
        if !saved.is_empty() {
            if let Some(pos) = names.iter().position(|n| n == &saved) {
                idx = pos + 1;
            }
        }
        *self.spk_sources.borrow_mut() = (names, default_name);
        self.spk_select.select(idx);
        self.bump();
    }

    pub fn refresh_ips(&self) {
        *self.local_ips.borrow_mut() = net_common::local_ips();
        self.bump();
    }

    pub fn show_qr(&self, visible: bool) {
        self.qr_visible.set(visible);
        if visible {
            self.qr_deadline
                .set(Some(Instant::now() + Duration::from_secs(60)));
        } else {
            self.qr_deadline.set(None);
        }
    }

    pub fn generate_new_key(&self) {
        let new_k = auth::new_key();
        auth::set_key(&new_k);
        {
            let mut s = self.settings.borrow_mut();
            s.pair_key = new_k;
            s.paired_devices.clear(); // se vuelven a anotar cuando escaneen el QR nuevo
            s.has_paired = false;
        }
        self.save_now();
        self.mic.drop_sessions();
        self.video.drop_sessions();
        self.speaker.drop_sessions();
        self.control.drop_sessions();
        self.confirm_new_key.set(false);
        self.confirm_revoke.set(false);
        self.add_log("warn", "Clave de emparejamiento nueva: escaneá el QR otra vez en el teléfono");
        self.bump();
    }

    pub fn all_voices(&self) -> Vec<Voice> {
        let mut out = voice_fx::builtin_voices();
        out.push(self.custom_voice.borrow().clone());
        out.extend(self.user_voices.borrow().iter().cloned());
        out
    }

    pub fn active_voice(&self) -> Voice {
        let id = self.settings.borrow().voice_preset.clone();
        let all = self.all_voices();
        all.into_iter()
            .find(|v| v.id == id)
            .unwrap_or_else(|| voice_fx::builtin_voices().into_iter().next().unwrap())
    }

    pub fn apply_voice(&self) {
        let enabled = self.settings.borrow().voice_enabled;
        let voice = self.active_voice();
        self.mic.chain().set_enabled(enabled);
        self.mic.chain().set_voice(voice.clone());
        if let Some(idx) = self.all_voices().iter().position(|v| v.id == voice.id) {
            self.voice_select.select(idx);
        }
        self.bump();
    }

    pub fn refresh_tray(&self) {
        let mic_s = self.mic.state();
        let cam_s = self.video.state();
        let spk_s = self.speaker.state();
        let connected = mic_s == "connected" || cam_s == "connected" || spk_s == "connected";
        let running = mic_s != "stopped" || cam_s != "stopped" || spk_s != "stopped";
        let status_text = if connected {
            "Teléfono conectado"
        } else if running {
            "Esperando al teléfono"
        } else {
            "Detenido"
        };
        if let Some(tray) = self.tray.borrow_mut().as_mut() {
            tray.update(running, connected, status_text);
        }
        self.sync_overlay();
    }

    pub fn sync_overlay(&self) {
        let s = self.settings.borrow();
        let muted = s.muted;
        let mic_live = self.mic.state() == "connected";
        let cam_live = self.video.state() == "connected";
        self.hotkeys
            .borrow()
            .update_status(mic_live, muted, cam_live, s.ptt_enabled);
    }

    pub fn apply_hotkeys_config(&self) {
        let s = self.settings.borrow().clone();
        self.hotkeys.borrow().configure(
            s.hotkey_mute_enabled,
            s.ptt_enabled,
            &s.ptt_key,
            s.overlay_enabled,
        );
        if s.ptt_enabled {
            self.mic.set_muted(true);
            self.settings.borrow_mut().muted = true;
        }
        self.sync_overlay();
    }

    pub fn toggle_mute(&self) {
        let next = !self.settings.borrow().muted;
        self.mic.set_muted(next);
        self.settings.borrow_mut().muted = next;
        self.schedule_save();
        self.show_message(
            if next { "warn" } else { "ok" },
            if next {
                "Micrófono silenciado"
            } else {
                "Micrófono activo"
            },
        );
        self.sync_overlay();
        self.bump();
    }

    pub fn cycle_favorite_preset(&self) {
        let favs = self.settings.borrow().voice_favorites.clone();
        let list: Vec<String> = if favs.is_empty() {
            self.all_voices().into_iter().map(|v| v.id).collect()
        } else {
            favs
        };
        if list.is_empty() {
            return;
        }
        let cur = self.settings.borrow().voice_preset.clone();
        let next_idx = list
            .iter()
            .position(|id| id == &cur)
            .map(|i| (i + 1) % list.len())
            .unwrap_or(0);
        let next_id = list[next_idx].clone();
        self.settings.borrow_mut().voice_preset = next_id.clone();
        self.save_now();
        self.apply_voice();
        let name = self.active_voice().name;
        self.show_message("ok", &format!("Preset de voz: {name}"));
    }

    pub fn record_paired_device(&self, ip: &str, name: &str) {
        let clean_ip = ip.split(':').next().unwrap_or(ip).trim();
        if clean_ip.is_empty() {
            return;
        }
        let now = local_day_and_time();
        {
            let mut s = self.settings.borrow_mut();
            if let Some(dev) = s.paired_devices.iter_mut().find(|d| d.ip == clean_ip) {
                if !name.trim().is_empty() {
                    dev.name = name.trim().to_string();
                }
                dev.last_seen = now;
            } else {
                s.paired_devices.push(PairedDevice {
                    name: if name.trim().is_empty() {
                        "Teléfono".to_string()
                    } else {
                        name.trim().to_string()
                    },
                    ip: clean_ip.to_string(),
                    last_seen: now,
                    allowed: true,
                });
            }
            s.has_paired = true;
        }
        self.schedule_save();
    }

    pub fn forget_phones(&self) {
        let result = self.settings.borrow_mut().forget_phones();
        match result {
            Ok(()) => {
                // Ya quedó guardado todo; falta que el descubrimiento vea los mismos ajustes
                self.save_deadline.set(None);
                if let Ok(mut bs) = self.beacon_settings.lock() {
                    *bs = self.settings.borrow().clone();
                }
                self.add_log("ok", "Se borraron los datos de los teléfonos conocidos");
            }
            Err(e) => {
                self.add_log("error", &format!("No se pudieron borrar del disco los teléfonos: {e}"));
                self.show_message("error", "No se pudo borrar la lista del disco");
            }
        }
        self.bump();
    }

    /// Una consulta a GitHub en segundo plano; si no se puede, no se muestra nada.
    pub fn check_updates(self: &Rc<Self>) {
        let Some(app) = self.app.borrow().clone() else {
            return;
        };
        if !self.settings.borrow().check_updates {
            return;
        }
        let st = self.clone();
        app.spawn_background(update_check::check, move |found| {
            if let Some(version) = found {
                st.add_log("ok", &format!("Hay una versión nueva de Mic Relay: {version}"));
                *st.new_version.borrow_mut() = Some(version);
                st.bump();
            }
        });
    }

    /// Baja la versión nueva, la pone en lugar de esta y reabre. Si algo falla queda todo como estaba.
    pub fn update_and_restart(self: &Rc<Self>, version: String) {
        let Some(app) = self.app.borrow().clone() else { return };
        if self.updating.replace(true) {
            return;
        }
        self.update_error.borrow_mut().clear();
        self.bump();
        let st = self.clone();
        app.spawn_background(
            move || updater::install(&version, updater::exe_path()),
            move |res| {
                st.updating.set(false);
                match res {
                    Ok(()) => {
                        updater::ask_restart();
                        st.quit_app();
                    }
                    Err(e) => {
                        st.add_log("error", &format!("Actualización: {e}"));
                        *st.update_error.borrow_mut() = e;
                        st.bump();
                    }
                }
            },
        );
    }

    /// La versión nueva a mostrar, salvo que se hayan apagado los avisos.
    pub fn update_notice(&self) -> Option<String> {
        self.settings.borrow().check_updates.then(|| self.new_version.borrow().clone()).flatten()
    }

    /// Arma el túnel si hay un solo equipo; con varios, deja la lista en `usb_pick` para elegir.
    pub fn activate_usb_tunnel(self: &Rc<Self>) {
        self.run_usb("Buscando equipos por USB…", phone_app::adb_devices, |st, res| match res {
            Ok(mut list) if list.len() == 1 => st.open_usb_tunnel(list.remove(0)),
            Ok(list) => {
                *st.usb_status.borrow_mut() =
                    ("idle".to_string(), "Hay más de un equipo. ¿Con cuál armo el túnel?".to_string());
                *st.usb_pick.borrow_mut() = list;
            }
            Err(err) => st.usb_failed(&err),
        });
    }

    pub fn open_usb_tunnel(self: &Rc<Self>, dev: AdbDevice) {
        let ports = {
            let s = self.settings.borrow();
            [s.port, s.cam_port, s.speaker_port, s.control_port]
        };
        let serial = dev.serial.clone();
        self.run_usb(
            "Abriendo el túnel USB…",
            move || net_common::setup_adb_usb(&serial, ports),
            move |st, res| match res {
                Ok(()) => {
                    *st.usb_status.borrow_mut() = (
                        "ok".to_string(),
                        format!("○ Túnel USB activo ({}). En el teléfono elegí «USB (127.0.0.1)».", dev.model),
                    );
                    st.add_log("ok", &format!("USB: túnel ADB activo para {} ({})", dev.model, dev.serial));
                    st.show_message("ok", "Túnel USB activado");
                }
                Err(err) => st.usb_failed(&err),
            },
        );
    }

    fn usb_failed(&self, err: &str) {
        *self.usb_status.borrow_mut() = ("warn".to_string(), format!("△ {err}"));
        self.show_message("warn", err);
    }

    /// `adb` puede tardar segundos: corre fuera del hilo de la interfaz, de a una tarea por vez.
    fn run_usb<T: Send + 'static>(
        self: &Rc<Self>,
        busy_text: &str,
        task: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        let Some(app) = self.app.borrow().clone() else {
            return;
        };
        if self.usb_busy.replace(true) {
            return;
        }
        self.usb_pick.borrow_mut().clear();
        *self.usb_status.borrow_mut() = ("idle".to_string(), busy_text.to_string());
        self.bump();
        let st = self.clone();
        app.spawn_background(task, move |result| {
            st.usb_busy.set(false);
            done(&st, result);
            st.bump();
        });
    }

    /// El diagnóstico lanza PowerShell: también va en segundo plano.
    pub fn refresh_net_diag(self: &Rc<Self>) {
        let Some(app) = self.app.borrow().clone() else {
            return;
        };
        let st = self.clone();
        app.spawn_background(net_common::diagnose_network, move |diag| {
            *st.net_diag.borrow_mut() = diag;
            st.bump();
        });
    }

    #[cfg(windows)]
    fn is_minimized(&self) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic};
        let mut hwnd = self.hwnd.get();
        if hwnd == 0 {
            let title: Vec<u16> = "Mic Relay\0".encode_utf16().collect();
            hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) } as isize;
            self.hwnd.set(hwnd);
        }
        hwnd != 0 && unsafe { IsIconic(hwnd as _) } != 0
    }

    #[cfg(not(windows))]
    fn is_minimized(&self) -> bool {
        false
    }

    pub fn show_window(&self) {
        self.window_visible.set(true);
        if let Some(win) = self.window.borrow().as_ref() {
            win.show();
            win.set_minimized(false);
        }
    }

    pub fn quit_app(&self) {
        if self.save_deadline.get().is_some() {
            self.save_now();
        }
        if let Some(stop) = self.playback_stop.borrow_mut().take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.hotkeys.borrow_mut().stop();
        crate::net_common::clear_adb_usb();
        self.mic.stop();
        self.video.stop();
        self.speaker.stop();
        self.control.stop();
        self.beacon.borrow_mut().stop();
        self.video.set_vcam(false);
        let _ = self.video.set_http(false, 5007);
        *self.tray.borrow_mut() = None;
        if let Some(app) = self.app.borrow().as_ref() {
            app.exit();
        }
    }

    pub fn handle_msg(&self, msg: UiMsg) {
        match msg {
            UiMsg::Engine(ev) => self.handle_engine_event(ev),
            UiMsg::Tray(cmd) => match cmd {
                TrayCmd::Show => self.show_window(),
                TrayCmd::Toggle => self.toggle_receiver(),
                TrayCmd::ToggleMute => self.toggle_mute(),
                TrayCmd::NextPreset => self.cycle_favorite_preset(),
                TrayCmd::Quit => self.quit_app(),
            },
            UiMsg::Hotkey(ev) => match ev {
                HotkeyEvent::ToggleMute => self.toggle_mute(),
                HotkeyEvent::NextPreset => self.cycle_favorite_preset(),
                HotkeyEvent::Taken(keys) => {
                    self.add_log("warn", &format!("El atajo {keys} no anda: ya lo usa otro programa"));
                }
                HotkeyEvent::PttState(pressed) => {
                    self.mic.set_muted(!pressed);
                    self.settings.borrow_mut().muted = !pressed;
                    self.sync_overlay();
                    self.refresh_tray();
                    self.bump();
                }
                HotkeyEvent::PttCaptured(opt) => {
                    self.ptt_capturing.set(false);
                    if let Some(key) = opt {
                        self.settings.borrow_mut().ptt_key = key.clone();
                        self.apply_hotkeys_config();
                        self.schedule_save();
                        self.show_message("ok", &format!("Tecla Push-to-Talk asignada: {key}"));
                    } else {
                        self.show_message("idle", "Captura de tecla cancelada");
                    }
                    self.bump();
                }
            },
            UiMsg::Tick => self.on_tick(),
        }
    }
}

fn local_hms() -> String {
    let (_, _, h, m, s) = local_time();
    format!("{h:02}:{m:02}:{s:02}")
}

fn local_day_and_time() -> String {
    let (day, month, h, m, _) = local_time();
    format!("{day:02}/{month:02} {h:02}:{m:02}")
}

/// Día, mes, hora, minuto y segundo.
fn local_time() -> (u16, u16, u16, u16, u16) {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTime {
            year: u16,
            month: u16,
            dow: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            ms: u16,
        }
        extern "system" {
            fn GetLocalTime(lp: *mut SystemTime);
        }
        let mut st = SystemTime {
            year: 0,
            month: 0,
            dow: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            ms: 0,
        };
        unsafe {
            GetLocalTime(&mut st);
        }
        (st.day, st.month, st.hour, st.minute, st.second)
    }
    #[cfg(not(windows))]
    {
        (0, 0, 0, 0, 0)
    }
}

#[cfg(windows)]
// `1 as *const u16` es el ID del recurso (MAKEINTRESOURCE), no un puntero colgante
#[allow(clippy::manual_dangling_ptr)]
fn set_windows_app_icon() {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR,
        WM_SETICON,
    };

    let title: Vec<u16> = OsStr::new("Mic Relay").encode_wide().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(null(), title.as_ptr());
        if !hwnd.is_null() {
            let hmod = GetModuleHandleW(null());
            let small = LoadImageW(hmod, 1 as *const u16, IMAGE_ICON, 16, 16, LR_DEFAULTCOLOR);
            let big = LoadImageW(hmod, 1 as *const u16, IMAGE_ICON, 32, 32, LR_DEFAULTCOLOR);
            if !small.is_null() {
                SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
            }
            if !big.is_null() {
                SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as isize);
            }
        }
    }
}

#[cfg(not(windows))]
fn set_windows_app_icon() {}

const TOP_BAR_H: f32 = 54.0;
const STATUS_BAR_H: f32 = 28.0;
/// Desde este ancho el visor queda fijo a la izquierda y las filas a la derecha.
const TWO_COLUMNS_W: f32 = 860.0;
/// Lo que ocupa la barra de desplazamiento.
const SCROLL_W: f32 = 10.0;

fn build_root(st: &Rc<UiState>, viewport: Size) -> BoxedWidget {
    let _ = st.rev.get();
    let _ = st.theme_mode.get();
    let t = st.tokens();

    let w = viewport.width;
    let pad = if w < 760.0 { 14.0 } else { 18.0 };
    let body_h = (viewport.height - TOP_BAR_H - STATUS_BAR_H - 2.0).max(200.0);
    let mut root = Flex::column()
        .size(viewport.width, viewport.height)
        .background(t.paper)
        .child(build_top_bar(st, &t, w, pad))
        .child(widgets::hrule(&t))
        .child(main_body(st, &t, w, body_h, pad))
        .child(widgets::hrule(&t))
        .child(build_status_bar(st, &t, w, pad));
    for layer in tour::layers(st, &t, viewport) {
        root = root.child(layer);
    }
    Box::new(root)
}

fn scroll(ctrl: &ScrollController, t: &UpliftoTokens, w: f32, h: f32, content: BoxedWidget) -> BoxedWidget {
    Box::new(
        ScrollView::controlled(Style::default(), ctrl.clone())
            .width(w)
            .height(h)
            .flex_shrink(0.0)
            .min_width(0.0)
            .background(t.paper)
            .child(content),
    )
}

/// Visor y filas: al lado si hay lugar, una arriba de la otra si no.
fn main_body(st: &Rc<UiState>, t: &UpliftoTokens, w: f32, h: f32, pad: f32) -> BoxedWidget {
    if w < TWO_COLUMNS_W {
        let inner = w - SCROLL_W;
        let content = Flex::column()
            .width(inner)
            .min_width(0.0)
            .child(Box::new(
                Flex::column()
                    .full_width()
                    .min_width(0.0)
                    .padding(pad)
                    .child(page_home::stage(st, t, inner - pad * 2.0, h * 0.9)),
            ))
            .child(widgets::hrule(t))
            .child(page_home::rows(st, t, pad));
        return scroll(&st.page_scroll, t, w, h, Box::new(content));
    }

    let rows_w = (w * 0.44).clamp(430.0, 600.0);
    let stage_w = w - rows_w - 1.0;
    let stage = Flex::column()
        .width(stage_w - SCROLL_W)
        .min_width(0.0)
        .padding(pad)
        .child(page_home::stage(st, t, stage_w - SCROLL_W - pad * 2.0, h - pad * 2.0));
    let rows = Flex::column()
        .width(rows_w - SCROLL_W)
        .min_width(0.0)
        .child(page_home::rows(st, t, pad));
    Box::new(
        Flex::row()
            .width(w)
            .height(h)
            .shrink(0.0)
            .min_width(0.0)
            .child(scroll(&st.stage_scroll, t, stage_w, h, Box::new(stage)))
            .child(Box::new(
                RawView::new(Style::default()).width(1.0).height(h).background(t.line),
            ))
            .child(scroll(&st.page_scroll, t, rows_w, h, Box::new(rows))),
    )
}

fn build_top_bar(st: &Rc<UiState>, t: &UpliftoTokens, w: f32, pad: f32) -> BoxedWidget {
    let left = Flex::row()
        .grow(1.0)
        .basis(0.0)
        .min_width(0.0)
        .gap(10.0)
        .align(Align::Center)
        .child(widgets::seal_mark(30.0, t))
        .child(Box::new(RawText::new("Mic Relay", t.ink, 18.0).bold(true).flex_shrink(0.0)));
    let mut bar = Flex::row()
        .width(w)
        .min_width(0.0)
        .height(TOP_BAR_H)
        .shrink(0.0)
        .padding_xy(pad, 0.0)
        .gap(12.0)
        .align(Align::Center)
        .justify(Justify::Between)
        .background(t.paper)
        .child(Box::new(left));
    if let Some(button) = update_button(st, t) {
        bar = bar.child(button);
    }
    Box::new(bar.child(phone_summary(st, t)))
}

fn update_button(st: &Rc<UiState>, t: &UpliftoTokens) -> Option<BoxedWidget> {
    let version = st.update_notice()?;
    let st = st.clone();
    Some(widgets::bar_button(
        "↓",
        &format!("Versión {version} disponible"),
        move || {
            st.page_scroll.set(0.0);
            st.open_row.set(Some(Row::System));
        },
        t,
    ))
}

/// Nombre, batería y temperatura que informa el teléfono conectado.
fn phone_summary(st: &UiState, t: &UpliftoTokens) -> BoxedWidget {
    let name = phone::phone_name(st);
    let (mark, dot, label) = if !name.is_empty() {
        ("○", t.ok_dot, name)
    } else if st.any_peer() {
        ("○", t.ok_dot, "Teléfono conectado".to_string())
    } else {
        ("-", t.idle_dot, "Sin teléfono".to_string())
    };
    let mut row = Flex::row()
        .gap(6.0)
        .shrink(0.0)
        .align(Align::Center)
        .child(Box::new(RawText::new(mark, dot, 12.0).bold(true)))
        .child(Box::new(RawText::new(label, t.ink, 13.0)));
    if let Some((txt, warn)) = phone::battery(st) {
        row = row.child(Box::new(RawText::new(
            format!("· {txt}"),
            if warn { t.warn_ink } else { t.ink_2 },
            12.5,
        )));
    }
    Box::new(row)
}

fn build_status_bar(st: &Rc<UiState>, t: &UpliftoTokens, w: f32, pad: f32) -> BoxedWidget {
    let address = match st.local_ips.borrow().first() {
        Some(ip) if st.is_running() => format!("Recibiendo en {ip}"),
        Some(_) => "Esta PC no está recibiendo".to_string(),
        None => "Sin red".to_string(),
    };
    Box::new(
        Flex::row()
            .width(w)
            .min_width(0.0)
            .height(STATUS_BAR_H)
            .shrink(0.0)
            .padding_xy(pad, 0.0)
            .gap(10.0)
            .align(Align::Center)
            .justify(Justify::Between)
            .background(t.sidebar)
            .child(Box::new(
                RawText::new(st.status_msg.get(), t.ink, 12.0)
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .min_width(0.0),
            ))
            .child(Box::new(RawText::new(address, t.ink_3, 11.5).flex_shrink(0.0))),
    )
}
