//! Página `03 Cámara`: vista previa 16:9, giro/espejo/resolución, OBS Virtual Camera y enlace MJPEG.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled, TextAlign};
use creamui::image::{Image, ImageFit};
use creamui::widgets::layout::{Align, Flex, Justify};
use creamui::widgets::raw::RawText;
use creamui::widgets::{
    Button, ButtonSize, ButtonState, ButtonVariant, SegmentedControl, Slider, TextInput,
};

use crate::ui::theme::UpliftoTokens;
use crate::ui::widgets;
use crate::ui::{UiState, OBS_URL};
use crate::video;

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, content_w: f32) -> BoxedWidget {
    let _ = st.cam_frame_id.get();
    let s = st.settings.borrow().clone();

    let preview_h = if content_w < 540.0 { 220.0 } else { 310.0 };

    // --- Vista previa ---
    let paused = st.video.is_paused();
    let frozen = st.video.is_frozen();
    let preview_box: BoxedWidget = if s.cam_hide_preview {
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .height(84.0)
                .background(t.preview_bg)
                .border(t.line_strong, 1.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .child(Box::new(
                    RawText::new("Vista previa oculta (ahorrando CPU/GPU)", t.preview_ink, 13.0)
                        .text_align(TextAlign::Center),
                )),
        )
    } else if let Some((_, img_data)) = st.cam_preview.borrow().as_ref() {
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .height(preview_h)
                .background(t.preview_bg)
                .border(t.line_strong, 1.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .child(Box::new(
                    Image::new(img_data.clone())
                        .fit(ImageFit::Contain)
                        .width("100%")
                        .height("100%"),
                )),
        )
    } else {
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .height(preview_h)
                .background(t.preview_bg)
                .border(t.line_strong, 1.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .child(Box::new(
                    RawText::new(
                        if paused {
                            "Cámara en pausa (mostrando imagen «Sin señal»)"
                        } else {
                            "Sin señal del teléfono"
                        },
                        t.preview_ink,
                        14.0,
                    )
                    .text_align(TextAlign::Center),
                )),
        )
    };

    let (sw, sh) = st.video.source_size();
    let cam_info = if sw > 0 && sh > 0 {
        let extra = if paused {
            " · EN PAUSA"
        } else if frozen {
            " · CONGELADA"
        } else {
            ""
        };
        format!(
            "Entrada {sw}×{sh} · {:.0} fps · {:.1} Mbps · {}{extra}",
            st.video.fps(),
            st.video.mbps(),
            st.video.codec_name()
        )
    } else {
        "Sin señal".to_string()
    };

    let st_pause = st.clone();
    let btn_pause = Button::styled(
        if paused { ButtonVariant::Primary } else { ButtonVariant::Secondary },
        ButtonSize::Sm,
        if paused { "Reanudar cámara" } else { "Pausar cámara" },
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
        if frozen { "Descongelar" } else { "Congelar cuadro" },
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
        "Capturar foto (PNG)",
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

    let st_grid = st.clone();
    let chk_grid = widgets::labeled_checkbox(
        "Grilla de tercios (3×3)",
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

    let st_hw = st.clone();
    let chk_hw = widgets::labeled_checkbox(
        "Decodificación GPU (Media Foundation, ideal 4K)",
        s.cam_hw_decode,
        true,
        move |v| {
            st_hw.settings.borrow_mut().cam_hw_decode = v;
            st_hw.video.set_hw_decode(v);
            st_hw.schedule_save();
            st_hw.show_message("ok", "Se aplicará al reconectar la cámara");
            st_hw.bump();
        },
        t,
    );

    let preview_panel = widgets::panel(
        "Vista previa",
        vec![],
        vec![
            preview_box,
            Box::new(
                RawText::new(&cam_info, t.ink_2, 12.5)
                    .width("100%")
                    .min_width(0.0),
            ),
            Box::new(
                Flex::row()
                    .full_width()
                    .min_width(0.0)
                    .gap(8.0)
                    .child(Box::new(btn_pause))
                    .child(Box::new(btn_freeze))
                    .child(Box::new(btn_snap)),
            ),
            chk_grid,
            chk_hide,
            chk_hw,
        ],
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
    let seg_rot = SegmentedControl::new(rot_idx, move |idx| {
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
    })
    .option("0°")
    .option("90°")
    .option("180°")
    .option("270°");

    let out_idx = if s.cam_out_height >= 1080 { 1 } else { 0 };
    let st_out = st.clone();
    let seg_out = SegmentedControl::new(out_idx, move |idx| {
        let h = if idx == 1 { 1080 } else { 720 };
        let reopen = st_out.settings.borrow().vcam_enabled;
        if reopen {
            st_out.video.set_vcam(false);
        }
        st_out.video.set_out_height(h);
        st_out.settings.borrow_mut().cam_out_height = h;
        st_out.schedule_save();
        if reopen {
            st_out.video.set_vcam(true);
        }
        st_out.bump();
    })
    .option("720p")
    .option("1080p");

    let fps_idx = if s.cam_out_fps >= 60 { 1 } else { 0 };
    let st_fps = st.clone();
    let seg_fps = SegmentedControl::new(fps_idx, move |idx| {
        let fps = if idx == 1 { 60 } else { 30 };
        let reopen = st_fps.settings.borrow().vcam_enabled;
        if reopen {
            st_fps.video.set_vcam(false);
        }
        st_fps.video.set_out_fps(fps);
        st_fps.settings.borrow_mut().cam_out_fps = fps;
        st_fps.schedule_save();
        if reopen {
            st_fps.video.set_vcam(true);
        }
        st_fps.bump();
    })
    .option("30 fps")
    .option("60 fps");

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

    let image_panel = widgets::panel(
        "Imagen",
        vec![],
        vec![
            widgets::form_row(
                "Girar",
                Box::new(seg_rot),
                Some("Se suma al giro automático según cómo sostengas el celular."),
                t,
            ),
            widgets::form_row(
                "Salida",
                Box::new(seg_out),
                Some("Tamaño de la webcam virtual. Se aplica la próxima vez que el teléfono inicie la cámara."),
                t,
            ),
            widgets::form_row(
                "Cuadros/s",
                Box::new(seg_fps),
                Some("Poné 60 si el celular manda 60 fps; con 30 se descarta la mitad."),
                t,
            ),
            chk_mirror,
        ],
        t,
    );

    // --- Salidas ---
    let st_obs = st.clone();
    let btn_obs = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Descargar OBS Studio",
        ButtonState::Normal,
        move || st_obs.open_url(OBS_URL),
    );

    let st_vcam = st.clone();
    let chk_vcam = widgets::labeled_checkbox(
        "Enviar a la cámara virtual (OBS Virtual Camera)",
        s.vcam_enabled,
        true,
        move |enabled| {
            st_vcam.settings.borrow_mut().vcam_enabled = enabled;
            st_vcam.schedule_save();
            st_vcam.video.set_vcam(enabled);
            if !enabled {
                st_vcam.status.borrow_mut().vcam_error.clear();
            }
            st_vcam.bump();
        },
        t,
    );

    let (avail, reason) = video::vcam_available();
    let err = &st.status.borrow().vcam_error;
    let vcam_badge = if st.video.vcam_running() {
        widgets::status_badge("Cámara virtual activa", "ok", t)
    } else if !err.is_empty() {
        widgets::status_badge(&err.chars().take(70).collect::<String>(), "error", t)
    } else if avail {
        widgets::status_badge("Disponible, desactivada", "idle", t)
    } else {
        widgets::status_badge(&reason.chars().take(70).collect::<String>(), "warn", t)
    };

    let st_link = st.clone();
    let chk_link = widgets::labeled_checkbox(
        "Habilitar enlace para OBS",
        s.obs_link_enabled,
        true,
        move |enabled| {
            let port = st_link.settings.borrow().obs_link_port;
            st_link.settings.borrow_mut().obs_link_enabled = enabled;
            st_link.schedule_save();
            st_link.video.set_http(enabled, port);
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
        "Aplicar imagen «Sin señal»",
        ButtonState::Normal,
        move || {
            let path = st_idle_apply.cam_idle_path_ctrl.value();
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

    let outputs_panel = widgets::panel(
        "Salidas",
        vec![Box::new(btn_obs)],
        vec![
            chk_vcam,
            vcam_badge,
            widgets::note_text(
                "Discord, Meet, Zoom y juegos la ven como «OBS Virtual Camera». Si OBS está abierto con su propia cámara virtual, cerrala antes.",
                t,
            ),
            widgets::hrule(t),
            chk_link,
            copy_link,
            widgets::note_text(
                "En OBS: Fuentes → + → Navegador → pegá el enlace (ancho 1280, alto 720).",
                t,
            ),
            widgets::hrule(t),
            widgets::form_row("Imagen en reposo", Box::new(idle_input), None, t),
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
        let sl = Slider::new(norm.clamp(0.0, 1.0), move |v| on_chg(v))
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

    // Presets PTZ (3 encuadres rápidos + guardar posición actual)
    let mut ptz_apply_row = Flex::row().full_width().min_width(0.0).gap(6.0);
    let mut ptz_save_row = Flex::row().full_width().min_width(0.0).gap(6.0);
    for (idx, preset) in s.cam_ptz_presets.iter().enumerate() {
        let p = preset.clone();
        let st_p = st.clone();
        let active = s.cam_zoom_pct == p.zoom_pct
            && s.cam_pan_x == p.pan_x
            && s.cam_pan_y == p.pan_y;
        ptz_apply_row = ptz_apply_row.child(Box::new(Button::styled(
            if active { ButtonVariant::Primary } else { ButtonVariant::Secondary },
            ButtonSize::Sm,
            &p.name,
            ButtonState::Normal,
            move || {
                {
                    let mut sg = st_p.settings.borrow_mut();
                    sg.cam_zoom_pct = p.zoom_pct;
                    sg.cam_pan_x = p.pan_x;
                    sg.cam_pan_y = p.pan_y;
                }
                st_p.video.set_ptz(p.zoom_pct, p.pan_x, p.pan_y);
                st_p.schedule_save();
                st_p.bump();
            },
        )));
        let st_sv = st.clone();
        let save_lbl = format!("Guardar en #{}", idx + 1);
        ptz_save_row = ptz_save_row.child(Box::new(Button::styled(
            ButtonVariant::Tertiary,
            ButtonSize::Sm,
            &save_lbl,
            ButtonState::Normal,
            move || {
                {
                    let mut sg = st_sv.settings.borrow_mut();
                    let (z, px, py) = (sg.cam_zoom_pct, sg.cam_pan_x, sg.cam_pan_y);
                    if let Some(slot) = sg.cam_ptz_presets.get_mut(idx) {
                        slot.zoom_pct = z;
                        slot.pan_x = px;
                        slot.pan_y = py;
                    }
                }
                st_sv.schedule_save();
                st_sv.show_message("ok", &format!("Encuadre guardado en #{}", idx + 1));
                st_sv.bump();
            },
        )));
    }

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

    let apply_color = |st_c: &Rc<UiState>| {
        let sg = st_c.settings.borrow();
        st_c.video.set_color_adjust(
            sg.cam_brightness,
            sg.cam_contrast,
            sg.cam_saturation,
            sg.cam_temp,
            sg.cam_sharpness,
        );
    };

    let st_bri = st.clone();
    let bri_row = slider_row(
        (s.cam_brightness + 50) as f32 / 100.0,
        format!("{:+}", s.cam_brightness),
        Box::new(move |v| {
            st_bri.settings.borrow_mut().cam_brightness = (v * 100.0 - 50.0).round() as i32;
            apply_color(&st_bri);
            st_bri.schedule_save();
            st_bri.bump();
        }),
    );

    let st_con = st.clone();
    let con_row = slider_row(
        (s.cam_contrast + 50) as f32 / 100.0,
        format!("{:+}", s.cam_contrast),
        Box::new(move |v| {
            st_con.settings.borrow_mut().cam_contrast = (v * 100.0 - 50.0).round() as i32;
            apply_color(&st_con);
            st_con.schedule_save();
            st_con.bump();
        }),
    );

    let st_sat = st.clone();
    let sat_row = slider_row(
        (s.cam_saturation + 50) as f32 / 100.0,
        format!("{:+}", s.cam_saturation),
        Box::new(move |v| {
            st_sat.settings.borrow_mut().cam_saturation = (v * 100.0 - 50.0).round() as i32;
            apply_color(&st_sat);
            st_sat.schedule_save();
            st_sat.bump();
        }),
    );

    let st_tmp = st.clone();
    let temp_row = slider_row(
        (s.cam_temp + 50) as f32 / 100.0,
        format!("{:+}", s.cam_temp),
        Box::new(move |v| {
            st_tmp.settings.borrow_mut().cam_temp = (v * 100.0 - 50.0).round() as i32;
            apply_color(&st_tmp);
            st_tmp.schedule_save();
            st_tmp.bump();
        }),
    );

    let st_shp = st.clone();
    let sharp_row = slider_row(
        s.cam_sharpness as f32 / 100.0,
        format!("{} %", s.cam_sharpness),
        Box::new(move |v| {
            st_shp.settings.borrow_mut().cam_sharpness = (v * 100.0).round() as i32;
            apply_color(&st_shp);
            st_shp.schedule_save();
            st_shp.bump();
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
                sg.cam_brightness = 0;
                sg.cam_contrast = 0;
                sg.cam_saturation = 0;
                sg.cam_temp = 0;
                sg.cam_sharpness = 0;
            }
            st_fx_reset.video.set_ptz(100, 0, 0);
            st_fx_reset.video.set_color_adjust(0, 0, 0, 0, 0);
            st_fx_reset.schedule_save();
            st_fx_reset.bump();
        },
    );

    let fx_panel = widgets::panel(
        "Encuadre PTZ y color (PC)",
        vec![Box::new(btn_fx_reset)],
        vec![
            widgets::form_row("Encuadres", Box::new(ptz_apply_row), None, t),
            Box::new(ptz_save_row),
            widgets::hrule(t),
            widgets::form_row("Zoom digital", zoom_row, None, t),
            widgets::form_row("Pan X", pan_x_row, None, t),
            widgets::form_row("Tilt Y", pan_y_row, None, t),
            widgets::hrule(t),
            widgets::form_row("Brillo", bri_row, None, t),
            widgets::form_row("Contraste", con_row, None, t),
            widgets::form_row("Saturación", sat_row, None, t),
            widgets::form_row("Temperatura", temp_row, None, t),
            widgets::form_row("Nitidez", sharp_row, None, t),
        ],
        t,
    );

    widgets::columns(
        vec![preview_panel, fx_panel],
        3.0,
        vec![image_panel, outputs_panel],
        2.0,
        content_w,
    )
}
