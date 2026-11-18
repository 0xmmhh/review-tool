//! Dark aurora theme constants (indigo gradient, glassy cards).

/// Shared palette + radii so future GPUI views stay consistent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub bg_deep: u32,
    pub card_fill: u32,
    pub card_border: u32,
    pub focus_border: u32,
    pub accent_blue: u32,
    pub accent_green: u32,
    pub accent_orange: u32,
    pub accent_red: u32,
    pub text_primary: u32,
    pub text_muted: u32,
    pub radius_px: u32,
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            bg_deep: 0x14122B,
            card_fill: 0x1E1B3A,
            card_border: 0x35315E,
            focus_border: 0x5B8DEF,
            accent_blue: 0x5B8DEF,
            accent_green: 0x3ECF6E,
            accent_orange: 0xF0A13C,
            accent_red: 0xE5534B,
            text_primary: 0xF2F0FF,
            text_muted: 0x8E8AA8,
            radius_px: 14,
        }
    }
}
