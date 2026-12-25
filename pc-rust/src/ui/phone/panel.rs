//! Panel de control remoto del teléfono y filas de calidad, balance de blancos y micrófono.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::Flex;
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, SegmentedControl, Select};
use serde_json::{json, Value};

use crate::ui::theme::UpliftoTokens;
use crate::ui::{page_camera, widgets, UiState};

use super::{by_itself, is_connected, phone_name, quality, send_cam_adv, send_cmd, HOT_C};

/// Fila «Calidad» y lo que el celular eligió. None con una app del celular anterior.
pub fn quality_rows(st: &Rc<UiState>, t: &UpliftoTokens) -> Option<Vec<BoxedWidget>> {
    let current = quality(st)?;
    const MODES: [&str; 3] = ["auto", "sharp", "manual"];
    let st_q = st.clone();
    let pick = SegmentedControl::new(
        MODES.iter().position(|m| *m == current).unwrap_or(0),
        move |idx| {
            let mode = MODES[idx.min(2)];
            if let Some(cfg) = st_q.ctl_cfg.borrow_mut().as_object_mut() {
                cfg.insert("quality".to_string(), json!(mode));
            }
            if mode != "manual" {
                page_camera::use_auto_output(&st_q);
            }
            send_cmd(
                &st_q,
                json!({"cmd": "camera", "action": "set", "quality": mode}),
            );
            st_q.bump();
        },
    )
    .option("Automático")
    .option("Más nitidez")
    .option("Manual");
    let chosen = st
        .ctl_phone_state
        .borrow()
        .get("cam_auto")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let hint = match current.as_str() {
        "manual" => None,
        _ if chosen.is_empty() => None,
        "sharp" => Some(format!("Ahora: {chosen}.")),
        _ => Some(format!("Recomendado. Ahora: {chosen}.")),
    };
    Some(vec![widgets::form_row(
        "Calidad",
        Box::new(pick),
        hint.as_deref(),
        t,
    )])
}

/// Panel «Control desde la PC»: datos del teléfono, batería y pantalla negra.
pub fn build_panel(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let connected = is_connected(st);
    let name = phone_name(st);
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

    phone_children.extend(overheat_rows(st, &pstate, connected, t));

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

    if !connected {
        phone_children.push(widgets::note_text(
            "En la app del celular tocá «Activar control remoto». Para iniciar algo desde cero, la app tiene que estar abierta.",
            t,
        ));
    }
    if !res_txt.is_empty() {
        phone_children.push(widgets::status_text(&res_st, &res_txt, t));
    }

    widgets::section("Control desde la PC", vec![badge], phone_children, t)
}

fn overheat_rows(
    st: &Rc<UiState>,
    pstate: &Value,
    connected: bool,
    t: &UpliftoTokens,
) -> Vec<BoxedWidget> {
    // La batería está siempre arriba; acá solo aparece la salida si se recalienta
    let hot = pstate
        .get("battery")
        .and_then(|b| b.get("temp_c"))
        .and_then(|v| v.as_f64())
        .filter(|c| connected && !by_itself(st) && *c >= HOT_C);
    let Some(c) = hot else {
        return Vec::new();
    };
    let st_cool = st.clone();
    vec![
        widgets::status_text("warn", &format!("△ El teléfono está a {c:.0} °C."), t),
        Box::new(Flex::row().child(Box::new(Button::styled(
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
                        "quality": "manual",
                        "height": 1080,
                        "fps": 30,
                        "bitrate_profile": "eco"
                    }),
                );
            },
        )))),
    ]
}

/// Balance de blancos del teléfono; `can_mix` agrega el manual, en kelvin.
pub fn white_balance_row(st: &Rc<UiState>, can_mix: bool, t: &UpliftoTokens) -> BoxedWidget {
    const MODES: [(&str, &str); 7] = [
        ("auto", "Auto"),
        ("daylight", "Día"),
        ("cloudy", "Nublado"),
        ("incandescent", "Tungsteno"),
        ("fluorescent", "Fluorescente"),
        ("shade", "Sombra"),
        ("manual", "Manual"),
    ];
    let offered = &MODES[..if can_mix { 7 } else { 6 }];
    let current = offered
        .iter()
        .position(|m| m.0 == *st.ctl_wb.borrow())
        .unwrap_or(0);
    let pick = |first: usize, modes: &[(&str, &str)]| {
        let labels: Vec<&str> = modes.iter().map(|m| m.1).collect();
        let st_wb = st.clone();
        let on_select = move |idx: usize| {
            if !is_connected(&st_wb) {
                return;
            }
            *st_wb.ctl_wb.borrow_mut() = MODES[first + idx].0.to_string();
            send_cam_adv(&st_wb);
            st_wb.bump();
        };
        let row = widgets::choices(
            &labels,
            current.checked_sub(first).filter(|i| *i < modes.len()),
            on_select,
            t,
        );
        Box::new(Flex::row().full_width().min_width(0.0).child(row)) as BoxedWidget
    };
    // En dos renglones a propósito: si los parte la ventana, el de abajo sale cortado
    let (top, bottom) = offered.split_at(4);
    let both = Flex::column()
        .grow(1.0)
        .basis(0.0)
        .min_width(0.0)
        .height(68.0)
        .gap(6.0)
        .child(pick(0, top))
        .child(pick(4, bottom));
    widgets::form_row("Bal. blancos", Box::new(both), None, t)
}

/// Entrada del micrófono del teléfono.
pub fn mic_input_row(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let connected = is_connected(st);
    let hello = st.control.hello();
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

    widgets::form_row("Entrada", Box::new(sel_mic), None, t)
}

/// Modo de envío del micrófono del teléfono.
pub fn mic_mode_row(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let connected = is_connected(st);
    let audio_mode = st.ctl_audio_mode.borrow().clone();
    let by_usb = st.control.peer().starts_with("127.");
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

    widgets::form_row(
        "Envío",
        Box::new(seg_mode),
        Some(if by_usb && audio_mode == "udp" {
            "Por USB no hay UDP: el teléfono manda Opus por TCP."
        } else {
            "PCM: máxima calidad. Opus TCP: ~10 veces menos datos. Opus UDP: menor demora (solo por WiFi)."
        }),
        t,
    )
}

/// Lo que se muestra en lugar de los controles cuando el teléfono no dejó que la PC lo maneje.
pub fn missing_note(t: &UpliftoTokens) -> BoxedWidget {
    widgets::status_text(
        "warn",
        "△ Para manejarlo desde acá, abrí la app en el teléfono y tocá «Activar control remoto».",
        t,
    )
}
