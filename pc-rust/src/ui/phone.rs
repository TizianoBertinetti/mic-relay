//! Control del teléfono desde la PC: estado que informa, comandos y los controles que usan
//! las páginas de Cámara y Micrófono.

use serde_json::{json, Value};

use crate::ui::UiState;

mod camera;
mod panel;

pub use camera::camera_rows;
pub use panel::{
    build_panel, mic_input_row, mic_mode_row, missing_note, quality_rows, white_balance_row,
};

const MAX_JPEG_HEIGHT: u32 = 1440;
/// Desde esta temperatura se avisa y se ofrece bajar la calidad.
const HOT_C: f64 = 43.0;

pub fn active_camera_caps(st: &UiState) -> Value {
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

    st.ctl_mic_keys.borrow_mut().clear();
    on_mics(st, &data["mics"]);
    fill_sizes(st, None, None);
}

/// Lista de micrófonos del teléfono. El elegido sigue elegido si todavía está; si no, Automático.
pub fn on_mics(st: &UiState, mics: &Value) {
    let mut keys = vec![String::new()];
    keys.extend(mics.as_array().into_iter().flatten().map(|m| m["key"].as_str().unwrap_or("").to_string()));
    let chosen = st.ctl_mic_keys.borrow().get(st.ctl_mic_ctrl.peek_selected()).cloned().unwrap_or_default();
    let idx = keys.iter().position(|k| *k == chosen).unwrap_or(0);
    *st.ctl_mic_keys.borrow_mut() = keys;
    st.ctl_mic_ctrl.select(idx);
}

/// El teléfono tiene el parlante iniciado (conectado o tratando de conectarse).
fn speaker_wanted(phone_state: &Value) -> bool {
    matches!(phone_state["spk"]["phase"].as_str(), Some(p) if !p.is_empty() && p != "IDLE")
}

pub fn on_phone_state(st: &UiState, data: Value) {
    let cfg = data.get("cfg").cloned().unwrap_or(Value::Null);
    let speaker_before = speaker_wanted(&st.ctl_phone_state.borrow());
    let speaker_now = speaker_wanted(&data);
    *st.ctl_phone_state.borrow_mut() = data;
    // «Iniciar parlante» en el teléfono alcanza: si la PC no lo tenía abierto, el teléfono se quedaba
    // en «Conectando». Solo al pedirlo, así apagarlo en la PC no lo vuelve a prender.
    if speaker_now && !speaker_before && st.speaker.state() == "stopped" {
        st.settings.borrow_mut().speaker_enabled = true;
        st.schedule_save();
        st.start_speaker();
        st.refresh_tray();
    }

    if cfg != *st.ctl_cfg.borrow() && cfg.is_object() {
        apply_cfg(st, cfg);
    }
}

fn apply_cfg(st: &UiState, cfg: Value) {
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

    let mic_key = cfg.get("mic_key").and_then(|v| v.as_str()).unwrap_or("");
    let idx = st
        .ctl_mic_keys
        .borrow()
        .iter()
        .position(|k| k == mic_key)
        .unwrap_or(0);
    st.ctl_mic_ctrl.select(idx);

    apply_cam_controls_cfg(st, &cfg);
}

fn apply_cam_controls_cfg(st: &UiState, cfg: &Value) {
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
    let number = |key: &str, default: i64| cfg.get(key).and_then(|v| v.as_i64()).unwrap_or(default);
    st.ctl_shutter_us.set(number("shutter_us", 0));
    st.ctl_wb_k.set(number("wb_k", 5000) as i32);
    st.ctl_wb_tint.set(number("wb_tint", 0) as i32);
    st.ctl_awb_lock
        .set(cfg.get("awb_lock").and_then(|v| v.as_bool()).unwrap_or(false));
    if let Some(bs) = cfg.get("black_screen").and_then(|v| v.as_bool()) {
        st.ctl_black_screen.set(bs);
    }
}

/// Resoluciones que ofrece el lente elegido con el formato y el códec actuales:
/// (ancho, alto, cuadros/s máximos).
fn offered_sizes(st: &UiState) -> Vec<(u32, u32, u32)> {
    let lens_caps = active_camera_caps(st);
    let list = |name: &str| {
        lens_caps
            .get(name)
            .and_then(|v| v.as_array())
            .filter(|a| !a.is_empty())
    };
    let is_43 = st.ctl_aspect.borrow().as_str() == "4:3";
    let is_jpeg = st.ctl_codec.borrow().as_str() == "jpeg";
    let sizes = if is_43 { list("sizes_4_3") } else { None }.or_else(|| list("sizes"));
    let number = |v: &Value, default: u64| v.as_u64().unwrap_or(default) as u32;
    sizes
        .into_iter()
        .flatten()
        .filter_map(|item| match item.as_array()?.as_slice() {
            [w, h, fps, ..] => Some((number(w, 0), number(h, 0), number(fps, 30))),
            _ => None,
        })
        .filter(|(_, h, _)| !is_jpeg || *h <= MAX_JPEG_HEIGHT)
        .collect()
}

fn fill_sizes(st: &UiState, select_height: Option<u32>, select_fps: Option<u32>) {
    let sizes = offered_sizes(st);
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

    let lens_caps = active_camera_caps(st);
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

pub fn send_cmd(st: &UiState, msg: Value) {
    let sent = st.control.send(&without_quality_fields(st, msg));
    warn_if_offline(st, sent);
}

/// Resolución, fps y códec no viajan cuando los maneja el teléfono.
fn without_quality_fields(st: &UiState, mut msg: Value) -> Value {
    if msg["cmd"] == "camera" && msg.get("quality").is_none() && by_itself(st) {
        if let Some(fields) = msg.as_object_mut() {
            for key in ["height", "fps", "codec"] {
                fields.remove(key);
            }
        }
    }
    msg
}

fn warn_if_offline(st: &UiState, sent: bool) {
    if !sent {
        *st.ctl_result.borrow_mut() = (
            "error".to_string(),
            "× No hay un teléfono conectado al control.".to_string(),
        );
        st.show_message("error", "No hay un teléfono conectado al control.");
        st.bump();
    }
}

/// Modo de calidad del celular («auto», «sharp» o «manual»); None si su app es anterior y no lo tiene.
pub fn quality(st: &UiState) -> Option<String> {
    st.ctl_cfg.borrow().get("quality")?.as_str().map(str::to_string)
}

/// Quien maneja la calidad es el celular: la resolución, los fps y el códec de la PC no valen.
fn by_itself(st: &UiState) -> bool {
    quality(st).is_some_and(|q| q != "manual")
}

pub fn send_cam_adv(st: &UiState) {
    let (front, height, fps, codec) = cam_params(st);
    let camera_id = st.ctl_camera_id.borrow().clone();
    let aspect = st.ctl_aspect.borrow().clone();
    let msg = without_quality_fields(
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
            "shutter_us": st.ctl_shutter_us.get(),
            "awb_lock": st.ctl_awb_lock.get(),
            "wb_k": st.ctl_wb_k.get(),
            "wb_tint": st.ctl_wb_tint.get(),
        }),
    );
    warn_if_offline(st, st.control.send_adjust(&msg));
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

pub fn is_connected(st: &UiState) -> bool {
    st.control.state() == "connected"
}

/// Nombre del teléfono conectado al control; vacío si no hay ninguno.
pub fn phone_name(st: &UiState) -> String {
    st.control
        .hello()
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Batería y temperatura que informa el teléfono, y si conviene avisar.
pub fn battery(st: &UiState) -> Option<(String, bool)> {
    battery_text(st.ctl_phone_state.borrow().get("battery")?)
}

fn battery_text(b: &Value) -> Option<(String, bool)> {
    let pct = b.get("pct")?.as_i64().filter(|p| (0..=100).contains(p))?;
    let charging = b.get("charging").and_then(|v| v.as_bool()).unwrap_or(false);
    // 0 es lo que manda Android cuando no la conoce
    let temp = b.get("temp_c").and_then(|v| v.as_f64()).filter(|c| *c > 1.0);
    let mut txt = format!("{pct} %");
    if charging {
        txt.push_str(" cargando");
    }
    if let Some(c) = temp {
        txt.push_str(&format!(" · {c:.0} °C"));
    }
    Some((txt, (pct <= 15 && !charging) || temp.is_some_and(|c| c >= HOT_C)))
}

/// Fase que informa el teléfono para un canal (`cam`, `mic` o `spk`).
pub fn channel_phase(st: &UiState, channel: &str) -> Option<String> {
    if !is_connected(st) {
        return None;
    }
    let ps = st.ctl_phone_state.borrow();
    let phase = ps.get(channel)?.get("phase").and_then(|v| v.as_str()).unwrap_or("");
    Some(if phase.is_empty() { "IDLE" } else { phase }.to_string())
}

pub fn camera_label(st: &UiState) -> String {
    let cams = st.ctl_cameras.borrow();
    cams.get(st.ctl_cam_ctrl.peek_selected())
        .and_then(|c| c.get("label"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn mic_params(st: &UiState) -> (String, String) {
    let mode = st.ctl_audio_mode.borrow().clone();
    let key = st
        .ctl_mic_keys
        .borrow()
        .get(st.ctl_mic_ctrl.peek_selected())
        .cloned()
        .unwrap_or_default();
    (mode, key)
}

pub fn start_camera(st: &UiState) {
    let (f, h, fps, c) = cam_params(st);
    let cid = st.ctl_camera_id.borrow().clone();
    send_cmd(
        st,
        json!({"cmd": "camera", "action": "start", "camera_id": cid, "front": f, "height": h, "fps": fps, "codec": c}),
    );
}

pub fn start_mic(st: &UiState) {
    let (mode, mic) = mic_params(st);
    send_cmd(st, json!({"cmd": "mic", "action": "start", "mode": mode, "mic": mic}));
}

pub fn start_speaker(st: &UiState) {
    send_cmd(st, json!({"cmd": "speaker", "action": "start"}));
}

pub fn stop(st: &UiState, cmd: &str) {
    send_cmd(st, json!({"cmd": cmd, "action": "stop"}));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_telefono_pide_el_parlante() {
        let phase = |p: &str| speaker_wanted(&json!({"spk": {"phase": p}}));
        assert!(phase("CONNECTING") && phase("RETRYING"));
        assert!(!phase("IDLE") && !phase("") && !speaker_wanted(&Value::Null));
    }

    #[test]
    fn bateria_con_y_sin_temperatura() {
        let txt = |v| battery_text(&v);
        assert_eq!(
            txt(json!({"pct": 80, "charging": false, "temp_c": 31.4})),
            Some(("80 % · 31 °C".to_string(), false))
        );
        assert_eq!(
            txt(json!({"pct": 80, "charging": true, "temp_c": 0.0})),
            Some(("80 % cargando".to_string(), false))
        );
    }

    #[test]
    fn bateria_avisa_por_poca_carga_o_calor() {
        let warn = |v| battery_text(&v).map(|(_, w)| w);
        assert_eq!(warn(json!({"pct": 12})), Some(true));
        assert_eq!(warn(json!({"pct": 12, "charging": true})), Some(false));
        assert_eq!(warn(json!({"pct": 90, "temp_c": 44.0})), Some(true));
    }

    #[test]
    fn bateria_desconocida_no_se_muestra() {
        assert_eq!(battery_text(&json!({"pct": -1})), None);
        assert_eq!(battery_text(&json!({})), None);
    }
}
