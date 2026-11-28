//! Full themes (T-145). A theme is a handful of source colours (background,
//! text, accent, three status colours and twelve syntax colours) plus the fonts
//! it comes with; [`build`] derives the rest of the UI palette from them and
//! nudges any text colour that would fall short of the contrast the app needs.
//! They follow the popular editor themes (Catppuccin, Tokyo Night, Dracula…).

use crate::theme::{Appearance, Colors, DiffColors, Theme, contrast, mix};

/// Syntax colours by family: comment, keyword, string, number, type,
/// function, property, tag, attribute, operator, plain, invalid.
pub type Syn = [u32; 12];

#[derive(Debug, Clone, Copy)]
pub struct ThemeDef {
    pub id: &'static str,
    pub name: &'static str,
    pub appearance: Appearance,
    pub bg: u32,
    pub fg: u32,
    pub accent: u32,
    pub success: u32,
    pub deletion: u32,
    pub warn: u32,
    pub syn: Syn,
    /// The code font the theme comes with (the user's own choice wins).
    pub code_font: Option<&'static str>,
    /// The interface font it comes with; `None` = the system font.
    pub ui_font: Option<&'static str>,
}

const JB: &str = "JetBrainsMono Nerd Font";
const GEIST: &str = "GeistMono Nerd Font";
const MONA: &str = "MonaspiceNe Nerd Font";
const COMMIT: &str = "CommitMono Nerd Font";
const OXP: &str = "0xProto Nerd Font";
const VICTOR: &str = "VictorMono Nerd Font";

macro_rules! def {
    ($id:literal, $name:literal, $app:ident, bg $bg:literal, fg $fg:literal, accent $ac:literal,
     ok $ok:literal, bad $bad:literal, warn $warn:literal, syn [$($s:literal),* $(,)?],
     code $code:expr, ui $ui:expr) => {
        ThemeDef {
            id: $id,
            name: $name,
            appearance: Appearance::$app,
            bg: $bg,
            fg: $fg,
            accent: $ac,
            success: $ok,
            deletion: $bad,
            warn: $warn,
            syn: [$($s),*],
            code_font: $code,
            ui_font: $ui,
        }
    };
}

pub const THEMES: &[ThemeDef] = &[
    def!("catppuccin-mocha", "Catppuccin Mocha", Dark, bg 0x1e1e2e, fg 0xcdd6f4, accent 0xcba6f7,
        ok 0xa6e3a1, bad 0xf38ba8, warn 0xf9e2af,
        syn [0x7f849c, 0xcba6f7, 0xa6e3a1, 0xfab387, 0xf9e2af, 0x89b4fa, 0x89dceb, 0xf38ba8, 0xf9e2af, 0x94e2d5, 0xcdd6f4, 0xf38ba8],
        code Some(JB), ui None),
    def!("catppuccin-macchiato", "Catppuccin Macchiato", Dark, bg 0x24273a, fg 0xcad3f5, accent 0xc6a0f6,
        ok 0xa6da95, bad 0xed8796, warn 0xeed49f,
        syn [0x8087a2, 0xc6a0f6, 0xa6da95, 0xf5a97f, 0xeed49f, 0x8aadf4, 0x91d7e3, 0xed8796, 0xeed49f, 0x8bd5ca, 0xcad3f5, 0xed8796],
        code Some(JB), ui None),
    def!("tokyo-night", "Tokyo Night", Dark, bg 0x1a1b26, fg 0xc0caf5, accent 0x7aa2f7,
        ok 0x9ece6a, bad 0xf7768e, warn 0xe0af68,
        syn [0x636da6, 0xbb9af7, 0x9ece6a, 0xff9e64, 0x2ac3de, 0x7aa2f7, 0x73daca, 0xf7768e, 0xe0af68, 0x89ddff, 0xc0caf5, 0xff5370],
        code Some(GEIST), ui None),
    def!("dracula", "Dracula", Dark, bg 0x282a36, fg 0xf8f8f2, accent 0xbd93f9,
        ok 0x50fa7b, bad 0xff5555, warn 0xf1fa8c,
        syn [0x7d8bb8, 0xff79c6, 0xf1fa8c, 0xbd93f9, 0x8be9fd, 0x50fa7b, 0x66d9ef, 0xff79c6, 0x50fa7b, 0xff79c6, 0xf8f8f2, 0xff5555],
        code Some(VICTOR), ui None),
    def!("one-dark", "One Dark Pro", Dark, bg 0x282c34, fg 0xabb2bf, accent 0x61afef,
        ok 0x98c379, bad 0xe06c75, warn 0xe5c07b,
        syn [0x7f848e, 0xc678dd, 0x98c379, 0xd19a66, 0xe5c07b, 0x61afef, 0xe06c75, 0xe06c75, 0xd19a66, 0x56b6c2, 0xabb2bf, 0xff6b6b],
        code Some(JB), ui None),
    def!("gruvbox-dark", "Gruvbox Dark", Dark, bg 0x282828, fg 0xebdbb2, accent 0xfabd2f,
        ok 0xb8bb26, bad 0xfb4934, warn 0xfabd2f,
        syn [0x928374, 0xfb4934, 0xb8bb26, 0xd3869b, 0xfabd2f, 0x8ec07c, 0x83a598, 0xfb4934, 0xfe8019, 0x8ec07c, 0xebdbb2, 0xfb4934],
        code Some(OXP), ui Some(OXP)),
    def!("nord", "Nord", Dark, bg 0x2e3440, fg 0xd8dee9, accent 0x88c0d0,
        ok 0xa3be8c, bad 0xbf616a, warn 0xebcb8b,
        syn [0x7b88a1, 0x81a1c1, 0xa3be8c, 0xb48ead, 0x8fbcbb, 0x88c0d0, 0x8fbcbb, 0x81a1c1, 0x8fbcbb, 0x81a1c1, 0xd8dee9, 0xbf616a],
        code Some(COMMIT), ui None),
    def!("rose-pine", "Rosé Pine", Dark, bg 0x191724, fg 0xe0def4, accent 0xc4a7e7,
        ok 0x9ccfd8, bad 0xeb6f92, warn 0xf6c177,
        syn [0x6e6a86, 0x31748f, 0xf6c177, 0xebbcba, 0x9ccfd8, 0xebbcba, 0xc4a7e7, 0x31748f, 0xc4a7e7, 0x908caa, 0xe0def4, 0xeb6f92],
        code Some(MONA), ui None),
    def!("kanagawa", "Kanagawa", Dark, bg 0x1f1f28, fg 0xdcd7ba, accent 0x7e9cd8,
        ok 0x98bb6c, bad 0xe46876, warn 0xe6c384,
        syn [0x727169, 0x957fb8, 0x98bb6c, 0xd27e99, 0x7aa89f, 0x7e9cd8, 0xe6c384, 0xe46876, 0xe6c384, 0xc0a36e, 0xdcd7ba, 0xe82424],
        code Some(MONA), ui None),
    def!("everforest", "Everforest", Dark, bg 0x2d353b, fg 0xd3c6aa, accent 0xa7c080,
        ok 0xa7c080, bad 0xe67e80, warn 0xdbbc7f,
        syn [0x859289, 0xe67e80, 0xa7c080, 0xd699b6, 0xdbbc7f, 0xa7c080, 0x83c092, 0xe67e80, 0xdbbc7f, 0xe69875, 0xd3c6aa, 0xe67e80],
        code Some(COMMIT), ui None),
    def!("github-dark", "GitHub Dark", Dark, bg 0x0d1117, fg 0xe6edf3, accent 0x58a6ff,
        ok 0x3fb950, bad 0xf85149, warn 0xd29922,
        syn [0x8b949e, 0xff7b72, 0xa5d6ff, 0x79c0ff, 0xffa657, 0xd2a8ff, 0x79c0ff, 0x7ee787, 0x79c0ff, 0xff7b72, 0xe6edf3, 0xf85149],
        code None, ui None),
    def!("night-owl", "Night Owl", Dark, bg 0x011627, fg 0xd6deeb, accent 0x82aaff,
        ok 0x22da6e, bad 0xef5350, warn 0xecc48d,
        syn [0x637777, 0xc792ea, 0xecc48d, 0xf78c6c, 0xffcb8b, 0x82aaff, 0x7fdbca, 0x7fdbca, 0xaddb67, 0x7fdbca, 0xd6deeb, 0xef5350],
        code Some(JB), ui Some(JB)),
    def!("synthwave", "Synthwave '84", Dark, bg 0x262335, fg 0xf4f1ff, accent 0xff7edb,
        ok 0x72f1b8, bad 0xfe4450, warn 0xfede5d,
        syn [0x8f93c6, 0xfede5d, 0xff8b39, 0xf97e72, 0xfe4450, 0x36f9f6, 0x72f1b8, 0xfe4450, 0xfede5d, 0xfede5d, 0xf4f1ff, 0xfe4450],
        code Some(VICTOR), ui Some(VICTOR)),
    def!("ayu-mirage", "Ayu Mirage", Dark, bg 0x1f2430, fg 0xcccac2, accent 0xffcc66,
        ok 0xd5ff80, bad 0xf28779, warn 0xffcc66,
        syn [0x8a93a6, 0xffa759, 0xd5ff80, 0xdfbfff, 0x73d0ff, 0xffd173, 0x5ccfe6, 0x5ccfe6, 0xffd173, 0xf29e74, 0xcccac2, 0xf28779],
        code Some(GEIST), ui None),
    def!("monokai-pro", "Monokai Pro", Dark, bg 0x2d2a2e, fg 0xfcfcfa, accent 0xffd866,
        ok 0xa9dc76, bad 0xff6188, warn 0xffd866,
        syn [0x8f8c90, 0xff6188, 0xffd866, 0xab9df2, 0x78dce8, 0xa9dc76, 0x78dce8, 0xff6188, 0xa9dc76, 0xff6188, 0xfcfcfa, 0xff6188],
        code Some(COMMIT), ui None),
    def!("vesper", "Vesper", Dark, bg 0x101010, fg 0xeeeeee, accent 0xffc799,
        ok 0x99ffe4, bad 0xff8080, warn 0xffc799,
        syn [0x8b8b8b, 0xa0a0a0, 0x99ffe4, 0xffc799, 0xffc799, 0xffc799, 0xeeeeee, 0xff8080, 0xffc799, 0xa0a0a0, 0xeeeeee, 0xff8080],
        code Some(GEIST), ui Some(GEIST)),
    def!("catppuccin-latte", "Catppuccin Latte", Light, bg 0xeff1f5, fg 0x4c4f69, accent 0x8839ef,
        ok 0x40a02b, bad 0xd20f39, warn 0xdf8e1d,
        syn [0x8c8fa1, 0x8839ef, 0x40a02b, 0xfe640b, 0xdf8e1d, 0x1e66f5, 0x179299, 0xd20f39, 0xdf8e1d, 0x179299, 0x4c4f69, 0xd20f39],
        code Some(JB), ui None),
    def!("cute-cupcake", "Cute Cupcake", Light, bg 0xf4f1c6, fg 0x3a3618, accent 0xe55aae,
        ok 0x1e8a52, bad 0xc03a4e, warn 0x9a7020,
        syn [0x7e7a52, 0x7a33b0, 0x8a6a00, 0x117a4d, 0x0c8480, 0x1f6fb8, 0x0c8480, 0xb83a8e, 0x1a8242, 0xb83a8e, 0x3a3618, 0xc03a4e],
        code None, ui None),
    def!("github-light", "GitHub Light", Light, bg 0xffffff, fg 0x1f2328, accent 0x0969da,
        ok 0x1a7f37, bad 0xcf222e, warn 0x9a6700,
        syn [0x6e7781, 0xcf222e, 0x0a3069, 0x0550ae, 0x953800, 0x8250df, 0x0550ae, 0x116329, 0x0550ae, 0xcf222e, 0x1f2328, 0x82071e],
        code None, ui None),
    def!("solarized-light", "Solarized Light", Light, bg 0xfdf6e3, fg 0x586e75, accent 0x268bd2,
        ok 0x859900, bad 0xdc322f, warn 0xb58900,
        syn [0x93a1a1, 0x859900, 0x2aa198, 0xd33682, 0xb58900, 0x268bd2, 0x268bd2, 0x268bd2, 0xb58900, 0x859900, 0x586e75, 0xdc322f],
        code Some(MONA), ui None),
    def!("rose-pine-dawn", "Rosé Pine Dawn", Light, bg 0xfaf4ed, fg 0x575279, accent 0x907aa9,
        ok 0x56949f, bad 0xb4637a, warn 0xea9d34,
        syn [0x9893a5, 0x286983, 0xea9d34, 0xd7827e, 0x56949f, 0xd7827e, 0x907aa9, 0x286983, 0x907aa9, 0x797593, 0x575279, 0xb4637a],
        code Some(MONA), ui None),
];

/// The theme called `id`.
pub fn find(id: &str) -> Option<&'static ThemeDef> {
    THEMES.iter().find(|t| t.id == id)
}

/// Move `fg` toward `target` until it reaches `min` contrast on every `bgs`.
fn ensure(mut fg: u32, bgs: &[u32], min: f32, target: u32) -> u32 {
    for _ in 0..40 {
        if bgs.iter().all(|&bg| contrast(fg, bg) >= min) {
            break;
        }
        fg = mix(fg, target, 0.06);
    }
    fg
}

fn rgba(rgb: u32, alpha: u32) -> u32 {
    (rgb << 8) | alpha
}

/// Themes carried over 1:1 from an editor theme: opaque colours exactly as
/// the original sets them (no contrast nudging, no glass), shown with the
/// Solid look whatever the Background setting says.
pub fn is_exact(id: &str) -> bool {
    id == "cute-cupcake"
}

/// "Cute Cupcake" by jenna-studio (MIT), from its `cute-cupcake` VS Code
/// theme: buttercream editor, periwinkle side bar, pink buttons.
fn cute_cupcake(d: &ThemeDef) -> Theme {
    let rgba_ff = |c: u32| (c << 8) | 0xff;
    let (editor, side, panel, line_hl, selection) =
        (0xf4f1c6, 0xdadcf6, 0xece7bc, 0xeae6a4, 0xe3b6e3);
    let (side_border, group_border, widget, focus) = (0xc4c7ee, 0xc0a4d4, 0xfbfae6, 0xc088c0);
    let (button, ink, muted, faint) = (0xe55aae, 0x3a3618, 0x5a5882, 0x7e7a52);
    let (ok, bad, warn) = (0x1e8a52, 0xc03a4e, 0x9a7020);
    let colors = Colors {
        brand: button,
        brand_fg: 0xffffff,
        ink,
        muted,
        faint,
        surface: editor,
        sunken: panel,
        sunken2: line_hl,
        code_bg: editor,
        hairline: rgba_ff(side_border),
        hairline_strong: rgba_ff(group_border),
        glass_subtle: rgba_ff(line_hl),
        glass_surface: rgba_ff(editor),
        glass_hover: rgba_ff(selection),
        glass_strong: rgba_ff(editor),
        glass_border: rgba_ff(group_border),
        accent: button,
        accent_hover: mix(button, 0x000000, 0.1),
        accent_pressed: mix(button, 0x000000, 0.2),
        accent_border: focus,
        success: ok,
        deletion: bad,
        note_fg: warn,
        note_bg: mix(editor, warn, 0.18),
        tooltip_bg: rgba_ff(widget),
        frame: panel,
        card: rgba_ff(editor),
        panel: rgba_ff(side),
        aurora: [editor, editor, editor],
        glass_base: panel,
    };
    let diff = DiffColors {
        text: ink,
        muted,
        faint: 0xb6ae6c,
        border: side_border,
        add_bg: mix(editor, ok, 0.16),
        del_bg: mix(editor, bad, 0.16),
        add_word_bg: mix(editor, ok, 0.32),
        del_word_bg: mix(editor, bad, 0.32),
        // The editor's own gutter colours for added and deleted lines.
        add_rail: 0x6fa86f,
        del_rail: 0xc86a6a,
        hunk_bg: editor,
    };
    Theme {
        appearance: d.appearance,
        colors,
        diff,
        repo_color: None,
        syn: Some(d.syn),
    }
}

/// The whole UI theme of `d`.
pub fn build(d: &ThemeDef) -> Theme {
    if d.id == "cute-cupcake" {
        return cute_cupcake(d);
    }
    let dark = d.appearance == Appearance::Dark;
    let (black, white) = (0x000000, 0xffffff);
    let toward = if dark { white } else { black };
    let bg = d.bg;
    let sunken = if dark {
        mix(bg, black, 0.28)
    } else {
        mix(bg, black, 0.04)
    };
    let sunken2 = mix(bg, d.fg, if dark { 0.10 } else { 0.08 });
    let code_bg = if dark {
        mix(bg, black, 0.12)
    } else {
        mix(bg, black, 0.025)
    };
    let surfaces = [bg, sunken, code_bg];

    let ink = ensure(d.fg, &surfaces, 7.5, toward);
    let muted = ensure(mix(ink, bg, 0.28), &surfaces, 4.8, toward);
    let faint = ensure(mix(ink, bg, 0.52), &[bg], 3.2, toward);
    let accent = d.accent;
    let mut brand = ensure(accent, &surfaces, 4.8, toward);
    for _ in 0..40 {
        if contrast(brand, mix(bg, brand, 0.12)) >= 4.7 {
            break;
        }
        brand = mix(brand, toward, 0.06);
    }
    let brand_fg = if contrast(black, accent) >= contrast(white, accent) {
        0x0b0c0e
    } else {
        0xffffff
    };
    let status = |c: u32| {
        // Readable as text on the surfaces and on its own 12 % tint.
        let mut c = ensure(c, &surfaces, 3.4, toward);
        for _ in 0..40 {
            if contrast(c, mix(bg, c, 0.12)) >= 4.6 {
                break;
            }
            c = mix(c, toward, 0.06);
        }
        c
    };
    let (success, deletion, warn) = (status(d.success), status(d.deletion), status(d.warn));
    let edge = if dark { d.fg } else { black };
    let glass = white;
    let colors = Colors {
        brand,
        brand_fg,
        ink,
        muted,
        faint,
        surface: bg,
        sunken,
        sunken2,
        code_bg,
        hairline: rgba(edge, if dark { 0x14 } else { 0x0f }),
        hairline_strong: rgba(edge, if dark { 0x1f } else { 0x1a }),
        glass_subtle: rgba(
            if dark { d.fg } else { glass },
            if dark { 0x0d } else { 0x47 },
        ),
        glass_surface: rgba(bg, 0x8c),
        glass_hover: rgba(
            if dark { d.fg } else { glass },
            if dark { 0x1a } else { 0xbf },
        ),
        glass_strong: rgba(bg, if dark { 0xe6 } else { 0xc7 }),
        glass_border: rgba(
            if dark { d.fg } else { glass },
            if dark { 0x1f } else { 0x8c },
        ),
        accent,
        accent_hover: mix(accent, toward, 0.2),
        accent_pressed: mix(accent, black, 0.2),
        accent_border: mix(accent, bg, 0.35),
        success,
        deletion,
        note_fg: warn,
        note_bg: mix(bg, warn, if dark { 0.2 } else { 0.18 }),
        tooltip_bg: rgba(bg, 0xf0),
        frame: if dark { sunken } else { mix(bg, black, 0.08) },
        card: rgba(bg, 0xf0),
        panel: if dark {
            rgba(sunken, 0x80)
        } else {
            rgba(bg, 0xb3)
        },
        aurora: if dark {
            [
                mix(sunken, accent, 0.05),
                mix(sunken, bg, 0.5),
                mix(sunken, accent, 0.24),
            ]
        } else {
            [
                mix(bg, accent, 0.12),
                mix(bg, accent, 0.06),
                mix(bg, d.success, 0.10),
            ]
        },
        glass_base: if dark {
            mix(bg, black, 0.5)
        } else {
            mix(bg, white, 0.35)
        },
    };
    let add_bg = mix(bg, success, if dark { 0.14 } else { 0.16 });
    let del_bg = mix(bg, deletion, if dark { 0.14 } else { 0.16 });
    let diff = DiffColors {
        text: ensure(ink, &[add_bg, del_bg, code_bg], 7.3, toward),
        muted,
        faint: mix(ink, bg, 0.62),
        border: mix(bg, d.fg, if dark { 0.14 } else { 0.18 }),
        add_bg,
        del_bg,
        add_word_bg: mix(bg, success, if dark { 0.34 } else { 0.32 }),
        del_word_bg: mix(bg, deletion, if dark { 0.34 } else { 0.32 }),
        add_rail: success,
        del_rail: deletion,
        hunk_bg: code_bg,
    };
    let mut syn = d.syn;
    for (i, c) in syn.iter_mut().enumerate() {
        // Comments recede; everything else stays readable on the code.
        let min = if i == 0 { 2.8 } else { 3.6 };
        *c = ensure(*c, &[code_bg, diff.add_bg, diff.del_bg], min, toward);
    }
    Theme {
        appearance: d.appearance,
        colors,
        diff,
        repo_color: None,
        syn: Some(syn),
    }
}
