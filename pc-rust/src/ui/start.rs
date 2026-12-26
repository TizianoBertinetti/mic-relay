//! Arranque: carga los ajustes, prende los motores y abre la ventana.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use creamui::core::{BoxedWidget, Size};
use creamui::reactive::Signal;
use creamui::render::{AppBuilder, AppHandle, CloseBehavior, WindowHandle, WindowOptions};
use creamui::widgets::{ScrollController, SelectController, TextController};
use serde_json::Value;

use super::page_home::Row;
use super::theme::uplifto_theme;
use super::{build_root, page_camera, phone_update, set_windows_app_icon, tour, ConnStatus, Stage, UiMsg, UiState, MAX_LOG_LINES};
use crate::auth;
use crate::control::ControlServer;
use crate::discovery::{Beacon, BeaconInfo};
use crate::hotkeys::HotkeyManager;
use crate::mic::MicEngine;
use crate::net_common::{self, Emit, NetDiagnostic};
use crate::settings::{self, Settings};
use crate::speaker::SpeakerEngine;
use crate::tray::{self, AppTray, TrayCmd};
use crate::updater;
use crate::video::VideoEngine;

pub fn run_gui(start_minimized: bool) {
    tray::set_app_user_model_id();
    updater::exe_path();
    updater::clean_leftovers();

    let (tx, rx) = mpsc::channel();
    let (tx_tray, rx_tray) = mpsc::channel();
    let Some(_only_one) = tray::acquire_single_instance(tx_tray.clone()) else {
        return;
    };
    let settings = load_settings();
    let events = tx.clone();
    let (engines, background_error) = Engines::new(&settings, Arc::new(move |ev| {
        let _ = events.send(UiMsg::Engine(ev));
    }));
    let fast_tick = Arc::new(AtomicBool::new(false));
    forward_tray(rx_tray, tx.clone());
    spawn_ticks(fast_tick.clone(), tx.clone());
    let hotkeys = HotkeyManager::start(move |ev| {
        let _ = tx.send(UiMsg::Hotkey(ev));
    });
    let tray = AppTray::build(tx_tray).ok();

    let state = Rc::new(UiState::new(&settings, engines, tray, hotkeys, fast_tick, start_minimized));
    prepare(&state, background_error);
    turn_on(&state);
    open_window(state, rx);
}

fn load_settings() -> Settings {
    let mut settings = Settings::load();
    if auth::decode_key(&settings.pair_key).is_none() {
        settings.pair_key = auth::new_key();
        let _ = settings.save();
    }
    auth::set_key(&settings.pair_key);
    settings
}

struct Engines {
    mic: Arc<MicEngine>,
    video: Arc<VideoEngine>,
    speaker: Arc<SpeakerEngine>,
    control: Arc<ControlServer>,
}

impl Engines {
    /// Con los ajustes guardados puestos. Devuelve también por qué no se pudo poner el fondo de la cámara.
    fn new(s: &Settings, emit: Emit) -> (Self, Option<String>) {
        let mic = Arc::new(MicEngine::new(emit.clone()));
        mic.set_gain(s.gain_pct as f32 / 100.0);
        mic.set_muted(s.muted);
        mic.set_latency_ms(s.latency_ms);
        mic.set_adaptive(s.jitter_adaptive);

        let video = Arc::new(VideoEngine::new(emit.clone()));
        video.set_rotation(s.cam_rotation);
        video.set_mirror(s.cam_mirror);
        video.set_ptz(s.cam_zoom_pct, s.cam_pan_x, s.cam_pan_y);
        video.set_look(s.cam_look, s.cam_sharpness);
        video.set_out_height(s.cam_out_height);
        page_camera::apply_out_fps(&video, s);
        let background_error = page_camera::apply_background(&video, s).err();
        if !s.cam_idle_image.is_empty() {
            let _ = video.set_idle_image(&s.cam_idle_image);
        }

        let speaker = Arc::new(SpeakerEngine::new(emit.clone()));
        speaker.set_source(s.speaker_source.clone());
        let control = Arc::new(ControlServer::new(emit));
        (Self { mic, video, speaker, control }, background_error)
    }
}

/// Anuncia la PC en la red con los puertos que estén puestos en ese momento.
fn beacon_for(settings: Arc<Mutex<Settings>>) -> Beacon {
    Beacon::new(Arc::new(move || {
        let s = settings.lock().unwrap();
        BeaconInfo {
            name: net_common::hostname(),
            mic: s.port,
            cam: s.cam_port,
            spk: s.speaker_port,
            ctl: s.control_port,
            id: auth::fingerprint(&s.pair_key),
        }
    }))
}

fn forward_tray(rx: Receiver<TrayCmd>, tx: Sender<UiMsg>) {
    let _ = thread::Builder::new()
        .name("tray-bridge".to_string())
        .spawn(move || rx.into_iter().try_for_each(|cmd| tx.send(UiMsg::Tray(cmd))));
}

fn spawn_ticks(fast: Arc<AtomicBool>, tx: Sender<UiMsg>) {
    let _ = thread::Builder::new().name("ui-tick".to_string()).spawn(move || loop {
        thread::sleep(Duration::from_millis(if fast.load(Ordering::Relaxed) { 33 } else { 200 }));
        if tx.send(UiMsg::Tick).is_err() {
            break;
        }
    });
}

impl UiState {
    fn new(
        settings: &Settings,
        engines: Engines,
        tray: Option<AppTray>,
        hotkeys: HotkeyManager,
        fast_tick: Arc<AtomicBool>,
        start_minimized: bool,
    ) -> Self {
        let beacon_settings = Arc::new(Mutex::new(settings.clone()));
        let beacon = beacon_for(beacon_settings.clone());
        Self {
            settings: RefCell::new(settings.clone()),
            mic: engines.mic,
            video: engines.video,
            speaker: engines.speaker,
            control: engines.control,
            beacon: RefCell::new(beacon),
            beacon_settings,
            tray: RefCell::new(tray),
            hotkeys: RefCell::new(hotkeys),
            window: RefCell::new(None),
            app: RefCell::new(None),
            start_minimized,
            applied_initial_hide: Cell::new(false),
            usb_status: RefCell::new(("idle".to_string(), String::new())),
            usb_busy: Cell::new(false),
            usb_pick: RefCell::new(Vec::new()),
            net_diag: RefCell::new(NetDiagnostic::default()),
            cam_idle_path_ctrl: TextController::new(&settings.cam_idle_image),
            cam_bg_path_ctrl: TextController::new(&settings.cam_bg_image),
            bg_seen: RefCell::new(None),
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
            ctl_shutter_us: Cell::new(0),
            ctl_awb_lock: Cell::new(false),
            ctl_wb_k: Cell::new(5000),
            ctl_wb_tint: Cell::new(0),
            ptt_capturing: Cell::new(false),
            window_visible: Cell::new(!start_minimized),
            hwnd: Cell::new(0),
            tour: Signal::new((!settings.has_paired).then_some(tour::Step::Ask)),
            stage: Signal::new(Stage::Camera),
            open_row: Signal::new(Some(Row::Camera)),
            more_open: Signal::new(false),
            pro_open: Signal::new(false),
            cam_tab: Signal::new(0),
            theme_mode: Signal::new(settings.theme.clone()),
            rev: Signal::new(0),
            mic_level: Signal::new(0.0),
            spk_level: Signal::new(0.0),
            cam_frame_id: Signal::new(0),
            qr_visible: Signal::new(false),
            tour_state: RefCell::new(tour::TourState::default()),
            tour_view_h: Cell::new(680.0),
            tone_busy: Signal::new(false),
            wave_rev: Signal::new(0),
            save_preset_open: Signal::new(false),
            confirm_new_key: Signal::new(false),
            confirm_revoke: Signal::new(false),
            confirm_delete_preset: Signal::new(false),
            status_msg: Signal::new(String::new()),
            status: RefCell::new(ConnStatus::default()),
            phone_update: RefCell::new(phone_update::Progress::default()),
            new_version: RefCell::new(None),
            updating: Cell::new(false),
            update_error: RefCell::new(String::new()),
            local_ips: RefCell::new(net_common::local_ips()),
            devices: RefCell::new(Vec::new()),
            spk_sources: RefCell::new((Vec::new(), String::new())),
            logs: RefCell::new(VecDeque::with_capacity(MAX_LOG_LINES)),
            cam_preview: RefCell::new(None),
            preview_id: Cell::new(0),
            raw_mic_level: Cell::new(0.0),
            wave: RefCell::new(VecDeque::new()),
            eq_drag: Rc::new(Cell::new(None)),
            raw_spk_level: Cell::new(0.0),
            tick_count: Cell::new(0),
            rec_status: RefCell::new((
                "idle".to_string(),
                "Hablá en el teléfono y tocá Grabar.".to_string(),
            )),
            playback_stop: RefCell::new(None),
            fast_tick,
            custom_voice: RefCell::new(settings.voice_custom.clone()),
            user_voices: RefCell::new(settings.voice_user.clone()),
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
            voice_select: SelectController::new(0),
            stage_scroll: ScrollController::new(0.0),
            voice_save_name: TextController::new(""),
            latency_ctrl: TextController::new(settings.latency_ms.to_string()),
            port_mic_ctrl: TextController::new(settings.port.to_string()),
            port_cam_ctrl: TextController::new(settings.cam_port.to_string()),
            port_spk_ctrl: TextController::new(settings.speaker_port.to_string()),
            port_ctl_ctrl: TextController::new(settings.control_port.to_string()),
            port_obs_ctrl: TextController::new(settings.obs_link_port.to_string()),
            save_deadline: Cell::new(None),
            qr_deadline: Cell::new(None),
            rec_deadline: Cell::new(None),
            msg_deadline: Cell::new(None),
        }
    }
}

/// Deja la pantalla lista y avisa lo que no salió bien al cargar.
fn prepare(state: &UiState, background_error: Option<String>) {
    state.refresh_devices();
    state.refresh_spk_sources();
    state.apply_voice();
    state.apply_hotkeys_config();
    if state.settings.borrow().revoked_on_load {
        state.add_log("warn", "Había teléfonos bloqueados: se generó una clave nueva. Volvé a escanear el QR.");
    }
    if !settings::secret_protection_works() {
        state.add_log("warn", "Windows no pudo cifrar la clave de emparejamiento: quedó guardada en claro.");
    }
    // La carpeta del programa lleva la versión: sin esto, Windows seguía abriendo la de antes
    #[cfg(not(debug_assertions))]
    if state.settings.borrow().windows_startup {
        if let Err(e) = settings::set_windows_startup(true) {
            state.add_log("warn", &format!("No se pudo actualizar el inicio con Windows ({e})"));
        }
    }
    if let Some(e) = background_error {
        state.add_log("error", &e);
        state.show_message("error", &e);
    }
}

/// Prende lo que quedó activado la última vez.
fn turn_on(state: &UiState) {
    let s = state.settings.borrow().clone();
    let _ = state.video.set_http(s.obs_link_enabled, s.obs_link_port);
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
}

fn open_window(state: Rc<UiState>, rx: Receiver<UiMsg>) {
    let (theme, close_to_tray) = {
        let s = state.settings.borrow();
        (uplifto_theme(&s.theme).0, s.close_to_tray)
    };
    let options = WindowOptions {
        title: "Mic Relay".to_string(),
        width: 1080,
        height: 680,
        close_behavior: if close_to_tray { CloseBehavior::Hide } else { CloseBehavior::Close },
        theme,
        ..Default::default()
    };
    let mut builder = AppBuilder::new();
    if close_to_tray {
        builder = builder.keep_running();
    }
    let (on_start, on_ready) = (state.clone(), state.clone());
    let rx = RefCell::new(Some(rx));
    builder
        .on_started(move |app| started(&on_start, &app, rx.borrow_mut().take()))
        .window(
            options,
            theme.colors.surface,
            move |win| window_ready(&on_ready, &win),
            move |viewport: Size| -> BoxedWidget { build_root(&state, viewport) },
        )
        .run();
}

fn started(state: &Rc<UiState>, app: &AppHandle, rx: Option<Receiver<UiMsg>>) {
    *state.app.borrow_mut() = Some(app.clone());
    state.refresh_net_diag();
    state.check_updates();
    let Some(rx) = rx else { return };
    let state = state.clone();
    app.spawn_stream(
        move |emit| rx.into_iter().for_each(emit),
        move |msg| {
            let tick = matches!(msg, UiMsg::Tick);
            state.handle_msg(msg);
            if tick {
                tour::tick(&state);
            }
        },
    );
}

fn window_ready(state: &Rc<UiState>, win: &WindowHandle) {
    win.set_min_size(Some((700, 480)));
    set_windows_app_icon();
    *state.window.borrow_mut() = Some(win.clone());
    let on_close = state.clone();
    win.on_close_requested(move || {
        let to_tray = on_close.settings.borrow().close_to_tray && on_close.tray.borrow().is_some();
        if to_tray {
            on_close.window_visible.set(false);
            if let Some(w) = on_close.window.borrow().as_ref() {
                w.hide();
            }
        } else {
            on_close.quit_app();
        }
        !to_tray
    });
    if state.start_minimized && state.tray.borrow().is_some() && !state.applied_initial_hide.replace(true) {
        win.hide();
    }
}
