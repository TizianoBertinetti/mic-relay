//! Sistema de diseño Uplifto: estilo japonés de los 90 (*washi* claro y *urushi* oscuro)
//! mapeado a `creamui::Theme` y `creamui::ColorScheme`.

use creamui::theme::{Color, ColorScheme, SelectionStyle, Theme, Typography};

#[derive(Debug, Clone, Copy)]
pub struct UpliftoTokens {
    pub is_dark: bool,
    pub paper: Color,
    pub sidebar: Color,
    pub panel: Color,
    pub panel_head: Color,
    pub field: Color,
    pub field_ro: Color,
    pub hover: Color,
    pub line: Color,
    pub line_strong: Color,
    pub ruled: Color,
    pub rule: Color,
    pub ink: Color,
    pub ink_2: Color,
    pub ink_3: Color,
    pub ink_off: Color,
    pub shu: Color,
    pub shu_hover: Color,
    pub shu_press: Color,
    pub shu_text: Color,
    pub on_shu: Color,
    pub ai: Color,
    pub select_bg: Color,
    pub ok_ink: Color,
    pub ok_bg: Color,
    pub ok_dot: Color,
    pub warn_ink: Color,
    pub warn_bg: Color,
    pub warn_dot: Color,
    pub err_ink: Color,
    pub err_bg: Color,
    pub err_dot: Color,
    pub idle_ink: Color,
    pub idle_bg: Color,
    pub idle_dot: Color,
    pub preview_bg: Color,
    pub preview_ink: Color,
}

impl UpliftoTokens {
    pub const fn light() -> Self {
        Self {
            is_dark: false,
            paper: Color::rgb(0xF2, 0xEE, 0xE6),
            sidebar: Color::rgb(0xE8, 0xE2, 0xD6),
            panel: Color::rgb(0xFC, 0xFA, 0xF6),
            panel_head: Color::rgb(0xF5, 0xF1, 0xE9),
            field: Color::rgb(0xFF, 0xFE, 0xFB),
            field_ro: Color::rgb(0xF3, 0xEF, 0xE7),
            hover: Color::rgb(0xEC, 0xE6, 0xDB),
            line: Color::rgb(0xDE, 0xD7, 0xCA),
            line_strong: Color::rgb(0xC3, 0xBA, 0xA9),
            ruled: Color::rgb(0xED, 0xE8, 0xDF),
            rule: Color::rgb(0x2B, 0x29, 0x25),
            ink: Color::rgb(0x23, 0x21, 0x1D),
            ink_2: Color::rgb(0x5F, 0x59, 0x4F),
            ink_3: Color::rgb(0x6F, 0x68, 0x5C),
            ink_off: Color::rgb(0xA3, 0x9C, 0x8F),
            shu: Color::rgb(0xC8, 0x40, 0x2B),
            shu_hover: Color::rgb(0xB5, 0x39, 0x24),
            shu_press: Color::rgb(0x9E, 0x31, 0x1E),
            shu_text: Color::rgb(0xB2, 0x3A, 0x26),
            on_shu: Color::rgb(0xFF, 0xF9, 0xF2),
            ai: Color::rgb(0x2D, 0x4C, 0x74),
            select_bg: Color::rgb(0xDC, 0xE3, 0xEC),
            ok_ink: Color::rgb(0x2E, 0x6B, 0x45),
            ok_bg: Color::rgb(0xE1, 0xED, 0xE2),
            ok_dot: Color::rgb(0x3E, 0x8C, 0x58),
            warn_ink: Color::rgb(0x86, 0x59, 0x0D),
            warn_bg: Color::rgb(0xF6, 0xEA, 0xCB),
            warn_dot: Color::rgb(0xD2, 0x9A, 0x20),
            err_ink: Color::rgb(0xA1, 0x29, 0x1E),
            err_bg: Color::rgb(0xF7, 0xE0, 0xDB),
            err_dot: Color::rgb(0xCC, 0x3B, 0x2C),
            idle_ink: Color::rgb(0x6A, 0x63, 0x58),
            idle_bg: Color::rgb(0xEC, 0xE7, 0xDE),
            idle_dot: Color::rgb(0xA9, 0xA0, 0x91),
            preview_bg: Color::rgb(0x1D, 0x1C, 0x1A),
            preview_ink: Color::rgb(0xE6, 0xDF, 0xD2),
        }
    }

    pub const fn dark() -> Self {
        Self {
            is_dark: true,
            paper: Color::rgb(0x1B, 0x1A, 0x18),
            sidebar: Color::rgb(0x15, 0x14, 0x13),
            panel: Color::rgb(0x23, 0x22, 0x20),
            panel_head: Color::rgb(0x1F, 0x1E, 0x1C),
            field: Color::rgb(0x18, 0x17, 0x15),
            field_ro: Color::rgb(0x1E, 0x1D, 0x1B),
            hover: Color::rgb(0x2B, 0x29, 0x26),
            line: Color::rgb(0x35, 0x32, 0x2D),
            line_strong: Color::rgb(0x4A, 0x46, 0x3F),
            ruled: Color::rgb(0x29, 0x27, 0x24),
            rule: Color::rgb(0xE7, 0xE0, 0xD3),
            ink: Color::rgb(0xEC, 0xE6, 0xDA),
            ink_2: Color::rgb(0xAB, 0xA3, 0x95),
            ink_3: Color::rgb(0x95, 0x8D, 0x80),
            ink_off: Color::rgb(0x6A, 0x64, 0x5A),
            shu: Color::rgb(0xC9, 0x45, 0x2E),
            shu_hover: Color::rgb(0xD6, 0x52, 0x39),
            shu_press: Color::rgb(0xA9, 0x3A, 0x26),
            shu_text: Color::rgb(0xE0, 0x6A, 0x50),
            on_shu: Color::rgb(0xFF, 0xF6, 0xEE),
            ai: Color::rgb(0x8E, 0xA8, 0xCB),
            select_bg: Color::rgb(0x2B, 0x36, 0x46),
            ok_ink: Color::rgb(0x8D, 0xC2, 0x9C),
            ok_bg: Color::rgb(0x1E, 0x2B, 0x22),
            ok_dot: Color::rgb(0x5D, 0xAA, 0x74),
            warn_ink: Color::rgb(0xDD, 0xB3, 0x5F),
            warn_bg: Color::rgb(0x30, 0x28, 0x1A),
            warn_dot: Color::rgb(0xD7, 0xA0, 0x30),
            err_ink: Color::rgb(0xEC, 0x8D, 0x7C),
            err_bg: Color::rgb(0x3A, 0x21, 0x1C),
            err_dot: Color::rgb(0xDD, 0x58, 0x40),
            idle_ink: Color::rgb(0xAB, 0xA3, 0x95),
            idle_bg: Color::rgb(0x2A, 0x28, 0x25),
            idle_dot: Color::rgb(0x6E, 0x67, 0x5D),
            preview_bg: Color::rgb(0x0F, 0x0E, 0x0D),
            preview_ink: Color::rgb(0xDD, 0xD6, 0xC8),
        }
    }

    pub fn from_mode(mode: &str) -> Self {
        if mode == "dark" {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn state_colors(&self, state: &str) -> (Color, Color, Color, &'static str) {
        match state {
            "ok" => (self.ok_ink, self.ok_bg, self.ok_dot, "○"),
            "warn" => (self.warn_ink, self.warn_bg, self.warn_dot, "△"),
            "error" => (self.err_ink, self.err_bg, self.err_dot, "×"),
            _ => (self.idle_ink, self.idle_bg, self.idle_dot, "-"),
        }
    }
}

pub fn uplifto_theme(mode: &str) -> (Theme, UpliftoTokens) {
    let t = UpliftoTokens::from_mode(mode);
    let colors = ColorScheme {
        surface: t.paper,
        surface_elevated: t.panel,
        surface_hover: t.hover,
        accent: t.shu,
        accent_hover: t.shu_hover,
        accent_pressed: t.shu_press,
        selection_background: t.select_bg,
        selection_text: t.ink,
        text_primary: t.ink,
        text_secondary: t.ink_2,
        text_disabled: t.ink_off,
        border: t.line,
        border_strong: t.line_strong,
        danger: t.err_dot,
        warning: t.warn_dot,
        success: t.ok_dot,
    };

    let mut theme = if t.is_dark {
        Theme::dark()
    } else {
        Theme::light()
    };
    theme.name = if t.is_dark { "Uplifto Urushi" } else { "Uplifto Washi" };
    theme.colors = colors;
    theme.font_family = "Segoe UI";
    theme.typography = Typography {
        caption: 11.5,
        body: 13.0,
        section: 16.0,
        title: 22.0,
    };
    theme.radius_small = 2.0;
    theme.radius_medium = 3.0;
    theme.radius_large = 4.0;
    theme.button_radius = 3.0;
    theme.checkbox_radius = 2.0;
    theme.input_radius = 3.0;
    theme.textarea_radius = 3.0;
    theme.card_radius = 3.0;
    theme.scroll_radius = 3.0;
    theme.tabs_radius = 3.0;
    theme.tab_radius = 2.0;
    theme.tab_selection = SelectionStyle::Indicator;
    theme.sidebar_radius = 0.0;
    theme.sidebar_item_radius = 3.0;
    theme.sidebar_selection = SelectionStyle::Indicator;
    theme.indicator_thickness = 3.0;

    (theme, t)
}
