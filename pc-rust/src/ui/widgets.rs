//! Widgets reutilizables de Mic Relay con estética Uplifto sobre CreamUI (`RawCanvas`, `RawView`, etc.).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use creamui::core::layout::{Dimension, Position, Style};
use creamui::core::{BoxedWidget, Point, Rect, StateStyle, Styled, TextAlign};
use creamui::image::{Image, ImageData, ImageFit};
use creamui::theme::Color;
use creamui::widgets::layout::{Align, Flex, Justify, Wrap};
use creamui::widgets::raw::{CanvasPaint, RawButton, RawCanvas, RawText, RawView};
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, Checkbox};
use qrcode::{Color as QrModule, QrCode};

use crate::ui::theme::UpliftoTokens;
use crate::mic::ScopeBlock;
use crate::voice_fx::{self, Voice, BAND_FREQS, GAIN_LIMIT};

/// Logo de la app (estilo *washi* / sello bermellón).
pub fn seal_mark(size: f32, t: &UpliftoTokens) -> BoxedWidget {
    static LOGO: OnceLock<Option<ImageData>> = OnceLock::new();
    let img = LOGO.get_or_init(|| {
        ImageData::from_bytes(include_bytes!("../../assets/logo_72.png")).ok()
    });
    if let Some(data) = img {
        return Box::new(
            Image::new(data.clone())
                .fit(ImageFit::Contain)
                .width(size)
                .height(size)
                .flex_shrink(0.0),
        );
    }
    let shu = t.shu;
    let on_shu = t.on_shu;
    let style = Style {
        size: creamui::core::layout::Size {
            width: Dimension::Length(size),
            height: Dimension::Length(size),
        },
        flex_shrink: 0.0,
        ..Default::default()
    };
    Box::new(RawCanvas::new(style, move |c| {
        let r = Rect {
            x: 0.0,
            y: 0.0,
            width: c.width,
            height: c.height,
        };
        c.fill_rect(r, shu, 2.0);
        c.fill_text(r, "M", on_shu, size * 0.56, TextAlign::Center);
    }))
}

/// Píldora de estado con marca tradicional japonesa (`○`, `△`, `×`, `-`).
pub fn status_badge(label: &str, state: &str, t: &UpliftoTokens) -> BoxedWidget {
    let (ink, bg, dot, mark) = t.state_colors(state);
    Box::new(
        Flex::row()
            .gap(6.0)
            .align(Align::Center)
            .padding_xy(9.0, 4.0)
            .background(bg)
            .border(dot, 1.0)
            .corner_radius(3.0)
            .child(Box::new(
                RawText::new(mark, dot, 11.5).bold(true),
            ))
            .child(Box::new(
                RawText::new(label, ink, 12.0).bold(true),
            )),
    )
}

/// Texto de estado multilínea con color según severidad.
pub fn status_text(state: &str, text: &str, t: &UpliftoTokens) -> BoxedWidget {
    let (ink, _, _, _) = t.state_colors(state);
    Box::new(RawText::new(text, ink, 12.5).width("100%").min_width(0.0))
}

/// Nota aclaratoria en tono secundario (`ink_3`).
pub fn note_text(text: &str, t: &UpliftoTokens) -> BoxedWidget {
    let formatted = if text.starts_with('※') {
        text.to_string()
    } else {
        format!("※ {text}")
    };
    Box::new(RawText::new(formatted, t.ink_3, 12.0).width("100%").min_width(0.0))
}

/// Disposición responsiva de dos columnas (o apiladas si el ancho disponible es chico).
pub fn columns(
    left: Vec<BoxedWidget>,
    left_stretch: f32,
    right: Vec<BoxedWidget>,
    right_stretch: f32,
    content_w: f32,
) -> BoxedWidget {
    if content_w < 820.0 {
        let mut all = Vec::with_capacity(left.len() + right.len());
        all.extend(left);
        all.extend(right);
        Box::new(
            Flex::column()
                .full_width()
                .min_width(0.0)
                .gap(14.0)
                .with_children(all),
        )
    } else {
        // Con anchos exactos los textos que ocupan varias líneas miden bien su alto
        let usable = content_w - 14.0;
        let left_w = usable * left_stretch / (left_stretch + right_stretch);
        let left_col: BoxedWidget = Box::new(
            Flex::column()
                .width(left_w)
                .shrink(0.0)
                .min_width(0.0)
                .gap(14.0)
                .with_children(left),
        );
        let right_col: BoxedWidget = Box::new(
            Flex::column()
                .width(usable - left_w)
                .shrink(0.0)
                .min_width(0.0)
                .gap(14.0)
                .with_children(right),
        );
        Box::new(
            Flex::row()
                .full_width()
                .min_width(0.0)
                .gap(14.0)
                .align(Align::Start)
                .child(left_col)
                .child(right_col),
        )
    }
}

/// Separador horizontal fino.
pub fn hrule(t: &UpliftoTokens) -> BoxedWidget {
    Box::new(
        RawView::new(Style::default())
            .width("100%")
            .height(1.0)
            .background(t.line),
    )
}

/// Panel: título, acciones opcionales y cuerpo sobre una misma superficie.
pub fn panel(
    title: &str,
    actions: Vec<BoxedWidget>,
    children: Vec<BoxedWidget>,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let mut head = Flex::row()
        .full_width()
        .min_width(0.0)
        .height(42.0)
        .shrink(0.0)
        .padding_xy(16.0, 0.0)
        .align(Align::Center)
        .justify(Justify::Between)
        .gap(8.0)
        .child(Box::new(
            RawText::new(title, t.ink, 14.0)
                .bold(true)
                .min_width(0.0)
                .flex_shrink(1.0),
        ));
    if !actions.is_empty() {
        head = head.child(Box::new(
            Flex::row()
                .gap(6.0)
                .shrink(0.0)
                .align(Align::Center)
                .with_children(actions),
        ));
    }
    Box::new(
        Flex::column()
            .full_width()
            .min_width(0.0)
            .background(t.panel)
            .border(t.line, 1.0)
            .corner_radius(4.0)
            .child(Box::new(head))
            .child(Box::new(
                Flex::column()
                    .full_width()
                    .min_width(0.0)
                    .gap(10.0)
                    .padding_xy(16.0, 2.0)
                    .with_children(children),
            ))
            .child(Box::new(RawView::new(Style::default()).height(14.0))),
    )
}

/// Grupo de controles dentro de una fila desplegable: título chico y contenido, sin recuadro.
pub fn section(
    title: &str,
    actions: Vec<BoxedWidget>,
    children: Vec<BoxedWidget>,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let mut head = Flex::row()
        .full_width()
        .min_width(0.0)
        .height(30.0)
        .shrink(0.0)
        .gap(8.0)
        .align(Align::Center)
        .justify(Justify::Between)
        .child(Box::new(RawText::new(title, t.ink, 13.0).bold(true).flex_shrink(0.0)));
    if !actions.is_empty() {
        head = head.child(Box::new(
            Flex::row()
                .gap(2.0)
                .shrink(0.0)
                .align(Align::Center)
                .with_children(actions),
        ));
    }
    let mut all: Vec<BoxedWidget> = vec![Box::new(head)];
    all.extend(children);
    stack(all, 10.0)
}

/// Columna a todo el ancho.
pub fn stack(children: Vec<BoxedWidget>, gap: f32) -> BoxedWidget {
    Box::new(
        Flex::column()
            .full_width()
            .min_width(0.0)
            .gap(gap)
            .with_children(children),
    )
}

/// Esquinas de visor sobre la vista previa.
pub fn viewfinder_corners(t: &UpliftoTokens) -> BoxedWidget {
    let color = t.shu;
    let full = Dimension::Percent(1.0);
    let style = Style {
        position: Position::Absolute,
        size: creamui::core::layout::Size { width: full, height: full },
        ..Default::default()
    };
    Box::new(RawCanvas::new(style, move |c| {
        let (inset, len, w) = (9.0, 16.0, 2.0);
        for (x, sx) in [(inset, 1.0), (c.width - inset, -1.0)] {
            for (y, sy) in [(inset, 1.0), (c.height - inset, -1.0)] {
                c.stroke_line(Point { x, y }, Point { x: x + sx * len, y }, color, w);
                c.stroke_line(Point { x, y }, Point { x, y: y + sy * len }, color, w);
            }
        }
    }))
}

/// Opciones excluyentes que bajan de renglón si no entran (a diferencia de `SegmentedControl`).
/// `selected` es `None` si ninguna coincide con el valor actual.
pub fn choices(
    labels: &[&str],
    selected: Option<usize>,
    on_select: impl Fn(usize) + 'static,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let cb: Rc<dyn Fn(usize)> = Rc::new(on_select);
    let mut row = Flex::row()
        .grow(1.0)
        .basis(0.0)
        .min_width(0.0)
        .wrap(Wrap::Wrap)
        .gap(6.0);
    for (idx, label) in labels.iter().enumerate() {
        let on = selected == Some(idx);
        let cb = cb.clone();
        row = row.child(Box::new(
            RawButton::new(Style::default(), move || cb(idx))
                .background(if on { t.ink } else { t.field })
                .border(if on { t.ink } else { t.line_strong }, 1.0)
                .corner_radius(3.0)
                .flex_shrink(0.0)
                .hover_style(StateStyle::new().background(if on { t.ink } else { t.hover }))
                .child(Box::new(
                    Flex::row().padding_xy(10.0, 5.0).child(Box::new(
                        RawText::new(*label, if on { t.paper } else { t.ink_2 }, 12.5),
                    )),
                )),
        ));
    }
    Box::new(row)
}

/// Renglón de texto que ocupa el ancho disponible. El `basis` en 0 evita que el alto se calcule
/// como si el texto tuviera que partirse.
pub fn line(text: impl Into<String>, color: Color, size: f32) -> BoxedWidget {
    Box::new(
        Flex::row().full_width().min_width(0.0).child(Box::new(
            Flex::column().grow(1.0).basis(0.0).min_width(0.0).child(Box::new(
                RawText::new(text, color, size).width("100%").min_width(0.0),
            )),
        )),
    )
}

/// Botón sin borde de la barra superior, con un signo opcional adelante.
pub fn bar_button(
    sign: &str,
    label: &str,
    on_click: impl Fn() + 'static,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let mut row = Flex::row().gap(6.0).align(Align::Center).padding_xy(9.0, 6.0);
    if !sign.is_empty() {
        row = row.child(Box::new(RawText::new(sign, t.ink_2, 14.0)));
    }
    Box::new(
        RawButton::new(Style::default(), on_click)
            .background(t.paper)
            .corner_radius(3.0)
            .flex_shrink(0.0)
            .hover_style(StateStyle::new().background(t.hover))
            .child(Box::new(row.child(Box::new(RawText::new(label, t.ink_2, 13.0))))),
    )
}

/// Fila de formulario: etiqueta fija a la izquierda (112 px), control flexible y nota opcional debajo.
pub fn form_row(
    label: &str,
    control: BoxedWidget,
    hint: Option<&str>,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let row = Flex::row()
        .full_width()
        .min_width(0.0)
        .gap(12.0)
        .align(Align::Center)
        .child(Box::new(
            RawText::new(label, t.ink_2, 12.5).width(112.0).flex_shrink(0.0),
        ))
        .child(Box::new(
            Flex::row()
                .grow(1.0)
                .basis(0.0)
                .min_width(0.0)
                .align(Align::Center)
                .gap(8.0)
                .child(control),
        ));

    if let Some(hint_str) = hint {
        Box::new(
            Flex::column()
                .full_width()
                .min_width(0.0)
                .gap(3.0)
                .child(Box::new(row))
                .child(Box::new(
                    Flex::row()
                        .full_width()
                        .min_width(0.0)
                        .gap(12.0)
                        .child(Box::new(
                            RawView::new(Style::default()).width(112.0).flex_shrink(0.0),
                        ))
                        .child(Box::new(
                            RawText::new(hint_str, t.ink_3, 11.5)
                                .flex_grow(1.0)
                                .flex_shrink(1.0)
                                .min_width(0.0),
                        )),
                )),
        )
    } else {
        Box::new(row)
    }
}

/// Campo monoespaciado de solo lectura con botón "Copiar".
pub fn copy_field(
    value: &str,
    on_copy: impl Fn(String) + 'static,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let val_owned = value.to_string();
    let label_box = Flex::row()
        .grow(1.0)
        .basis(0.0)
        .min_width(0.0)
        .padding_xy(10.0, 6.0)
        .background(t.field_ro)
        .border(t.line_strong, 1.0)
        .corner_radius(3.0)
        .align(Align::Center)
        .child(Box::new(
            RawText::new(value, t.ink, 12.5)
                .font_family("Consolas")
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .min_width(0.0),
        ));

    let btn = Button::styled(
        ButtonVariant::Secondary,
        ButtonSize::Sm,
        "Copiar",
        ButtonState::Normal,
        move || {
            on_copy(val_owned.clone());
        },
    )
    .flex_shrink(0.0);

    Box::new(
        Flex::row()
            .full_width()
            .min_width(0.0)
            .gap(8.0)
            .align(Align::Center)
            .child(Box::new(label_box))
            .child(Box::new(btn)),
    )
}

/// Vúmetro de 32 segmentos (verde / ámbar / bermellón).
pub fn meter_bar(level: f32, t: &UpliftoTokens) -> BoxedWidget {
    const SEGMENTS: usize = 32;
    let level = level.clamp(0.0, 1.0);
    let bg = t.field;
    let border = t.line_strong;
    let unlit = t.line;
    let ok = t.ok_dot;
    let warn = t.warn_dot;
    let err = t.err_dot;

    let style = Style {
        size: creamui::core::layout::Size {
            width: Dimension::Percent(1.0),
            height: Dimension::Length(28.0),
        },
        min_size: creamui::core::layout::Size {
            width: Dimension::Length(60.0),
            height: Dimension::Length(28.0),
        },
        flex_grow: 1.0,
        ..Default::default()
    };

    Box::new(RawCanvas::new(style, move |c| {
        let r = Rect {
            x: 0.0,
            y: 0.0,
            width: c.width,
            height: c.height,
        };
        c.fill_rect(r, bg, 2.0);
        // borde sutil
        c.stroke_line(Point { x: 0.0, y: 0.5 }, Point { x: c.width, y: 0.5 }, border, 1.0);
        c.stroke_line(Point { x: 0.0, y: c.height - 0.5 }, Point { x: c.width, y: c.height - 0.5 }, border, 1.0);
        c.stroke_line(Point { x: 0.5, y: 0.0 }, Point { x: 0.5, y: c.height }, border, 1.0);
        c.stroke_line(Point { x: c.width - 0.5, y: 0.0 }, Point { x: c.width - 0.5, y: c.height }, border, 1.0);

        let pad = 4.0;
        let gap = 2.0;
        let inner_w = (c.width - pad * 2.0).max(1.0);
        let inner_h = (c.height - pad * 2.0).max(1.0);
        let seg_w = (inner_w - gap * (SEGMENTS as f32 - 1.0)) / SEGMENTS as f32;
        let lit = (level * SEGMENTS as f32).round() as usize;

        for i in 0..SEGMENTS {
            let x = pad + i as f32 * (seg_w + gap);
            let frac = i as f32 / (SEGMENTS - 1) as f32;
            let col = if i < lit {
                if frac > 0.92 {
                    err
                } else if frac > 0.78 {
                    warn
                } else {
                    ok
                }
            } else {
                unlit
            };
            c.fill_rect(
                Rect {
                    x,
                    y: pad,
                    width: seg_w.max(1.0),
                    height: inner_h,
                },
                col,
                0.0,
            );
        }
    }))
}

/// La onda viaja del celular a la PC y a mitad de camino pasa por los efectos: a la izquierda, lo que
/// entra; a la derecha, lo que sale, con lo que entró de fondo. `blocks` va del más nuevo al más viejo.
pub fn wave_strip(blocks: Vec<ScopeBlock>, gain: f32, t: &UpliftoTokens) -> BoxedWidget {
    const HEIGHT: f32 = 186.0;
    const STEP: f32 = 4.0;
    let (ink, ink_2, panel, idle, ghost, out) = (t.ink, t.ink_2, t.panel, t.hover, t.line_strong, t.shu);
    let style = Style {
        size: creamui::core::layout::Size {
            width: Dimension::Percent(1.0),
            height: Dimension::Length(HEIGHT),
        },
        min_size: creamui::core::layout::Size {
            width: Dimension::Length(60.0),
            height: Dimension::Length(HEIGHT),
        },
        ..Default::default()
    };
    // En escala lineal una voz normal casi no se vería
    let shown = |level: f32| level.clamp(0.0, 1.0).powf(0.6);
    Box::new(RawCanvas::new(style, move |c| {
        let rect = |x: f32, y: f32, width: f32, height: f32| Rect { x, y, width, height };
        let (phone_w, phone_h, pc_w, pc_h) = (62.0, 116.0, 112.0, 78.0);
        let mid = 80.0;
        let label_y = 160.0;
        let left = phone_w + 18.0;
        let right = (c.width - pc_w - 18.0).max(left + STEP * 4.0);
        let half = ((right - left) * 0.5 / STEP).floor() as usize;
        let split = left + half as f32 * STEP;

        // Celular
        let level_in = blocks.first().map_or(0.0, |b| shown(b.raw_peak));
        let y = mid - phone_h * 0.5;
        c.fill_rect(rect(0.0, y, phone_w, phone_h), ink, 11.0);
        c.fill_rect(rect(2.0, y + 2.0, phone_w - 4.0, phone_h - 4.0), panel, 9.0);
        let (sx, sy, sw, sh) = (7.0, y + 7.0, phone_w - 14.0, phone_h - 14.0);
        c.fill_rect(rect(sx, sy, sw, sh), idle, 4.0);
        c.fill_rect(rect(sx, sy + sh * (1.0 - level_in), sw, sh * level_in), ink_2, 4.0);
        c.fill_rect(rect(phone_w * 0.5 - 6.0, y + 10.0, 12.0, 4.0), ink, 2.0);
        c.fill_text(rect(0.0, label_y, phone_w, 18.0), "Celular", ink, 12.5, TextAlign::Center);

        // PC
        let level_out = blocks.get(half * 2).map_or(0.0, |b| shown(b.fx_peak * gain));
        let px = c.width - pc_w;
        let y = mid - pc_h * 0.5 - 8.0;
        c.fill_rect(rect(px, y, pc_w, pc_h), ink, 5.0);
        c.fill_rect(rect(px + 2.0, y + 2.0, pc_w - 4.0, pc_h - 4.0), panel, 3.0);
        let (sx, sy, sw, sh) = (px + 7.0, y + 7.0, pc_w - 14.0, pc_h - 14.0);
        c.fill_rect(rect(sx, sy, sw, sh), idle, 2.0);
        c.fill_rect(rect(sx, sy + sh * (1.0 - level_out), sw, sh * level_out), out, 2.0);
        c.fill_rect(rect(px + pc_w * 0.5 - 4.0, y + pc_h, 8.0, 14.0), ink, 0.0);
        c.fill_rect(rect(px + pc_w * 0.5 - 26.0, y + pc_h + 14.0, 52.0, 2.0), ink, 0.0);
        c.fill_text(rect(px, label_y, pc_w, 18.0), "PC", ink, 12.5, TextAlign::Center);

        // Onda
        let bar = |level: f32| (shown(level) * 124.0).max(2.0);
        for i in 0..half * 2 {
            let x = left + i as f32 * STEP;
            let block = blocks.get(i).copied().unwrap_or_default();
            let raw = bar(block.raw_peak);
            let raw_color = if i < half { ink_2 } else { ghost };
            c.fill_rect(rect(x, mid - raw * 0.5, 2.5, raw), raw_color, 1.0);
            if i >= half {
                let fx = bar(block.fx_peak * gain);
                c.fill_rect(rect(x, mid - fx * 0.5, 2.5, fx), out, 1.0);
            }
        }
        c.fill_rect(rect(split - 2.0, 16.0, 2.0, 132.0), ink, 0.0);
        c.fill_text(rect(split - 80.0, 0.0, 160.0, 16.0), "Efectos de voz", ink_2, 11.5, TextAlign::Center);
    }))
}

const EQ_F_MIN: f64 = 30.0;
const EQ_F_MAX: f64 = 16_000.0;
const EQ_DB_RANGE: f64 = 15.0;
const EQ_HEIGHT: f32 = 210.0;
/// Margen del gráfico para los números: izquierda, arriba, derecha y abajo.
const EQ_MARGIN: [f32; 4] = [34.0, 10.0, 12.0, 22.0];

/// Qué banda toca y a cuántos dB lleva un punto del gráfico. `band` fija la que ya se arrastra.
fn eq_at(point: Point, width: f32, height: f32, band: Option<usize>) -> (usize, f32) {
    let [left, top, right, bottom] = EQ_MARGIN;
    let log_min = EQ_F_MIN.log10();
    let log_span = EQ_F_MAX.log10() - log_min;
    let nx = (point.x - left) / (width - left - right).max(1.0);
    let band = band.unwrap_or_else(|| {
        let distance = |f: f32| (((f as f64).log10() - log_min) / log_span) as f32 - nx;
        (0..BAND_FREQS.len())
            .min_by(|&a, &b| distance(BAND_FREQS[a]).abs().total_cmp(&distance(BAND_FREQS[b]).abs()))
            .unwrap_or(0)
    });
    let half = (height - top - bottom).max(1.0) * 0.5;
    let db = (top + half - point.y) / half * EQ_DB_RANGE as f32;
    (band, (db.clamp(-GAIN_LIMIT, GAIN_LIMIT) * 10.0).round() / 10.0)
}

/// Dónde va el gráfico dentro del recuadro: de Hz y dB a píxeles.
struct EqArea {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl EqArea {
    fn new(width: f32, height: f32) -> Self {
        let [left, top, margin_right, margin_bottom] = EQ_MARGIN;
        Self { left, top, right: (width - margin_right).max(left + 20.0), bottom: (height - margin_bottom).max(top + 20.0) }
    }

    fn x(&self, hz: f64) -> f32 {
        let place = (hz / EQ_F_MIN).log10() / (EQ_F_MAX / EQ_F_MIN).log10();
        self.left + place as f32 * (self.right - self.left)
    }

    fn y(&self, db: f64) -> f32 {
        let half = (self.bottom - self.top) * 0.5;
        self.top + half - (db.clamp(-EQ_DB_RANGE, EQ_DB_RANGE) / EQ_DB_RANGE) as f32 * half
    }

    fn at(&self, (hz, db): (f64, f64)) -> Point {
        Point { x: self.x(hz), y: self.y(db) }
    }
}

struct EqPlot {
    /// Curva y puntos, en Hz y dB.
    curve: Vec<(f64, f64)>,
    bands: Vec<(f64, f64)>,
    background: Color,
    line: Color,
    line_strong: Color,
    ink: Color,
    accent: Color,
    node: Color,
}

impl EqPlot {
    fn new(voice: &Voice, active: bool, t: &UpliftoTokens) -> Self {
        const POINTS: i32 = 120;
        let hz: Vec<f64> =
            (0..POINTS).map(|i| EQ_F_MIN * (EQ_F_MAX / EQ_F_MIN).powf(f64::from(i) / f64::from(POINTS - 1))).collect();
        let db = if active { voice_fx::response_db(voice, &hz) } else { vec![0.0; hz.len()] };
        let gain = |g: f32| if active { f64::from(g) } else { 0.0 };
        Self {
            curve: hz.into_iter().zip(db).collect(),
            bands: BAND_FREQS.iter().zip(&voice.gains).map(|(&f, &g)| (f64::from(f), gain(g))).collect(),
            background: t.field,
            line: t.line,
            line_strong: t.line_strong,
            ink: t.ink_3,
            accent: if active { t.shu } else { t.ink_3 },
            node: t.panel,
        }
    }

    fn paint(&self, c: &mut CanvasPaint) {
        let (w, h) = (c.width, c.height);
        c.fill_rect(Rect { x: 0.0, y: 0.0, width: w, height: h }, self.background, 2.0);
        let corners = [(0.5, 0.5), (w - 0.5, 0.5), (w - 0.5, h - 0.5), (0.5, h - 0.5), (0.5, 0.5)];
        for side in corners.windows(2) {
            let [from, to] = [side[0], side[1]].map(|(x, y)| Point { x, y });
            c.stroke_line(from, to, self.line_strong, 1.0);
        }
        let area = EqArea::new(w, h);
        self.paint_grid(c, &area);
        for part in self.curve.windows(2) {
            c.stroke_line(area.at(part[0]), area.at(part[1]), self.accent, 2.0);
        }
        for &band in &self.bands {
            let Point { x, y } = area.at(band);
            for (r, color) in [(8.0, self.accent), (5.0, self.node)] {
                c.fill_rect(Rect { x: x - r, y: y - r, width: r * 2.0, height: r * 2.0 }, color, r);
            }
        }
    }

    fn paint_grid(&self, c: &mut CanvasPaint, area: &EqArea) {
        for (hz, lbl) in [(100.0, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
            let x = area.x(hz);
            c.stroke_line(Point { x, y: area.top }, Point { x, y: area.bottom }, self.line, 1.0);
            c.fill_text(
                Rect { x: x - 20.0, y: area.bottom + 3.0, width: 40.0, height: 14.0 },
                lbl,
                self.ink,
                10.0,
                TextAlign::Center,
            );
        }
        for (db, lbl) in [(-12.0, "-12"), (0.0, "0"), (12.0, "+12")] {
            let y = area.y(db);
            let lc = if db == 0.0 { self.line_strong } else { self.line };
            c.stroke_line(Point { x: area.left, y }, Point { x: area.right, y }, lc, 1.0);
            c.fill_text(
                Rect { x: 2.0, y: y - 7.0, width: 28.0, height: 14.0 },
                lbl,
                self.ink,
                10.0,
                TextAlign::End,
            );
        }
    }
}

/// Ecualizador: la curva de respuesta (30 Hz..16 kHz, ±15 dB) y cinco puntos que se arrastran.
pub fn eq_curve(
    voice: &Voice,
    active: bool,
    dragging: Rc<Cell<Option<usize>>>,
    on_change: impl Fn(usize, f32) + 'static,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let plot = EqPlot::new(voice, active, t);
    let style = Style {
        size: creamui::core::layout::Size {
            width: Dimension::Percent(1.0),
            height: Dimension::Length(EQ_HEIGHT),
        },
        min_size: creamui::core::layout::Size {
            width: Dimension::Length(60.0),
            height: Dimension::Length(EQ_HEIGHT),
        },
        ..Default::default()
    };

    let on_change: Rc<dyn Fn(usize, f32)> = Rc::new(on_change);
    let (on_start, on_move) = (on_change.clone(), on_change);
    let (start, moving, end) = (dragging.clone(), dragging.clone(), dragging);
    let canvas = RawCanvas::new(style, move |c| plot.paint(c))
        .on_drag_start(move |p, rect| {
            let (band, db) = eq_at(p, rect.width, rect.height, None);
            start.set(Some(band));
            on_start(band, db);
        })
        .on_drag(move |p, rect| {
            if let Some(band) = moving.get() {
                on_move(band, eq_at(p, rect.width, rect.height, Some(band)).1);
            }
        })
        .on_drag_end(move || end.set(None));
    Box::new(canvas)
}

/// Código QR renderizado con módulos nítidos negro sobre blanco (sin depender del tema).
pub fn qr_canvas(uri: &str, size: f32) -> BoxedWidget {
    let matrix: Vec<bool>;
    let width: usize;
    if let Ok(code) = QrCode::with_error_correction_level(uri.as_bytes(), qrcode::EcLevel::M) {
        width = code.width();
        matrix = code
            .to_colors()
            .into_iter()
            .map(|c| c == QrModule::Dark)
            .collect();
    } else {
        width = 0;
        matrix = Vec::new();
    }

    let style = Style {
        size: creamui::core::layout::Size {
            width: Dimension::Length(size),
            height: Dimension::Length(size),
        },
        flex_shrink: 0.0,
        ..Default::default()
    };

    Box::new(RawCanvas::new(style, move |c| {
        c.fill_rect(
            Rect { x: 0.0, y: 0.0, width: c.width, height: c.height },
            Color::rgb(255, 255, 255),
            0.0,
        );
        if width == 0 {
            return;
        }
        let quiet = 4.0f32;
        let cell = c.width.min(c.height) / (width as f32 + 2.0 * quiet);
        let ox = (c.width - width as f32 * cell) * 0.5;
        let oy = (c.height - width as f32 * cell) * 0.5;
        let black = Color::rgb(0, 0, 0);
        for y in 0..width {
            for x in 0..width {
                if matrix[y * width + x] {
                    c.fill_rect(
                        Rect {
                            x: ox + x as f32 * cell,
                            y: oy + y as f32 * cell,
                            width: cell + 0.4,
                            height: cell + 0.4,
                        },
                        black,
                        0.0,
                    );
                }
            }
        }
    }))
}

/// Tarjeta de preajuste de voz (nombre y estrella de favorito).
pub fn preset_card(
    voice: &Voice,
    active: bool,
    fav: bool,
    on_select: impl Fn(String) + 'static,
    on_fav: impl Fn(String) + 'static,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let vid_sel = voice.id.clone();
    let vid_fav = voice.id.clone();
    let border_col = if active { t.shu } else { t.line_strong };
    let border_w = if active { 2.0 } else { 1.0 };
    let fav_col = if fav { t.shu_text } else { t.ink_3 };

    let select_btn = RawButton::new(
        Style::default(),
        move || on_select(vid_sel.clone()),
    )
    .flex_grow(1.0)
    .flex_shrink(1.0)
    .min_width(0.0)
    .height(40.0 - border_w * 2.0)
    .background(t.field)
    .hover_style(StateStyle::new().background(t.hover))
    .child(Box::new(
        Flex::row()
            .fill()
            .min_width(0.0)
            .padding_xy(12.0, 4.0)
            .gap(10.0)
            .align(Align::Center)
            .child(Box::new(
                RawText::new(&voice.name, if active { t.shu_text } else { t.ink }, 12.5)
                    .bold(active)
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .min_width(0.0),
            )),
    ));

    let fav_btn = RawButton::new(
        Style::default(),
        move || on_fav(vid_fav.clone()),
    )
    .width(34.0)
    .flex_shrink(0.0)
    .height(40.0 - border_w * 2.0)
    .background(t.field)
    .hover_style(StateStyle::new().background(t.hover))
    .child(Box::new(
        Flex::row()
            .fill()
            .align(Align::Center)
            .justify(Justify::Center)
            .child(Box::new(
                RawText::new(if fav { "★" } else { "☆" }, fav_col, 15.0)
                    .text_align(TextAlign::Center),
            )),
    ));

    Box::new(
        Flex::row()
            .full_width()
            .min_width(0.0)
            .height(40.0)
            .border(border_col, border_w)
            .corner_radius(3.0)
            .background(t.field)
            .child(Box::new(select_btn))
            .child(Box::new(fav_btn)),
    )
}

/// Checkbox con etiqueta clickable.
pub fn labeled_checkbox(
    label: &str,
    checked: bool,
    enabled: bool,
    on_toggle: impl Fn(bool) + 'static,
    t: &UpliftoTokens,
) -> BoxedWidget {
    let cb: Rc<dyn Fn(bool)> = Rc::new(on_toggle);
    let cb1 = cb.clone();
    let cb2 = cb;
    let next = !checked;
    let txt_col = if enabled { t.ink } else { t.ink_off };
    let chk = Checkbox::new(checked, move || {
        if enabled {
            cb1(next);
        }
    })
    .flex_shrink(0.0);
    Box::new(
        RawButton::new(Style::default(), move || {
            if enabled {
                cb2(next);
            }
        })
        .padding(2.0)
        .min_width(0.0)
        .flex_shrink(1.0)
        .child(Box::new(
            Flex::row()
                .min_width(0.0)
                .gap(8.0)
                .align(Align::Center)
                .child(Box::new(chk))
                .child(Box::new(
                    RawText::new(label, txt_col, 13.0)
                        .flex_shrink(1.0)
                        .min_width(0.0),
                )),
        )),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_punto_del_ecualizador_cae_donde_se_lo_suelta() {
        for (w, h) in [(300.0, EQ_HEIGHT), (900.0, EQ_HEIGHT)] {
            let area = EqArea::new(w, h);
            for (band, &hz) in BAND_FREQS.iter().enumerate() {
                for db in [-GAIN_LIMIT, -3.5, 0.0, 7.0, GAIN_LIMIT] {
                    let at = area.at((f64::from(hz), f64::from(db)));
                    let (got, value) = eq_at(at, w, h, None);
                    assert_eq!(got, band);
                    assert!((value - db).abs() < 0.11, "{hz} Hz: {value} y {db}");
                }
            }
        }
    }

    #[test]
    fn el_ecualizador_toma_la_banda_mas_cercana_y_respeta_el_tope() {
        let (w, h) = (446.0, EQ_HEIGHT);
        let mid = EQ_MARGIN[1] + (h - EQ_MARGIN[1] - EQ_MARGIN[3]) * 0.5;
        let at = |x: f32, y: f32, band| eq_at(Point { x, y }, w, h, band);
        assert_eq!(at(EQ_MARGIN[0] + 400.0 * 0.558, mid, None), (2, 0.0));
        assert_eq!(at(0.0, 0.0, None), (0, GAIN_LIMIT));
        assert_eq!(at(w, h, None), (4, -GAIN_LIMIT));
        // Mientras se arrastra, pasar por encima de otra banda no la cambia
        assert_eq!(at(w, mid, Some(1)), (1, 0.0));
    }
}
