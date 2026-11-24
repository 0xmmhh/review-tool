//! The settings panel (T-090): `⌘,` (or the gear in the queue) opens it
//! over any screen. `j`/`k` pick a row, `h`/`l` (or ←/→, or a click on the
//! arrows) change its value, which applies and is saved at once. `↵` on the
//! agent row edits the command. The model here is pure; `view.rs` owns the
//! text field and the keys.

use crate::components;
use crate::settings::{self, Settings};
use gpui::{FontWeight, div, prelude::*, px, rgb, rgba};
use shell::Theme;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Agent,
    DiffView,
    UiFont,
    CodeFont,
    CodeSize,
    Glass,
    Backdrop,
    Motion,
}

pub const ITEMS: [Item; 8] = [
    Item::Agent,
    Item::DiffView,
    Item::UiFont,
    Item::CodeFont,
    Item::CodeSize,
    Item::Glass,
    Item::Backdrop,
    Item::Motion,
];

/// Interface fonts offered when installed (`None` = the system font).
const UI_FONTS: &[&str] = &[
    "Inter",
    "Geist",
    "SF Pro Text",
    "Helvetica Neue",
    "Avenir Next",
    "IBM Plex Sans",
    "Source Sans 3",
    "Lato",
];

/// Monospace fonts offered when installed.
const CODE_FONTS: &[&str] = &[
    "Menlo",
    "SF Mono",
    "Monaco",
    "JetBrains Mono",
    "Fira Code",
    "Geist Mono",
    "IBM Plex Mono",
    "Berkeley Mono",
    "Cascadia Code",
    "Source Code Pro",
    "Iosevka",
];

/// Glass tint changes in steps of 1/16.
const TINT_STEP: i32 = 16;

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Agent => "Agent command",
            Item::DiffView => "Diff view",
            Item::UiFont => "Interface font",
            Item::CodeFont => "Code font",
            Item::CodeSize => "Code size",
            Item::Glass => "Glass tint",
            Item::Backdrop => "Backdrop",
            Item::Motion => "Motion",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Item::Agent => {
                "ACP agent for planning, notes and Ask; used from the next plan or question"
            }
            Item::DiffView => "One column, or old and new side by side (S)",
            Item::UiFont => "Everything except code",
            Item::CodeFont => "Diff, code blocks, branch names",
            Item::CodeSize => "Rows stay 20 px tall",
            Item::Glass => "How dark the blurred window is",
            Item::Backdrop => "Blurred desktop, or the videos' painted gradient",
            Item::Motion => "Reduced replaces movement with short fades",
        }
    }
}

pub struct Panel {
    pub sel: usize,
    /// Interface fonts to cycle through; `None` = the system font.
    pub ui_fonts: Vec<Option<String>>,
    pub code_fonts: Vec<String>,
    /// The last save failed: why.
    pub error: Option<String>,
}

impl Panel {
    /// The panel with the fonts of `installed` that it offers.
    pub fn new(installed: &[String]) -> Self {
        let has = |f: &&&str| installed.iter().any(|i| i == **f);
        let mut code_fonts: Vec<String> = CODE_FONTS
            .iter()
            .filter(has)
            .map(|f| f.to_string())
            .collect();
        if code_fonts.is_empty() {
            code_fonts.push(settings::CODE_FONT.into());
        }
        Self {
            sel: 0,
            ui_fonts: std::iter::once(None)
                .chain(UI_FONTS.iter().filter(has).map(|f| Some(f.to_string())))
                .collect(),
            code_fonts,
            error: None,
        }
    }

    pub fn item(&self) -> Item {
        ITEMS[self.sel]
    }

    /// Step `item`'s value by `d` (±1) in `s`. `false` when it cannot
    /// change that way (the agent row is edited as text).
    pub fn change(&self, s: &mut Settings, item: Item, d: i32) -> bool {
        match item {
            Item::Agent => false,
            Item::DiffView => {
                s.diff_view = Some(toggle_view(s.diff_view.as_deref()).into());
                true
            }
            Item::UiFont => {
                s.ui_font = cycle(&self.ui_fonts, &s.ui_font, d);
                true
            }
            Item::CodeFont => {
                let cur = s.code_font.clone().unwrap_or(settings::CODE_FONT.into());
                s.code_font = Some(cycle(&self.code_fonts, &cur, d));
                true
            }
            Item::CodeSize => {
                let cur = s.code_size.unwrap_or(settings::CODE_SIZE);
                s.code_size = Some(cycle(&settings::CODE_SIZES, &cur, d));
                true
            }
            Item::Glass => {
                let cur = i32::from(s.glass_tint.unwrap_or(crate::chrome::GLASS_TINT));
                s.glass_tint = Some((cur + d * TINT_STEP).clamp(0, 255) as u8);
                true
            }
            Item::Backdrop => {
                let aurora = s.backdrop.as_deref() == Some("aurora");
                s.backdrop = Some(if aurora { "glass" } else { "aurora" }.into());
                true
            }
            Item::Motion => {
                let order = [None, Some(true), Some(false)];
                s.reduced_motion = cycle(&order, &s.reduced_motion, d);
                true
            }
        }
    }
}

/// The other diff view.
pub fn toggle_view(cur: Option<&str>) -> &'static str {
    if cur == Some("split") {
        "unified"
    } else {
        "split"
    }
}

/// The value after `cur` in `list` (wrapping), `d` steps on; the first
/// value when `cur` is not in the list.
fn cycle<T: Clone + PartialEq>(list: &[T], cur: &T, d: i32) -> T {
    let n = list.len() as i32;
    // Not in the list: forward lands on the first, back on the last.
    let i = list
        .iter()
        .position(|x| x == cur)
        .map_or(if d > 0 { -1 } else { 0 }, |i| i as i32);
    list[((i + d) % n + n) as usize % list.len()].clone()
}

/// The value as shown in the row.
pub fn value(s: &Settings, item: Item) -> String {
    match item {
        Item::Agent => s
            .agent_cmd
            .clone()
            .unwrap_or_else(|| agent::acp::DEFAULT_AGENT_CMD.into()),
        Item::DiffView => match s.diff_view.as_deref() {
            Some("split") => "Split".into(),
            _ => "Unified".into(),
        },
        Item::UiFont => s.ui_font.clone().unwrap_or_else(|| "System".into()),
        Item::CodeFont => s.code_font.clone().unwrap_or(settings::CODE_FONT.into()),
        Item::CodeSize => format!("{} px", s.code_size.unwrap_or(settings::CODE_SIZE)),
        Item::Glass => format!(
            "{}%",
            (f32::from(s.glass_tint.unwrap_or(crate::chrome::GLASS_TINT)) / 2.55).round()
        ),
        Item::Backdrop => match s.backdrop.as_deref() {
            Some("aurora") => "Aurora gradient".into(),
            _ => "Glass".into(),
        },
        Item::Motion => match s.reduced_motion {
            None => "Follow macOS".into(),
            Some(true) => "Reduced".into(),
            Some(false) => "Full".into(),
        },
    }
}

/// What a click in the panel asks the view to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Select(usize),
    Change(usize, i32),
    EditAgent,
    OpenFile,
    Close,
}

pub type Handler = Rc<dyn Fn(Event, &mut gpui::App)>;

fn arrow(
    t: &Theme,
    id: (&'static str, usize),
    glyph: &'static str,
    ev: Event,
    on: &Handler,
) -> gpui::Stateful<gpui::Div> {
    let on = on.clone();
    div()
        .id(id)
        .px(px(8.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(rgb(t.colors.faint))
        .hover(|d| {
            d.bg(rgba(t.colors.glass_hover))
                .text_color(rgb(t.colors.ink))
        })
        .on_click(move |_, _, cx| on(ev, cx))
        .child(glyph)
}

/// The panel: a card of rows over a dimmed screen. `agent_field` is the
/// text field while the agent command is being edited.
pub fn render(
    t: &Theme,
    panel: &Panel,
    s: &Settings,
    agent_field: Option<gpui::AnyElement>,
    on: &Handler,
) -> gpui::Div {
    let mut agent_field = agent_field;
    let rows = ITEMS.iter().enumerate().map(|(i, &item)| {
        let sel = i == panel.sel;
        let select = on.clone();
        let editing = item == Item::Agent && agent_field.is_some();
        let value: gpui::AnyElement = if editing {
            div()
                .flex_1()
                .min_w_0()
                .children(agent_field.take())
                .into_any_element()
        } else if item == Item::Agent {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(crate::diffview::mono())
                        .text_size(px(13.))
                        .child(value(s, item)),
                )
                .child(arrow(t, ("set-edit", i), "Edit", Event::EditAgent, on))
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(arrow(t, ("set-prev", i), "‹", Event::Change(i, -1), on))
                .child(
                    div()
                        .min_w(px(150.))
                        .flex()
                        .justify_center()
                        .when(item == Item::UiFont, |d| {
                            d.when_some(s.ui_font.clone(), |d, f| d.font_family(f))
                        })
                        .when(item == Item::CodeFont, |d| {
                            d.font_family(crate::diffview::mono())
                        })
                        .child(value(s, item)),
                )
                .child(arrow(t, ("set-next", i), "›", Event::Change(i, 1), on))
                .into_any_element()
        };
        div()
            .id(("setting", i))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgba(0))
            .when(sel, |d| {
                d.bg(rgba(t.colors.glass_hover))
                    .border_color(rgba(t.colors.hairline_strong))
            })
            .on_click(move |_, _, cx| select(Event::Select(i), cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(260.))
                    .child(div().text_size(px(15.)).child(item.label()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(t.colors.faint))
                            .child(item.hint()),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_end()
                    .text_size(px(15.))
                    .text_color(rgb(if sel { t.colors.ink } else { t.colors.muted }))
                    .child(value),
            )
    });
    let close = on.clone();
    let open_file = on.clone();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(components::with_alpha(t.colors.sunken, 0xb3)))
        .child(
            div()
                .w(px(760.))
                .rounded(px(14.))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_strong))
                .shadow_lg()
                .p(px(20.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(22.))
                                .font_weight(FontWeight::BOLD)
                                .child("Settings"),
                        )
                        .child(
                            div()
                                .id("settings-close")
                                .cursor_pointer()
                                .on_click(move |_, _, cx| close(Event::Close, cx))
                                .child(components::hint(t, "esc", "close")),
                        ),
                )
                .child(div().flex().flex_col().gap(px(2.)).children(rows))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(13.))
                        .text_color(rgb(t.colors.faint))
                        .child(match &panel.error {
                            Some(e) => div()
                                .text_color(rgb(t.colors.deletion))
                                .child(format!("Could not save: {e}")),
                            None => div().child(
                                "Changes apply and save at once. Environment variables still win.",
                            ),
                        })
                        .child(
                            div()
                                .id("settings-file")
                                .cursor_pointer()
                                .on_click(move |_, _, cx| open_file(Event::OpenFile, cx))
                                .flex()
                                .gap(px(14.))
                                .child(components::hint(t, "J K", "pick"))
                                .child(components::hint(t, "H L", "change"))
                                .child(components::hint(t, "E", "edit the file")),
                        ),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> Panel {
        Panel::new(&["Menlo".into(), "JetBrains Mono".into(), "Inter".into()])
    }

    #[test]
    fn offers_only_installed_fonts() {
        let p = panel();
        assert_eq!(p.ui_fonts, vec![None, Some("Inter".into())]);
        assert_eq!(p.code_fonts, vec!["Menlo", "JetBrains Mono"]);
        // Nothing known installed: Menlo is still offered.
        assert_eq!(Panel::new(&[]).code_fonts, vec!["Menlo"]);
    }

    #[test]
    fn values_cycle_both_ways_and_wrap() {
        let p = panel();
        let mut s = Settings::defaults();
        assert!(p.change(&mut s, Item::CodeFont, 1));
        assert_eq!(s.code_font.as_deref(), Some("JetBrains Mono"));
        p.change(&mut s, Item::CodeFont, 1);
        assert_eq!(s.code_font.as_deref(), Some("Menlo"));
        p.change(&mut s, Item::CodeFont, -1);
        assert_eq!(s.code_font.as_deref(), Some("JetBrains Mono"));

        p.change(&mut s, Item::UiFont, 1);
        assert_eq!(s.ui_font.as_deref(), Some("Inter"));
        p.change(&mut s, Item::UiFont, 1);
        assert_eq!(s.ui_font, None);

        p.change(&mut s, Item::CodeSize, 1);
        assert_eq!(s.code_size, Some(15));
        p.change(&mut s, Item::Motion, 1);
        assert_eq!(s.reduced_motion, Some(true));
        p.change(&mut s, Item::Backdrop, 1);
        assert_eq!(s.backdrop.as_deref(), Some("aurora"));
        assert!(!p.change(&mut s, Item::Agent, 1));
        p.change(&mut s, Item::DiffView, 1);
        assert_eq!(value(&s, Item::DiffView), "Split");
        p.change(&mut s, Item::DiffView, -1);
        assert_eq!(value(&s, Item::DiffView), "Unified");
    }

    #[test]
    fn a_font_not_in_the_list_steps_onto_the_list() {
        let p = panel();
        let mut s = Settings::defaults();
        s.code_font = Some("Comic Mono".into());
        p.change(&mut s, Item::CodeFont, 1);
        assert_eq!(s.code_font.as_deref(), Some("Menlo"));
        s.code_font = Some("Comic Mono".into());
        p.change(&mut s, Item::CodeFont, -1);
        assert_eq!(s.code_font.as_deref(), Some("JetBrains Mono"));
    }

    #[test]
    fn glass_tint_steps_and_clamps() {
        let p = panel();
        let mut s = Settings::defaults();
        s.glass_tint = Some(250);
        p.change(&mut s, Item::Glass, 1);
        assert_eq!(s.glass_tint, Some(255));
        s.glass_tint = Some(8);
        p.change(&mut s, Item::Glass, -1);
        assert_eq!(s.glass_tint, Some(0));
        assert_eq!(value(&s, Item::Glass), "0%");
    }
}
