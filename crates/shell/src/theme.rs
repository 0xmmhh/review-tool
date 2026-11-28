//! Theme tokens. The dark palettes are graphite glass with one accent each
//! (T-131: the mint is gone; the user picks the palette in Settings), Tokyo
//! Night syntax colors. Light palette and repo tinting are kept from 1git.
//!
//! Colors are `u32`: RGB as `0xRRGGBB`, RGBA as `0xRRGGBBAA`.

/// Light or dark palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

/// Flat UI colors. Fields marked `RGBA` carry an alpha channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Colors {
    pub brand: u32,
    pub brand_fg: u32,
    pub ink: u32,
    pub muted: u32,
    pub faint: u32,
    pub surface: u32,
    pub sunken: u32,
    pub sunken2: u32,
    pub code_bg: u32,
    pub hairline: u32,
    pub hairline_strong: u32, // RGBA
    pub glass_subtle: u32,    // RGBA
    pub glass_surface: u32,   // RGBA
    pub glass_hover: u32,     // RGBA
    pub glass_strong: u32,    // RGBA
    pub glass_border: u32,    // RGBA
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_pressed: u32,
    pub accent_border: u32,
    pub success: u32,
    pub deletion: u32,
    pub note_fg: u32,
    pub note_bg: u32,
    pub tooltip_bg: u32, // RGBA
    pub frame: u32,
    /// Opaque-ish card glass (hunk cards, step header), RGBA.
    pub card: u32,
    /// Translucent column glass (sidebar), RGBA.
    pub panel: u32,
    /// Aurora backdrop stops: top-left, center, bottom-right (RGB).
    pub aurora: [u32; 3],
    /// The tint laid over the blurred window (RGB; its strength is the
    /// glass setting): near black on dark palettes, near white on light.
    pub glass_base: u32,
}

/// Diff-view colors (unchanged by repo tinting).
#[derive(Debug, Clone, PartialEq)]
pub struct DiffColors {
    pub text: u32,
    pub muted: u32,
    pub faint: u32,
    pub border: u32,
    pub add_bg: u32,
    pub del_bg: u32,
    pub add_word_bg: u32,
    pub del_word_bg: u32,
    pub add_rail: u32,
    pub del_rail: u32,
    pub hunk_bg: u32,
}

/// Semantic syntax role, mapped to a color per appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyntaxRole {
    Comment,
    Keyword,
    String,
    Escape,
    Number,
    Boolean,
    TypeName,
    TypeBuiltin,
    Constructor,
    Function,
    FunctionBuiltin,
    Macro,
    Property,
    Constant,
    Variable,
    VariableSpecial,
    Parameter,
    Operator,
    Punctuation,
    Tag,
    Attribute,
    Label,
    Invalid,
    Plain,
}

/// Everything the UI needs to paint: appearance, flat colors, diff palette.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub appearance: Appearance,
    pub colors: Colors,
    pub diff: DiffColors,
    pub repo_color: Option<u32>,
    /// The theme's own syntax colours (see `themes::Syn`); `None` = the
    /// built-in dark or light set.
    pub syn: Option<crate::themes::Syn>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme::dark()
    }
}

/// A named colour scheme the user picks in Settings (T-131). Dark ones are
/// the graphite base with this accent: `accent.0` is the lighter tone (text,
/// hover), `accent.1` the filled one (buttons, rails). Light ones use one
/// accent for both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub id: &'static str,
    pub name: &'static str,
    pub appearance: Appearance,
    pub accent: (u32, u32),
}

/// The built-in palettes, the default first.
pub const PALETTES: &[Palette] = &[Palette {
    id: "indigo",
    name: "Indigo",
    appearance: Appearance::Dark,
    accent: (0xa5b4fc, 0x818cf8),
}];

/// The palette called `id`, else the default.
pub fn palette(id: &str) -> &'static Palette {
    PALETTES.iter().find(|p| p.id == id).unwrap_or(&PALETTES[0])
}

/// A theme as the settings list it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub id: &'static str,
    pub name: &'static str,
    pub appearance: Appearance,
    pub accent: u32,
}

/// Every theme the user can pick: the default (Indigo) first, then the
/// themes of `themes::THEMES` (T-145).
pub fn catalog() -> Vec<Choice> {
    PALETTES
        .iter()
        .map(|p| Choice {
            id: p.id,
            name: p.name,
            appearance: p.appearance,
            accent: p.accent.1,
        })
        .chain(crate::themes::THEMES.iter().map(|d| Choice {
            id: d.id,
            name: d.name,
            appearance: d.appearance,
            accent: d.accent,
        }))
        .collect()
}

/// The catalog id for `id` (the default when unknown).
pub fn resolve_id(id: &str) -> &'static str {
    catalog()
        .into_iter()
        .find(|c| c.id == id)
        .map_or(PALETTES[0].id, |c| c.id)
}

/// The code and interface fonts a theme comes with.
pub fn fonts_of(id: &str) -> (Option<&'static str>, Option<&'static str>) {
    crate::themes::find(id).map_or((None, None), |d| (d.code_font, d.ui_font))
}

impl Theme {
    /// The theme of the palette called `id` (the default for an unknown id).
    pub fn palette(id: &str) -> Self {
        if let Some(d) = crate::themes::find(id) {
            return crate::themes::build(d);
        }
        let p = palette(id);
        match p.appearance {
            Appearance::Dark => {
                let mut t = Self::dark_base();
                let (light, mid) = p.accent;
                let c = &mut t.colors;
                c.brand = light;
                c.brand_fg = 0x0b0c0e;
                c.accent = mid;
                c.accent_hover = light;
                c.accent_pressed = mix(mid, 0x000000, 0.2);
                c.accent_border = mix(mid, c.surface, 0.35);
                c.aurora = [0x141518, 0x16181b, mix(0x101114, mid, 0.22)];
                // The accent colours the surfaces too, so a palette changes
                // the whole window, not only the highlights (T-132).
                let tint = |v: u32, a: f32| mix(v, mid, a);
                c.surface = tint(c.surface, 0.07);
                c.sunken = tint(c.sunken, 0.07);
                c.sunken2 = tint(c.sunken2, 0.12);
                c.code_bg = tint(c.code_bg, 0.06);
                c.frame = tint(c.frame, 0.07);
                c.glass_base = tint(c.glass_base, 0.14);
                c.card = tint_rgba(c.card, mid, 0.07);
                c.panel = tint_rgba(c.panel, mid, 0.14);
                c.glass_strong = tint_rgba(c.glass_strong, mid, 0.07);
                c.glass_surface = tint_rgba(c.glass_surface, mid, 0.10);
                c.tooltip_bg = tint_rgba(c.tooltip_bg, mid, 0.07);
                t.diff.hunk_bg = tint(t.diff.hunk_bg, 0.06);
                t.diff.border = tint(t.diff.border, 0.12);
                t
            }
            Appearance::Light => {
                let mut t = Self::light();
                let c = &mut t.colors;
                let a = p.accent.1;
                c.brand = a;
                c.accent = a;
                c.accent_hover = a;
                c.accent_pressed = a;
                c.accent_border = a;
                let tint = |v: u32, k: f32| mix(v, a, k);
                c.sunken = tint(c.sunken, 0.05);
                c.sunken2 = tint(c.sunken2, 0.08);
                c.code_bg = tint(c.code_bg, 0.05);
                c.frame = tint(c.frame, 0.12);
                c.glass_base = tint(c.glass_base, 0.10);
                c.panel = tint_rgba(c.panel, a, 0.08);
                t.diff.hunk_bg = tint(t.diff.hunk_bg, 0.05);
                t
            }
        }
    }

    /// The "Solid" look: opaque VS Code (Dark+/Light+) greys instead of
    /// glass. The palette keeps its accent and syntax colours.
    pub fn solid(mut self) -> Self {
        let dark = self.appearance == Appearance::Dark;
        let c = &mut self.colors;
        // (editor, side bar, raised, hover, selected, border)
        let (editor, side, raised, hover, selected, border) = if dark {
            (0x1e1e1e, 0x252526, 0x2d2d30, 0x2a2d2e, 0x37373d, 0x3c3c3c)
        } else {
            (0xffffff, 0xf3f3f3, 0xececec, 0xe8e8e8, 0xe4e6f1, 0xd4d4d4)
        };
        let opaque = |v: u32| (v << 8) | 0xff;
        c.surface = side;
        c.sunken = editor;
        c.sunken2 = raised;
        c.code_bg = editor;
        c.frame = editor;
        c.glass_base = editor;
        c.hairline = opaque(border);
        c.hairline_strong = opaque(border);
        c.glass_subtle = opaque(hover);
        c.glass_surface = opaque(side);
        c.glass_hover = opaque(selected);
        c.glass_strong = opaque(side);
        c.glass_border = opaque(border);
        c.tooltip_bg = opaque(raised);
        c.card = opaque(side);
        c.panel = opaque(side);
        self.diff.hunk_bg = editor;
        self.diff.border = border;
        self
    }

    pub fn dark() -> Self {
        Self::palette(PALETTES[0].id)
    }

    /// The graphite base every dark palette starts from.
    fn dark_base() -> Self {
        Self {
            appearance: Appearance::Dark,
            colors: Colors {
                brand: 0x5eead4,
                brand_fg: 0x0b1f1c,
                ink: 0xf2f3f5,
                muted: 0xc4c8cf,
                faint: 0x8b909a,
                surface: 0x18191c,
                sunken: 0x111214,
                sunken2: 0x2a2c31,
                code_bg: 0x17181b,
                hairline: 0xffffff14,
                hairline_strong: 0xffffff1f,
                glass_subtle: 0xffffff0d,
                glass_surface: 0x16171a8c,
                glass_hover: 0xffffff1a,
                glass_strong: 0x1a1b1ee6,
                glass_border: 0xffffff1f,
                accent: 0x2dd4bf,
                accent_hover: 0x5eead4,
                accent_pressed: 0x14b8a6,
                accent_border: 0x2a9d8f,
                success: 0x2ecc71,
                deletion: 0xf2708f,
                note_fg: 0xe3b341,
                note_bg: 0x3a2f1a,
                tooltip_bg: 0x1a1b1ef0,
                frame: 0x111214,
                card: 0x18191cf0,
                panel: 0x0b0c0e66,
                aurora: [0x141518, 0x16181b, 0x0d2b29],
                glass_base: 0x0c0d0f,
            },
            diff: DiffColors {
                text: 0xd3d7de,
                muted: 0xa0a6b0,
                faint: 0x565b65,
                border: 0x2c2e33,
                add_bg: 0x1c2a25,
                del_bg: 0x2d1f25,
                add_word_bg: 0x3c5734,
                del_word_bg: 0x612845,
                add_rail: 0x72bb51,
                del_rail: 0xd94174,
                hunk_bg: 0x16171a,
            },
            repo_color: None,
            syn: None,
        }
    }

    pub fn light() -> Self {
        Self {
            appearance: Appearance::Light,
            colors: Colors {
                brand: 0x406bde,
                brand_fg: 0xffffff,
                ink: 0x111111,
                muted: 0x5a5a5a,
                faint: 0x7f7f7f,
                surface: 0xffffff,
                sunken: 0xf7f7f8,
                sunken2: 0xf2f2f2,
                code_bg: 0xf4f4f5,
                hairline: 0x0000000f,
                hairline_strong: 0x0000001a,
                glass_subtle: 0xffffff47,
                glass_surface: 0xffffff8c,
                glass_hover: 0xffffffbf,
                glass_strong: 0xffffffc7,
                glass_border: 0xffffff8c,
                accent: 0x406bde,
                accent_hover: 0x406bde,
                accent_pressed: 0x406bde,
                accent_border: 0x406bde,
                success: 0x16712f,
                deletion: 0xa8434b,
                note_fg: 0x8a6420,
                note_bg: 0xf6ecd9,
                tooltip_bg: 0xfffffff0,
                frame: 0xdfe3ea,
                card: 0xfffffff0,
                panel: 0xffffffb3,
                aurora: [0xe9e4f7, 0xe3e8f7, 0xe2f1ec],
                glass_base: 0xf4f5f7,
            },
            diff: DiffColors {
                text: 0x1f2328,
                muted: 0x59636e,
                faint: 0x818b98,
                border: 0xd1d9e0,
                add_bg: 0xdafbe1,
                del_bg: 0xffebe9,
                add_word_bg: 0xaceebb,
                del_word_bg: 0xffcecb,
                add_rail: 0x4ac26b,
                del_rail: 0xff8182,
                hunk_bg: 0xf6f8fa,
            },
            repo_color: None,
            syn: None,
        }
    }

    pub fn for_appearance(a: Appearance) -> Self {
        match a {
            Appearance::Light => Self::light(),
            Appearance::Dark => Self::dark(),
        }
    }

    pub fn syntax(&self, role: SyntaxRole) -> u32 {
        if let Some(syn) = &self.syn {
            use SyntaxRole::*;
            return syn[match role {
                Comment => 0,
                Keyword => 1,
                String | Escape => 2,
                Number | Boolean | Constant => 3,
                TypeName | TypeBuiltin | Constructor => 4,
                Function | FunctionBuiltin | Macro => 5,
                Property => 6,
                VariableSpecial | Tag => 7,
                Attribute | Label => 8,
                Operator | Punctuation => 9,
                Variable | Parameter | Plain => 10,
                Invalid => 11,
            }];
        }
        match self.appearance {
            Appearance::Dark => dark_syntax(role),
            Appearance::Light => light_syntax(role),
        }
    }

    /// Port of 1git `RepositoryTheme.create`: tint surfaces/accents with a repo
    /// color and pick a brand foreground that stays readable on all of them.
    pub fn with_repo_color(&self, color: u32) -> Self {
        let dark = self.appearance == Appearance::Dark;
        let base = &self.colors;
        let mut c = base.clone();

        c.surface = mix(base.surface, color, 0.035);
        c.accent = mix(c.surface, color, if dark { 0.18 } else { 0.12 });
        c.accent_hover = mix(c.surface, color, if dark { 0.25 } else { 0.20 });
        c.accent_pressed = mix(c.surface, color, if dark { 0.13 } else { 0.26 });
        c.accent_border = mix(c.surface, color, 0.5);

        let target = if dark { 0xffffff } else { 0x111111 };
        let mut fg = mix(color, target, if dark { 0.42 } else { 0.25 });
        for _ in 0..20 {
            let bgs = [c.surface, c.accent, c.accent_hover, c.accent_pressed];
            if bgs.iter().all(|&bg| contrast(fg, bg) >= 4.5) {
                break;
            }
            fg = mix(fg, target, 0.18);
        }
        c.brand = fg;
        c.brand_fg = fg;

        c.sunken = mix(base.sunken, color, 0.045);
        c.sunken2 = mix(base.sunken2, color, if dark { 0.16 } else { 0.10 });
        c.frame = mix(base.frame, color, 0.55);

        Self {
            appearance: self.appearance,
            colors: c,
            diff: self.diff.clone(),
            repo_color: Some(color),
            syn: self.syn,
        }
    }
}

fn dark_syntax(role: SyntaxRole) -> u32 {
    // Tokyo Night, as sampled from the reference videos.
    use SyntaxRole::*;
    match role {
        Comment => 0x565f89,
        Keyword => 0xbb9af7,
        Operator | Punctuation => 0x89ddff,
        Escape | String => 0x9ece6a,
        Number | Boolean | Constant => 0xff9e64,
        TypeName | TypeBuiltin | Constructor => 0x2ac3de,
        Function | FunctionBuiltin | Macro => 0x7aa2f7,
        Property => 0x73daca,
        VariableSpecial | Tag => 0xf7768e,
        Attribute | Label => 0xe0af68,
        Invalid => 0xff5370,
        Variable | Parameter | Plain => 0xc0caf5,
    }
}

fn light_syntax(role: SyntaxRole) -> u32 {
    use SyntaxRole::*;
    match role {
        Comment => 0x59636e,
        Keyword | Operator | Escape => 0xcf222e,
        String => 0x0a3069,
        Number | Boolean | TypeBuiltin | FunctionBuiltin | Constant | VariableSpecial
        | Attribute => 0x0550ae,
        TypeName | Constructor | Label => 0x953800,
        Function | Macro => 0x8250df,
        Tag => 0x116329,
        Invalid => 0x82071e,
        Property | Variable | Parameter | Punctuation | Plain => 0x1f2328,
    }
}

/// [`mix`] for an `0xRRGGBBAA` colour: the tint changes the RGB, the alpha stays.
pub fn tint_rgba(color: u32, tint: u32, amount: f32) -> u32 {
    (mix(color >> 8, tint, amount) << 8) | (color & 0xff)
}

/// Linear blend of two RGB colors: `round(b + (t - b) * amount)` per channel.
pub fn mix(base: u32, tint: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let b = ((base >> shift) & 0xff) as f32;
        let t = ((tint >> shift) & 0xff) as f32;
        (b + (t - b) * amount).round().clamp(0.0, 255.0) as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// WCAG 2 contrast ratio of two RGB colors (1.0 ..= 21.0).
pub fn contrast(a: u32, b: u32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn luminance(c: u32) -> f32 {
    0.2126 * linear_channel((c >> 16) & 0xff)
        + 0.7152 * linear_channel((c >> 8) & 0xff)
        + 0.0722 * linear_channel(c & 0xff)
}

fn linear_channel(v: u32) -> f32 {
    let c = v as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Repo tint presets offered in the repository color picker.
pub const REPO_COLOR_PRESETS: [(&str, u32); 8] = [
    ("Blue", 0x528bff),
    ("Violet", 0xa478ef),
    ("Rose", 0xe879a0),
    ("Orange", 0xe99855),
    ("Amber", 0xd9b34a),
    ("Green", 0x62ae86),
    ("Teal", 0x46b8b3),
    ("Slate", 0x8294b3),
];

/// Type, spacing, radius, icon, and layout scales in logical px.
pub mod scale {
    /// (name, font size, line height)
    pub const TEXT: [(&str, f32, f32); 7] = [
        ("2xs", 9., 12.),
        ("xs", 10., 14.),
        ("sm", 11., 16.),
        ("md", 12., 18.),
        ("lg", 14., 20.),
        ("xl", 18., 24.),
        ("2xl", 20., 28.),
    ];

    /// Font size and line height for a text style. Panics on unknown names.
    pub fn text(name: &str) -> (f32, f32) {
        TEXT.iter()
            .find(|(n, _, _)| *n == name)
            .map(|&(_, size, line)| (size, line))
            .unwrap_or_else(|| panic!("unknown text size: {name}"))
    }

    pub const WEIGHT_REGULAR: u16 = 400;
    pub const WEIGHT_MEDIUM: u16 = 500;
    pub const WEIGHT_SEMIBOLD: u16 = 600;
    pub const WEIGHT_BOLD: u16 = 700;

    /// 4px spacing scale: the step is multiplied by 4. Panics on unknown steps.
    pub fn spacing(step: f32) -> f32 {
        const STEPS: [f32; 22] = [
            0., 0.25, 0.5, 0.75, 1., 1.5, 2., 2.5, 3., 3.5, 4., 4.5, 5., 6., 7., 8., 9., 10., 12.,
            14., 16., 20.,
        ];
        if STEPS.contains(&step) {
            step * 4.
        } else {
            panic!("unknown spacing step: {step}")
        }
    }

    pub const RADIUS_XS: f32 = 2.;
    pub const RADIUS_SM: f32 = 4.;
    pub const RADIUS_MD: f32 = 4.;
    pub const RADIUS_LG: f32 = 6.;
    pub const RADIUS_XL: f32 = 8.;
    pub const RADIUS_2XL: f32 = 14.;

    pub const ICON_XS: f32 = 12.;
    pub const ICON_SM: f32 = 14.;
    pub const ICON_MD: f32 = 16.;
    pub const ICON_LG: f32 = 18.;
    pub const ICON_XL: f32 = 20.;

    pub const CONTROL_SM: f32 = 24.;
    pub const CONTROL_MD: f32 = 28.;
    pub const ITEM_HEIGHT: f32 = 26.;
    pub const CHECKBOX: f32 = 12.;

    pub const CONTROL_PADDING: f32 = 10.;
    pub const PAGE_PADDING: f32 = 28.;
    pub const SECTION_GAP: f32 = 20.;
    pub const CONTENT_GAP: f32 = 8.;

    pub const CODE_FONT: &str = "Menlo";
    pub const CODE_SIZE: f32 = 11.;
    pub const CODE_LINE: f32 = 20.;

    // Window shell (1git workspace-layout).
    pub const TITLEBAR_CONTROLS_WIDTH: f32 = 86.;
    pub const TAB_HEIGHT: f32 = 36.;
    pub const TAB_WIDTH: f32 = 210.;
    pub const TAB_RADIUS: f32 = 10.;
    pub const TAB_SHOULDER: f32 = 10.;
    pub const TAB_AVATAR: f32 = 14.;
    pub const TOOLBAR_HEIGHT: f32 = 42.;
    pub const SURFACE_INSET: f32 = 6.;
    pub const SURFACE_RADIUS: f32 = 14.;
    /// Opacity of the frame color over the blurred desktop (macOS vibrancy).
    /// 1git's frame lets the wallpaper bleed through; the surface stays opaque.
    pub const FRAME_OPACITY: f32 = 0.92;
    pub const ICON_RAIL_WIDTH: f32 = 44.;
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROLES: [SyntaxRole; 24] = [
        SyntaxRole::Comment,
        SyntaxRole::Keyword,
        SyntaxRole::String,
        SyntaxRole::Escape,
        SyntaxRole::Number,
        SyntaxRole::Boolean,
        SyntaxRole::TypeName,
        SyntaxRole::TypeBuiltin,
        SyntaxRole::Constructor,
        SyntaxRole::Function,
        SyntaxRole::FunctionBuiltin,
        SyntaxRole::Macro,
        SyntaxRole::Property,
        SyntaxRole::Constant,
        SyntaxRole::Variable,
        SyntaxRole::VariableSpecial,
        SyntaxRole::Parameter,
        SyntaxRole::Operator,
        SyntaxRole::Punctuation,
        SyntaxRole::Tag,
        SyntaxRole::Attribute,
        SyntaxRole::Label,
        SyntaxRole::Invalid,
        SyntaxRole::Plain,
    ];

    #[test]
    fn dark_palette_samples() {
        let t = Theme::dark();
        assert_eq!(t.appearance, Appearance::Dark);
        // Graphite and the default palette's indigo (T-131); the diff rails
        // keep the videos' hues.
        // Surfaces carry a little of the accent (T-132).
        assert_eq!(t.colors.surface, mix(0x18191c, 0x818cf8, 0.07));
        assert_eq!(t.colors.brand, 0xa5b4fc);
        assert_eq!(t.colors.card, tint_rgba(0x18191cf0, 0x818cf8, 0.07));
        assert_eq!(t.colors.frame, mix(0x111214, 0x818cf8, 0.07));
        // A palette with another accent changes them.
        assert_ne!(Theme::palette("dracula").colors.surface, t.colors.surface);
        assert_eq!(t.repo_color, None);
        assert_eq!(t.diff.add_bg, 0x1c2a25);
        assert_eq!(t.diff.del_rail, 0xd94174);
    }

    #[test]
    fn light_palette_samples() {
        let t = Theme::light();
        assert_eq!(t.appearance, Appearance::Light);
        assert_eq!(t.colors.ink, 0x111111);
        assert_eq!(t.colors.surface, 0xffffff);
        assert_eq!(t.colors.hairline_strong, 0x0000001a);
        assert_eq!(t.colors.accent, 0x406bde);
        assert_eq!(t.colors.note_bg, 0xf6ecd9);
        assert_eq!(t.diff.del_rail, 0xff8182);
        assert_eq!(t.diff.hunk_bg, 0xf6f8fa);
    }

    #[test]
    fn default_is_dark() {
        assert_eq!(Theme::default(), Theme::dark());
        assert_eq!(Theme::for_appearance(Appearance::Light), Theme::light());
        assert_eq!(Theme::for_appearance(Appearance::Dark), Theme::dark());
    }

    #[test]
    fn syntax_samples() {
        let dark = Theme::dark();
        // Tokyo Night, sampled from the reference videos.
        assert_eq!(dark.syntax(SyntaxRole::Keyword), 0xbb9af7);
        assert_eq!(dark.syntax(SyntaxRole::Comment), 0x565f89);
        assert_eq!(dark.syntax(SyntaxRole::TypeName), 0x2ac3de);
        assert_eq!(dark.syntax(SyntaxRole::Function), 0x7aa2f7);
        assert_eq!(dark.syntax(SyntaxRole::Number), 0xff9e64);
        assert_eq!(dark.syntax(SyntaxRole::String), 0x9ece6a);
        assert_eq!(dark.syntax(SyntaxRole::Plain), 0xc0caf5);

        let light = Theme::light();
        assert_eq!(light.syntax(SyntaxRole::Keyword), 0xcf222e);
        assert_eq!(light.syntax(SyntaxRole::String), 0x0a3069);
        assert_eq!(light.syntax(SyntaxRole::Number), 0x0550ae);
        assert_eq!(light.syntax(SyntaxRole::TypeName), 0x953800);
        assert_eq!(light.syntax(SyntaxRole::Function), 0x8250df);
        assert_eq!(light.syntax(SyntaxRole::Tag), 0x116329);
        assert_eq!(light.syntax(SyntaxRole::Invalid), 0x82071e);
        assert_eq!(light.syntax(SyntaxRole::Punctuation), 0x1f2328);
    }

    #[test]
    fn mix_blends_rgb_channels() {
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(mix(0x000000, 0xffffff, 0.0), 0x000000);
        assert_eq!(mix(0x000000, 0xffffff, 1.0), 0xffffff);
        assert_eq!(mix(0x102030, 0x102030, 0.7), 0x102030);
    }

    #[test]
    fn contrast_extremes() {
        assert!((contrast(0x000000, 0xffffff) - 21.0).abs() < 0.01);
        assert!((contrast(0xffffff, 0x000000) - 21.0).abs() < 0.01);
        assert!((contrast(0x123456, 0x123456) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn repo_tint_uses_base_surfaces() {
        let base = Theme::dark();
        let tinted = base.with_repo_color(0x528bff);
        assert_eq!(tinted.repo_color, Some(0x528bff));
        assert_eq!(
            tinted.colors.surface,
            mix(base.colors.surface, 0x528bff, 0.035)
        );
        assert_eq!(
            tinted.colors.sunken,
            mix(base.colors.sunken, 0x528bff, 0.045)
        );
        assert_eq!(tinted.colors.frame, mix(base.colors.frame, 0x528bff, 0.55));
        assert_eq!(
            tinted.colors.accent_border,
            mix(tinted.colors.surface, 0x528bff, 0.5)
        );
        assert_eq!(tinted.colors.brand, tinted.colors.brand_fg);
    }

    #[test]
    fn repo_tint_keeps_contrast_for_every_preset() {
        for (name, color) in REPO_COLOR_PRESETS {
            for appearance in [Appearance::Dark, Appearance::Light] {
                let theme = Theme::for_appearance(appearance).with_repo_color(color);
                let c = &theme.colors;
                for bg in [c.surface, c.accent, c.accent_hover, c.accent_pressed] {
                    let ratio = contrast(c.brand, bg);
                    assert!(
                        ratio >= 4.5,
                        "{name} on {appearance:?}: brand {:#08x} vs {bg:#08x} = {ratio}",
                        c.brand
                    );
                }
            }
        }
    }

    #[test]
    fn repo_tint_leaves_diff_and_syntax_alone() {
        for (_, color) in REPO_COLOR_PRESETS {
            for appearance in [Appearance::Dark, Appearance::Light] {
                let base = Theme::for_appearance(appearance);
                let tinted = base.with_repo_color(color);
                assert_eq!(tinted.diff, base.diff);
                for role in ROLES {
                    assert_eq!(tinted.syntax(role), base.syntax(role));
                }
            }
        }
    }

    #[test]
    fn every_palette_is_readable() {
        assert_eq!(PALETTES[0].id, "indigo");
        let mut ids: Vec<_> = catalog().iter().map(|p| p.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), catalog().len(), "theme ids are unique");
        assert!(
            catalog().iter().any(|p| p.appearance == Appearance::Light),
            "light themes stay"
        );
        assert!(catalog().len() >= 20, "a real choice of themes");
        for p in catalog() {
            let t = Theme::palette(p.id);
            assert_eq!(t.appearance, p.appearance);
            let c = &t.colors;
            let ink = |fg: u32, bg: u32, min: f32, what: &str| {
                let r = contrast(fg, bg);
                assert!(r >= min, "{}: {what} {fg:#08x} on {bg:#08x} = {r:.2}", p.id);
            };
            // A theme ported 1:1 keeps its author's colours (its pink accent
            // is 2.9:1 on the cream): only body text and the diff are held
            // to the bar.
            let exact = crate::themes::is_exact(p.id);
            for bg in [c.surface, c.sunken, c.code_bg] {
                ink(c.ink, bg, 7., "ink");
                if exact {
                    continue;
                }
                ink(c.muted, bg, 4.5, "muted");
                ink(c.brand, bg, 4.5, "brand");
                ink(c.success, bg, 3., "success");
                ink(c.deletion, bg, 3., "deletion");
            }
            if exact {
                for bg in [t.diff.add_bg, t.diff.del_bg, t.diff.hunk_bg] {
                    ink(t.diff.text, bg, 7., "diff text");
                }
                continue;
            }
            ink(c.faint, c.surface, 3., "faint");
            // Status badges: coloured text on its own 12 % tint (file M/A/D/R).
            for fg in [c.note_fg, c.success, c.deletion, c.brand] {
                ink(fg, mix(c.surface, fg, 0.12), 4.5, "badge text on its tint");
            }
            // Text on a filled accent (primary buttons).
            ink(c.brand_fg, c.accent, 4.5, "brand_fg on accent");
            // The diff: code text on added / removed lines.
            for bg in [t.diff.add_bg, t.diff.del_bg, t.diff.hunk_bg] {
                ink(t.diff.text, bg, 7., "diff text");
            }
            for role in ROLES {
                // Comments are meant to recede (the videos' Tokyo Night).
                let min = if role == SyntaxRole::Comment { 2.5 } else { 3. };
                ink(t.syntax(role), t.diff.hunk_bg, min, "syntax");
            }
        }
        assert_eq!(palette("no-such").id, "indigo");
    }

    #[test]
    fn spacing_and_text_scales() {
        assert_eq!(scale::spacing(2.5), 10.0);
        assert_eq!(scale::spacing(0.0), 0.0);
        assert_eq!(scale::spacing(20.0), 80.0);
        assert_eq!(scale::text("lg"), (14.0, 20.0));
        assert_eq!(scale::text("2xs"), (9.0, 12.0));
    }

    #[test]
    #[should_panic(expected = "unknown spacing step")]
    fn spacing_rejects_unknown_steps() {
        scale::spacing(2.25);
    }

    #[test]
    #[should_panic(expected = "unknown text size")]
    fn text_rejects_unknown_names() {
        scale::text("huge");
    }
}
