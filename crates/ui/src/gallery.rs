//! `review --gallery`: every base component on one page, for visual review
//! against the 1git screenshots.

use gpui::{Context, IntoElement, Render, Window, div, prelude::*, px, rgb};
use shell::Theme;
use shell::theme::scale;

use crate::assets::{ALL_ICONS, Icon};
use crate::components::{self as c, ButtonKind};

pub struct Gallery {
    theme: Theme,
}

impl Gallery {
    pub fn new() -> Self {
        Self {
            theme: Theme::dark(),
        }
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let section = |title: &str| c::section_label(t, title).mt(px(scale::SECTION_GAP));
        let content = div()
            .id("gallery")
            .size_full()
            .overflow_y_scroll()
            .p(px(scale::PAGE_PADDING))
            .flex()
            .flex_col()
            .gap(px(scale::CONTENT_GAP))
            .text_color(rgb(t.colors.ink))
            .child(section("Keycaps and mnemonics"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(scale::spacing(3.)))
                    .children(
                        ["esc", "⌘B", "⌥↵", "^J", "space", "L", "U", "?"].map(|k| c::keycap(t, k)),
                    )
                    .child(c::mnemonic(t, "Conversation", true))
                    .child(c::mnemonic(t, "Verdict", true))
                    .child(c::mnemonic(t, "Changes", false)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(scale::spacing(4.)))
                    .child(c::hint(t, "↵", "review"))
                    .child(c::hint(t, "?", "all keys")),
            )
            .child(section("Buttons"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(scale::spacing(2.)))
                    .child(c::button(
                        t,
                        "g-primary",
                        ButtonKind::Primary,
                        Some(Icon::ArrowRight),
                        "Start the review",
                        Some("↵"),
                    ))
                    .child(c::button(
                        t,
                        "g-secondary",
                        ButtonKind::Secondary,
                        None,
                        "Amend",
                        None,
                    ))
                    .child(c::button(
                        t,
                        "g-ghost",
                        ButtonKind::Ghost,
                        Some(Icon::Undo2),
                        "Undo",
                        Some("U"),
                    ))
                    .child(c::button(
                        t,
                        "g-success",
                        ButtonKind::Success,
                        Some(Icon::Check),
                        "Looks good",
                        Some("L"),
                    ))
                    .child(
                        c::icon_button(t, "g-icon", Icon::SlidersHorizontal, false)
                            .tooltip(c::tooltip(t, "Diff settings", None)),
                    )
                    .child(c::icon_button(t, "g-icon-on", Icon::Search, true)),
            )
            .child(section("Icons"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(scale::spacing(3.)))
                    .children(
                        ALL_ICONS
                            .iter()
                            .map(|&i| c::icon(i, scale::ICON_LG, t.colors.muted)),
                    ),
            )
            .child(section("List rows"))
            .child(div().w(px(520.)).flex().flex_col().children(
                [("graftui", true), ("lazypihole", false)].map(|(name, selected)| {
                    c::list_row(t, name, selected)
                        .child(c::avatar(t, name, 24., t.colors.brand))
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(name))
                        .child(div().text_color(rgb(t.colors.faint)).child("0xmmhh"))
                        .child(div().flex_1())
                        .child(c::badge(t, "3"))
                }),
            ))
            .child(c::hairline(t))
            .child(section("Progress"))
            .child(div().w(px(320.)).child(c::progress_bar(t, 0.4)))
            .child(section("Glass bar and tooltip"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(scale::spacing(4.)))
                    .child(
                        c::glass_bar(t)
                            .child(c::hint(t, "y", "yank"))
                            .child(c::hint(t, "esc", "cancel")),
                    )
                    .child(
                        div()
                            .id("g-tip")
                            .child(c::mnemonic(t, "Queue", true))
                            .tooltip(c::tooltip(t, "Back to the review queue", Some("Q"))),
                    ),
            );
        div()
            .size_full()
            .bg(rgb(t.colors.surface))
            .text_size(px(scale::text("lg").0))
            .child(content)
    }
}
