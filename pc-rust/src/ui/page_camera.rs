//! Cámara: la imagen del visor, sus botones y los ajustes del teléfono y de la PC.

use std::rc::Rc;
use std::sync::Arc;

use creamui::core::{BoxedWidget, Styled, TextAlign};
use creamui::image::{Image, ImageFit};
use creamui::widgets::layout::{Align, Flex, Justify};
use creamui::widgets::raw::RawText;
use creamui::widgets::{
    Button, ButtonSize, ButtonState, ButtonVariant, SegmentedControl, Slider, TextInput,
};

use crate::ui::theme::UpliftoTokens;
use crate::background::{Backdrop, Status};
use crate::settings::Settings;
use crate::ui::{page_pro, phone, widgets, UiState, OBS_URL};
use crate::{sharpen, video};

/// La imagen de la cámara con alto fijo.
pub fn preview(st: &Rc<UiState>, t: &UpliftoTokens, preview_h: f32) -> BoxedWidget {
    let _ = st.cam_frame_id.get();
    let paused = st.video.is_paused();
    let hidden = st.settings.borrow().cam_hide_preview;
    let frame = Flex::row()
        .full_width()
        .min_width(0.0)
        .height(preview_h)
        .shrink(0.0)
        .background(t.preview_bg)
        .corner_radius(4.0)
        .align(Align::Center)
        .justify(Justify::Center);

    if !hidden {
        if let Some((_, img)) = st.cam_preview.borrow().as_ref() {
            return Box::new(
                frame
                    .child(Box::new(
                        Image::new(img.clone())
                            .fit(ImageFit::Contain)
                            .width("100%")
                            .height("100%"),
                    ))
                    .child(widgets::viewfinder_corners(t)),
            );
        }
    }
    let text = if hidden {
        "Vista previa oculta (ahorra CPU)"
    } else if paused {
        "Cámara en pausa: se ve la imagen «Sin señal»"
    } else {
        "Sin señal del teléfono"
    };
    Box::new(
        frame
            .child(Box::new(
                RawText::new(text, t.preview_ink, 13.0).text_align(TextAlign::Center),
            ))
            .child(widgets::viewfinder_corners(t)),
    )
}

/// Pausar, congelar y sacar una foto: van debajo de la imagen.
pub fn stage_buttons(st: &Rc<UiState>) -> BoxedWidget {
    let paused = st.video.is_paused();
    let frozen = st.video.is_frozen();

    let st_pause = st.clone();
    let btn_pause = Button::styled(
        if paused { ButtonVariant::Primary } else { ButtonVariant::Secondary },
        ButtonSize::Sm,
        if paused { "Reanudar" } else { "Pausar" },
        ButtonState::Normal,
        move || {
            let next = !st_pause.video.is_paused();
            st_pause.video.set_paused(next);
            if next {
                *st_pause.cam_preview.borrow_mut() = None;
            }
            st_pause.bump();
        },
    );

    let st_freeze = st.clone();
    let btn_freeze = Button::styled(
        if frozen { ButtonVariant::Primary } else { ButtonVariant::Secondary },
        ButtonSize::Sm,
        if frozen { "Descongelar" } else { "Congelar" },
        ButtonState::Normal,
        move || {
            let next = !st_freeze.video.is_frozen();
            st_freeze.video.set_frozen(next);
            st_freeze.bump();
        },
    );

    let st_snap = st.clone();
    let btn_snap = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "Sacar foto",
        ButtonState::Normal,
        move || match st_snap.video.save_snapshot() {
            Ok(path) => {
                let msg = format!("Foto guardada: {}", path.display());
                st_snap.add_log("ok", &msg);
                st_snap.show_message("ok", "Foto guardada en Imágenes/MicRelay");
            }
            Err(e) => {
                st_snap.show_message("warn", &e);
            }
        },
    );

    Box::new(
        Flex::row()
            .full_width()
            .min_width(0.0)
            .gap(8.0)
            .child(Box::new(btn_pause))
            .child(Box::new(btn_freeze))
            .child(Box::new(btn_snap)),
    )
}

/// Pone el fondo guardado. Falla si la imagen elegida no se puede abrir: queda el original.
pub fn apply_background(video: &video::VideoEngine, s: &Settings) -> Result<(), String> {
    let backdrop = match s.cam_background.as_str() {
        "blur" => Backdrop::Blur,
        "color" => Backdrop::Color(s.cam_bg_color),
        "image" if !s.cam_bg_image.trim().is_empty() => match image::open(s.cam_bg_image.trim()) {
            Ok(img) => Backdrop::Image(Arc::new(img)),
            Err(e) => {
                // Quien elige una imagen quiere tapar lo que hay atrás: sin ella se desenfoca, no se muestra
                video.set_background(Backdrop::Blur);
                return Err(format!("No se pudo abrir la imagen de fondo, se desenfoca: {e}"));
            }
        },
        _ => Backdrop::Original,
    };
    video.set_background(backdrop);
    Ok(())
}

/// Fondo de la cámara: qué poner detrás y, según el caso, de qué color o qué imagen.
fn background_rows(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    const KINDS: [&str; 4] = ["original", "blur", "color", "image"];
    const COLORS: [(&str, [u8; 3]); 5] =
        [("Verde", [0, 177, 64]), ("Azul", [0, 71, 187]), ("Gris", [96, 96, 96]), ("Blanco", [240, 240, 240]), ("Negro", [0, 0, 0])];
    let s = st.settings.borrow().clone();
    let change = |st: &Rc<UiState>, edit: &dyn Fn(&mut Settings)| {
        edit(&mut st.settings.borrow_mut());
        if let Err(e) = apply_background(&st.video, &st.settings.borrow()) {
            st.show_message("error", &e);
        }
        st.schedule_save();
        st.bump();
    };
    let st_kind = st.clone();
    let pick = widgets::choices(
        &["Original", "Desenfocado", "Color", "Imagen"],
        KINDS.iter().position(|k| *k == s.cam_background).or(Some(0)),
        move |idx| change(&st_kind, &|s| s.cam_background = KINDS[idx].to_string()),
        t,
    );
    let mut rows = vec![widgets::form_row("Fondo", pick, None, t)];
    match s.cam_background.as_str() {
        "color" => {
            let st_color = st.clone();
            let pick = widgets::choices(
                &COLORS.map(|c| c.0),
                COLORS.iter().position(|c| c.1 == s.cam_bg_color),
                move |idx| change(&st_color, &|s| s.cam_bg_color = COLORS[idx].1),
                t,
            );
            rows.push(widgets::form_row("Color", pick, None, t));
        }
        "image" => {
            let input = TextInput::controlled(&st.cam_bg_path_ctrl)
                .placeholder("Ruta de una imagen PNG o JPG")
                .width("100%")
                .min_width(0.0)
                .flex_grow(1.0)
                .flex_shrink(1.0);
            let st_img = st.clone();
            let use_it = Button::styled(ButtonVariant::Secondary, ButtonSize::Sm, "Usar", ButtonState::Normal, move || {
                // «Copiar como ruta de acceso» del Explorador la deja entre comillas
                let path = st_img.cam_bg_path_ctrl.value().trim().trim_matches('"').to_string();
                change(&st_img, &|s| s.cam_bg_image = path.clone());
            });
            let row = Flex::row().full_width().min_width(0.0).gap(8.0).child(Box::new(input)).child(Box::new(use_it));
            rows.push(widgets::form_row("Archivo", Box::new(row), None, t));
        }
        _ => {}
    }
    match st.video.background_status() {
        Some(Status::Loading) => rows.push(widgets::status_text("idle", "Preparando el recorte de la persona…", t)),
        Some(Status::Failed(e)) => {
            rows.push(widgets::status_text("warn", &format!("△ No se puede separar el fondo en esta PC: se ve el original. {e}"), t));
        }
        Some(Status::Stopped(e)) => {
            rows.push(widgets::status_text("warn", &format!("△ El recorte de la persona se cortó y la imagen quedó tapada. Elegí «Original» y volvé a poner el fondo. {e}"), t));
        }
        _ => {}
    }
    rows
}

/// Fps de la cámara virtual según lo guardado (0 es automático).
pub fn apply_out_fps(video: &video::VideoEngine, s: &Settings) {
    match s.cam_out_fps {
        0 => video.set_out_fps(s.cam_auto_fps, true),
        fps => video.set_out_fps(fps, false),
    }
}

/// Al elegir una calidad automática, la salida y la nitidez de la PC también pasan a automático.
pub fn use_auto_output(st: &UiState) {
    let s = {
        let mut s = st.settings.borrow_mut();
        (s.cam_out_height, s.cam_out_fps, s.cam_sharpness) = (0, 0, sharpen::AUTO);
        s.clone()
    };
    st.video.set_out_height(0);
    apply_out_fps(&st.video, &s);
    st.video.set_look(s.cam_look, s.cam_sharpness);
    st.schedule_save();
}

/// Lo que más se toca: lente, resolución, zoom y si se muestra como webcam.
pub fn basic(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let mut rows = if phone::is_connected(st) {
        let r = phone::camera_rows(st, t);
        let mut rows = vec![r.lens];
        rows.extend(phone::quality_rows(st, t).unwrap_or_default());
        rows.extend(background_rows(st, t));
        if phone::quality(st).is_none_or(|q| q == "manual") {
            rows.extend([r.resolution, r.fps]);
        }
        rows.extend([r.quick_zoom, r.zoom, r.focus]);
        rows.extend(r.focus_dist);
        rows.push(r.torch);
        rows
    } else {
        let mut rows = vec![phone::missing_note(t)];
        rows.extend(background_rows(st, t));
        rows
    };
    let notice = st.status.borrow().cam_notice.clone();
    if !notice.is_empty() {
        rows.push(widgets::status_text("warn", &format!("△ {notice}"), t));
    }
    let st_vcam = st.clone();
    rows.push(widgets::labeled_checkbox(
        "Mostrarla como webcam (OBS Virtual Camera)",
        st.settings.borrow().vcam_enabled,
        true,
        move |enabled| st_vcam.enable_vcam(enabled),
        t,
    ));
    let (avail, reason) = video::vcam_available();
    let err = st.status.borrow().vcam_error.clone();
    if !err.is_empty() {
        rows.push(widgets::status_text("error", &format!("× {err}"), t));
        let st_retry = st.clone();
        rows.push(Box::new(Flex::row().child(Box::new(Button::styled(
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            "Probar de nuevo",
            ButtonState::Normal,
            move || st_retry.enable_vcam(true),
        )))));
    } else if !avail {
        let st_obs = st.clone();
        rows.push(widgets::status_text("warn", &format!("△ {reason}"), t));
        rows.push(Box::new(Flex::row().child(Box::new(Button::styled(
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            "Descargar OBS Studio",
            ButtonState::Normal,
            move || st_obs.open_url(OBS_URL),
        )))));
    }
    rows
}

/// El resto, en dos pestañas.
pub fn more(st: &Rc<UiState>, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    let s = st.settings.borrow().clone();

    let st_grid = st.clone();
    let chk_grid = widgets::labeled_checkbox(
        "Grilla de tercios",
        s.cam_grid,
        true,
        move |v| {
            st_grid.settings.borrow_mut().cam_grid = v;
            st_grid.preview_id.set(0);
            st_grid.schedule_save();
            st_grid.bump();
        },
        t,
    );

    let st_hide = st.clone();
    let chk_hide = widgets::labeled_checkbox(
        "Ocultar vista previa (ahorra CPU)",
        s.cam_hide_preview,
        true,
        move |v| {
            st_hide.settings.borrow_mut().cam_hide_preview = v;
            if v {
                *st_hide.cam_preview.borrow_mut() = None;
            } else {
                st_hide.preview_id.set(0);
            }
            st_hide.schedule_save();
            st_hide.bump();
        },
        t,
    );

    // --- Imagen ---
    let rot_idx = match s.cam_rotation {
        90 => 1,
        180 => 2,
        270 => 3,
        _ => 0,
    };
    let st_rot = st.clone();
    let seg_rot = widgets::choices(
        &["0°", "90°", "180°", "270°"],
        Some(rot_idx),
        move |idx| {
        let deg = match idx {
            1 => 90,
            2 => 180,
            3 => 270,
            _ => 0,
        };
        st_rot.video.set_rotation(deg);
        st_rot.settings.borrow_mut().cam_rotation = deg;
        st_rot.schedule_save();
        st_rot.bump();
    },
        t,
    );

    const HEIGHTS: [u32; 5] = [0, 720, 1080, 1440, 2160];
    let st_out = st.clone();
    let seg_out = widgets::choices(
        &["Automático", "720p", "1080p", "1440p", "4K"],
        HEIGHTS.iter().position(|&h| h == s.cam_out_height),
        move |idx| {
            let h = HEIGHTS[idx];
            let mut s = st_out.settings.borrow().clone();
            s.cam_out_height = h;
            if h == 2160 {
                s.cam_out_fps = 30;
            }
            st_out.video.set_out_height(h);
            apply_out_fps(&st_out.video, &s);
            *st_out.settings.borrow_mut() = s;
            st_out.schedule_save();
            st_out.bump();
        },
        t,
    );

    const FPS: [u32; 3] = [0, 30, 60];
    let st_fps = st.clone();
    let seg_fps = widgets::choices(
        // 4K a 60 no entra: decodificar y achicar un cuadro tarda más que los 16,7 ms que hay
        if s.cam_out_height == 2160 { &["30 fps"] } else { &["Automático", "30 fps", "60 fps"] },
        if s.cam_out_height == 2160 { Some(0) } else { FPS.iter().position(|&f| f == s.cam_out_fps) },
        move |idx| {
            if st_fps.settings.borrow().cam_out_height == 2160 {
                return;
            }
            st_fps.settings.borrow_mut().cam_out_fps = FPS[idx];
            apply_out_fps(&st_fps.video, &st_fps.settings.borrow());
            st_fps.schedule_save();
            st_fps.bump();
        },
        t,
    );

    let st_mir = st.clone();
    let chk_mirror = widgets::labeled_checkbox(
        "Espejar la imagen",
        s.cam_mirror,
        true,
        move |val| {
            st_mir.video.set_mirror(val);
            st_mir.settings.borrow_mut().cam_mirror = val;
            st_mir.schedule_save();
            st_mir.bump();
        },
        t,
    );

    // --- Salidas ---
    let st_link = st.clone();
    let chk_link = widgets::labeled_checkbox(
        "Habilitar el enlace",
        s.obs_link_enabled,
        true,
        move |enabled| {
            let port = st_link.settings.borrow().obs_link_port;
            st_link.settings.borrow_mut().obs_link_enabled = enabled;
            st_link.schedule_save();
            if let Err(e) = st_link.video.set_http(enabled, port) {
                st_link.show_message("error", &e);
            }
            st_link.bump();
        },
        t,
    );

    let url = format!("http://127.0.0.1:{}/", s.obs_link_port);
    let st_cp = st.clone();
    let copy_link = widgets::copy_field(
        &url,
        move |txt| st_cp.copy_to_clipboard(&txt, "Enlace copiado al portapapeles"),
        t,
    );

    let st_idle_apply = st.clone();
    let btn_idle_apply = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "Aplicar",
        ButtonState::Normal,
        move || {
            let path = st_idle_apply.cam_idle_path_ctrl.value().trim().trim_matches('"').to_string();
            match st_idle_apply.video.set_idle_image(&path) {
                Ok(()) => {
                    st_idle_apply.settings.borrow_mut().cam_idle_image = path;
                    st_idle_apply.schedule_save();
                    st_idle_apply.show_message("ok", "Imagen «Sin señal» actualizada");
                }
                Err(e) => {
                    st_idle_apply.show_message("error", &format!("No se pudo cargar imagen: {e}"));
                }
            }
            st_idle_apply.bump();
        },
    );

    let st_idle_clear = st.clone();
    let btn_idle_clear = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Restablecer",
        ButtonState::Normal,
        move || {
            st_idle_clear.cam_idle_path_ctrl.set_value(String::new());
            let _ = st_idle_clear.video.set_idle_image("");
            st_idle_clear.settings.borrow_mut().cam_idle_image.clear();
            st_idle_clear.schedule_save();
            st_idle_clear.show_message("ok", "Fondo «Sin señal» restablecido");
            st_idle_clear.bump();
        },
    );

    let idle_input = TextInput::controlled(&st.cam_idle_path_ctrl)
        .placeholder("Ruta a PNG/JPG personalizado (vacío = predeterminado)")
        .width("100%")
        .min_width(0.0);

    let webcam_panel = widgets::section(
        "Webcam de Windows",
        vec![],
        vec![
            widgets::form_row(
                "Tamaño",
                seg_out,
                Some("Automático usa 1080p, lo que mejor aceptan los programas. 1440p y 4K gastan más."),
                t,
            ),
            widgets::form_row(
                "Cuadros/s",
                seg_fps,
                Some(if s.cam_out_height == 2160 {
                    "En 4K no se llega a 60."
                } else {
                    "Automático sube a 60 si el celular los manda."
                }),
                t,
            ),
            widgets::note_text(
                "Discord, Meet, Zoom y juegos la ven como «OBS Virtual Camera». Si OBS está abierto con su propia cámara virtual, cerrala antes.",
                t,
            ),
        ],
        t,
    );
    let link_panel = widgets::section(
        "Enlace para OBS",
        vec![],
        vec![
            chk_link,
            copy_link,
            widgets::note_text(
                "En OBS: Fuentes, +, Navegador, y pegá el enlace (ancho 1280, alto 720).",
                t,
            ),
        ],
        t,
    );
    let idle_panel = widgets::section(
        "Imagen «Sin señal»",
        vec![],
        vec![
            widgets::form_row("Archivo", Box::new(idle_input), None, t),
            Box::new(
                Flex::row()
                    .full_width()
                    .min_width(0.0)
                    .gap(8.0)
                    .child(Box::new(btn_idle_apply))
                    .child(Box::new(btn_idle_clear)),
            ),
        ],
        t,
    );

    // --- Ajustes de imagen (PC) ---
    let slider_row = |norm: f32, label_txt: String, on_chg: Box<dyn Fn(f32)>| -> BoxedWidget {
        let sl = Slider::new(norm.clamp(0.0, 1.0), on_chg)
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
                .child(Box::new(sl))
                .child(Box::new(
                    RawText::new(label_txt, t.ink_2, 12.0)
                        .width(54.0)
                        .flex_shrink(0.0),
                )),
        )
    };

    // Tres encuadres guardados: aplicarlos, o pisar uno con el actual
    let names: Vec<&str> = s.cam_ptz_presets.iter().map(|p| p.name.as_str()).collect();
    let current = s.cam_ptz_presets.iter().position(|p| {
        s.cam_zoom_pct == p.zoom_pct && s.cam_pan_x == p.pan_x && s.cam_pan_y == p.pan_y
    });
    let st_p = st.clone();
    let ptz_apply_row = widgets::choices(
        &names,
        current,
        move |idx| {
            let Some(p) = st_p.settings.borrow().cam_ptz_presets.get(idx).cloned() else {
                return;
            };
            {
                let mut sg = st_p.settings.borrow_mut();
                sg.cam_zoom_pct = p.zoom_pct;
                sg.cam_pan_x = p.pan_x;
                sg.cam_pan_y = p.pan_y;
            }
            st_p.video.set_ptz(p.zoom_pct, p.pan_x, p.pan_y);
            if let Some(pro) = p.pro {
                page_pro::use_preset(&st_p, &pro);
            }
            st_p.schedule_save();
            st_p.bump();
        },
        t,
    );
    let st_sv = st.clone();
    let ptz_save_row = widgets::choices(
        &names,
        None,
        move |idx| {
            let pro = page_pro::to_preset(&st_sv);
            let name = {
                let mut sg = st_sv.settings.borrow_mut();
                let (z, px, py) = (sg.cam_zoom_pct, sg.cam_pan_x, sg.cam_pan_y);
                let Some(slot) = sg.cam_ptz_presets.get_mut(idx) else {
                    return;
                };
                slot.zoom_pct = z;
                slot.pan_x = px;
                slot.pan_y = py;
                slot.pro = Some(pro);
                slot.name.clone()
            };
            st_sv.schedule_save();
            st_sv.show_message("ok", &format!("Encuadre, color y ajustes Pro guardados en «{name}»"));
            st_sv.bump();
        },
        t,
    );

    let st_zoom = st.clone();
    let zoom_row = slider_row(
        (s.cam_zoom_pct - 100) as f32 / 200.0,
        format!("{} %", s.cam_zoom_pct),
        Box::new(move |v| {
            let pct = (100.0 + v * 200.0).round() as i32;
            st_zoom.video.set_zoom_pct(pct);
            st_zoom.settings.borrow_mut().cam_zoom_pct = pct;
            st_zoom.schedule_save();
            st_zoom.bump();
        }),
    );

    let st_px = st.clone();
    let pan_x_row = slider_row(
        (s.cam_pan_x + 100) as f32 / 200.0,
        format!("{:+}", s.cam_pan_x),
        Box::new(move |v| {
            let val = (v * 200.0 - 100.0).round() as i32;
            let py = {
                let mut sg = st_px.settings.borrow_mut();
                sg.cam_pan_x = val;
                sg.cam_pan_y
            };
            st_px.video.set_pan(val, py);
            st_px.schedule_save();
            st_px.bump();
        }),
    );

    let st_py = st.clone();
    let pan_y_row = slider_row(
        (s.cam_pan_y + 100) as f32 / 200.0,
        format!("{:+}", s.cam_pan_y),
        Box::new(move |v| {
            let val = (v * 200.0 - 100.0).round() as i32;
            let px = {
                let mut sg = st_py.settings.borrow_mut();
                sg.cam_pan_y = val;
                sg.cam_pan_x
            };
            st_py.video.set_pan(px, val);
            st_py.schedule_save();
            st_py.bump();
        }),
    );

    let st_fx_reset = st.clone();
    let btn_fx_reset = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Restablecer",
        ButtonState::Normal,
        move || {
            {
                let mut sg = st_fx_reset.settings.borrow_mut();
                sg.cam_zoom_pct = 100;
                sg.cam_pan_x = 0;
                sg.cam_pan_y = 0;
            }
            st_fx_reset.video.set_ptz(100, 0, 0);
            st_fx_reset.schedule_save();
            st_fx_reset.bump();
        },
    );

    let framing_panel = widgets::section(
        "Encuadre en la PC",
        vec![Box::new(btn_fx_reset)],
        vec![
            widgets::form_row("Usar", ptz_apply_row, None, t),
            widgets::form_row("Guardar actual en", ptz_save_row, Some("Guarda también el color y los ajustes Pro."), t),
            widgets::form_row("Zoom digital", zoom_row, None, t),
            widgets::form_row("Horizontal", pan_x_row, None, t),
            widgets::form_row("Vertical", pan_y_row, None, t),
            widgets::form_row(
                "Girar",
                seg_rot,
                Some("Se suma al giro automático según cómo sostengas el celular."),
                t,
            ),
            chk_mirror,
        ],
        t,
    );
    let viewer_panel = widgets::section("Visor", vec![], vec![chk_grid, chk_hide], t);
    let tab = st.cam_tab.get();
    let st_tab = st.clone();
    let tabs = SegmentedControl::new(tab, move |idx| st_tab.cam_tab.set(idx))
        .option("Encuadre")
        .option("Salida");
    let mut out: Vec<BoxedWidget> = vec![Box::new(tabs)];
    match tab {
        0 => out.extend([framing_panel, viewer_panel]),
        _ => {
            let (sw, sh) = st.video.source_size();
            let signal = if sw > 0 && sh > 0 {
                format!("{sw}×{sh} · {}", st.video.codec_name())
            } else {
                "Sin señal".to_string()
            };
            let mut stream = vec![widgets::form_row(
                "Señal",
                widgets::line(signal, t.ink, 12.5),
                None,
                t,
            )];
            if phone::is_connected(st) {
                let r = phone::camera_rows(st, t);
                stream.push(r.aspect);
                if phone::quality(st).is_none_or(|q| q == "manual") {
                    stream.push(r.codec);
                }
                stream.push(r.bitrate);
            }
            out.push(widgets::section("Transmisión", vec![], stream, t));
            out.extend([webcam_panel, link_panel, idle_panel]);
        }
    }
    out
}
