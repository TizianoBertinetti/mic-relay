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

pub fn on_hello(st: &UiState, data: Value) {
    let caps = data.get("caps").cloned().unwrap_or(Value::Null);
    *st.ctl_caps.borrow_mut() = caps;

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
        if let Some(bs) = cfg.get("black_screen").and_then(|v| v.as_bool()) {
            st.ctl_black_screen.set(bs);
        }
    }
}

fn fill_sizes(st: &UiState, select_height: Option<u32>, select_fps: Option<u32>) {
    let lens_key = if st.ctl_lens_front.get() {
        "front"
    } else {
        "back"
    };
    let caps = st.ctl_caps.borrow().clone();
    let lens_caps = caps.get(lens_key).cloned().unwrap_or(Value::Null);
    let codec = st.ctl_codec.borrow().clone();

    let mut sizes: Vec<(u32, u32, u32)> = Vec::new();
    if let Some(arr) = lens_caps.get("sizes").and_then(|v| v.as_array()) {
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
    send_cmd(
        st,
        json!({
            "cmd": "camera",
            "action": "set",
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
    let st_lens = st.clone();
    let seg_lens = SegmentedControl::new(if lens_front { 1 } else { 0 }, move |idx| {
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
    .option("Frontal");

    let caps = st.ctl_caps.borrow().clone();
    let lens_caps = caps
        .get(if lens_front { "front" } else { "back" })
        .cloned()
        .unwrap_or(Value::Null);
    let codec = st.ctl_codec.borrow().clone();
    let mut res_labels = Vec::new();
    if let Some(arr) = lens_caps.get("sizes").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(nums) = item.as_array() {
                if nums.len() >= 2 {
                    let w = nums[0].as_u64().unwrap_or(0) as u32;
                    let h = nums[1].as_u64().unwrap_or(0) as u32;
                    if codec != "jpeg" || h <= MAX_JPEG_HEIGHT {
                        res_labels.push(format!("{h}p  ({w}×{h})"));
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
                send_cmd(
                    &st_cam,
                    json!({"cmd": "camera", "action": "start", "front": f, "height": h, "fps": fps, "codec": c}),
                );
            }
        },
    )
    .disabled(!connected);

    let caps = st.ctl_caps.borrow().clone();
    let lens_key = if st.ctl_lens_front.get() { "front" } else { "back" };
    let has_flash = caps
        .get(lens_key)
        .and_then(|c| c.get("has_flash"))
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

    let zoom_range = caps
        .get(lens_key)
        .and_then(|c| c.get("zoom_range"))
        .and_then(|v| v.as_array());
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
    .option("Fluor.");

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

    let cam_panel = widgets::panel(
        "Cámara",
        vec![widgets::status_badge(phase_text(cam_phase), phase_light(cam_phase), t)],
        vec![
            widgets::form_row("Lente", Box::new(seg_lens), None, t),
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
            widgets::form_row("Exposición", Box::new(ev_row), None, t),
            widgets::form_row("Bal. blancos", Box::new(seg_wb), None, t),
            chk_torch,
            chk_ae,
            chk_stab,
        ],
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
