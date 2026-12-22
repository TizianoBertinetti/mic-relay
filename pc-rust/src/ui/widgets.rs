//! Widgets reutilizables de Mic Relay con estética Uplifto sobre CreamUI (`RawCanvas`, `RawView`, etc.).

use std::rc::Rc;
use std::sync::OnceLock;

use creamui::core::layout::{Dimension, Position, Style};
use creamui::core::{BoxedWidget, Point, Rect, StateStyle, Styled, TextAlign};
use creamui::image::{Image, ImageData, ImageFit};
use creamui::theme::Color;
use creamui::widgets::layout::{Align, Flex, Justify, Wrap};
use creamui::widgets::raw::{RawButton, RawCanvas, RawText, RawView};
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, Checkbox};
use qrcode::{Color as QrModule, QrCode};

use crate::ui::theme::UpliftoTokens;
use crate::voice_fx::{self, Voice, BAND_FREQS};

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

/// Curva de respuesta del ecualizador (eje logarítmico 30 Hz..16 kHz, ±15 dB).
pub fn eq_curve(voice: &Voice, active: bool, t: &UpliftoTokens) -> BoxedWidget {
    const F_MIN: f64 = 30.0;
    const F_MAX: f64 = 16_000.0;
    const DB_RANGE: f64 = 15.0;
    const N_PTS: usize = 120;

    let log_min = F_MIN.log10();
    let log_span = F_MAX.log10() - log_min;
    let freqs: Vec<f64> = (0..N_PTS)
        .map(|i| F_MIN * (F_MAX / F_MIN).powf(i as f64 / (N_PTS - 1) as f64))
        .collect();
    let resp = if active {
        voice_fx::response_db(voice, &freqs)
    } else {
        vec![0.0; N_PTS]
    };

    let pts_norm: Vec<(f32, f32)> = freqs
        .iter()
        .zip(resp.iter())
        .map(|(&f, &db)| {
            let nx = ((f.log10() - log_min) / log_span) as f32;
            let ny = (db.clamp(-DB_RANGE, DB_RANGE) / DB_RANGE) as f32;
            (nx, ny)
        })
        .collect();
    let band_pts: Vec<(f32, f32)> = BAND_FREQS
        .iter()
        .zip(voice.gains.iter())
        .map(|(&f0, &g)| {
            let nx = (((f0 as f64).log10() - log_min) / log_span) as f32;
            let g_val = if active { g as f64 } else { 0.0 };
            let ny = (g_val.clamp(-DB_RANGE, DB_RANGE) / DB_RANGE) as f32;
            (nx, ny)
        })
        .collect();
    let grid_x: Vec<(f32, &'static str)> = [(100.0_f64, "100"), (1000.0_f64, "1k"), (10_000.0_f64, "10k")]
        .into_iter()
        .map(|(f, lbl)| (((f.log10() - log_min) / log_span) as f32, lbl))
        .collect();

    let bg = t.field;
    let line_c = t.line;
    let line_strong = t.line_strong;
    let ink_3 = t.ink_3;
    let curve_col = if active { t.shu } else { t.ink_3 };
    let node_fill = t.panel;

    let style = Style {
        size: creamui::core::layout::Size {
            width: Dimension::Percent(1.0),
            height: Dimension::Length(154.0),
        },
        min_size: creamui::core::layout::Size {
            width: Dimension::Length(60.0),
            height: Dimension::Length(154.0),
        },
        ..Default::default()
    };

    Box::new(RawCanvas::new(style, move |c| {
        let w = c.width;
        let h = c.height;
        c.fill_rect(Rect { x: 0.0, y: 0.0, width: w, height: h }, bg, 2.0);
        c.stroke_line(Point { x: 0.0, y: 0.5 }, Point { x: w, y: 0.5 }, line_strong, 1.0);
        c.stroke_line(Point { x: 0.0, y: h - 0.5 }, Point { x: w, y: h - 0.5 }, line_strong, 1.0);
        c.stroke_line(Point { x: 0.5, y: 0.0 }, Point { x: 0.5, y: h }, line_strong, 1.0);
        c.stroke_line(Point { x: w - 0.5, y: 0.0 }, Point { x: w - 0.5, y: h }, line_strong, 1.0);

        let left = 34.0;
        let top = 10.0;
        let right = (w - 12.0).max(left + 20.0);
        let bottom = (h - 22.0).max(top + 20.0);
        let pw = right - left;
        let ph = bottom - top;
        let mid_y = top + ph * 0.5;
        let half_ph = ph * 0.5;

        // Rejilla de frecuencias
        for &(nx, lbl) in &grid_x {
            let x = left + nx * pw;
            c.stroke_line(Point { x, y: top }, Point { x, y: bottom }, line_c, 1.0);
            c.fill_text(
                Rect { x: x - 20.0, y: bottom + 3.0, width: 40.0, height: 14.0 },
                lbl,
                ink_3,
                10.0,
                TextAlign::Center,
            );
        }
        // Rejilla de dB
        for (db_norm, lbl) in [(-12.0 / 15.0, "-12"), (0.0, "0"), (12.0 / 15.0, "+12")] {
            let y = mid_y - db_norm * half_ph;
            let lc = if db_norm == 0.0 { line_strong } else { line_c };
            c.stroke_line(Point { x: left, y }, Point { x: right, y }, lc, 1.0);
            c.fill_text(
                Rect { x: 2.0, y: y - 7.0, width: 28.0, height: 14.0 },
                lbl,
                ink_3,
                10.0,
                TextAlign::End,
            );
        }

        // Curva de respuesta logarítmica precalculada
        let mut prev: Option<Point> = None;
        for &(nx, ny) in &pts_norm {
            let pt = Point {
                x: left + nx * pw,
                y: mid_y - ny * half_ph,
            };
            if let Some(p0) = prev {
                c.stroke_line(p0, pt, curve_col, 2.0);
            }
            prev = Some(pt);
        }

        // Nodos de las 5 bandas
        for &(nx, ny) in &band_pts {
            let cx = left + nx * pw;
            let cy = mid_y - ny * half_ph;
            c.fill_rect(
                Rect { x: cx - 4.0, y: cy - 4.0, width: 8.0, height: 8.0 },
                curve_col,
                4.0,
            );
            c.fill_rect(
                Rect { x: cx - 2.0, y: cy - 2.0, width: 4.0, height: 4.0 },
                node_fill,
                2.0,
            );
        }
    }))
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

/// Tarjeta de preajuste de voz (icono 3 barras, nombre y estrella de favorito).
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
    let icon_bg = if active { t.shu } else { t.line };
    let bar_col = if active { t.on_shu } else { t.ink_3 };
    let fav_col = if fav { t.shu_text } else { t.ink_3 };

    let icon_style = Style {
        size: creamui::core::layout::Size {
            width: Dimension::Length(38.0),
            height: Dimension::Length(38.0),
        },
        flex_shrink: 0.0,
        ..Default::default()
    };
    let icon = RawCanvas::new(icon_style, move |c| {
        c.fill_rect(Rect { x: 0.0, y: 0.0, width: c.width, height: c.height }, icon_bg, 2.0);
        for (i, bh) in [10.0f32, 20.0, 14.0].iter().enumerate() {
            c.fill_rect(
                Rect {
                    x: 8.5 + i as f32 * 8.0,
                    y: (c.height - bh) * 0.5,
                    width: 5.0,
                    height: *bh,
                },
                bar_col,
                0.0,
            );
        }
    });

    let select_btn = RawButton::new(
        Style::default(),
        move || on_select(vid_sel.clone()),
    )
    .flex_grow(1.0)
    .flex_shrink(1.0)
    .min_width(0.0)
    .height(54.0)
    .background(t.field)
    .hover_style(StateStyle::new().background(t.hover))
    .child(Box::new(
        Flex::row()
            .fill()
            .min_width(0.0)
            .padding_xy(8.0, 6.0)
            .gap(10.0)
            .align(Align::Center)
            .child(Box::new(icon))
            .child(Box::new(
                RawText::new(&voice.name, t.ink, 12.5)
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
    .height(54.0)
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
            .height(56.0)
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
