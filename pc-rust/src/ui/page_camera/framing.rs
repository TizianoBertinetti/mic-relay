//! Encuadre en la PC y visor de la cámara.

use std::rc::Rc;

use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, Slider};

use crate::settings::Settings;
use crate::ui::theme::UpliftoTokens;
use crate::ui::{page_pro, widgets, UiState};

pub(super) fn panels(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> Vec<BoxedWidget> {
    vec![framing_panel(st, s, t), viewer_panel(st, s, t)]
}

fn framing_panel(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let (ptz_apply_row, ptz_save_row) = ptz_preset_rows(st, s, t);
    let zoom_row = zoom_slider(st, s, t);
    let pan_x_row = pan_x_slider(st, s, t);
    let pan_y_row = pan_y_slider(st, s, t);
    let seg_rot = rotation_choices(st, s, t);
    let chk_mirror = mirror_checkbox(st, s, t);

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

    widgets::section(
        "Encuadre en la PC",
        vec![Box::new(btn_fx_reset)],
        vec![
            widgets::form_row("Usar", ptz_apply_row, None, t),
            widgets::form_row(
                "Guardar actual en",
                ptz_save_row,
                Some("Guarda también el color y los ajustes Pro."),
                t,
            ),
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
    )
}

fn ptz_preset_rows(
    st: &Rc<UiState>,
    s: &Settings,
    t: &UpliftoTokens,
) -> (BoxedWidget, BoxedWidget) {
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
            st_sv.show_message(
                "ok",
                &format!("Encuadre, color y ajustes Pro guardados en «{name}»"),
            );
            st_sv.bump();
        },
        t,
    );
    (ptz_apply_row, ptz_save_row)
}

fn slider_row(
    norm: f32,
    label_txt: String,
    on_chg: Box<dyn Fn(f32)>,
    t: &UpliftoTokens,
) -> BoxedWidget {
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
}

fn zoom_slider(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let st_zoom = st.clone();
    slider_row(
        (s.cam_zoom_pct - 100) as f32 / 200.0,
        format!("{} %", s.cam_zoom_pct),
        Box::new(move |v| {
            let pct = (100.0 + v * 200.0).round() as i32;
            st_zoom.video.set_zoom_pct(pct);
            st_zoom.settings.borrow_mut().cam_zoom_pct = pct;
            st_zoom.schedule_save();
            st_zoom.bump();
        }),
        t,
    )
}

fn pan_x_slider(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let st_px = st.clone();
    slider_row(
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
        t,
    )
}

fn pan_y_slider(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let st_py = st.clone();
    slider_row(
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
        t,
    )
}

fn rotation_choices(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let rot_idx = match s.cam_rotation {
        90 => 1,
        180 => 2,
        270 => 3,
        _ => 0,
    };
    let st_rot = st.clone();
    widgets::choices(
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
    )
}

fn mirror_checkbox(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
    let st_mir = st.clone();
    widgets::labeled_checkbox(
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
    )
}

fn viewer_panel(st: &Rc<UiState>, s: &Settings, t: &UpliftoTokens) -> BoxedWidget {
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

    widgets::section("Visor", vec![], vec![chk_grid, chk_hide], t)
}
