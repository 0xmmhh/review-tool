//! Themes ported 1:1 from editor themes (T-151, T-152). Every colour below is the
//! one the original VS Code theme sets (translucent colours flattened over
//! the editor background), with no contrast nudging, and each is drawn with
//! the Solid look: opaque surfaces, nothing translucent.
//!
//! Sources (VS Code Marketplace): Fili.VSCode2026 Dark by FiliArrochada
//! (MIT), Omarchy by just-a-man (MIT), Cursor Dark by evanlong (no licence
//! stated), Cute Cupcake by jenna-studio (MIT). None of them sets a font; the
//! `code_font` / `ui_font` of each are our picks (T-154); since T-200 only
//! OpenMono ships with the app (T-214), so a theme's font applies when installed.

use crate::theme::{Appearance, Colors, DiffColors, Theme, mix};

/// Syntax colours by family: comment, keyword, string, number, type,
/// function, property, tag, attribute, operator, plain, invalid.
pub type Syn = [u32; 12];

/// One ported theme: the colours the app needs, picked from the original.
#[derive(Debug, Clone, Copy)]
pub struct Ported {
    pub id: &'static str,
    pub name: &'static str,
    pub appearance: Appearance,
    /// Editor background: cards and code.
    pub editor: u32,
    /// Side bar background: the sidebar panel.
    pub side: u32,
    /// Behind the cards: the window.
    pub window: u32,
    pub line_hl: u32,
    pub hover: u32,
    pub selected: u32,
    pub border: u32,
    pub group_border: u32,
    /// Tooltips and widgets.
    pub widget: u32,
    /// Outline of a focused element.
    pub focus: u32,
    /// Fill of buttons, and the text on it.
    pub button: u32,
    pub button_fg: u32,
    /// The accent as text and outlines (the button colour when it reads).
    pub brand: u32,
    pub ink: u32,
    pub muted: u32,
    pub faint: u32,
    pub ok: u32,
    pub bad: u32,
    pub warn: u32,
    pub add_rail: u32,
    pub del_rail: u32,
    pub add_bg: u32,
    pub del_bg: u32,
    pub add_word: u32,
    pub del_word: u32,
    pub syn: Syn,
    /// Fonts that suit the theme (the user's own choice wins afterwards).
    pub code_font: &'static str,
    pub ui_font: Option<&'static str>,
}

/// The theme used when none (or an unknown one) is chosen.
pub const DEFAULT_ID: &str = "fili-dark";

pub const PORTED: &[Ported] = &[
    Ported {
        id: "fili-dark",
        name: "Fili.VSCode2026 Dark",
        appearance: Appearance::Dark,
        editor: 0x1e1e1e,
        side: 0x282828,
        window: 0x282828,
        line_hl: 0x272727,
        hover: 0x313131,
        selected: 0x353535,
        border: 0x454545,
        group_border: 0x454545,
        widget: 0x2c2c2c,
        focus: 0x9184ee,
        button: 0x403582,
        button_fg: 0xfafafa,
        brand: 0x9184ee,
        ink: 0xdcdcdc,
        muted: 0xd1d1d1,
        faint: 0x8a8a8a,
        ok: 0x0dbc79,
        bad: 0xd03e3e,
        warn: 0xe5e510,
        add_rail: 0x6ccb5f,
        del_rail: 0xff99a4,
        add_bg: 0x15352c,
        del_bg: 0x2d0000,
        add_word: 0x265e4d,
        del_word: 0x3c0000,
        syn: [
            0x57a64a, 0x569cd6, 0xd69d85, 0xb5cea8, 0x4ec9b0, 0xdcdcaa, 0xd7ba7d, 0x569cd6,
            0x92caf4, 0xb4b4b4, 0xdcdcdc, 0xfc3e36,
        ],
        code_font: "JetBrainsMono Nerd Font",
        ui_font: None,
    },
    Ported {
        id: "omarchy",
        name: "Omarchy",
        appearance: Appearance::Dark,
        editor: 0x2e3440,
        side: 0x2e3440,
        window: 0x2e3440,
        line_hl: 0x3b4252,
        hover: 0x3b4252,
        selected: 0x3b4955,
        border: 0x3b4252,
        group_border: 0x3b4252,
        widget: 0x2e3440,
        focus: 0x88c0d0,
        button: 0x88c0d0,
        button_fg: 0x2e3440,
        brand: 0x88c0d0,
        ink: 0xadb5c4,
        muted: 0x8a92a2,
        faint: 0x667080,
        ok: 0xa3be8c,
        bad: 0xbf616a,
        warn: 0xebcb8b,
        add_rail: 0xa3be8c,
        del_rail: 0xdf8892,
        add_bg: 0x35483e,
        del_bg: 0x49373d,
        add_word: 0x495d4d,
        del_word: 0x59404a,
        syn: [
            0x667080, 0x81a1c1, 0xa3be8c, 0xb48ead, 0x8fbcbb, 0x88c0d0, 0x8fbcbb, 0x81a1c1,
            0x8fbcbb, 0x81a1c1, 0xadb5c4, 0xbf616a,
        ],
        code_font: "MonaspiceNe Nerd Font",
        ui_font: Some("MonaspiceNe Nerd Font"),
    },
    Ported {
        id: "cursor-dark",
        name: "Cursor Dark",
        appearance: Appearance::Dark,
        editor: 0x181818,
        side: 0x141414,
        window: 0x141414,
        line_hl: 0x262626,
        hover: 0x262626,
        selected: 0x313131,
        border: 0x282828,
        group_border: 0x282828,
        widget: 0x141414,
        focus: 0x383838,
        button: 0x81a1c1,
        button_fg: 0x191c22,
        brand: 0x81a1c1,
        ink: 0xf0f0f0,
        muted: 0x9a9a9a,
        faint: 0x666666,
        ok: 0x3fa266,
        bad: 0xfc6b83,
        warn: 0xf1b467,
        add_rail: 0x3fa266,
        del_rail: 0xe34671,
        add_bg: 0x203428,
        del_bg: 0x381322,
        add_word: 0x24412f,
        del_word: 0x5c3138,
        syn: [
            0x9a9a9a, 0x82d2ce, 0xe394dc, 0xebc88d, 0x87c3ff, 0xefb080, 0xd6d6dd, 0xaaa0fa,
            0xaaa0fa, 0xd6d6dd, 0xf0f0f0, 0xe34671,
        ],
        code_font: "GeistMono Nerd Font",
        ui_font: None,
    },
    Ported {
        id: "cute-cupcake",
        name: "Cute Cupcake",
        appearance: Appearance::Light,
        editor: 0xf4f1c6,
        side: 0xdadcf6,
        window: 0xece7bc,
        line_hl: 0xeae6a4,
        hover: 0xcdd0f3,
        selected: 0xe3b6e3,
        border: 0xc4c7ee,
        group_border: 0xc0a4d4,
        widget: 0xfbfae6,
        focus: 0xc088c0,
        button: 0xe55aae,
        button_fg: 0xffffff,
        // Darkened from the original e55aae (2.9:1 as text on the cream) to 5.3:1;
        // the button keeps the original fill.
        brand: 0xb02a7a,
        ink: 0x3a3618,
        muted: 0x5a5882,
        faint: 0x7e7a52,
        ok: 0x1e8a52,
        bad: 0xc03a4e,
        warn: 0x9a7020,
        add_rail: 0x6fa86f,
        del_rail: 0xc86a6a,
        add_bg: 0xd2e1c7,
        del_bg: 0xefd0cc,
        add_word: 0xb0d0a1,
        del_word: 0xe5b4b4,
        syn: [
            0x7e7a52, 0x7a33b0, 0x8a6a00, 0x117a4d, 0x0c8480, 0x1f6fb8, 0x0c8480, 0xb83a8e,
            0x1a8242, 0xb83a8e, 0x3a3618, 0xc03a4e,
        ],
        code_font: "VictorMono Nerd Font",
        ui_font: Some("Avenir Next"),
    },
];

pub fn find(id: &str) -> Option<&'static Ported> {
    PORTED.iter().find(|t| t.id == id)
}

pub fn default_theme() -> &'static Ported {
    find(DEFAULT_ID).unwrap_or(&PORTED[0])
}

/// The whole UI theme of `d`.
pub fn build(d: &Ported) -> Theme {
    let dark = d.appearance == Appearance::Dark;
    let opaque = |c: u32| (c << 8) | 0xff;
    let toward = if dark { 0xffffff } else { 0x000000 };
    let colors = Colors {
        brand: d.brand,
        brand_fg: d.button_fg,
        ink: d.ink,
        muted: d.muted,
        faint: d.faint,
        surface: d.editor,
        sunken: d.window,
        sunken2: d.line_hl,
        code_bg: d.editor,
        hairline: opaque(d.border),
        hairline_strong: opaque(d.group_border),
        glass_subtle: opaque(d.line_hl),
        glass_surface: opaque(d.editor),
        glass_hover: opaque(d.selected),
        glass_strong: opaque(d.editor),
        glass_border: opaque(d.group_border),
        accent: d.button,
        accent_hover: mix(d.button, toward, 0.12),
        accent_pressed: mix(d.button, 0x000000, 0.2),
        accent_border: d.focus,
        success: d.ok,
        deletion: d.bad,
        note_fg: d.warn,
        note_bg: mix(d.editor, d.warn, if dark { 0.2 } else { 0.18 }),
        tooltip_bg: opaque(d.widget),
        frame: d.window,
        card: opaque(d.editor),
        panel: opaque(d.side),
        aurora: [d.editor; 3],
        glass_base: d.window,
    };
    let diff = DiffColors {
        text: d.ink,
        muted: d.muted,
        faint: d.faint,
        border: d.border,
        add_bg: d.add_bg,
        del_bg: d.del_bg,
        add_word_bg: d.add_word,
        del_word_bg: d.del_word,
        add_rail: d.add_rail,
        del_rail: d.del_rail,
        hunk_bg: d.editor,
    };
    Theme {
        appearance: d.appearance,
        colors,
        diff,
        repo_color: None,
        syn: Some(d.syn),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ported_theme_names_a_font_and_the_picker_finds_it() {
        for p in PORTED {
            assert!(!p.code_font.is_empty(), "{}", p.id);
            assert_eq!(crate::theme::fonts_of(p.id), (Some(p.code_font), p.ui_font));
        }
    }

    #[test]
    fn cupcake_accent_reads_as_text_on_its_cream() {
        let p = find("cute-cupcake").unwrap();
        let lum = |c: u32| {
            let f = |v: u32| {
                let x = v as f64 / 255.;
                if x <= 0.03928 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c >> 16 & 255) + 0.7152 * f(c >> 8 & 255) + 0.0722 * f(c & 255)
        };
        let (a, b) = (lum(p.brand), lum(p.editor));
        assert!((b + 0.05) / (a + 0.05) >= 4.5);
    }
}
