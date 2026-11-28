//! Base components in the 1git style. Every screen builds from these, so the
//! look stays consistent: keycap chips, mnemonic labels, section labels,
//! buttons, list rows, the floating glass bar, tooltips, badges and icons.
//!
//! All colors and sizes come from `shell::theme`; no hex values here.

use gpui::{
    AnyView, App, Div, ElementId, FontWeight, IntoElement, ParentElement, Render, SharedString,
    Stateful, Styled, Svg, Window, div, prelude::*, px, rgb, rgba, svg,
};
use shell::theme::{Theme, scale};

use crate::assets::Icon;

/// An outline icon tinted with `color` (`0xRRGGBB`).
pub fn icon(icon: Icon, size: f32, color: u32) -> Svg {
    svg()
        .path(icon.path())
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}

/// A small key chip: `esc`, `⌘B`, `L`. 1git style: sm text, 4px radius,
/// strong hairline border, `sunken2` fill, faint text.
pub fn keycap(t: &Theme, label: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .h(px(KEYCAP_HEIGHT))
        .min_w(px(KEYCAP_HEIGHT))
        .px(px(scale::spacing(1.)))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(scale::RADIUS_SM))
        .border_1()
        .border_color(rgba(t.colors.hairline_strong))
        .bg(rgb(t.colors.sunken2))
        .text_size(px(scale::text("sm").0))
        .line_height(px(KEYCAP_HEIGHT - 2.))
        .font_weight(FontWeight::MEDIUM)
        // muted, not faint: a key hint is read at a glance (T-136)
        .text_color(rgb(t.colors.muted))
        .child(label.into())
}

/// Height of a keycap chip.
pub const KEYCAP_HEIGHT: f32 = 18.;

/// A label whose first letter is its shortcut, drawn as a keycap:
/// `[C]onversation`, `[V]erdict`, `[Q]ueue`. With `show_key == false` the
/// label is plain text (used where the key does not apply right now).
pub fn mnemonic(t: &Theme, label: &str, show_key: bool) -> Div {
    let (key, rest) = split_mnemonic(label);
    let row = div().flex().items_center().gap(px(scale::spacing(1.)));
    if !show_key || key.is_empty() {
        return row.child(label.to_string());
    }
    row.child(keycap(t, key)).child(rest)
}

/// `("C", "onversation")` for `"Conversation"`; the key is upper-cased.
pub fn split_mnemonic(label: &str) -> (String, String) {
    let mut chars = label.chars();
    match chars.next() {
        Some(c) => (c.to_uppercase().to_string(), chars.as_str().to_string()),
        None => (String::new(), String::new()),
    }
}

/// A keycap followed by a short description: `[↵] review`.
pub fn hint(t: &Theme, key: &str, label: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(scale::spacing(1.5)))
        .text_size(px(scale::text("md").0))
        .text_color(rgb(t.colors.muted))
        .child(keycap(t, key.to_string()))
        .child(label.to_string())
}

/// UPPERCASE, faint, small, medium weight: "YOUR PULL REQUESTS", "12 STEPS".
pub fn section_label(t: &Theme, text: &str) -> Div {
    div()
        .text_size(px(scale::text("sm").0))
        .line_height(px(scale::text("sm").1))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(t.colors.faint))
        .child(text.to_uppercase())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Accent fill, the screen's one main action ("Start the review", "Approve").
    Primary,
    /// Flat grey fill ("Comment now", "Request changes").
    Secondary,
    /// No fill until hovered ("Cancel", "Discard").
    Ghost,
    /// Grey fill with the deletion colour for its text: a verdict that blocks
    /// the merge ("Request changes").
    Danger,
}

/// A 28px button: optional leading icon, label, optional trailing keycap.
pub fn button(
    t: &Theme,
    id: impl Into<ElementId>,
    kind: ButtonKind,
    leading: Option<Icon>,
    label: &str,
    key: Option<&str>,
) -> Stateful<Div> {
    let c = &t.colors;
    let (bg, hover, fg, border) = match kind {
        ButtonKind::Primary => (
            Some(rgb(c.accent)),
            rgb(c.accent_hover),
            c.brand_fg,
            Some(rgb(c.accent_border)),
        ),
        ButtonKind::Secondary => (Some(rgb(c.sunken2)), rgba(c.glass_hover), c.ink, None),
        ButtonKind::Ghost => (None, rgba(c.glass_hover), c.muted, None),
        ButtonKind::Danger => (Some(rgb(c.sunken2)), rgba(c.glass_hover), c.deletion, None),
    };
    div()
        .id(id)
        .flex_none()
        .h(px(scale::CONTROL_MD))
        .px(px(scale::CONTROL_PADDING))
        .flex()
        .items_center()
        .gap(px(scale::spacing(1.5)))
        .rounded(px(scale::RADIUS_LG))
        .text_size(px(scale::text("md").0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(fg))
        .cursor_pointer()
        .when_some(bg, |d, bg| d.bg(bg))
        .when_some(border, |d, b| d.border_1().border_color(b))
        .hover(move |s| s.bg(hover))
        .when_some(leading, |d, i| d.child(icon(i, scale::ICON_SM, fg)))
        .child(label.to_string())
        .when_some(key, |d, k| d.child(keycap(t, k.to_string())))
}

/// A bare outline icon button (refresh, search, sliders).
pub fn icon_button(t: &Theme, id: impl Into<ElementId>, i: Icon, active: bool) -> Stateful<Div> {
    let color = if active { t.colors.ink } else { t.colors.muted };
    div()
        .id(id)
        .flex_none()
        .size(px(scale::CONTROL_MD))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(scale::RADIUS_LG))
        .cursor_pointer()
        .when(active, |d| d.bg(rgba(t.colors.glass_hover)))
        .hover(|s| s.bg(rgba(t.colors.glass_hover)))
        .child(icon(i, scale::ICON_MD, color))
}

/// A full-width list row; the selected row gets a rounded `sunken2` fill.
pub fn list_row(t: &Theme, id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    list_row_with(t, id, selected, true)
}

/// `list_row`, with the hover fill optional: a caller that fades it in
/// itself (the queue, T-137) turns the instant one off.
pub fn list_row_with(
    t: &Theme,
    id: impl Into<ElementId>,
    selected: bool,
    hover: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .min_h(px(scale::ITEM_HEIGHT))
        .px(px(scale::CONTROL_PADDING))
        .py(px(scale::spacing(1.5)))
        .flex()
        .items_center()
        .gap(px(scale::spacing(2.5)))
        .rounded(px(scale::RADIUS_XL))
        .cursor_pointer()
        .when(selected, |d| d.bg(rgb(t.colors.sunken2)))
        .when(!selected && hover, |d| {
            d.hover(|s| s.bg(rgba(t.colors.glass_subtle)))
        })
}

/// Floating translucent pill for overlays: "Start the review", the visual-mode
/// pill, key-hint footers. Callers position it (e.g. `absolute().bottom_4()`).
pub fn glass_bar(t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(scale::spacing(3.)))
        .px(px(scale::spacing(3.)))
        .py(px(scale::spacing(2.)))
        .rounded_full()
        .bg(rgba(t.colors.glass_strong))
        .border_1()
        .border_color(rgba(t.colors.glass_border))
        .shadow_lg()
}

/// Amber count pill used for tab badges and agent-note counts: `3`, `99+`.
pub fn badge(t: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .h(px(18.))
        .px(px(scale::spacing(1.5)))
        .flex()
        .items_center()
        .rounded(px(scale::RADIUS_LG))
        .bg(rgb(t.colors.note_bg))
        .text_size(px(scale::text("sm").0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(t.colors.note_fg))
        .child(text.into())
}

/// A round letter avatar as in the videos: a solid colored circle with a
/// white initial (`F` for fff, `D` for demo).
pub fn avatar(_t: &Theme, label: &str, size: f32, color: u32) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::linear_gradient(
            135.,
            gpui::linear_color_stop(rgb(color), 0.),
            gpui::linear_color_stop(rgba(with_alpha(color, 0xb0)), 1.),
        ))
        .text_size(px((size * 0.5).round()))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(0xffffff))
        .child(split_mnemonic(label).0)
}

/// The agent's logo by its command name: Claude's or omp's mark, else a
/// robot outline.
pub fn agent_icon(t: &Theme, agent: &str, size: f32) -> gpui::AnyElement {
    let name = agent.to_ascii_lowercase();
    let logo = if name.contains("claude") {
        Some("logos/claude.svg")
    } else if name == "omp" || name.contains("oh-my-pi") {
        Some("logos/omp.svg")
    } else {
        None
    };
    match logo {
        Some(path) => gpui::img(path)
            .flex_none()
            .size(px(size))
            .into_any_element(),
        None => icon(crate::assets::Icon::Bot, size, t.colors.ink).into_any_element(),
    }
}

/// A thin horizontal progress bar, `done` in success green.
pub fn progress_bar(t: &Theme, fraction: f32) -> Div {
    let fraction = fraction.clamp(0., 1.);
    div()
        .w_full()
        .h(px(3.))
        .rounded_full()
        .bg(rgba(t.colors.hairline_strong))
        .child(
            div()
                .h_full()
                .w(gpui::relative(fraction))
                .rounded_full()
                .bg(rgb(t.colors.success)),
        )
}

/// A hairline divider (1px, horizontal).
pub fn hairline(t: &Theme) -> Div {
    div().w_full().h(px(1.)).bg(rgba(t.colors.hairline))
}

/// Tooltip content view, for `.tooltip(tooltip(t, "Review queue"))`.
pub struct Tooltip {
    text: SharedString,
    key: Option<SharedString>,
    theme: Theme,
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        div()
            .flex()
            .items_center()
            .gap(px(scale::spacing(1.5)))
            .px(px(scale::spacing(2.)))
            .py(px(scale::spacing(1.)))
            .rounded(px(scale::RADIUS_LG))
            .bg(rgba(t.colors.tooltip_bg))
            .border_1()
            .border_color(rgba(t.colors.hairline_strong))
            // A long value (a title, a path) wraps instead of running off
            // the screen (T-126).
            .max_w(px(520.))
            .text_size(px(scale::text("sm").0))
            .text_color(rgb(t.colors.ink))
            .child(self.text.clone())
            .when_some(self.key.clone(), |d, k| d.child(keycap(t, k)))
    }
}

/// Builder for `Stateful<Div>::tooltip`: a label and an optional shortcut.
pub fn tooltip(
    t: &Theme,
    text: &str,
    key: Option<&str>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let theme = t.clone();
    let text = SharedString::from(text.to_string());
    let key = key.map(|k| SharedString::from(k.to_string()));
    move |_, cx| {
        cx.new(|_| Tooltip {
            text: text.clone(),
            key: key.clone(),
            theme: theme.clone(),
        })
        .into()
    }
}

/// `0xRRGGBB` + alpha byte → `0xRRGGBBAA`.
pub fn with_alpha(color: u32, alpha: u8) -> u32 {
    (color << 8) | alpha as u32
}

/// A ring with an arc filled clockwise from 12 o'clock to `fraction` (the
/// Verdict "seen" donut, v1-15).
pub fn donut(size: f32, stroke: f32, fraction: f32, track: u32, fill: u32) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let c = bounds.center();
            let r = size / 2. - stroke / 2.;
            let radii = gpui::point(px(r), px(r));
            let at = |turn: f32| {
                let a = turn * std::f32::consts::TAU;
                gpui::point(c.x + px(r * a.sin()), c.y - px(r * a.cos()))
            };
            let ring = |from: f32, to: f32| {
                let mut b = gpui::PathBuilder::stroke(px(stroke));
                b.move_to(at(from));
                // Two half arcs make a full circle; one arc for the rest.
                if to - from >= 0.999 {
                    b.arc_to(radii, px(0.), false, true, at(from + 0.5));
                    b.arc_to(radii, px(0.), false, true, at(from));
                } else {
                    b.arc_to(radii, px(0.), to - from > 0.5, true, at(to));
                }
                b.build().ok()
            };
            if let Some(p) = ring(0., 1.) {
                window.paint_path(p, rgba(track));
            }
            if fraction > 0.001
                && let Some(p) = ring(0., fraction.min(1.))
            {
                window.paint_path(p, rgb(fill));
            }
        },
    )
    .size(px(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonic_splits_first_letter_upper_cased() {
        assert_eq!(
            split_mnemonic("Conversation"),
            ("C".to_string(), "onversation".to_string())
        );
        assert_eq!(
            split_mnemonic("queue"),
            ("Q".to_string(), "ueue".to_string())
        );
        assert_eq!(split_mnemonic(""), (String::new(), String::new()));
        assert_eq!(split_mnemonic("ł"), ("Ł".to_string(), String::new()));
    }

    #[test]
    fn alpha_is_appended() {
        assert_eq!(with_alpha(0x69ba86, 0x24), 0x69ba8624);
    }
}
