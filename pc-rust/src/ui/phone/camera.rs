//! Controles de la cámara del teléfono armados como filas de formulario.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::RawText;
use creamui::widgets::{
    Button, ButtonSize, ButtonState, ButtonVariant, SegmentedControl, Select, Slider,
};
use serde_json::{json, Value};

use crate::ui::theme::UpliftoTokens;
use crate::ui::{page_pro, widgets, UiState};

use super::{
    active_camera_caps, cam_params, fill_sizes, is_connected, offered_sizes, send_cam_adv, send_cmd,
};

/// Controles de la cámara del teléfono, ya armados como filas de formulario.
pub struct CameraRows {
    pub lens: BoxedWidget,
    pub aspect: BoxedWidget,
    pub resolution: BoxedWidget,
    pub fps: BoxedWidget,
    pub codec: BoxedWidget,
    pub bitrate: BoxedWidget,
    pub quick_zoom: BoxedWidget,
    pub zoom: BoxedWidget,
    pub focus: BoxedWidget,
    pub focus_dist: Option<BoxedWidget>,
    pub antibanding: BoxedWidget,
    pub noise: BoxedWidget,
    pub torch: BoxedWidget,
    pub stabilization: BoxedWidget,
}

pub fn camera_rows(st: &Rc<UiState>, t: &UpliftoTokens) -> CameraRows {
    let connected = is_connected(st);
    let lens_caps = active_camera_caps(st);
    let aspect_cur = st.ctl_aspect.borrow().clone();
    let codec = st.ctl_codec.borrow().clone();
    let focus_mode_cur = st.ctl_focus_mode.borrow().clone();
    let (min_zoom, max_zoom) = zoom_bounds(&lens_caps);

    CameraRows {
        lens: widgets::form_row("Lente", lens_control(st, connected), None, t),
        aspect: widgets::form_row("Formato", aspect_control(st, &aspect_cur, connected), None, t),
        resolution: widgets::form_row(
            "Resolución",
            resolution_control(st, connected),
            None,
            t,
        ),
        fps: widgets::form_row("Cuadros/s", fps_control(st, connected), None, t),
        codec: widgets::form_row("Códec", codec_control(st, &codec, connected), None, t),
        bitrate: widgets::form_row("Bitrate", bitrate_control(st, connected, t), None, t),
        quick_zoom: widgets::form_row(
            "Zoom rápido",
            quick_zoom_row(st, min_zoom, max_zoom, connected),
            None,
            t,
        ),
        zoom: widgets::form_row(
            "Zoom",
            zoom_slider_row(st, min_zoom, max_zoom, connected, t),
            None,
            t,
        ),
        focus: widgets::form_row("Enfoque", focus_row(st, &focus_mode_cur, connected), None, t),
        focus_dist: (focus_mode_cur == "manual").then(|| {
            widgets::form_row(
                "Distancia",
                focus_dist_row(st, &lens_caps, connected, t),
                None,
                t,
            )
        }),
        antibanding: widgets::form_row(
            "Anti-parpadeo",
            antibanding_control(st, connected, t),
            None,
            t,
        ),
        noise: widgets::form_row("Red. ruido", noise_control(st, connected, t), None, t),
        torch: torch_checkbox(st, &lens_caps, connected, t),
        stabilization: stabilization_checkbox(st, connected, t),
    }
}

fn lens_control(st: &Rc<UiState>, connected: bool) -> BoxedWidget {
    let lens_front = st.ctl_lens_front.get();
    let cameras_list = st.ctl_cameras.borrow().clone();
    if !cameras_list.is_empty() {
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
    }
}

fn aspect_control(st: &Rc<UiState>, aspect_cur: &str, connected: bool) -> BoxedWidget {
    let st_asp = st.clone();
    Box::new(
        SegmentedControl::new(if aspect_cur == "4:3" { 1 } else { 0 }, move |idx| {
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
        .option("4:3"),
    )
}

fn resolution_control(st: &Rc<UiState>, connected: bool) -> BoxedWidget {
    let mut res_labels: Vec<String> = offered_sizes(st)
        .iter()
        .map(|(w, h, _)| {
            let mp = f64::from(*w) * f64::from(*h) / 1_000_000.0;
            format!("{h}p  ({w}×{h} · {mp:.1} MP)")
        })
        .collect();
    if res_labels.is_empty() {
        res_labels.push("720p".to_string());
    }
    let res_refs: Vec<&str> = res_labels.iter().map(|s| s.as_str()).collect();
    let st_res = st.clone();
    Box::new(
        Select::controlled(&res_refs, st.ctl_res_ctrl.clone())
            .on_select(move |_| {
                if !connected {
                    return;
                }
                // Los cuadros/s que se ofrecen dependen de la resolución recién elegida
                fill_sizes(&st_res, None, None);
                let (f, h, fps, c) = cam_params(&st_res);
                send_cmd(
                    &st_res,
                    json!({"cmd": "camera", "action": "set", "front": f, "height": h, "fps": fps, "codec": c}),
                );
                st_res.bump();
            })
            .width("100%")
            .min_width(0.0)
            .flex_grow(1.0)
            .flex_shrink(1.0),
    )
}

fn fps_control(st: &Rc<UiState>, connected: bool) -> BoxedWidget {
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
    Box::new(
        Select::controlled(&fps_refs, st.ctl_fps_ctrl.clone())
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
            .flex_shrink(1.0),
    )
}

fn codec_control(st: &Rc<UiState>, codec: &str, connected: bool) -> BoxedWidget {
    let codec_idx = match codec {
        "hevc" => 1,
        "jpeg" => 2,
        _ => 0,
    };
    let st_codec = st.clone();
    Box::new(
        SegmentedControl::new(codec_idx, move |idx| {
            if !connected {
                return;
            }
            st_codec.status.borrow_mut().cam_notice.clear();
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
        .option("JPEG"),
    )
}

fn bitrate_control(st: &Rc<UiState>, connected: bool, t: &UpliftoTokens) -> BoxedWidget {
    let bp_cur = st.ctl_bitrate_profile.borrow().clone();
    let bp_idx = match bp_cur.as_str() {
        "eco" => 0,
        "high" => 2,
        _ => 1,
    };
    let st_bp = st.clone();
    widgets::choices(
        &["Ahorro", "Equilibrado", "Alta"],
        Some(bp_idx),
        move |idx| {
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
        },
        t,
    )
}

fn zoom_bounds(lens_caps: &Value) -> (f64, f64) {
    let zoom_range = lens_caps.get("zoom_range").and_then(|v| v.as_array());
    let min_zoom = zoom_range
        .and_then(|a| a.first())
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0);
    let max_zoom = zoom_range
        .and_then(|a| a.get(1))
        .and_then(|v| v.as_f64())
        .unwrap_or(4.0);
    (min_zoom, max_zoom)
}

fn zoom_slider_row(
    st: &Rc<UiState>,
    min_zoom: f64,
    max_zoom: f64,
    connected: bool,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let zoom_val = st.ctl_zoom.get();
    let zoom_ratio =
        1.0 / (1.0 / min_zoom - f64::from(zoom_val) * (1.0 / min_zoom - 1.0 / max_zoom));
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
    Box::new(
        Flex::row()
            .full_width()
            .min_width(0.0)
            .gap(10.0)
            .align(Align::Center)
            .child(Box::new(sl_zoom))
            .child(Box::new(
                RawText::new(format!("{zoom_ratio:.1}×").replace('.', ","), t.ink_2, 12.0)
                    .width(48.0)
                    .flex_shrink(0.0),
            )),
    )
}

fn quick_zoom_row(st: &Rc<UiState>, min_zoom: f64, max_zoom: f64, connected: bool) -> BoxedWidget {
    // El deslizador va parejo en ángulo de visión, como lo entiende el teléfono
    let place = move |ratio: f64| {
        ((1.0 / min_zoom - 1.0 / ratio) / (1.0 / min_zoom - 1.0 / max_zoom).max(1e-6))
            .clamp(0.0, 1.0) as f32
    };
    let mut row = Flex::row().full_width().min_width(0.0).gap(6.0);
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
        row = row.child(Box::new(
            Button::styled(
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                lbl,
                ButtonState::Normal,
                move || {
                    if connected {
                        st_qr.ctl_zoom.set(place(r));
                        send_cam_adv(&st_qr);
                        st_qr.bump();
                    }
                },
            )
            .disabled(!connected),
        ));
    }
    Box::new(row)
}

fn focus_row(st: &Rc<UiState>, focus_mode_cur: &str, connected: bool) -> BoxedWidget {
    let focus_idx = if focus_mode_cur == "manual" { 1 } else { 0 };
    let st_fm = st.clone();
    let seg_focus = SegmentedControl::new(focus_idx, move |idx| {
        if !connected {
            return;
        }
        if idx == 1 {
            // Se parte de donde estaba el automático
            if let Some(now) = page_pro::live(&st_fm) {
                st_fm.ctl_focus_dist.set(now.focus);
            }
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

    Box::new(
        Flex::row()
            .full_width()
            .min_width(0.0)
            .gap(8.0)
            .align(Align::Center)
            .child(Box::new(seg_focus))
            .child(Box::new(btn_refocus)),
    )
}

fn focus_dist_row(
    st: &Rc<UiState>,
    lens_caps: &Value,
    connected: bool,
    t: &UpliftoTokens,
) -> BoxedWidget {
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
    Box::new(
        Flex::row()
            .full_width()
            .min_width(0.0)
            .gap(10.0)
            .align(Align::Center)
            .child(Box::new(sl_focus))
            .child(Box::new(
                RawText::new(
                    page_pro::focus_text(
                        focus_dist,
                        lens_caps
                            .get("min_focus_dist")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(10.0),
                    ),
                    t.ink_2,
                    12.0,
                )
                .width(48.0)
                .flex_shrink(0.0),
            )),
    )
}

fn antibanding_control(st: &Rc<UiState>, connected: bool, t: &UpliftoTokens) -> BoxedWidget {
    // Anti-parpadeo (50 Hz Argentina / 60 Hz)
    let ab_cur = st.ctl_antibanding.borrow().clone();
    let ab_idx = match ab_cur.as_str() {
        "50hz" => 1,
        "60hz" => 2,
        "off" => 3,
        _ => 0,
    };
    let st_ab = st.clone();
    widgets::choices(
        &["Auto", "50 Hz", "60 Hz", "Apagado"],
        Some(ab_idx),
        move |idx| {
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
        },
        t,
    )
}

fn noise_control(st: &Rc<UiState>, connected: bool, t: &UpliftoTokens) -> BoxedWidget {
    let nr_cur = st.ctl_nr_mode.borrow().clone();
    let nr_idx = match nr_cur.as_str() {
        "hq" => 1,
        "off" => 2,
        _ => 0,
    };
    let st_nr = st.clone();
    widgets::choices(
        &["Rápida", "Alta", "Apagado"],
        Some(nr_idx),
        move |idx| {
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
        },
        t,
    )
}

fn torch_checkbox(
    st: &Rc<UiState>,
    lens_caps: &Value,
    connected: bool,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let has_flash = lens_caps
        .get("has_flash")
        .and_then(|v| v.as_bool())
        .unwrap_or(!st.ctl_lens_front.get());
    let st_torch = st.clone();
    widgets::labeled_checkbox(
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
    )
}

fn stabilization_checkbox(st: &Rc<UiState>, connected: bool, t: &UpliftoTokens) -> BoxedWidget {
    let st_stab = st.clone();
    widgets::labeled_checkbox(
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
    )
}
