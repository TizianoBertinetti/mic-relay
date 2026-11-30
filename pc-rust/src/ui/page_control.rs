//! Página `05 Control`: maneja la cámara, el micrófono y el parlante del teléfono desde la PC.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::RawText;
use creamui::widgets::{
    Button, ButtonSize, ButtonState, ButtonVariant, SegmentedControl, Select, Slider,
};
use serde_json::{json, Value};

use crate::ui::theme::UpliftoTokens;
use crate::ui::widgets;
use crate::ui::UiState;

const MAX_JPEG_HEIGHT: u32 = 1440;

fn phase_light(phase: &str) -> &'static str {
    match phase {
        "CONNECTING" => "warn",
        "STREAMING" => "ok",
        "RETRYING" => "error",
        _ => "idle",
    }
}

fn phase_text(phase: &str) -> &str {
    match phase {
        "IDLE" => "Detenido",
        "CONNECTING" => "Conectando",
        "STREAMING" => "Transmitiendo",
        "RETRYING" => "Sin conexión",
        other => other,
    }
}

fn active_camera_caps(st: &UiState) -> Value {
    let cams = st.ctl_cameras.borrow();
    if !cams.is_empty() {
        let wanted = st.ctl_camera_id.borrow().clone();
        if !wanted.is_empty() {
            if let Some(c) = cams
                .iter()
                .find(|c| c.get("id").and_then(|v| v.as_str()) == Some(wanted.as_str()))
            {
                return c.clone();
            }
        }
        let idx = st.ctl_cam_ctrl.peek_selected();
        if let Some(c) = cams.get(idx).or_else(|| cams.first()) {
            return c.clone();
        }
    }
    let lens_key = if st.ctl_lens_front.get() { "front" } else { "back" };
    st.ctl_caps
        .borrow()
        .get(lens_key)
        .cloned()
        .unwrap_or(Value::Null)
}

pub fn on_hello(st: &UiState, data: Value) {
    let caps = data.get("caps").cloned().unwrap_or(Value::Null);
    *st.ctl_caps.borrow_mut() = caps;

    let cams = data
        .get("cameras")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if let Some(first) = cams.first() {
        let cur_id = st.ctl_camera_id.borrow().clone();
        let idx = if !cur_id.is_empty() {
            cams.iter()
                .position(|c| c.get("id").and_then(|v| v.as_str()) == Some(cur_id.as_str()))
                .unwrap_or(0)
        } else {
            0
        };
        if let Some(sel) = cams.get(idx).or(Some(first)) {
            if let Some(id) = sel.get("id").and_then(|v| v.as_str()) {
                *st.ctl_camera_id.borrow_mut() = id.to_string();
            }
            if let Some(f) = sel.get("front").and_then(|v| v.as_bool()) {
                st.ctl_lens_front.set(f);
            }
        }
        st.ctl_cam_ctrl.select(idx);
    }
    *st.ctl_cameras.borrow_mut() = cams;

    let mut keys = vec![String::new()];
    if let Some(mics) = data.get("mics").and_then(|v| v.as_array()) {
        for m in mics {
            keys.push(
                m.get("key")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            );
        }
    }
    *st.ctl_mic_keys.borrow_mut() = keys;
    st.ctl_mic_ctrl.select(0);
    fill_sizes(st, None, None);
}

pub fn on_phone_state(st: &UiState, data: Value) {
    let cfg = data.get("cfg").cloned().unwrap_or(Value::Null);
    *st.ctl_phone_state.borrow_mut() = data;

    if cfg != *st.ctl_cfg.borrow() && cfg.is_object() {
        *st.ctl_cfg.borrow_mut() = cfg.clone();
        let front = cfg.get("front").and_then(|v| v.as_bool()).unwrap_or(false);
        st.ctl_lens_front.set(front);
        if let Some(cid) = cfg.get("camera_id").and_then(|v| v.as_str()) {
            if !cid.is_empty() {
                *st.ctl_camera_id.borrow_mut() = cid.to_string();
                let cams = st.ctl_cameras.borrow();
                if let Some(pos) = cams
                    .iter()
                    .position(|c| c.get("id").and_then(|v| v.as_str()) == Some(cid))
                {
                    st.ctl_cam_ctrl.select(pos);
                }
            }
        }

        if let Some(asp) = cfg.get("aspect").and_then(|v| v.as_str()) {
            *st.ctl_aspect.borrow_mut() = if asp == "4:3" { "4:3" } else { "16:9" }.to_string();
        }
        let codec = cfg
            .get("codec")
            .and_then(|v| v.as_str())
            .unwrap_or("h264")
            .to_string();
        *st.ctl_codec.borrow_mut() = codec;

        let mode = cfg
            .get("audio_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("pcm")
            .to_string();
        *st.ctl_audio_mode.borrow_mut() = mode;

        let sel_h = cfg
            .get("height")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);
        let sel_f = cfg.get("fps").and_then(|v| v.as_u64()).map(|v| v as u32);
        fill_sizes(st, sel_h, sel_f);

        let mic_key = cfg
            .get("mic_key")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let idx = st
            .ctl_mic_keys
            .borrow()
            .iter()
            .position(|k| k == mic_key)
            .unwrap_or(0);
        st.ctl_mic_ctrl.select(idx);

        if let Some(z) = cfg.get("zoom").and_then(|v| v.as_f64()) {
            st.ctl_zoom.set((z as f32).clamp(0.0, 1.0));
        }
        if let Some(t) = cfg.get("torch").and_then(|v| v.as_bool()) {
            st.ctl_torch.set(t);
        }
        if let Some(ae) = cfg.get("ae_lock").and_then(|v| v.as_bool()) {
            st.ctl_ae_lock.set(ae);
        }
        if let Some(ev) = cfg.get("ev").and_then(|v| v.as_i64()) {
            st.ctl_ev.set(ev as i32);
        }
        if let Some(wb) = cfg.get("wb").and_then(|v| v.as_str()) {
            *st.ctl_wb.borrow_mut() = wb.to_string();
        }
        if let Some(stab) = cfg.get("stab").and_then(|v| v.as_bool()) {
            st.ctl_stab.set(stab);
        }
        if let Some(bp) = cfg.get("bitrate_profile").and_then(|v| v.as_str()) {
            *st.ctl_bitrate_profile.borrow_mut() = bp.to_string();
        }
        if let Some(fm) = cfg.get("focus_mode").and_then(|v| v.as_str()) {
            *st.ctl_focus_mode.borrow_mut() = fm.to_string();
        }
        if let Some(fd) = cfg.get("focus_dist").and_then(|v| v.as_f64()) {
            st.ctl_focus_dist.set((fd as f32).clamp(0.0, 1.0));
        }
        if let Some(ab) = cfg.get("antibanding").and_then(|v| v.as_str()) {
            *st.ctl_antibanding.borrow_mut() = ab.to_string();
        }
        if let Some(nr) = cfg.get("nr_mode").and_then(|v| v.as_str()) {
            *st.ctl_nr_mode.borrow_mut() = nr.to_string();
        }
        if let Some(iso) = cfg.get("iso").and_then(|v| v.as_i64()) {
            st.ctl_iso.set(iso as i32);
        }
        if let Some(bs) = cfg.get("black_screen").and_then(|v| v.as_bool()) {
            st.ctl_black_screen.set(bs);
        }
    }
}

fn fill_sizes(st: &UiState, select_height: Option<u32>, select_fps: Option<u32>) {
    let lens_caps = active_camera_caps(st);
    let codec = st.ctl_codec.borrow().clone();
    let is_43 = st.ctl_aspect.borrow().as_str() == "4:3";
    let sizes_arr = if is_43 {
        lens_caps
            .get("sizes_4_3")
            .and_then(|v| v.as_array())
            .filter(|a| !a.is_empty())
            .or_else(|| lens_caps.get("sizes").and_then(|v| v.as_array()))
    } else {
        lens_caps.get("sizes").and_then(|v| v.as_array())
    };

    let mut sizes: Vec<(u32, u32, u32)> = Vec::new();
    if let Some(arr) = sizes_arr {
        for item in arr {
            if let Some(nums) = item.as_array() {
                if nums.len() >= 3 {
                    let w = nums[0].as_u64().unwrap_or(0) as u32;
                    let h = nums[1].as_u64().unwrap_or(0) as u32;
                    let max_fps = nums[2].as_u64().unwrap_or(30) as u32;
                    if codec != "jpeg" || h <= MAX_JPEG_HEIGHT {
                        sizes.push((w, h, max_fps));
                    }
                }
            }
        }
    }

    let cur_h = select_height.or_else(|| {
        let heights = st.ctl_res_heights.borrow();
        heights.get(st.ctl_res_ctrl.peek_selected()).copied()
    });
    let cur_f = select_fps.or_else(|| {
        let fpss = st.ctl_fps_vals.borrow();
        fpss.get(st.ctl_fps_ctrl.peek_selected()).copied()
    });

    let heights: Vec<u32> = sizes.iter().map(|s| s.1).collect();
    let res_idx = cur_h
        .and_then(|h| heights.iter().position(|&x| x == h))
        .unwrap_or_else(|| heights.len().saturating_sub(1));
    let selected_h = heights.get(res_idx).copied().unwrap_or(720);
    let max_fps = sizes
        .iter()
        .find(|s| s.1 == selected_h)
        .map(|s| s.2)
        .unwrap_or(30);

    let mut fps_vals = Vec::new();
    if let Some(arr) = lens_caps.get("fps").and_then(|v| v.as_array()) {
        for v in arr {
            let f = v.as_u64().unwrap_or(30) as u32;
            if f <= max_fps {
                fps_vals.push(f);
            }
        }
    } else if max_fps >= 30 {
        fps_vals.push(30);
    }

    let fps_idx = cur_f
        .and_then(|f| fps_vals.iter().position(|&x| x == f))
        .unwrap_or_else(|| fps_vals.len().saturating_sub(1));

    *st.ctl_res_heights.borrow_mut() = heights;
    *st.ctl_fps_vals.borrow_mut() = fps_vals;
    st.ctl_res_ctrl.select(res_idx);
    st.ctl_fps_ctrl.select(fps_idx);
}

fn send_cmd(st: &UiState, msg: Value) {
    if !st.control.send(&msg) {
        *st.ctl_result.borrow_mut() = (
            "error".to_string(),
            "× No hay un teléfono conectado al control.".to_string(),
        );
        st.show_message("error", "No hay un teléfono conectado al control.");
        st.bump();
    }
}

fn send_cam_adv(st: &UiState) {
    let (front, height, fps, codec) = cam_params(st);
    let camera_id = st.ctl_camera_id.borrow().clone();
    let aspect = st.ctl_aspect.borrow().clone();
    send_cmd(
        st,
        json!({
            "cmd": "camera",
            "action": "set",
            "camera_id": camera_id,
            "aspect": aspect,
            "front": front,
            "height": height,
            "fps": fps,
            "codec": codec,
            "zoom": st.ctl_zoom.get(),
            "torch": st.ctl_torch.get(),
            "ae_lock": st.ctl_ae_lock.get(),
            "ev": st.ctl_ev.get(),
            "wb": st.ctl_wb.borrow().as_str(),
            "stab": st.ctl_stab.get(),
            "bitrate_profile": st.ctl_bitrate_profile.borrow().as_str(),
            "focus_mode": st.ctl_focus_mode.borrow().as_str(),
            "focus_dist": st.ctl_focus_dist.get(),
            "antibanding": st.ctl_antibanding.borrow().as_str(),
            "nr_mode": st.ctl_nr_mode.borrow().as_str(),
            "iso": st.ctl_iso.get(),
        }),
    );
}

fn cam_params(st: &UiState) -> (bool, u32, u32, String) {
    let front = st.ctl_lens_front.get();
    let h = st
        .ctl_res_heights
        .borrow()
        .get(st.ctl_res_ctrl.peek_selected())
        .copied()
        .unwrap_or(720);
    let fps = st
        .ctl_fps_vals
        .borrow()
        .get(st.ctl_fps_ctrl.peek_selected())
        .copied()
        .unwrap_or(30);
    let codec = st.ctl_codec.borrow().clone();
    (front, h, fps, codec)
}

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    let connected = st.control.state() == "connected";
    let hello = st.control.hello();
    let name = hello
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let pstate = st.ctl_phone_state.borrow().clone();

    let badge = if connected {
        widgets::status_badge(&format!("Conectado: {name}"), "ok", t)
    } else {
        widgets::status_badge("Sin teléfono", "idle", t)
    };

    let phone_lbl = if connected {
        let visible = pstate
            .get("visible")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let vis_txt = if visible { "abierta" } else { "en segundo plano" };
        format!("{name} · {} · app {vis_txt}", st.control.peer())
    } else {
        "Ningún teléfono conectado al control.".to_string()
    };

    let (res_st, res_txt) = st.ctl_result.borrow().clone();

    let mut phone_children: Vec<BoxedWidget> = vec![Box::new(
        RawText::new(&phone_lbl, t.ink, 12.5)
            .width("100%")
            .min_width(0.0),
    )];

    if connected {
        if let Some(batt) = pstate.get("battery") {
            let pct = batt.get("pct").and_then(|v| v.as_i64()).unwrap_or(-1);
            let chg = batt.get("charging").and_then(|v| v.as_bool()).unwrap_or(false);
            let temp = batt.get("temp_c").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if pct >= 0 {
                let icon = if chg { "⚡ Cargando" } else { "🔋 Batería" };
                let label = if temp > 1.0 {
                    format!("{icon} {pct}% · {temp:.1} °C")
                } else {
                    format!("{icon} {pct}%")
                };
                let level = if temp >= 43.0 || pct <= 15 { "warn" } else { "ok" };
                let mut row = Flex::row()
                    .full_width()
                    .min_width(0.0)
                    .gap(8.0)
                    .align(Align::Center)
                    .child(widgets::status_badge(&label, level, t));
                if temp >= 43.0 {
                    let st_cool = st.clone();
                    row = row.child(Box::new(Button::styled(
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        "Bajar a 1080p 30fps",
                        ButtonState::Normal,
                        move || {
                            send_cmd(
                                &st_cool,
                                json!({
                                    "cmd": "camera",
                                    "action": "set",
                                    "height": 1080,
                                    "fps": 30,
                                    "bitrate_profile": "eco"
                                }),
                            );
                        },
                    )));
                }
                phone_children.push(Box::new(row));
            }
        }
    }

    let st_blk = st.clone();
    phone_children.push(widgets::labeled_checkbox(
        "Modo pantalla negra / ahorro OLED en el teléfono",
        st.ctl_black_screen.get(),
        connected,
        move |on| {
            st_blk.ctl_black_screen.set(on);
            if connected {
                send_cmd(
                    &st_blk,
                    json!({"cmd": "display", "action": "set", "black_screen": on}),
                );
            }
            st_blk.bump();
        },
        t,
    ));

    phone_children.push(widgets::note_text(
        "En la app del celular tocá «Activar control desde la PC». Para iniciar la cámara o el micrófono desde cero, \
         la app tiene que estar abierta en el teléfono; cambiar o detener lo que ya corre funciona aunque la pantalla esté apagada.",
        t,
    ));
    phone_children.push(widgets::status_text(&res_st, &res_txt, t));

    let phone_panel = widgets::panel("Teléfono", vec![badge], phone_children, t);

    // --- Parlante ---
    let spk_obj = pstate.get("spk");
    let spk_phase = spk_obj
        .and_then(|s| s.get("phase"))
        .and_then(|v| v.as_str())
        .unwrap_or("IDLE");
    let spk_detail = spk_obj
        .and_then(|s| s.get("detail"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let spk_running = spk_phase != "IDLE";
    let st_spk = st.clone();
    let btn_spk = Button::styled(
        if spk_running {
            ButtonVariant::Destructive
        } else {
            ButtonVariant::Primary
        },
        ButtonSize::Md,
        if spk_running {
            "Detener parlante"
        } else {
            "Iniciar parlante"
        },
        ButtonState::Normal,
        move || {
            let action = if spk_running { "stop" } else { "start" };
            send_cmd(&st_spk, json!({"cmd": "speaker", "action": action}));
        },
    )
    .disabled(!connected);

    let spk_panel = widgets::panel(
        "Parlante",
        vec![widgets::status_badge(phase_text(spk_phase), phase_light(spk_phase), t)],
        vec![
            Box::new(
                RawText::new(
                    if spk_detail.is_empty() { "-" } else { spk_detail },
                    t.ink_2,
                    12.5,
                )
                .width("100%")
                .min_width(0.0),
            ),
            Box::new(btn_spk),
        ],
        t,
    );

    // --- Cámara ---
    let lens_front = st.ctl_lens_front.get();
    let cameras_list = st.ctl_cameras.borrow().clone();
    let lens_ctrl: BoxedWidget = if !cameras_list.is_empty() {
        let cam_labels: Vec<String> = cameras_list
            .iter()
            .map(|c| {
                c.get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Cámara")
                    .to_string()
            })
            .collect();
        let cam_refs: Vec<&str> = cam_labels.iter().map(|s| s.as_str()).collect();
        let st_lens = st.clone();
        Box::new(
            Select::controlled(&cam_refs, st.ctl_cam_ctrl.clone())
                .on_select(move |idx| {
                    if !connected {
                        return;
                    }
                    let chosen = st_lens.ctl_cameras.borrow().get(idx).cloned();
                    if let Some(c) = chosen {
                        let cid = c.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let front = c.get("front").and_then(|v| v.as_bool()).unwrap_or(false);
                        *st_lens.ctl_camera_id.borrow_mut() = cid.clone();
                        st_lens.ctl_lens_front.set(front);
                        fill_sizes(&st_lens, None, None);
                        let (f, h, fps, codec) = cam_params(&st_lens);
                        send_cmd(
                            &st_lens,
                            json!({
                                "cmd": "camera",
                                "action": "set",
                                "camera_id": cid,
                                "front": f,
                                "height": h,
                                "fps": fps,
                                "codec": codec,
                            }),
                        );
                        st_lens.bump();
                    }
                })
                .width("100%")
                .min_width(0.0)
                .flex_grow(1.0)
                .flex_shrink(1.0),
        )
    } else {
        let st_lens = st.clone();
        Box::new(
            SegmentedControl::new(if lens_front { 1 } else { 0 }, move |idx| {
                if !connected {
                    return;
                }
                st_lens.ctl_lens_front.set(idx == 1);
                fill_sizes(&st_lens, None, None);
                let (f, h, fps, c) = cam_params(&st_lens);
                send_cmd(
                    &st_lens,
                    json!({"cmd": "camera", "action": "set", "front": f, "height": h, "fps": fps, "codec": c}),
                );
                st_lens.bump();
            })
            .option("Trasera")
            .option("Frontal"),
        )
    };

    let lens_caps = active_camera_caps(st);
    let aspect_cur = st.ctl_aspect.borrow().clone();
    let st_asp = st.clone();
    let seg_aspect = SegmentedControl::new(if aspect_cur == "4:3" { 1 } else { 0 }, move |idx| {
        if !connected {
            return;
        }
        let next = if idx == 1 { "4:3" } else { "16:9" };
        *st_asp.ctl_aspect.borrow_mut() = next.to_string();
        fill_sizes(&st_asp, None, None);
        let (f, h, fps, c) = cam_params(&st_asp);
        let cid = st_asp.ctl_camera_id.borrow().clone();
        send_cmd(
            &st_asp,
            json!({"cmd": "camera", "action": "set", "camera_id": cid, "aspect": next, "front": f, "height": h, "fps": fps, "codec": c}),
        );
        st_asp.bump();
    })
    .option("16:9")
    .option("4:3");

    let codec = st.ctl_codec.borrow().clone();
    let mut res_labels = Vec::new();
    let sizes_arr = if aspect_cur == "4:3" {
        lens_caps
            .get("sizes_4_3")
            .and_then(|v| v.as_array())
            .filter(|a| !a.is_empty())
            .or_else(|| lens_caps.get("sizes").and_then(|v| v.as_array()))
    } else {
        lens_caps.get("sizes").and_then(|v| v.as_array())
    };
    if let Some(arr) = sizes_arr {
        for item in arr {
            if let Some(nums) = item.as_array() {
                if nums.len() >= 2 {
                    let w = nums[0].as_u64().unwrap_or(0) as u32;
                    let h = nums[1].as_u64().unwrap_or(0) as u32;
                    if codec != "jpeg" || h <= MAX_JPEG_HEIGHT {
                        let mp = (w as f64 * h as f64) / 1_000_000.0;
                        res_labels.push(format!("{h}p  ({w}×{h} · {mp:.1} MP)"));
                    }
                }
            }
        }
    }
    if res_labels.is_empty() {
        res_labels.push("720p".to_string());
    }
    let res_refs: Vec<&str> = res_labels.iter().map(|s| s.as_str()).collect();
    let st_res = st.clone();
    let sel_res = Select::controlled(&res_refs, st.ctl_res_ctrl.clone())
        .on_select(move |_| {
            if !connected {
                return;
            }
            let (f, h, fps, c) = cam_params(&st_res);
            send_cmd(
                &st_res,
                json!({"cmd": "camera", "action": "set", "front": f, "height": h, "fps": fps, "codec": c}),
            );
        })
        .width("100%")
        .min_width(0.0)
        .flex_grow(1.0)
        .flex_shrink(1.0);

    let fps_labels: Vec<String> = {
        let vals = st.ctl_fps_vals.borrow();
        if vals.is_empty() {
            vec!["30 fps".to_string()]
        } else {
            vals.iter().map(|f| format!("{f} fps")).collect()
        }
    };
    let fps_refs: Vec<&str> = fps_labels.iter().map(|s| s.as_str()).collect();
    let st_fps = st.clone();
    let sel_fps = Select::controlled(&fps_refs, st.ctl_fps_ctrl.clone())
        .on_select(move |_| {
            if !connected {
                return;
            }
            let (f, h, fps, c) = cam_params(&st_fps);
            send_cmd(
                &st_fps,
                json!({"cmd": "camera", "action": "set", "front": f, "height": h, "fps": fps, "codec": c}),
            );
        })
        .width("100%")
        .min_width(0.0)
        .flex_grow(1.0)
        .flex_shrink(1.0);

    let codec_idx = match codec.as_str() {
        "hevc" => 1,
        "jpeg" => 2,
        _ => 0,
    };
    let st_codec = st.clone();
    let seg_codec = SegmentedControl::new(codec_idx, move |idx| {
        if !connected {
            return;
        }
        *st_codec.ctl_codec.borrow_mut() = match idx {
            1 => "hevc",
            2 => "jpeg",
            _ => "h264",
        }
        .to_string();
        fill_sizes(&st_codec, None, None);
        let (f, h, fps, c) = cam_params(&st_codec);
        send_cmd(
            &st_codec,
            json!({
                "cmd": "camera",
                "action": "set",
                "front": f,
                "height": h,
                "fps": fps,
                "codec": c,
                "bitrate_profile": st_codec.ctl_bitrate_profile.borrow().as_str()
            }),
        );
        st_codec.bump();
    })
    .option("H.264")
    .option("H.265")
    .option("JPEG");

    let bp_cur = st.ctl_bitrate_profile.borrow().clone();
    let bp_idx = match bp_cur.as_str() {
        "eco" => 0,
        "high" => 2,
        _ => 1,
    };
    let st_bp = st.clone();
    let seg_bitrate = SegmentedControl::new(bp_idx, move |idx| {
        if !connected {
            return;
        }
        let next = match idx {
            0 => "eco",
            2 => "high",
            _ => "balanced",
        };
        *st_bp.ctl_bitrate_profile.borrow_mut() = next.to_string();
        send_cam_adv(&st_bp);
        st_bp.bump();
    })
    .option("Ahorro")
    .option("Equilibrado")
    .option("Alta");

    let cam_obj = pstate.get("cam");
    let cam_phase = cam_obj
        .and_then(|s| s.get("phase"))
        .and_then(|v| v.as_str())
        .unwrap_or("IDLE");
    let cam_detail = cam_obj
        .and_then(|s| s.get("detail"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let cam_running = cam_phase != "IDLE";
    let st_cam = st.clone();
    let btn_cam = Button::styled(
        if cam_running {
            ButtonVariant::Destructive
        } else {
            ButtonVariant::Primary
        },
        ButtonSize::Md,
        if cam_running {
            "Detener cámara"
        } else {
            "Iniciar cámara"
        },
        ButtonState::Normal,
        move || {
            if cam_running {
                send_cmd(&st_cam, json!({"cmd": "camera", "action": "stop"}));
            } else {
                let (f, h, fps, c) = cam_params(&st_cam);
                let cid = st_cam.ctl_camera_id.borrow().clone();
                send_cmd(
                    &st_cam,
                    json!({"cmd": "camera", "action": "start", "camera_id": cid, "front": f, "height": h, "fps": fps, "codec": c}),
                );
            }
        },
    )
    .disabled(!connected);

    let has_flash = lens_caps
        .get("has_flash")
        .and_then(|v| v.as_bool())
        .unwrap_or(!st.ctl_lens_front.get());

    let zoom_val = st.ctl_zoom.get();
    let st_zoom = st.clone();
    let sl_zoom = Slider::new(zoom_val.clamp(0.0, 1.0), move |v| {
        st_zoom.ctl_zoom.set(v);
        if connected {
            send_cam_adv(&st_zoom);
        }
        st_zoom.bump();
    })
    .width("100%")
    .min_width(0.0)
    .flex_grow(1.0)
    .flex_shrink(1.0);
    let zoom_row = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(10.0)
        .align(Align::Center)
        .child(Box::new(sl_zoom))
        .child(Box::new(
            RawText::new(format!("{:.0} %", zoom_val * 100.0), t.ink_2, 12.0)
                .width(48.0)
                .flex_shrink(0.0),
        ));

    let st_torch = st.clone();
    let chk_torch = widgets::labeled_checkbox(
        "Linterna / Flash",
        st.ctl_torch.get(),
        connected && has_flash,
        move |on| {
            st_torch.ctl_torch.set(on);
            if connected {
                send_cam_adv(&st_torch);
            }
            st_torch.bump();
        },
        t,
    );

    let st_ae = st.clone();
    let chk_ae = widgets::labeled_checkbox(
        "Bloquear exposición / foco (AE/AF)",
        st.ctl_ae_lock.get(),
        connected,
        move |on| {
            st_ae.ctl_ae_lock.set(on);
            if connected {
                send_cam_adv(&st_ae);
            }
            st_ae.bump();
        },
        t,
    );

    let ev_val = st.ctl_ev.get();
    let st_ev_dec = st.clone();
    let btn_ev_dec = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "-",
        ButtonState::Normal,
        move || {
            let next = (st_ev_dec.ctl_ev.get() - 1).clamp(-12, 12);
            st_ev_dec.ctl_ev.set(next);
            if connected {
                send_cam_adv(&st_ev_dec);
            }
            st_ev_dec.bump();
        },
    )
    .disabled(!connected);
    let st_ev_zero = st.clone();
    let btn_ev_zero = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "0",
        ButtonState::Normal,
        move || {
            st_ev_zero.ctl_ev.set(0);
            if connected {
                send_cam_adv(&st_ev_zero);
            }
            st_ev_zero.bump();
        },
    )
    .disabled(!connected);
    let st_ev_inc = st.clone();
    let btn_ev_inc = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "+",
        ButtonState::Normal,
        move || {
            let next = (st_ev_inc.ctl_ev.get() + 1).clamp(-12, 12);
            st_ev_inc.ctl_ev.set(next);
            if connected {
                send_cam_adv(&st_ev_inc);
            }
            st_ev_inc.bump();
        },
    )
    .disabled(!connected);
    let ev_row = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(8.0)
        .align(Align::Center)
        .child(Box::new(btn_ev_dec))
        .child(Box::new(btn_ev_zero))
        .child(Box::new(btn_ev_inc))
        .child(Box::new(
            RawText::new(format!("EV {:+}", ev_val), t.ink_2, 12.0)
                .width(56.0)
                .flex_shrink(0.0),
        ));

    let zoom_range = lens_caps.get("zoom_range").and_then(|v| v.as_array());
    let min_zoom = zoom_range
        .and_then(|a| a.first())
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0);
    let max_zoom = zoom_range
        .and_then(|a| a.get(1))
        .and_then(|v| v.as_f64())
        .unwrap_or(4.0);

    let mut quick_zoom_row = Flex::row().full_width().min_width(0.0).gap(6.0);
    let mut ratios: Vec<(f64, &str)> = Vec::new();
    if min_zoom <= 0.85 {
        ratios.push((min_zoom.max(0.5), "0.5×"));
    }
    ratios.push((1.0, "1×"));
    if max_zoom >= 2.0 {
        ratios.push((2.0, "2×"));
    }
    if max_zoom >= 3.0 {
        ratios.push((3.0, "3×"));
    }
    for (r, lbl) in ratios {
        let st_qr = st.clone();
        quick_zoom_row = quick_zoom_row.child(Box::new(
            Button::styled(
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                lbl,
                ButtonState::Normal,
                move || {
                    if connected {
                        send_cmd(
                            &st_qr,
                            json!({"cmd": "camera", "action": "set", "zoom_ratio": r}),
                        );
                    }
                },
            )
            .disabled(!connected),
        ));
    }

    let wb_cur = st.ctl_wb.borrow().clone();
    let wb_idx = match wb_cur.as_str() {
        "daylight" => 1,
        "cloudy" => 2,
        "incandescent" => 3,
        "fluorescent" => 4,
        "shade" => 5,
        _ => 0,
    };
    let st_wb = st.clone();
    let seg_wb = SegmentedControl::new(wb_idx, move |idx| {
        if !connected {
            return;
        }
        let next = match idx {
            1 => "daylight",
            2 => "cloudy",
            3 => "incandescent",
            4 => "fluorescent",
            5 => "shade",
            _ => "auto",
        };
        *st_wb.ctl_wb.borrow_mut() = next.to_string();
        send_cam_adv(&st_wb);
        st_wb.bump();
    })
    .option("Auto")
    .option("Día")
    .option("Nub.")
    .option("Tung.")
    .option("Fluor.")
    .option("Sombra");

    // Enfoque (Auto / Manual + Reenfocar + Distancia manual)
    let focus_mode_cur = st.ctl_focus_mode.borrow().clone();
    let focus_idx = if focus_mode_cur == "manual" { 1 } else { 0 };
    let st_fm = st.clone();
    let seg_focus = SegmentedControl::new(focus_idx, move |idx| {
        if !connected {
            return;
        }
        *st_fm.ctl_focus_mode.borrow_mut() = if idx == 1 { "manual" } else { "auto" }.to_string();
        send_cam_adv(&st_fm);
        st_fm.bump();
    })
    .option("Auto")
    .option("Manual");

    let st_refocus = st.clone();
    let btn_refocus = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "Reenfocar",
        ButtonState::Normal,
        move || {
            if connected {
                send_cmd(&st_refocus, json!({"cmd": "camera", "action": "refocus"}));
            }
        },
    )
    .disabled(!connected);

    let focus_row = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(8.0)
        .align(Align::Center)
        .child(Box::new(seg_focus))
        .child(Box::new(btn_refocus));

    let focus_dist = st.ctl_focus_dist.get();
    let st_fd = st.clone();
    let sl_focus = Slider::new(focus_dist.clamp(0.0, 1.0), move |v| {
        st_fd.ctl_focus_dist.set(v);
        *st_fd.ctl_focus_mode.borrow_mut() = "manual".to_string();
        if connected {
            send_cam_adv(&st_fd);
        }
        st_fd.bump();
    })
    .width("100%")
    .min_width(0.0)
    .flex_grow(1.0)
    .flex_shrink(1.0);
    let focus_dist_row = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(10.0)
        .align(Align::Center)
        .child(Box::new(sl_focus))
        .child(Box::new(
            RawText::new(format!("{:.0} %", focus_dist * 100.0), t.ink_2, 12.0)
                .width(48.0)
                .flex_shrink(0.0),
        ));

    // ISO (Auto / 100..3200)
    let iso_vals = [0, 100, 200, 400, 800, 1600, 3200];
    let iso_cur = st.ctl_iso.get();
    let iso_idx = iso_vals.iter().position(|&v| v == iso_cur).unwrap_or(0);
    let st_iso = st.clone();
    let seg_iso = SegmentedControl::new(iso_idx, move |idx| {
        if !connected {
            return;
        }
        if let Some(&v) = iso_vals.get(idx) {
            st_iso.ctl_iso.set(v);
            send_cam_adv(&st_iso);
            st_iso.bump();
        }
    })
    .option("Auto")
    .option("100")
    .option("200")
    .option("400")
    .option("800")
    .option("1600")
    .option("3200");

    // Anti-parpadeo (50 Hz Argentina / 60 Hz)
    let ab_cur = st.ctl_antibanding.borrow().clone();
    let ab_idx = match ab_cur.as_str() {
        "50hz" => 1,
        "60hz" => 2,
        "off" => 3,
        _ => 0,
    };
    let st_ab = st.clone();
    let seg_ab = SegmentedControl::new(ab_idx, move |idx| {
        if !connected {
            return;
        }
        let next = match idx {
            1 => "50hz",
            2 => "60hz",
            3 => "off",
            _ => "auto",
        };
        *st_ab.ctl_antibanding.borrow_mut() = next.to_string();
        send_cam_adv(&st_ab);
        st_ab.bump();
    })
    .option("Auto")
    .option("50 Hz")
    .option("60 Hz")
    .option("Off");

    // Reducción de ruido de cámara
    let nr_cur = st.ctl_nr_mode.borrow().clone();
    let nr_idx = match nr_cur.as_str() {
        "hq" => 1,
        "off" => 2,
        _ => 0,
    };
    let st_nr = st.clone();
    let seg_nr = SegmentedControl::new(nr_idx, move |idx| {
        if !connected {
            return;
        }
        let next = match idx {
            1 => "hq",
            2 => "off",
            _ => "auto",
        };
        *st_nr.ctl_nr_mode.borrow_mut() = next.to_string();
        send_cam_adv(&st_nr);
        st_nr.bump();
    })
    .option("Rápida")
    .option("Alta")
    .option("Off");

    let st_stab = st.clone();
    let chk_stab = widgets::labeled_checkbox(
        "Estabilización de video (EIS/OIS)",
        st.ctl_stab.get(),
        connected,
        move |on| {
            st_stab.ctl_stab.set(on);
            if connected {
                send_cam_adv(&st_stab);
            }
            st_stab.bump();
        },
        t,
    );

    let mut cam_children: Vec<BoxedWidget> = vec![
        widgets::form_row("Cámara / Lente", lens_ctrl, None, t),
        widgets::form_row("Formato", Box::new(seg_aspect), None, t),
        widgets::form_row("Resolución", Box::new(sel_res), None, t),
        widgets::form_row("Cuadros/s", Box::new(sel_fps), None, t),
        widgets::form_row("Códec", Box::new(seg_codec), None, t),
        widgets::form_row("Bitrate", Box::new(seg_bitrate), None, t),
        widgets::form_row(
            "Estado",
            Box::new(
                RawText::new(
                    if cam_detail.is_empty() { "-" } else { cam_detail },
                    t.ink_2,
                    12.5,
                )
                .width("100%")
                .min_width(0.0),
            ),
            None,
            t,
        ),
        Box::new(btn_cam),
        widgets::hrule(t),
        widgets::form_row("Lente rápida", Box::new(quick_zoom_row), None, t),
        widgets::form_row("Zoom lente", Box::new(zoom_row), None, t),
        widgets::form_row("Enfoque", Box::new(focus_row), None, t),
    ];
    if focus_mode_cur == "manual" {
        cam_children.push(widgets::form_row("Dist. foco", Box::new(focus_dist_row), None, t));
    }
    cam_children.extend([
        widgets::form_row("ISO", Box::new(seg_iso), None, t),
        widgets::form_row("Exposición", Box::new(ev_row), None, t),
        widgets::form_row("Bal. blancos", Box::new(seg_wb), None, t),
        widgets::form_row("Anti-parpadeo", Box::new(seg_ab), None, t),
        widgets::form_row("Red. ruido", Box::new(seg_nr), None, t),
        chk_torch,
        chk_ae,
        chk_stab,
    ]);

    let cam_panel = widgets::panel(
        "Cámara",
        vec![widgets::status_badge(phase_text(cam_phase), phase_light(cam_phase), t)],
        cam_children,
        t,
    );

    // --- Micrófono ---
    let audio_mode = st.ctl_audio_mode.borrow().clone();
    let mode_idx = match audio_mode.as_str() {
        "opus" => 1,
        "udp" => 2,
        _ => 0,
    };
    let st_mode = st.clone();
    let seg_mode = SegmentedControl::new(mode_idx, move |idx| {
        if !connected {
            return;
        }
        let m = match idx {
            1 => "opus",
            2 => "udp",
            _ => "pcm",
        };
        *st_mode.ctl_audio_mode.borrow_mut() = m.to_string();
        let mic_key = st_mode
            .ctl_mic_keys
            .borrow()
            .get(st_mode.ctl_mic_ctrl.peek_selected())
            .cloned()
            .unwrap_or_default();
        send_cmd(
            &st_mode,
            json!({"cmd": "mic", "action": "set", "mode": m, "mic": mic_key}),
        );
        st_mode.bump();
    })
    .option("PCM · TCP")
    .option("Opus · TCP")
    .option("Opus · UDP");

    let mut mic_labels = vec!["Automático".to_string()];
    if let Some(mics) = hello.get("mics").and_then(|v| v.as_array()) {
        for m in mics {
            mic_labels.push(
                m.get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?")
                    .to_string(),
            );
        }
    }
    let mic_refs: Vec<&str> = mic_labels.iter().map(|s| s.as_str()).collect();
    let st_micsel = st.clone();
    let sel_mic = Select::controlled(&mic_refs, st.ctl_mic_ctrl.clone())
        .on_select(move |idx| {
            if !connected {
                return;
            }
            let mic_key = st_micsel
                .ctl_mic_keys
                .borrow()
                .get(idx)
                .cloned()
                .unwrap_or_default();
            let mode = st_micsel.ctl_audio_mode.borrow().clone();
            send_cmd(
                &st_micsel,
                json!({"cmd": "mic", "action": "set", "mode": mode, "mic": mic_key}),
            );
        })
        .width("100%")
        .min_width(0.0)
        .flex_grow(1.0)
        .flex_shrink(1.0);

    let mic_obj = pstate.get("mic");
    let mic_phase = mic_obj
        .and_then(|s| s.get("phase"))
        .and_then(|v| v.as_str())
        .unwrap_or("IDLE");
    let mic_detail = mic_obj
        .and_then(|s| s.get("detail"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let mic_running = mic_phase != "IDLE";
    let st_mic = st.clone();
    let btn_mic = Button::styled(
        if mic_running {
            ButtonVariant::Destructive
        } else {
            ButtonVariant::Primary
        },
        ButtonSize::Md,
        if mic_running {
            "Detener micrófono"
        } else {
            "Iniciar micrófono"
        },
        ButtonState::Normal,
        move || {
            if mic_running {
                send_cmd(&st_mic, json!({"cmd": "mic", "action": "stop"}));
            } else {
                let mode = st_mic.ctl_audio_mode.borrow().clone();
                let mic_key = st_mic
                    .ctl_mic_keys
                    .borrow()
                    .get(st_mic.ctl_mic_ctrl.peek_selected())
                    .cloned()
                    .unwrap_or_default();
                send_cmd(
                    &st_mic,
                    json!({"cmd": "mic", "action": "start", "mode": mode, "mic": mic_key}),
                );
            }
        },
    )
    .disabled(!connected);

    let mic_panel = widgets::panel(
        "Micrófono",
        vec![widgets::status_badge(phase_text(mic_phase), phase_light(mic_phase), t)],
        vec![
            widgets::form_row("Modo", Box::new(seg_mode), None, t),
            widgets::form_row("Entrada", Box::new(sel_mic), None, t),
            widgets::form_row(
                "Estado",
                Box::new(
                    RawText::new(
                        if mic_detail.is_empty() { "-" } else { mic_detail },
                        t.ink_2,
                        12.5,
                    )
                    .width("100%")
                    .min_width(0.0),
                ),
                None,
                t,
            ),
            Box::new(btn_mic),
        ],
        t,
    );

    widgets::columns(
        vec![phone_panel, spk_panel],
        2.0,
        vec![cam_panel, mic_panel],
        3.0,
        content_w,
    )
}
