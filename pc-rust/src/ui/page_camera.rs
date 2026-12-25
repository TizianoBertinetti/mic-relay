//! Cámara: la imagen del visor, sus botones y los ajustes del teléfono y de la PC.

use std::rc::Rc;
use std::sync::Arc;

use creamui::core::{BoxedWidget, Styled, TextAlign};
use creamui::image::{Image, ImageFit};
use creamui::widgets::layout::{Align, Flex, Justify};
use creamui::widgets::raw::RawText;
use creamui::widgets::{
    Button, ButtonSize, ButtonState, ButtonVariant, SegmentedControl, TextInput,
};

use crate::ui::theme::UpliftoTokens;
use crate::background::{Backdrop, Status};
use crate::settings::Settings;
use crate::ui::{phone, widgets, UiState, OBS_URL};
use crate::{sharpen, video};

mod framing;
mod output;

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
    let tab = st.cam_tab.get();
    let st_tab = st.clone();
    let tabs = SegmentedControl::new(tab, move |idx| st_tab.cam_tab.set(idx))
        .option("Encuadre")
        .option("Salida");
    let mut out: Vec<BoxedWidget> = vec![Box::new(tabs)];
    match tab {
        0 => out.extend(framing::panels(st, &s, t)),
        _ => out.extend(output::panels(st, &s, t)),
    }
    out
}
