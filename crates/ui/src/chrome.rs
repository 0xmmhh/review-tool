//! 1git-style window chrome: title-bar tabs, the left icon rail, and the
//! rounded content surface every screen renders in.

use gpui::{
    AnyElement, App, Div, FontWeight, MouseButton, Stateful, Window, div, prelude::*, px, rgb, rgba,
};
use shell::theme::{Theme, scale};

/// One browser-like tab in the title bar.
pub struct ChromeTab {
    /// Bold part, e.g. `graftui`.
    pub label: String,
    /// Dim part after `" / "`, e.g. `#72`; empty for none.
    pub suffix: String,
    /// Optional pill on the right, e.g. `3` or `99+`.
    pub badge: Option<String>,
    pub active: bool,
}

/// Which icon in the left rail is highlighted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RailItem {
    Queue,
    Review,
    Settings,
}

gpui::actions!(chrome, [BackToQueue]);

/// Dispatch the action `AppView` handles for "back to the queue".
fn back_to_queue(_: &gpui::ClickEvent, window: &mut Window, cx: &mut App) {
    window.dispatch_action(Box::new(BackToQueue), cx);
}

/// Wrap `content` in the window shell: title bar on top, then rail + surface.
pub fn chrome(
    theme: &Theme,
    tabs: &[ChromeTab],
    rail_active: RailItem,
    content: AnyElement,
    _cx: &mut App,
) -> Div {
    div()
        .size_full()
        .bg(rgba(
            (theme.colors.frame << 8) | (scale::FRAME_OPACITY * 255.) as u32,
        ))
        .flex()
        .flex_col()
        .child(title_bar(theme, tabs))
        .child(
            div()
                .flex_1()
                .flex()
                .child(rail(theme, rail_active))
                .child(surface(theme, content)),
        )
}

/// Traffic-light spacer, Home button, tabs, and the empty drag strip.
fn title_bar(theme: &Theme, tabs: &[ChromeTab]) -> Div {
    div()
        .h(px(scale::TAB_HEIGHT + scale::spacing(1.5)))
        .flex()
        .items_end()
        // Keeps the traffic lights clear of our own controls.
        .child(div().w(px(scale::TITLEBAR_CONTROLS_WIDTH)).h_full())
        .child(home_button(theme))
        .child(div().w(px(scale::spacing(1.5))))
        .child(
            div()
                .flex()
                .items_end()
                .gap(px(scale::spacing(0.5)))
                .children(tabs.iter().map(|tab| tab_button(theme, tab))),
        )
        .child(drag_strip())
}

/// The square house button; clicking it returns to the queue like the queue tab.
fn home_button(theme: &Theme) -> Stateful<Div> {
    div()
        .id("chrome-home")
        .size(px(scale::CONTROL_MD))
        .rounded(px(scale::RADIUS_LG))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(scale::ICON_MD))
        .text_color(rgb(theme.colors.muted))
        .cursor_pointer()
        .hover(|s| s.bg(rgba(theme.colors.glass_hover)))
        .on_click(back_to_queue)
        .child("⌂")
}

/// One title-bar tab. Only an inactive tab responds to clicks (the queue tab
/// while a review is open); an active tab does nothing, as specified.
fn tab_button(theme: &Theme, tab: &ChromeTab) -> Stateful<Div> {
    let ink = if tab.active {
        theme.colors.ink
    } else {
        theme.colors.muted
    };
    div()
        .id(format!("chrome-tab-{}", tab.label))
        .w(px(scale::TAB_WIDTH))
        .h(px(scale::TAB_HEIGHT))
        .flex_none()
        .rounded_t(px(scale::TAB_RADIUS))
        .px(px(scale::spacing(3.)))
        .flex()
        .items_center()
        .gap(px(scale::spacing(2.)))
        .when(tab.active, |d| d.bg(rgb(theme.colors.surface)))
        .when(!tab.active, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgba(theme.colors.glass_subtle)))
                .on_click(back_to_queue)
        })
        .child(
            div()
                .size(px(scale::TAB_AVATAR))
                .flex_none()
                .rounded_full()
                .bg(rgb(theme.colors.sunken2))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(scale::text("2xs").0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme.colors.ink))
                .child(first_letter(&tab.label)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .text_size(px(13.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(ink))
                        .child(tab.label.clone()),
                )
                .when(!tab.suffix.is_empty(), |d| {
                    d.child(div().text_color(rgb(theme.colors.faint)).child(" / "))
                        .child(
                            div()
                                .text_color(rgb(theme.colors.muted))
                                .child(tab.suffix.clone()),
                        )
                }),
        )
        .child(div().flex_1())
        .when_some(tab.badge.clone(), |d, badge| {
            d.child(
                div()
                    .h(px(18.))
                    .px(px(scale::spacing(1.5)))
                    .rounded(px(scale::RADIUS_LG))
                    .bg(rgb(theme.colors.note_bg))
                    .text_size(px(scale::text("sm").0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme.colors.note_fg))
                    .flex()
                    .items_center()
                    .child(badge),
            )
        })
}

/// Empty part of the title bar: drags the window, double-click zooms it.
fn drag_strip() -> Stateful<Div> {
    div()
        .id("chrome-drag-strip")
        .flex_1()
        .h_full()
        .on_mouse_down(MouseButton::Left, |ev, window, _| {
            if ev.click_count > 1 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
}

/// Narrow icon rail: Queue and Review on top, Settings pinned to the bottom.
fn rail(theme: &Theme, active: RailItem) -> Div {
    div()
        .w(px(scale::ICON_RAIL_WIDTH))
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(scale::spacing(2.)))
        .pb(px(scale::spacing(2.5)))
        .gap(px(scale::spacing(1.5)))
        .child(
            rail_item(theme, "rail-queue", "☰", active == RailItem::Queue).on_click(back_to_queue),
        )
        .child(rail_item(
            theme,
            "rail-review",
            "⎇",
            active == RailItem::Review,
        ))
        .child(div().flex_1())
        .child(rail_item(
            theme,
            "rail-settings",
            "⚙",
            active == RailItem::Settings,
        ))
}

/// A 32×32 rail button. Settings has no handler yet.
fn rail_item(theme: &Theme, id: &'static str, glyph: &'static str, active: bool) -> Stateful<Div> {
    let ink = if active {
        theme.colors.ink
    } else {
        theme.colors.muted
    };
    div()
        .id(id)
        .size(px(32.))
        .rounded(px(scale::RADIUS_XL))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(scale::ICON_LG))
        .text_color(rgb(ink))
        .when(active, |d| d.bg(rgba(theme.colors.glass_hover)))
        .when(!active, |d| {
            d.hover(|s| s.bg(rgba(theme.colors.glass_subtle)))
        })
        .child(glyph)
}

/// The large rounded panel the current screen renders in.
fn surface(theme: &Theme, content: AnyElement) -> Div {
    div()
        .flex_1()
        .mr(px(scale::SURFACE_INSET))
        .mb(px(scale::SURFACE_INSET))
        .rounded(px(scale::SURFACE_RADIUS))
        .bg(rgb(theme.colors.surface))
        .overflow_hidden()
        .child(content)
}

/// First character of a tab label, upper-cased for the avatar circle.
fn first_letter(label: &str) -> String {
    label
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_letter_is_uppercase_first_char() {
        assert_eq!(first_letter("graftui"), "G");
        assert_eq!(first_letter("Review queue"), "R");
        assert_eq!(first_letter(""), "");
    }
}
