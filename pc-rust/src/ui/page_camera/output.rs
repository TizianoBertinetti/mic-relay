//! Salidas de video: transmisión del teléfono, webcam de Windows, enlace OBS e imagen sin señal.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::Flex;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, TextInput};

use crate::settings::Settings;
use crate::ui::theme::UpliftoTokens;
use crate::ui::{phone, widgets, UiState};

use super::apply_out_fps;

pub(super) fn panels(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    vec![
        stream_panel(st, t),
        webcam_panel(st, s, t),
        link_panel(st, s, t),
        idle_panel(st, t),
    ]
}

fn stream_panel(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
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
    widgets::section("Transmisión", vec![], stream, t)
}

fn webcam_panel(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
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

    widgets::section(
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
    )
}

fn link_panel(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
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

    widgets::section(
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
    )
}

fn idle_panel(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let st_idle_apply = st.clone();
    let btn_idle_apply = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "Aplicar",
        ButtonState::Normal,
        move || {
            let path = st_idle_apply
                .cam_idle_path_ctrl
                .value()
                .trim()
                .trim_matches('"')
                .to_string();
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

    widgets::section(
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
    )
}
