//! Página `06 Registro`: visor de hasta 500 eventos con marca `○`/`△`/`×`/`-`, Copiar y Limpiar.

use std::rc::Rc;

use creamui::core::layout::Style;
use creamui::core::{BoxedWidget, Styled};
use creamui::widgets::layout::Flex;
use creamui::widgets::raw::RawText;
use creamui::widgets::{Button, ButtonSize, ButtonState, ButtonVariant, ScrollView};

use crate::ui::theme::UpliftoTokens;
use crate::ui::widgets;
use crate::ui::UiState;

pub fn build(st: &Rc<UiState>, t: &UpliftoTokens, avail_w: f32) -> BoxedWidget {
    let st_cp = st.clone();
    let btn_copy = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Copiar",
        ButtonState::Normal,
        move || {
            let joined = st_cp
                .logs
                .borrow()
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            st_cp.copy_to_clipboard(&joined, "Registro copiado al portapapeles");
        },
    );

    let st_clr = st.clone();
    let btn_clear = Button::styled(
        ButtonVariant::Tertiary,
        ButtonSize::Sm,
        "Limpiar",
        ButtonState::Normal,
        move || {
            st_clr.logs.borrow_mut().clear();
            st_clr.bump();
        },
    );

    let lines = st.logs.borrow().clone();
    let rows: Vec<BoxedWidget> = if lines.is_empty() {
        vec![widgets::note_text("Todavía no hay eventos registrados.", t)]
    } else {
        lines
            .iter()
            .map(|line| {
                let color = if line.contains("  × ") {
                    t.err_ink
                } else if line.contains("  △ ") {
                    t.warn_ink
                } else if line.contains("  ○ ") {
                    t.ok_ink
                } else {
                    t.ink_2
                };
                Box::new(
                    RawText::new(line, color, 12.0)
                        .font_family("Consolas")
                        .width("100%")
                        .min_width(0.0),
                ) as BoxedWidget
            })
            .collect()
    };

    let inner_w = (avail_w - 38.0).max(180.0);
    let list = ScrollView::controlled(Style::default(), st.log_scroll.clone())
        .flex_grow(1.0)
        .width("100%")
        .height("100%")
        .min_width(0.0)
        .background(t.field)
        .border(t.line, 1.0)
        .corner_radius(2.0)
        .child(Box::new(
            Flex::column()
                .width(inner_w)
                .min_width(0.0)
                .padding_xy(10.0, 8.0)
                .gap(3.0)
                .with_children(rows),
        ));

    Box::new(
        Flex::column()
            .fill()
            .background(t.panel)
            .border(t.line, 1.0)
            .corner_radius(3.0)
            .child(Box::new(
                Flex::row()
                    .full_width()
                    .padding_xy(14.0, 9.0)
                    .background(t.panel_head)
                    .justify(creamui::widgets::layout::Justify::Between)
                    .align(creamui::widgets::layout::Align::Center)
                    .child(Box::new(
                        RawText::new("EVENTOS", t.ink_2, 11.5).bold(true),
                    ))
                    .child(Box::new(
                        Flex::row()
                            .gap(6.0)
                            .child(Box::new(btn_copy))
                            .child(Box::new(btn_clear)),
                    )),
            ))
            .child(widgets::hrule(t))
            .child(Box::new(
                Flex::column()
                    .fill()
                    .grow(1.0)
                    .padding_xy(12.0, 10.0)
                    .child(Box::new(list)),
            )),
    )
}
