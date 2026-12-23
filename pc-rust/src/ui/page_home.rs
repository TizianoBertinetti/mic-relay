//! La pantalla principal: el visor con los medidores y las lecturas, y las filas desplegables
//! con los ajustes de cada cosa. No hay otras páginas: todo se abre acá.

use std::rc::Rc;

use creamui::core::layout::Style;
use creamui::core::{BoxedWidget, StateStyle, Styled};
use creamui::widgets::layout::{Align, Flex};
use creamui::widgets::raw::{RawButton, RawText, RawView};
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant};

use crate::mic;
use crate::ui::device::Device;
use crate::ui::theme::UpliftoTokens;
use crate::ui::{
    page_camera, page_log, page_mic, page_phone, page_pro, page_settings, page_speaker, page_voice, phone,
    phone_update, tour, widgets, Stage, UiState,
};
use crate::video;

/// Alto de todo lo que va debajo de la imagen: botones, medidores y lecturas.
const STAGE_CHROME: f32 = 196.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Camera,
    Mic,
    Speaker,
    Phone,
    System,
}

impl Row {
    pub const ALL: [Row; 5] = [Row::Camera, Row::Mic, Row::Speaker, Row::Phone, Row::System];

    fn device(self) -> Option<Device> {
        match self {
            Row::Camera => Some(Device::Camera),
            Row::Mic => Some(Device::Mic),
            Row::Speaker => Some(Device::Speaker),
            _ => None,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Row::Phone => "Teléfono",
            Row::System => "Sistema",
            _ => self.device().map_or("", Device::title),
        }
    }
}

// ---------------------------------------------------------------------------
// Visor
// ---------------------------------------------------------------------------

/// Columna del visor. El editor de voz y el registro ocupan su lugar mientras están abiertos.
pub fn stage(st: &Rc<UiState>, t: &UpliftoTokens, w: f32, avail_h: f32) -> BoxedWidget {
    let title = match st.stage.get() {
        Stage::Camera => {
            let preview_h = (w * 9.0 / 16.0).min((avail_h - STAGE_CHROME).max(170.0));
            return widgets::stack(
                vec![
                    page_camera::preview(st, t, preview_h),
                    page_camera::stage_buttons(st),
                    meters(st, t),
                    readouts(st, t),
                ],
                14.0,
            );
        }
        Stage::Voice => "Editor de voz",
        Stage::Log => "Registro",
    };
    let st_back = st.clone();
    let head = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(6.0)
        .align(Align::Center)
        .child(widgets::bar_button(
            "←",
            "Volver al visor",
            move || st_back.show_stage(Stage::Camera),
            t,
        ))
        .child(Box::new(RawText::new(title, t.ink, 15.0).bold(true).flex_shrink(0.0)));
    let content = if st.stage.get() == Stage::Voice {
        page_voice::build(st, t, w)
    } else {
        Box::new(
            Flex::column()
                .full_width()
                .min_width(0.0)
                .height((avail_h - 46.0).max(240.0))
                .child(page_log::build(st, t, w)),
        )
    };
    widgets::stack(vec![Box::new(head), content], 12.0)
}

/// Nivel del micrófono y del parlante, siempre a la vista.
fn meters(st: &Rc<UiState>, t: &UpliftoTokens) -> BoxedWidget {
    let muted = st.settings.borrow().muted;
    let st_mute = st.clone();
    let btn_mute = Button::styled(
        if muted { ButtonVariant::Primary } else { ButtonVariant::Secondary },
        ButtonSize::Sm,
        if muted { "Activar" } else { "Silenciar" },
        ButtonState::Normal,
        move || {
            st_mute.toggle_mute();
            st_mute.refresh_tray();
        },
    )
    .width(MUTE_W)
    .flex_shrink(0.0);

    let row = |label: &str, level: f32, end: BoxedWidget| -> BoxedWidget {
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(10.0)
                .align(Align::Center)
                .child(Box::new(
                    RawText::new(label, t.ink_2, 12.5).width(66.0).flex_shrink(0.0),
                ))
                .child(Box::new(
                    Flex::row()
                        .grow(1.0)
                        .basis(0.0)
                        .min_width(0.0)
                        .child(widgets::meter_bar(level, t)),
                ))
                .child(end),
        )
    };
    widgets::stack(
        vec![
            row("Micrófono", st.mic_level.get(), Box::new(btn_mute)),
            row(
                "Parlante",
                st.spk_level.get(),
                Box::new(RawView::new(Style::default()).width(MUTE_W).flex_shrink(0.0)),
            ),
        ],
        8.0,
    )
}

const MUTE_W: f32 = 84.0;

/// Lecturas grandes de lo que está llegando.
fn readouts(st: &UiState, t: &UpliftoTokens) -> BoxedWidget {
    let cam = Device::Camera.engine_state(st) == "connected";
    let mic = Device::Mic.engine_state(st) == "connected";
    let num = |on: bool, v: String| if on { v } else { "–".to_string() };
    let mut mbps = 0.0;
    if cam {
        mbps += st.video.mbps();
    }
    if mic {
        mbps += st.mic.kbps() / 1000.0;
    }
    let cells = [
        ("Cuadros", num(cam, format!("{:.0}", st.video.fps())), "fps"),
        ("Datos", num(cam || mic, format!("{mbps:.1}").replace('.', ",")), "Mbps"),
        ("Búfer de voz", num(mic, st.mic.buffer_ms().to_string()), "ms"),
    ];
    let mut row = Flex::row().full_width().min_width(0.0).gap(12.0);
    for (label, value, unit) in cells {
        row = row.child(Box::new(
            Flex::column()
                .grow(1.0)
                .basis(0.0)
                .min_width(0.0)
                .child(Box::new(RawText::new(label, t.ink_3, 12.0).flex_shrink(0.0)))
                .child(Box::new(
                    Flex::row()
                        .gap(5.0)
                        .align(Align::End)
                        .child(Box::new(
                            RawText::new(value, t.ink, 24.0).bold(true).flex_shrink(0.0),
                        ))
                        .child(Box::new(
                            Flex::row()
                                .padding_xy(0.0, 4.0)
                                .child(Box::new(RawText::new(unit, t.ink_3, 12.0))),
                        )),
                )),
        ));
    }
    Box::new(row)
}

// ---------------------------------------------------------------------------
// Filas
// ---------------------------------------------------------------------------

/// Las cinco filas; solo una abierta a la vez. `pad` es el margen lateral.
pub fn rows(st: &Rc<UiState>, t: &UpliftoTokens, pad: f32) -> BoxedWidget {
    let open = st.open_row.get();
    let mut children = Vec::new();
    for row in Row::ALL {
        let is_open = open == Some(row);
        let head = row_head(st, t, row, is_open, pad);
        children.push(if row == Row::Phone { tour::mark(st, tour::Target::PhoneRow, head) } else { head });
        if is_open {
            children.push(row_body(st, t, row, pad));
        }
        children.push(widgets::hrule(t));
    }
    widgets::stack(children, 0.0)
}

fn row_head(st: &Rc<UiState>, t: &UpliftoTokens, row: Row, is_open: bool, pad: f32) -> BoxedWidget {
    let (level, text) = summary(st, row);
    let color = match level {
        "ok" => t.ok_ink,
        "warn" => t.warn_ink,
        "error" => t.err_ink,
        _ => t.ink_3,
    };
    let toggle = {
        let st_c = st.clone();
        move || st_c.toggle_row(row)
    };
    let sign = {
        let col = if is_open { t.shu_text } else { t.ink_2 };
        RawText::new(if is_open { "–" } else { "+" }, col, 18.0)
            .width(16.0)
            .flex_shrink(0.0)
    };
    // Título, resumen y signo son un solo botón: toda la fila abre y cierra
    let open_btn = RawButton::new(Style::default(), toggle)
        .flex_grow(1.0)
        .flex_shrink(1.0)
        .flex_basis(0.0)
        .min_width(0.0)
        .height(ROW_H)
        .background(t.paper)
        .hover_style(StateStyle::new().background(t.hover))
        .child(Box::new(
            Flex::row()
                .fill()
                .min_width(0.0)
                .padding_xy(pad, 0.0)
                .gap(12.0)
                .align(Align::Center)
                .child(Box::new(sign))
                .child(Box::new(
                    Flex::column()
                        .grow(1.0)
                        .basis(0.0)
                        .min_width(0.0)
                        .gap(1.0)
                        .child(Box::new(
                            RawText::new(row.title(), t.ink, 15.0).bold(true).flex_shrink(0.0),
                        ))
                        .child(widgets::line(text, color, 12.0)),
                )),
        ));
    let mut head = Flex::row()
        .full_width()
        .min_width(0.0)
        .align(Align::Center)
        .child(Box::new(open_btn));
    if let Some(dev) = row.device() {
        head = head.child(Box::new(
            Flex::row().shrink(0.0).padding_xy(pad, 0.0).child(match dev {
                Device::Camera => tour::mark(st, tour::Target::CameraPower, power_button(st, dev)),
                Device::Mic => tour::mark(st, tour::Target::MicPower, power_button(st, dev)),
                Device::Speaker => power_button(st, dev),
            }),
        ));
    }
    Box::new(head)
}

const ROW_H: f32 = 62.0;

fn row_body(st: &Rc<UiState>, t: &UpliftoTokens, row: Row, pad: f32) -> BoxedWidget {
    let more = st.more_open.get();
    let mut items = match row {
        Row::Camera => page_camera::basic(st, t),
        Row::Mic => page_mic::basic(st, t),
        Row::Speaker => page_speaker::basic(st, t),
        Row::Phone => page_phone::build(st, t, false),
        Row::System => page_settings::basic(st, t),
    };
    if row != Row::Speaker {
        if row == Row::Camera {
            let pro = st.pro_open.get();
            let st_pro = st.clone();
            items.push(Box::new(Flex::row().child(Box::new(Button::styled(
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                if pro { "Cerrar Pro" } else { "Pro" },
                ButtonState::Normal,
                move || st_pro.pro_open.set(!pro),
            )))));
            if pro {
                items.extend(page_pro::build(st, t));
            }
        }
        let st_more = st.clone();
        items.push(Box::new(Flex::row().child(Box::new(Button::styled(
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            if more { "Menos ajustes" } else { "Más ajustes" },
            ButtonState::Normal,
            move || st_more.more_open.set(!more),
        )))));
        if more {
            items.extend(match row {
                Row::Camera => page_camera::more(st, t),
                Row::Mic => page_mic::more(st, t),
                Row::Phone => page_phone::build(st, t, true),
                _ => page_settings::more(st, t),
            });
        }
    }
    Box::new(
        Flex::column()
            .full_width()
            .min_width(0.0)
            .padding_xy(pad, 0.0)
            .child(widgets::stack(items, 12.0))
            .child(Box::new(RawView::new(Style::default()).height(18.0))),
    )
}

/// Lo que dice cada fila cerrada: el estado y, si anda, cómo está configurada.
fn summary(st: &UiState, row: Row) -> (&'static str, String) {
    if let Some(dev) = row.device() {
        return device_summary(st, dev);
    }
    if row == Row::System {
        let s = st.settings.borrow();
        let start = if s.windows_startup { "Inicia con Windows" } else { "Se abre a mano" };
        let theme = if s.theme == "dark" { "tema oscuro" } else { "tema claro" };
        return ("idle", format!("{start} · {theme}"));
    }
    let name = phone::phone_name(st);
    if !name.is_empty() && phone_update::available(st) {
        return ("warn", format!("{name} · hay una versión nueva de la app"));
    }
    if !name.is_empty() {
        return ("ok", format!("{name} · control activo"));
    }
    if st.any_peer() {
        return ("ok", "Conectado, sin control desde la PC".to_string());
    }
    if !st.settings.borrow().has_paired {
        return ("warn", "Falta emparejarlo con el QR".to_string());
    }
    ("idle", "Sin conectar".to_string())
}

fn device_summary(st: &UiState, dev: Device) -> (&'static str, String) {
    let err = dev.error(st);
    if !err.is_empty() {
        return ("error", err);
    }
    let state = dev.state(st);
    if dev.engine_state(st) != "connected" {
        let text = if state.level == "warn" && !phone::is_connected(st) {
            format!("Tocá «Iniciar {}» en el teléfono", dev.title().to_lowercase())
        } else {
            state.label.to_string()
        };
        return (state.level, text);
    }
    let mut parts = Vec::new();
    if state.level != "ok" {
        parts.push(state.label.to_string());
    }
    match dev {
        Device::Camera => {
            let lens = phone::camera_label(st);
            if !lens.is_empty() {
                parts.push(lens);
            }
            let (_, h) = st.video.source_size();
            if h > 0 {
                parts.push(format!("{h}p"));
            }
            parts.push(if st.video.vcam_running() {
                "OBS Virtual Camera".to_string()
            } else if video::vcam_available().0 {
                "sin webcam".to_string()
            } else {
                "falta OBS Studio".to_string()
            });
        }
        Device::Mic => {
            if st.settings.borrow().voice_enabled {
                let voice = st.active_voice();
                if !voice.is_flat() {
                    parts.push(voice.name);
                }
            }
            let key = st.settings.borrow().device.clone();
            match mic::resolve_device(&key, &st.devices.borrow()) {
                // Lo que entra por «CABLE Input» se elige como «CABLE Output» en los programas
                Some(d) if d.is_cable() => parts.push("CABLE Output".to_string()),
                Some(d) => parts.push(d.name),
                None => parts.push("sin salida".to_string()),
            }
        }
        Device::Speaker => {
            parts.push(st.speaker.format_text());
            parts.push(format!("{:.0} kbps", st.speaker.kbps()));
        }
    }
    (state.level, parts.join(" · "))
}

/// Bermellón solo para iniciar: es la única acción principal de cada dispositivo.
fn power_button(st: &Rc<UiState>, dev: Device) -> BoxedWidget {
    let running = dev.state(st).running;
    let st_c = st.clone();
    Box::new(
        Button::styled(
            if running { ButtonVariant::Secondary } else { ButtonVariant::Primary },
            ButtonSize::Md,
            if running { "Detener" } else { "Iniciar" },
            ButtonState::Normal,
            move || {
                if running {
                    dev.stop(&st_c);
                } else {
                    dev.start(&st_c);
                }
            },
        )
        .width(92.0)
        .flex_shrink(0.0),
    )
}
