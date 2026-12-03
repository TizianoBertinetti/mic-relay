//! Interfaz gráfica principal de Mic Relay sobre `sammwyy/creamui` con estética Uplifto.

pub mod page_audio;
pub mod page_camera;
pub mod page_conn;
pub mod page_control;
pub mod page_log;
pub mod page_settings;
pub mod page_speaker;
pub mod page_voice;
pub mod theme;
pub mod widgets;

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use creamui::core::layout::Style;
use creamui::core::{BoxedWidget, Size, Styled};
use creamui::image::ImageData;
use creamui::reactive::Signal;
use creamui::render::{AppBuilder, AppHandle, CloseBehavior, WindowHandle, WindowOptions};
use creamui::widgets::layout::{Align, Flex, Justify};
use creamui::widgets::raw::{RawText, RawView};
use creamui::widgets::{ScrollController, ScrollView, SelectController, TextController};
use serde_json::Value;

use crate::auth;
use crate::control::ControlServer;
use crate::discovery::{Beacon, BeaconInfo};
use crate::hotkeys::{HotkeyEvent, HotkeyManager};
use crate::mic::{self, MicEngine, OutputDevice};
use crate::net_common::{self, EngineEvent, NetDiagnostic};
use crate::settings::{PairedDevice, Settings};
use crate::speaker::{self, SpeakerEngine};
use crate::tray::{self, AppTray, SingleInstanceGuard, TrayCmd};
use crate::ui::theme::{uplifto_theme, UpliftoTokens};
use crate::video::{self, VideoEngine};
use crate::voice_fx::{self, Voice};

pub const VBCABLE_URL: &str = "https://vb-audio.com/Cable/";
pub const OBS_URL: &str = "https://obsproject.com/download";
pub const MAX_LOG_LINES: usize = 500;

pub const SECTIONS: [(&str, &str, &str, &str); 8] = [
    ("link", "00", "Conexión", "Recibí el micrófono y la cámara del celular en la PC."),
    ("audio", "01", "Audio", "Salida de audio, latencia y prueba del cable virtual."),
    ("voice", "02", "Voz", "Efectos del micrófono: ecualizador, reducción de ruido, compresor y preajustes."),
    ("camera", "03", "Cámara", "Vista previa y salidas de la cámara del celular: webcam virtual y OBS."),
    ("speaker", "04", "Parlante", "Usá el teléfono como parlante de la PC: el audio de la PC suena también en el celular."),
    ("control", "05", "Control", "Manejá la cámara, el micrófono y el parlante del teléfono desde la PC."),
    ("log", "06", "Registro", "Lo que va pasando con las conexiones."),
    ("settings", "07", "Ajustes", "Apariencia, puertos e inicio de la aplicación."),
];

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
    pub net_diag: RefCell<NetDiagnostic>,
    pub cam_idle_path_ctrl: TextController,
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
    pub ptt_capturing: Cell<bool>,
    pub window_visible: Cell<bool>,

    // Señales reactivas de CreamUI
    pub active_section: Signal<usize>,
    pub conn_tab: Signal<usize>,
    pub theme_mode: Signal<String>,
    pub rev: Signal<u64>,
    pub mic_level: Signal<f32>,
    pub spk_level: Signal<f32>,
    pub cam_frame_id: Signal<u64>,
    pub qr_visible: Signal<bool>,
    pub tone_busy: Signal<bool>,
    pub voice_filter: Signal<usize>,
    pub save_preset_open: Signal<bool>,
    pub confirm_new_key: Signal<bool>,
    pub confirm_delete_preset: Signal<bool>,
    pub status_msg: Signal<String>,

    // Estado interno no-Send
    pub status: RefCell<ConnStatus>,
    pub local_ips: RefCell<Vec<String>>,
    pub devices: RefCell<Vec<OutputDevice>>,
    pub spk_sources: RefCell<(Vec<String>, String)>,
    pub logs: RefCell<VecDeque<String>>,
    pub cam_preview: RefCell<Option<(u64, ImageData)>>,
    pub preview_id: Cell<u64>,
    pub raw_mic_level: Cell<f32>,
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
    pub voice_search: TextController,
    pub voice_save_name: TextController,
    pub latency_ctrl: TextController,
    pub hp_ctrl: TextController,
    pub port_mic_ctrl: TextController,
    pub port_cam_ctrl: TextController,
    pub port_spk_ctrl: TextController,
    pub port_ctl_ctrl: TextController,
    pub port_obs_ctrl: TextController,
    pub ptt_key_ctrl: SelectController,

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
        let _ = s.save();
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
        let _ = std::process::Command::new("rundll32")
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
            self.refresh_tray();
            self.bump();
        } else {
            self.start_receiver();
        }
    }

    pub fn start_receiver(&self) {
        let s = self.settings.borrow().clone();
        {
            let mut st = self.status.borrow_mut();
            st.mic_error.clear();
            st.cam_error.clear();
            st.spk_error.clear();
        }

        let devices = self.devices.borrow().clone();
        let dev = mic::resolve_device(&s.device, &devices);
        let mut mic_err = String::new();
        let mut cam_err = String::new();

        if let Some(d) = dev {
            if let Err(e) = self.mic.start(s.port, Some(d)) {
                mic_err = net_common::port_busy_error("micrófono", s.port, &e);
                self.add_log("error", &format!("Micrófono: no se pudo abrir el puerto {} ({e})", s.port));
            }
        } else {
            mic_err = if s.device.is_empty() {
                "No encontré CABLE Input (VB-Cable).".to_string()
            } else {
                "La salida de audio elegida no está disponible.".to_string()
            };
            self.add_log("error", &mic_err);
        }

        if let Err(e) = self.video.start(s.cam_port) {
            cam_err = net_common::port_busy_error("cámara", s.cam_port, &e);
            self.add_log("error", &format!("Cámara: no se pudo abrir el puerto {} ({e})", s.cam_port));
        }

        if s.speaker_enabled {
            self.start_speaker();
        }

        {
            let mut st = self.status.borrow_mut();
            st.mic_error = mic_err.clone();
            st.cam_error = cam_err.clone();
        }

        if !mic_err.is_empty() && !cam_err.is_empty() {
            self.show_message("error", "No se pudo iniciar el receptor");
        } else if !mic_err.is_empty() {
            self.show_message("warn", "El micrófono no se pudo iniciar; la cámara sí");
        }
        self.refresh_tray();
        self.bump();
    }

    pub fn start_speaker(&self) {
        let port = self.settings.borrow().speaker_port;
        if let Err(e) = self.speaker.start(port) {
            let msg = net_common::port_busy_error("parlante", port, &e);
            self.status.borrow_mut().spk_error = msg;
            self.add_log("error", &format!("Parlante: no se pudo abrir el puerto {port} ({e})"));
        }
    }

    pub fn restart_if_running(&self) {
        if self.is_running() {
            self.mic.stop();
            self.video.stop();
            self.speaker.stop();
            self.start_receiver();
        }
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
        }
        self.save_now();
        self.mic.drop_sessions();
        self.video.drop_sessions();
        self.speaker.drop_sessions();
        self.control.drop_sessions();
        self.confirm_new_key.set(false);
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
        self.hp_ctrl.set_value(format!("{}", voice.hp.round() as i32));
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
        let muted = self.mic.chain().enabled() && false || s.muted;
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

    pub fn sync_blocked_ips(&self) {
        let blocked: HashSet<String> = self
            .settings
            .borrow()
            .paired_devices
            .iter()
            .filter(|d| !d.allowed && !d.ip.is_empty())
            .map(|d| d.ip.clone())
            .collect();
        net_common::set_blocked_ips(blocked);
    }

    pub fn record_paired_device(&self, ip: &str, name: &str) {
        let clean_ip = ip.split(':').next().unwrap_or(ip).trim();
        if clean_ip.is_empty() {
            return;
        }
        let now = local_hms();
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
        }
        self.schedule_save();
        self.sync_blocked_ips();
    }

    pub fn toggle_device_allowed(&self, ip: &str) {
        {
            let mut s = self.settings.borrow_mut();
            if let Some(dev) = s.paired_devices.iter_mut().find(|d| d.ip == ip) {
                dev.allowed = !dev.allowed;
            }
        }
        self.save_now();
        self.sync_blocked_ips();
        self.mic.drop_sessions();
        self.video.drop_sessions();
        self.speaker.drop_sessions();
        self.control.drop_sessions();
        self.bump();
    }

    /// `adb` puede tardar segundos: corre fuera del hilo de la interfaz.
    pub fn activate_usb_tunnel(self: &Rc<Self>) {
        let Some(app) = self.app.borrow().clone() else {
            return;
        };
        if self.usb_busy.replace(true) {
            return;
        }
        let s = self.settings.borrow().clone();
        *self.usb_status.borrow_mut() = ("idle".to_string(), "Abriendo el túnel USB…".to_string());
        self.bump();
        let st = self.clone();
        app.spawn_background(
            move || net_common::setup_adb_usb(s.port, s.cam_port, s.speaker_port, s.control_port),
            move |result| st.finish_usb_tunnel(result),
        );
    }

    fn finish_usb_tunnel(&self, result: Result<String, String>) {
        self.usb_busy.set(false);
        match result {
            Ok(serial) => {
                *self.usb_status.borrow_mut() = (
                    "ok".to_string(),
                    format!("○ Túnel USB activo ({serial}). En el teléfono elegí «USB (127.0.0.1)»."),
                );
                self.add_log("ok", &format!("USB: túnel ADB activo para {serial}"));
                self.show_message("ok", "Túnel USB activado");
            }
            Err(err) => {
                *self.usb_status.borrow_mut() = ("warn".to_string(), format!("△ {err}"));
                self.show_message("warn", &err);
            }
        }
        self.bump();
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
        self.video.set_http(false, 5007);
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

    fn handle_engine_event(&self, ev: EngineEvent) {
        match ev {
            EngineEvent::Log { level, text } => self.add_log(&level, &text),
            EngineEvent::MicState { state, detail } => {
                self.status.borrow_mut().mic_peer = if state == "connected" {
                    self.fast_tick.store(true, Ordering::Relaxed);
                    self.record_paired_device(&detail, "");
                    detail
                } else {
                    String::new()
                };
                if state == "connected" {
                    self.show_qr(false);
                }
                self.sync_overlay();
                self.refresh_tray();
                self.bump();
            }
            EngineEvent::CamState { state, detail } => {
                self.status.borrow_mut().cam_peer = if state == "connected" {
                    self.fast_tick.store(true, Ordering::Relaxed);
                    self.record_paired_device(&detail, "");
                    detail
                } else {
                    String::new()
                };
                if state == "connected" {
                    self.show_qr(false);
                }
                self.sync_overlay();
                self.refresh_tray();
                self.bump();
            }
            EngineEvent::SpkState { state, detail } => {
                self.status.borrow_mut().spk_peer = if state == "connected" {
                    self.fast_tick.store(true, Ordering::Relaxed);
                    self.record_paired_device(&detail, "");
                    detail
                } else {
                    String::new()
                };
                self.refresh_tray();
                self.bump();
            }
            EngineEvent::ControlState { state, .. } => {
                if state != "connected" {
                    *self.ctl_caps.borrow_mut() = Value::Null;
                    *self.ctl_cfg.borrow_mut() = Value::Null;
                    *self.ctl_phone_state.borrow_mut() = Value::Null;
                    self.ctl_cameras.borrow_mut().clear();
                    self.ctl_camera_id.borrow_mut().clear();
                    self.ctl_black_screen.set(false);
                }
                self.refresh_tray();
                self.bump();
            }
            EngineEvent::ControlHello(data) => {
                if let Some(name) = data.get("name").and_then(|v| v.as_str()) {
                    let peer = self.control.peer();
                    if !peer.is_empty() {
                        self.record_paired_device(&peer, name);
                    }
                }
                page_control::on_hello(self, data);
                self.bump();
            }
            EngineEvent::ControlPhoneState(data) => {
                page_control::on_phone_state(self, data);
                self.bump();
            }
            EngineEvent::ControlResult { ok, msg } => {
                let st = if ok { "ok" } else { "error" };
                let prefix = if ok { "○ " } else { "× " };
                *self.ctl_result.borrow_mut() = (st.to_string(), format!("{prefix}{msg}"));
                self.show_message(st, &msg);
                self.bump();
            }
            EngineEvent::Vcam { running: _, error } => {
                self.status.borrow_mut().vcam_error = error;
                self.bump();
            }
            EngineEvent::RecordDone => {
                self.rec_deadline.set(None);
                let has = self.mic.recording().is_some();
                *self.rec_status.borrow_mut() = if has {
                    ("ok".to_string(), "○ Listo: oí la grabación con y sin efectos.".to_string())
                } else {
                    ("warn".to_string(), "No se grabó audio.".to_string())
                };
                self.bump();
            }
            EngineEvent::ToneDone { error } => {
                self.tone_busy.set(false);
                if !error.is_empty() {
                    self.add_log("error", &format!("Prueba de audio: no se pudo reproducir el tono ({error})"));
                    self.show_message("error", "No se pudo reproducir el tono de prueba. Verificá la salida elegida.");
                }
            }
        }
    }

    fn on_tick(&self) {
        let now = Instant::now();

        if let Some(dl) = self.save_deadline.get() {
            if now >= dl {
                self.save_now();
            }
        }
        if let Some(dl) = self.qr_deadline.get() {
            if now >= dl {
                self.show_qr(false);
            }
        }
        if let Some(dl) = self.rec_deadline.get() {
            if now >= dl {
                self.rec_deadline.set(None);
                if self.mic.is_recording() {
                    self.mic.stop_record();
                    self.handle_engine_event(EngineEvent::RecordDone);
                }
            }
        }
        if let Some(dl) = self.msg_deadline.get() {
            if now >= dl {
                self.msg_deadline.set(None);
                self.status_msg.set(String::new());
            }
        }

        let section = self.active_section.peek();
        let mic_conn = self.mic.state() == "connected";
        let cam_conn = self.video.state() == "connected";
        let spk_conn = self.speaker.state() == "connected";

        // Vúmetro del micrófono
        let mic_pk = self.mic.take_level();
        let db = if mic_pk > 1e-5 { 20.0 * mic_pk.log10() } else { -90.0 };
        let target = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        let next_lvl = target.max(self.raw_mic_level.get() - 0.05).max(0.0);
        self.raw_mic_level.set(next_lvl);
        if section == 0 && (next_lvl - self.mic_level.peek()).abs() > 0.005 {
            self.mic_level.set(next_lvl);
        }

        // Vúmetro del parlante
        let spk_pk = self.speaker.take_level();
        let sdb = if spk_pk > 1e-5 { 20.0 * spk_pk.log10() } else { -90.0 };
        let starget = ((sdb + 60.0) / 60.0).clamp(0.0, 1.0);
        let snext = starget.max(self.raw_spk_level.get() - 0.05).max(0.0);
        self.raw_spk_level.set(snext);
        if section == 4 && (snext - self.spk_level.peek()).abs() > 0.005 {
            self.spk_level.set(snext);
        }

        // Refresco de textos de kbps cada ~500ms (15 ticks) solo con sesión conectada
        let tc = self.tick_count.get().wrapping_add(1);
        self.tick_count.set(tc);
        if tc % 15 == 0 && ((section == 0 && mic_conn) || (section == 4 && spk_conn)) {
            self.bump();
        }

        // Vista previa de cámara (solo si la ventana es visible, estamos en Cámara y no está oculta)
        let (hide_preview, show_grid) = {
            let s = self.settings.borrow();
            (s.cam_hide_preview, s.cam_grid)
        };
        if section == 3 && !hide_preview && self.window_visible.get() {
            let fid = self.video.frame_id();
            if fid != self.preview_id.get() {
                self.preview_id.set(fid);
                if let Some(frame) = self.video.latest() {
                    let w = frame.width as usize;
                    let h = frame.height as usize;
                    let (pw, ph, mut rgba) = if w > 960 && h >= 2 {
                        let pw = w / 2;
                        let ph = h / 2;
                        let mut rgba = Vec::with_capacity(pw * ph * 4);
                        for row in 0..ph {
                            let src_row = &frame.rgb[(row * 2) * w * 3..];
                            for col in 0..pw {
                                let off = col * 6;
                                rgba.extend_from_slice(&[
                                    src_row[off],
                                    src_row[off + 1],
                                    src_row[off + 2],
                                    255,
                                ]);
                            }
                        }
                        (pw as u32, ph as u32, rgba)
                    } else {
                        let mut rgba = Vec::with_capacity(w * h * 4);
                        for px in frame.rgb.chunks_exact(3) {
                            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                        }
                        (frame.width, frame.height, rgba)
                    };
                    if show_grid && pw >= 12 && ph >= 12 {
                        let uw = pw as usize;
                        let uh = ph as usize;
                        for &gx in &[uw / 3, (uw * 2) / 3] {
                            for y in 0..uh {
                                let off = (y * uw + gx) * 4;
                                rgba[off] = rgba[off].saturating_add(70);
                                rgba[off + 1] = rgba[off + 1].saturating_add(70);
                                rgba[off + 2] = rgba[off + 2].saturating_add(70);
                            }
                        }
                        for &gy in &[uh / 3, (uh * 2) / 3] {
                            for x in 0..uw {
                                let off = (gy * uw + x) * 4;
                                rgba[off] = rgba[off].saturating_add(70);
                                rgba[off + 1] = rgba[off + 1].saturating_add(70);
                                rgba[off + 2] = rgba[off + 2].saturating_add(70);
                            }
                        }
                    }
                    if let Ok(img) = ImageData::from_premultiplied_rgba(pw, ph, rgba) {
                        *self.cam_preview.borrow_mut() = Some((fid, img));
                    }
                } else {
                    *self.cam_preview.borrow_mut() = None;
                }
                self.cam_frame_id.set(fid);
            }
        }

        let any_fast = mic_conn
            || cam_conn
            || spk_conn
            || next_lvl > 0.001
            || snext > 0.001
            || self.rec_deadline.get().is_some()
            || self.save_deadline.get().is_some();
        self.fast_tick.store(any_fast, Ordering::Relaxed);
    }
}

fn local_hms() -> String {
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
        format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
    }
    #[cfg(not(windows))]
    {
        "00:00:00".to_string()
    }
}

#[cfg(windows)]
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

pub fn run_gui(start_minimized: bool) {
    tray::set_app_user_model_id();

    let (tx_ui, rx_ui): (Sender<UiMsg>, Receiver<UiMsg>) = mpsc::channel();
    let (tx_tray, rx_tray): (Sender<TrayCmd>, Receiver<TrayCmd>) = mpsc::channel();

    let Some(_instance_guard): Option<SingleInstanceGuard> = tray::acquire_single_instance(tx_tray.clone()) else {
        return;
    };

    let mut initial_settings = Settings::load();
    if auth::decode_key(&initial_settings.pair_key).is_none() {
        initial_settings.pair_key = auth::new_key();
        let _ = initial_settings.save();
    }
    auth::set_key(&initial_settings.pair_key);

    let (initial_theme, _) = uplifto_theme(&initial_settings.theme);
    let close_behavior = if initial_settings.close_to_tray {
        CloseBehavior::Hide
    } else {
        CloseBehavior::Close
    };

    let emit_mic = {
        let tx = tx_ui.clone();
        Arc::new(move |ev: EngineEvent| {
            let _ = tx.send(UiMsg::Engine(ev));
        })
    };
    let mic = Arc::new(MicEngine::new(emit_mic.clone()));
    mic.set_gain(initial_settings.gain_pct as f32 / 100.0);
    mic.set_muted(initial_settings.muted);
    mic.set_latency_ms(initial_settings.latency_ms);
    mic.set_adaptive(initial_settings.jitter_adaptive);

    let video = Arc::new(VideoEngine::new(emit_mic.clone()));
    video.set_rotation(initial_settings.cam_rotation);
    video.set_mirror(initial_settings.cam_mirror);
    video.set_ptz(
        initial_settings.cam_zoom_pct,
        initial_settings.cam_pan_x,
        initial_settings.cam_pan_y,
    );
    video.set_color_adjust(
        initial_settings.cam_brightness,
        initial_settings.cam_contrast,
        initial_settings.cam_saturation,
        initial_settings.cam_temp,
        initial_settings.cam_sharpness,
    );
    video.set_hw_decode(initial_settings.cam_hw_decode);
    video.set_out_height(initial_settings.cam_out_height);
    video.set_out_fps(initial_settings.cam_out_fps);
    if !initial_settings.cam_idle_image.is_empty() {
        let _ = video.set_idle_image(&initial_settings.cam_idle_image);
    }

    let speaker = Arc::new(SpeakerEngine::new(emit_mic.clone()));
    speaker.set_source(initial_settings.speaker_source.clone());

    let control = Arc::new(ControlServer::new(emit_mic));

    let custom_voice = initial_settings.voice_custom.clone();
    let user_voices = initial_settings.voice_user.clone();

    let port_mic_str = initial_settings.port.to_string();
    let port_cam_str = initial_settings.cam_port.to_string();
    let port_spk_str = initial_settings.speaker_port.to_string();
    let port_ctl_str = initial_settings.control_port.to_string();
    let port_obs_str = initial_settings.obs_link_port.to_string();
    let lat_str = initial_settings.latency_ms.to_string();
    let hp_str = custom_voice.hp.round().to_string();
    let theme_mode_str = initial_settings.theme.clone();
    let keep_running_flag = initial_settings.close_to_tray;

    let settings_arc_for_beacon = Arc::new(std::sync::Mutex::new(initial_settings.clone()));
    let beacon_settings_c = settings_arc_for_beacon.clone();
    let beacon = Beacon::new(Arc::new(move || {
        let s = beacon_settings_c.lock().unwrap();
        BeaconInfo {
            name: net_common::hostname(),
            mic: s.port,
            cam: s.cam_port,
            spk: s.speaker_port,
            ctl: s.control_port,
            id: auth::fingerprint(&s.pair_key),
        }
    }));

    // Puente de eventos Tray + Ticker -> UiMsg
    let tx_bridge = tx_ui.clone();
    thread::Builder::new()
        .name("tray-bridge".to_string())
        .spawn(move || {
            while let Ok(cmd) = rx_tray.recv() {
                if tx_bridge.send(UiMsg::Tray(cmd)).is_err() {
                    break;
                }
            }
        })
        .ok();

    let fast_tick = Arc::new(AtomicBool::new(false));
    let fast_tick_c = fast_tick.clone();
    let tx_tick = tx_ui.clone();
    thread::Builder::new()
        .name("ui-tick".to_string())
        .spawn(move || loop {
            let ms = if fast_tick_c.load(Ordering::Relaxed) { 33 } else { 200 };
            thread::sleep(Duration::from_millis(ms));
            if tx_tick.send(UiMsg::Tick).is_err() {
                break;
            }
        })
        .ok();

    let rx_cell = RefCell::new(Some(rx_ui));
    let ui_tray = tray::AppTray::build(tx_tray).ok();
    let tx_hk = tx_ui.clone();
    let hotkeys = HotkeyManager::start(move |ev| {
        let _ = tx_hk.send(UiMsg::Hotkey(ev));
    });
    let cam_idle_path_str = initial_settings.cam_idle_image.clone();
    let net_diag_init = net_common::NetDiagnostic::default();

    let state = Rc::new(UiState {
        settings: RefCell::new(initial_settings.clone()),
        mic,
        video,
        speaker,
        control,
        beacon: RefCell::new(beacon),
        beacon_settings: settings_arc_for_beacon,
        tray: RefCell::new(ui_tray),
        hotkeys: RefCell::new(hotkeys),
        window: RefCell::new(None),
        app: RefCell::new(None),
        start_minimized,
        applied_initial_hide: Cell::new(false),
        usb_status: RefCell::new(("idle".to_string(), String::new())),
        usb_busy: Cell::new(false),
        net_diag: RefCell::new(net_diag_init),
        cam_idle_path_ctrl: TextController::new(&cam_idle_path_str),
        ptt_key_ctrl: SelectController::new(
            crate::hotkeys::PTT_KEYS
                .iter()
                .position(|k| *k == initial_settings.ptt_key)
                .unwrap_or(0),
        ),
        ctl_zoom: Cell::new(0.0),
        ctl_torch: Cell::new(false),
        ctl_ae_lock: Cell::new(false),
        ctl_ev: Cell::new(0),
        ctl_wb: RefCell::new("auto".to_string()),
        ctl_stab: Cell::new(true),
        ctl_bitrate_profile: RefCell::new("balanced".to_string()),
        ctl_black_screen: Cell::new(false),
        ctl_cameras: RefCell::new(Vec::new()),
        ctl_cam_ctrl: SelectController::new(0),
        ctl_camera_id: RefCell::new(String::new()),
        ctl_aspect: RefCell::new("16:9".to_string()),
        ctl_focus_mode: RefCell::new("auto".to_string()),
        ctl_focus_dist: Cell::new(0.0),
        ctl_antibanding: RefCell::new("auto".to_string()),
        ctl_nr_mode: RefCell::new("auto".to_string()),
        ctl_iso: Cell::new(0),
        ptt_capturing: Cell::new(false),
        window_visible: Cell::new(!start_minimized),
        active_section: Signal::new(0),
        conn_tab: Signal::new(0),
        theme_mode: Signal::new(theme_mode_str),
        rev: Signal::new(0),
        mic_level: Signal::new(0.0),
        spk_level: Signal::new(0.0),
        cam_frame_id: Signal::new(0),
        qr_visible: Signal::new(false),
        tone_busy: Signal::new(false),
        voice_filter: Signal::new(0),
        save_preset_open: Signal::new(false),
        confirm_new_key: Signal::new(false),
        confirm_delete_preset: Signal::new(false),
        status_msg: Signal::new(String::new()),
        status: RefCell::new(ConnStatus::default()),
        local_ips: RefCell::new(net_common::local_ips()),
        devices: RefCell::new(Vec::new()),
        spk_sources: RefCell::new((Vec::new(), String::new())),
        logs: RefCell::new(VecDeque::with_capacity(MAX_LOG_LINES)),
        cam_preview: RefCell::new(None),
        preview_id: Cell::new(0),
        raw_mic_level: Cell::new(0.0),
        raw_spk_level: Cell::new(0.0),
        tick_count: Cell::new(0),
        rec_status: RefCell::new((
            "idle".to_string(),
            "Hablá en el teléfono y tocá Grabar.".to_string(),
        )),
        playback_stop: RefCell::new(None),
        fast_tick,
        custom_voice: RefCell::new(custom_voice),
        user_voices: RefCell::new(user_voices),
        ctl_caps: RefCell::new(Value::Null),
        ctl_cfg: RefCell::new(Value::Null),
        ctl_phone_state: RefCell::new(Value::Null),
        ctl_result: RefCell::new(("idle".to_string(), String::new())),
        ctl_lens_front: Cell::new(false),
        ctl_codec: RefCell::new("h264".to_string()),
        ctl_audio_mode: RefCell::new("pcm".to_string()),
        ctl_res_ctrl: SelectController::new(0),
        ctl_res_heights: RefCell::new(Vec::new()),
        ctl_fps_ctrl: SelectController::new(0),
        ctl_fps_vals: RefCell::new(Vec::new()),
        ctl_mic_ctrl: SelectController::new(0),
        ctl_mic_keys: RefCell::new(Vec::new()),
        page_scroll: ScrollController::new(0.0),
        log_scroll: ScrollController::new(0.0),
        device_select: SelectController::new(0),
        spk_select: SelectController::new(0),
        voice_search: TextController::new(""),
        voice_save_name: TextController::new(""),
        latency_ctrl: TextController::new(&lat_str),
        hp_ctrl: TextController::new(&hp_str),
        port_mic_ctrl: TextController::new(&port_mic_str),
        port_cam_ctrl: TextController::new(&port_cam_str),
        port_spk_ctrl: TextController::new(&port_spk_str),
        port_ctl_ctrl: TextController::new(&port_ctl_str),
        port_obs_ctrl: TextController::new(&port_obs_str),
        save_deadline: Cell::new(None),
        qr_deadline: Cell::new(None),
        rec_deadline: Cell::new(None),
        msg_deadline: Cell::new(None),
    });

    state.refresh_devices();
    state.refresh_spk_sources();
    state.apply_voice();
    state.sync_blocked_ips();
    state.apply_hotkeys_config();

    let s = state.settings.borrow().clone();
    state.video.set_http(s.obs_link_enabled, s.obs_link_port);
    if s.vcam_enabled {
        state.video.set_vcam(true);
    }
    if s.discovery_enabled {
        state.beacon.borrow_mut().start();
    }
    if let Err(e) = state.control.start(s.control_port) {
        state.add_log("error", &format!("Control: no se pudo abrir el puerto {} ({e})", s.control_port));
    }
    if s.auto_listen {
        state.start_receiver();
    }

    let state_start = state.clone();
    let state_ready = state.clone();
    let state_build = state;

    let mut builder = AppBuilder::new();
    if keep_running_flag {
        builder = builder.keep_running();
    }

    let options = WindowOptions {
        title: "Mic Relay".to_string(),
        width: 1080,
        height: 680,
        close_behavior,
        theme: initial_theme.clone(),
        ..Default::default()
    };

    builder
        .on_started(move |app| {
            *state_start.app.borrow_mut() = Some(app.clone());
            state_start.refresh_net_diag();

            if let Some(rx) = rx_cell.borrow_mut().take() {
                let st_stream = state_start.clone();
                app.spawn_stream(
                    move |emit| {
                        while let Ok(msg) = rx.recv() {
                            emit(msg);
                        }
                    },
                    move |msg| {
                        st_stream.handle_msg(msg);
                    },
                );
            }
        })
        .window(
            options,
            initial_theme.colors.surface,
            move |win| {
                win.set_min_size(Some((700, 480)));
                set_windows_app_icon();
                *state_ready.window.borrow_mut() = Some(win.clone());
                let st_close = state_ready.clone();
                win.on_close_requested(move || {
                    let close_to_tray = st_close.settings.borrow().close_to_tray
                        && st_close.tray.borrow().is_some();
                    if close_to_tray {
                        st_close.window_visible.set(false);
                        if let Some(w) = st_close.window.borrow().as_ref() {
                            w.hide();
                        }
                        false
                    } else {
                        st_close.quit_app();
                        true
                    }
                });
                if state_ready.start_minimized
                    && state_ready.tray.borrow().is_some()
                    && !state_ready.applied_initial_hide.get()
                {
                    state_ready.applied_initial_hide.set(true);
                    win.hide();
                }
            },
            move |viewport: Size| -> BoxedWidget { build_root(&state_build, viewport) },
        )
        .run();
}

fn build_root(st: &Rc<UiState>, viewport: Size) -> BoxedWidget {
    let _ = st.rev.get();
    let _ = st.theme_mode.get();
    let active_idx = st.active_section.get();
    let t = st.tokens();

    let s = st.settings.borrow().clone();
    let conn = st.status.borrow();

    // Sidebar
    let mut nav_items: Vec<BoxedWidget> = Vec::new();
    for (idx, (_key, num, title, _desc)) in SECTIONS.iter().enumerate() {
        if idx == 7 {
            nav_items.push(widgets::nav_separator(&t));
        }
        let st_c = st.clone();
        nav_items.push(widgets::sidebar_item(
            num,
            title,
            active_idx == idx,
            Rc::new(move || {
                st_c.active_section.set(idx);
                st_c.page_scroll.set(0.0);
            }),
            &t,
        ));
    }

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
    let side_phone = if !phone_name.is_empty() {
        phone_name
    } else if !peers.is_empty() {
        "Teléfono conectado".to_string()
    } else {
        "Sin teléfono".to_string()
    };
    let running = st.is_running();
    let side_addr = if let Some(first) = peers.first() {
        first.clone()
    } else if running {
        format!(
            "Escuchando · puertos {}, {} y {}",
            s.port, s.cam_port, s.speaker_port
        )
    } else {
        String::new()
    };

    let side_batt = {
        let ps = st.ctl_phone_state.borrow();
        ps.get("battery").and_then(|b| {
            let pct = b.get("pct")?.as_i64()?;
            let chg = b.get("charging").and_then(|v| v.as_bool()).unwrap_or(false);
            let temp = b.get("temp_c").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let icon = if chg { "⚡" } else { "🔋" };
            let txt = if temp > 1.0 {
                format!("{icon} {pct}% · {temp:.1} °C")
            } else {
                format!("{icon} {pct}%")
            };
            let warn = pct <= 15 || temp >= 43.0;
            Some((txt, warn))
        })
    };

    drop(conn);

    let sidebar_w = if viewport.width < 860.0 { 188.0 } else { 224.0 };
    let main_w = (viewport.width - sidebar_w - 1.0).max(280.0);
    let page_pad = if main_w < 640.0 { 14.0 } else { 24.0 };
    let scroll_inner_w = (main_w - 10.0).max(260.0);
    let content_w = (scroll_inner_w - page_pad * 2.0).max(220.0);
    let compact_h = viewport.height < 640.0;
    let side_pad_y = if compact_h { 10.0 } else { 18.0 };
    let side_gap_h = if compact_h { 10.0 } else { 22.0 };
    let side_pad_x = if sidebar_w < 200.0 { 12.0 } else { 18.0 };

    let sidebar = Flex::column()
        .width(sidebar_w)
        .full_height()
        .shrink(0.0)
        .background(t.sidebar)
        .padding_xy(0.0, side_pad_y)
        .child(Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .padding_xy(side_pad_x, 0.0)
                .gap(10.0)
                .align(Align::Center)
                .child(widgets::seal_mark(36.0, &t))
                .child(Box::new(
                    Flex::column()
                        .grow(1.0)
                        .basis(0.0)
                        .min_width(0.0)
                        .gap(1.0)
                        .child(Box::new(
                            RawText::new("Mic Relay", t.ink, 15.0)
                                .bold(true)
                                .width("100%")
                                .min_width(0.0),
                        ))
                        .child(Box::new(
                            RawText::new("Micrófono y cámara", t.ink_3, 11.5)
                                .width("100%")
                                .min_width(0.0),
                        )),
                )),
        ))
        .child(Box::new(RawView::new(Style::default()).height(side_gap_h)))
        .child(Box::new(
            Flex::column()
                .full_width()
                .min_width(0.0)
                .grow(1.0)
                .with_children(nav_items),
        ))
        .child(widgets::nav_separator(&t))
        .child(Box::new(
            Flex::column()
                .full_width()
                .min_width(0.0)
                .padding_xy(side_pad_x, 6.0)
                .gap(2.0)
                .child(Box::new(
                    RawText::new(&side_phone, t.ink, 12.5)
                        .bold(true)
                        .width("100%")
                        .min_width(0.0),
                ))
                .child(Box::new(
                    RawText::new(&side_addr, t.ink_3, 11.0)
                        .width("100%")
                        .min_width(0.0),
                ))
                .with_children(if let Some((btxt, bwarn)) = side_batt {
                    vec![Box::new(
                        RawText::new(btxt, if bwarn { t.warn_ink } else { t.ok_ink }, 11.0)
                            .bold(bwarn)
                            .width("100%")
                            .min_width(0.0),
                    ) as BoxedWidget]
                } else {
                    vec![]
                }),
        ))
        .child(Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .padding_xy(side_pad_x, 4.0)
                .child(widgets::theme_switcher(
                    t.is_dark,
                    {
                        let st_th = st.clone();
                        move |mode| st_th.set_theme_mode(mode)
                    },
                    &t,
                )),
        ));

    // Encabezado de página
    let (_key, num, title, desc) = SECTIONS[active_idx];
    let mut header = Flex::row()
        .width(main_w)
        .min_width(0.0)
        .padding_xy(page_pad, if compact_h { 12.0 } else { 18.0 })
        .gap(12.0)
        .align(Align::Center)
        .justify(Justify::Between)
        .background(t.paper)
        .child(Box::new(
            Flex::column()
                .gap(2.0)
                .grow(1.0)
                .basis(0.0)
                .min_width(0.0)
                .child(Box::new(
                    Flex::row()
                        .full_width()
                        .min_width(0.0)
                        .gap(8.0)
                        .align(Align::Center)
                        .child(Box::new(
                            RawText::new(num, t.shu_text, 12.5)
                                .font_family("Consolas")
                                .bold(true)
                                .flex_shrink(0.0),
                        ))
                        .child(Box::new(
                            RawText::new(title, t.ink, 20.0)
                                .bold(true)
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_width(0.0),
                        )),
                ))
                .child(Box::new(
                    RawText::new(desc, t.ink_2, 12.5)
                        .width("100%")
                        .min_width(0.0),
                )),
        ));

    if active_idx == 0 {
        let mic_s = st.mic.state();
        let cam_s = st.video.state();
        let spk_s = st.speaker.state();
        let (badge_st, badge_txt) = if mic_s == "connected" || cam_s == "connected" || spk_s == "connected" {
            ("ok", "Teléfono conectado")
        } else if mic_s == "listening" || cam_s == "listening" || spk_s == "listening" {
            ("warn", "Esperando al teléfono")
        } else {
            ("idle", "Detenido")
        };
        header = header.child(widgets::status_badge(badge_txt, badge_st, &t));
    }

    // Contenido de la página activa
    let page_content: BoxedWidget = match active_idx {
        0 => page_conn::build(st, &t, content_w),
        1 => page_audio::build(st, &t, content_w),
        2 => page_voice::build(st, &t, content_w),
        3 => page_camera::build(st, &t, content_w),
        4 => page_speaker::build(st, &t, content_w),
        5 => page_control::build(st, &t, content_w),
        6 => page_log::build(st, &t, (main_w - page_pad * 2.0).max(220.0)),
        _ => page_settings::build(st, &t, content_w),
    };

    let main_body: BoxedWidget = if active_idx == 6 {
        Box::new(
            Flex::column()
                .width(main_w)
                .min_width(0.0)
                .grow(1.0)
                .padding_xy(page_pad, 14.0)
                .child(page_content),
        )
    } else {
        Box::new(
            ScrollView::controlled(Style::default(), st.page_scroll.clone())
                .flex_grow(1.0)
                .width(main_w)
                .min_width(0.0)
                .background(t.paper)
                .child(Box::new(
                    Flex::column()
                        .width(scroll_inner_w)
                        .min_width(0.0)
                        .padding(page_pad)
                        .gap(14.0)
                        .child(page_content),
                )),
        )
    };

    // Barra de estado inferior
    let status_bar = build_status_bar(st, &t, main_w);

    let main_col = Flex::column()
        .width(main_w)
        .full_height()
        .min_width(0.0)
        .background(t.paper)
        .child(Box::new(header))
        .child(widgets::hrule(&t))
        .child(main_body)
        .child(widgets::hrule(&t))
        .child(status_bar);

    Box::new(
        Flex::row()
            .size(viewport.width, viewport.height)
            .background(t.paper)
            .child(Box::new(sidebar))
            .child(Box::new(
                RawView::new(Style::default())
                    .width(1.0)
                    .height("100%")
                    .background(t.line),
            ))
            .child(Box::new(main_col)),
    )
}

fn build_status_bar(st: &Rc<UiState>, t: &UpliftoTokens, main_w: f32) -> BoxedWidget {
    let mic_s = st.mic.state();
    let cam_s = st.video.state();
    let spk_s = st.speaker.state();
    let (rec_st, rec_lbl) = if mic_s == "connected" || cam_s == "connected" || spk_s == "connected" {
        ("ok", "conectado")
    } else if mic_s == "listening" || cam_s == "listening" || spk_s == "listening" {
        ("warn", "escuchando")
    } else {
        ("idle", "detenido")
    };

    let has_cable = mic::find_cable(&st.devices.borrow()).is_some();
    let (cable_st, cable_lbl) = if has_cable {
        ("ok", "detectado")
    } else {
        ("warn", "no detectado")
    };

    let (vcam_avail, _) = video::vcam_available();
    let vcam_err = &st.status.borrow().vcam_error;
    let (vcam_st, vcam_lbl) = if st.video.vcam_running() {
        ("ok", "activa")
    } else if !vcam_err.is_empty() {
        ("error", "error")
    } else if vcam_avail {
        ("idle", "desactivada")
    } else {
        ("warn", "no disponible")
    };

    let msg = st.status_msg.get();

    let status_item = |prefix: &str, lbl: &str, state: &str| -> BoxedWidget {
        let (_, _, dot, mark) = t.state_colors(state);
        Box::new(
            Flex::row()
                .gap(5.0)
                .align(Align::Center)
                .child(Box::new(RawText::new(mark, dot, 11.0).bold(true)))
                .child(Box::new(
                    RawText::new(format!("{prefix}: {lbl}"), t.ink_2, 11.5),
                )),
        )
    };

    let compact_bar = main_w < 680.0;
    Box::new(
        Flex::row()
            .width(main_w)
            .min_width(0.0)
            .height(28.0)
            .shrink(0.0)
            .padding_xy(if compact_bar { 10.0 } else { 16.0 }, 0.0)
            .gap(10.0)
            .align(Align::Center)
            .justify(Justify::Between)
            .background(t.sidebar)
            .child(Box::new(
                Flex::row()
                    .gap(if compact_bar { 10.0 } else { 18.0 })
                    .shrink(0.0)
                    .align(Align::Center)
                    .child(status_item("Receptor", rec_lbl, rec_st))
                    .child(status_item("Cable virtual", cable_lbl, cable_st))
                    .child(status_item("Cámara virtual", vcam_lbl, vcam_st)),
            ))
            .child(Box::new(
                RawText::new(&msg, t.ink_2, 11.5)
                    .flex_shrink(1.0)
                    .min_width(0.0),
            )),
    )
}
