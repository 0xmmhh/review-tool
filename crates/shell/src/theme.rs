//! 1git theme tokens: dark/light palettes, per-repo tinting, and scales.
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
}

impl Default for Theme {
    fn default() -> Self {
        Theme::dark()
    }
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            appearance: Appearance::Dark,
            colors: Colors {
                brand: 0x80a7ff,
                brand_fg: 0x80a7ff,
                ink: 0xe8eaed,
                muted: 0xb3b8c2,
                faint: 0x89909c,
                surface: 0x202227,
                sunken: 0x1b1d22,
                sunken2: 0x2d3038,
                code_bg: 0x25282f,
                hairline: 0xffffff0f,
                hairline_strong: 0xffffff1f,
                glass_subtle: 0x181a1f47,
                glass_surface: 0x181a1f8c,
                glass_hover: 0x2d3038bf,
                glass_strong: 0x181a1fc7,
                glass_border: 0xffffff1f,
                accent: 0x2b3542,
                accent_hover: 0x303e53,
                accent_pressed: 0x253043,
                accent_border: 0x4a6080,
                success: 0x69ba86,
                deletion: 0xe0878e,
                note_fg: 0xd9b98a,
                note_bg: 0x3e3828,
                tooltip_bg: 0x202227eb,
                frame: 0x3a4a63,
            },
            diff: DiffColors {
                text: 0xe6edf3,
                muted: 0xa4acb7,
                faint: 0x8e96a3,
                border: 0x343841,
                add_bg: 0x25392d,
                del_bg: 0x422a30,
                add_word_bg: 0x365940,
                del_word_bg: 0x703b46,
                add_rail: 0x3d6149,
                del_rail: 0x704148,
                hunk_bg: 0x25282f,
            },
            repo_color: None,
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
                success: 0x1a7f37,
                deletion: 0xb2676b,
                note_fg: 0x8a6420,
                note_bg: 0xf6ecd9,
                tooltip_bg: 0xfffffff0,
                frame: 0xdfe3ea,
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
        }
    }

    pub fn for_appearance(a: Appearance) -> Self {
        match a {
            Appearance::Light => Self::light(),
            Appearance::Dark => Self::dark(),
        }
    }

    pub fn syntax(&self, role: SyntaxRole) -> u32 {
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
        }
    }
}

fn dark_syntax(role: SyntaxRole) -> u32 {
    use SyntaxRole::*;
    match role {
        Comment => 0xb1bac4,
        Keyword | Operator | Escape => 0xff7b72,
        String => 0xa5d6ff,
        Number | Boolean | TypeBuiltin | FunctionBuiltin | Constant | VariableSpecial
        | Attribute => 0x79c0ff,
        TypeName | Constructor | Label => 0xffa657,
        Function | Macro => 0xd2a8ff,
        Tag => 0x7ee787,
        Invalid => 0xffa198,
        Property | Variable | Parameter | Punctuation | Plain => 0xe6edf3,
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
    pub const UI_FONT: &str = "Inter";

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
    pub const FRAME_OPACITY: f32 = 0.86;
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
        assert_eq!(t.colors.surface, 0x202227);
        assert_eq!(t.colors.brand, 0x80a7ff);
        assert_eq!(t.colors.hairline, 0xffffff0f);
        assert_eq!(t.colors.glass_surface, 0x181a1f8c);
        assert_eq!(t.colors.tooltip_bg, 0x202227eb);
        assert_eq!(t.colors.frame, 0x3a4a63);
        assert_eq!(t.repo_color, None);
        assert_eq!(t.diff.add_bg, 0x25392d);
        assert_eq!(t.diff.hunk_bg, 0x25282f);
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
        assert_eq!(dark.syntax(SyntaxRole::Keyword), 0xff7b72);
        assert_eq!(dark.syntax(SyntaxRole::Operator), 0xff7b72);
        assert_eq!(dark.syntax(SyntaxRole::Comment), 0xb1bac4);
        assert_eq!(dark.syntax(SyntaxRole::Attribute), 0x79c0ff);
        assert_eq!(dark.syntax(SyntaxRole::Constructor), 0xffa657);
        assert_eq!(dark.syntax(SyntaxRole::Macro), 0xd2a8ff);
        assert_eq!(dark.syntax(SyntaxRole::Tag), 0x7ee787);
        assert_eq!(dark.syntax(SyntaxRole::Invalid), 0xffa198);
        assert_eq!(dark.syntax(SyntaxRole::Plain), 0xe6edf3);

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
        assert_eq!(tinted.colors.surface, 0x22262f);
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
