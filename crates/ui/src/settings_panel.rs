//! The settings panel (T-090): `⌘,` (or the gear in the queue) opens it
//! over any screen. `j`/`k` pick a row, `h`/`l` (or ←/→, or a click on the
//! arrows) change its value, which applies and is saved at once. `↵` on a
//! text row (agent command, model, instructions) edits it. The model here is
//! pure; `view/` owns the text field and the keys.

use crate::assets::Icon;
use crate::components;
use crate::settings::{self, Settings};
use agent::style::{Explain, Strictness};
use gpui::{FontWeight, div, prelude::*, px, rgb, rgba};
use shell::Theme;
use std::rc::Rc;

impl Item {
    /// Rows edited as text (↵); the agent row also cycles presets.
    pub fn is_text(self) -> bool {
        matches!(
            self,
            Item::Agent | Item::Model | Item::Instructions | Item::DescInstructions
        )
    }

    /// What the text field starts with when editing this row.
    pub fn text(self, s: &Settings) -> String {
        match self {
            Item::Model => settings::model_of(&value(s, Item::Agent)).unwrap_or_default(),
            Item::Instructions => s.instructions.clone().unwrap_or_default(),
            Item::DescInstructions => s.desc_instructions.clone().unwrap_or_default(),
            _ => value(s, Item::Agent),
        }
    }

    /// Store `text` typed into this row.
    pub fn set_text(self, s: &mut Settings, text: &str) {
        let text = text.trim();
        match self {
            Item::Agent => s.agent_cmd = (!text.is_empty()).then(|| text.to_string()),
            Item::Model => s.agent_cmd = Some(settings::with_model(&value(s, Item::Agent), text)),
            Item::Instructions => s.instructions = (!text.is_empty()).then(|| text.to_string()),
            Item::DescInstructions => {
                s.desc_instructions = (!text.is_empty()).then(|| text.to_string())
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Agent,
    Model,
    Strictness,
    Explain,
    Answers,
    Instructions,
    DescStyle,
    DescInstructions,
    DiffView,
    DiffWrap,
    AiNotes,
    Palette,
    UiFont,
    CodeFont,
    UiSize,
    CodeSize,
    Glass,
    Backdrop,
    Animations,
    Motion,
    KeyMotion,
    TitleMotion,
    TabMotion,
}

pub const ITEMS: [Item; 23] = [
    Item::Agent,
    Item::Model,
    Item::Strictness,
    Item::Explain,
    Item::Answers,
    Item::Instructions,
    Item::DescStyle,
    Item::DescInstructions,
    Item::DiffView,
    Item::DiffWrap,
    Item::AiNotes,
    Item::Palette,
    Item::UiFont,
    Item::CodeFont,
    Item::UiSize,
    Item::CodeSize,
    Item::Glass,
    Item::Backdrop,
    Item::Animations,
    Item::Motion,
    Item::KeyMotion,
    Item::TitleMotion,
    Item::TabMotion,
];

/// Interface fonts offered when installed (`None` = the system font).
const UI_FONTS: &[&str] = &[
    "OpenMono",
    "JetBrainsMono Nerd Font",
    "GeistMono Nerd Font",
    "MonaspiceNe Nerd Font",
    "CommitMono Nerd Font",
    "0xProto Nerd Font",
    "VictorMono Nerd Font",
    "Geist",
    "SF Pro Text",
    "Helvetica Neue",
    "Avenir Next",
    "IBM Plex Sans",
    "Source Sans 3",
    "Lato",
    "Avenir",
    "Seravek",
    "Verdana",
    "Trebuchet MS",
    "Noto Sans",
    "DM Sans",
    "Manrope",
    "Public Sans",
    "Plus Jakarta Sans",
    "Space Grotesk",
    "Ioskeley Mono",
];

/// Monospace fonts offered when installed.
const CODE_FONTS: &[&str] = &[
    "OpenMono Nerd",
    "JetBrainsMono Nerd Font",
    "GeistMono Nerd Font",
    "MonaspiceNe Nerd Font",
    "CommitMono Nerd Font",
    "0xProto Nerd Font",
    "VictorMono Nerd Font",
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
    "Andale Mono",
    "Courier New",
    "Hack",
    "Commit Mono",
    "Monaspace Neon",
    "Maple Mono",
    "Victor Mono",
    "Input Mono",
    "IoskeleyMonoTerm Nerd Font",
];

/// Glass tint changes in steps of 1/16.
const TINT_STEP: i32 = 16;

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Agent => "Agent",
            Item::Model => "Model",
            Item::Strictness => "Review strictness",
            Item::Explain => "Explain for",
            Item::Answers => "Answer length",
            Item::Instructions => "Extra instructions",
            Item::DescStyle => "Drafted descriptions",
            Item::DescInstructions => "Extra instructions for descriptions",
            Item::DiffView => "Diff view",
            Item::DiffWrap => "Long lines",
            Item::AiNotes => "Agent notes",
            Item::Palette => "Theme",
            Item::UiFont => "Interface font",
            Item::CodeFont => "Code font",
            Item::UiSize => "Interface size",
            Item::CodeSize => "Code size",
            Item::Glass => "Glass tint",
            Item::Backdrop => "Window style",
            Item::Motion => "Motion",
            Item::Animations => "Animations",
            Item::KeyMotion => "Animate key presses",
            Item::TitleMotion => "Animate the title",
            Item::TabMotion => "Animate tab changes",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Item::Agent => "Pick an installed agent (‹ ›), or ↵ to type a command",
            Item::Model => "Passed as --model; empty = the agent's default",
            Item::Strictness => "A PR marked Important or Critical (I) is reviewed harder",
            Item::Explain => {
                "How the AI summary and steps are written: Plain, Junior or Expert. Same content"
            }
            Item::Answers => "How long the agent's answers in Ask are",
            Item::Instructions => "Told to the agent every time, e.g. \"Write in Polish\"",
            Item::DescStyle => "What gd drafts for your own PR: Short, Standard or Detailed",
            Item::DescInstructions => {
                "Only for descriptions, e.g. \"Use our template: Why / What / Risk\""
            }
            Item::DiffView => "Unified (one column) or split (old and new side by side), S",
            Item::DiffWrap => "Scroll sideways (zh zl, trackpad), or wrap (zw)",
            Item::AiNotes => "Show the agent's notes in the diff and the step list",
            Item::Palette => "Colours, typefaces and syntax together; applies at once",
            Item::UiFont => "Everything except code. More: install any font, it shows up here",
            Item::CodeFont => "Diff and code. More: install a Nerd Font from nerdfonts.com",
            Item::UiSize => "Text size of everything except code",
            Item::CodeSize => "Text size in the diff; rows stay 20 px tall",
            Item::Glass => "How dark the blurred window is",
            Item::Backdrop => "Liquid glass, solid VS Code colours, or a painted gradient",
            Item::Animations => {
                "Off: everything changes at once. On: the motion settings below apply"
            }
            Item::Motion => "Reduced replaces movement with short fades",
            Item::KeyMotion if cfg!(target_os = "macos") => {
                "Off: j, k, ⌘J and the other keys act instantly; the mouse still animates"
            }
            Item::KeyMotion => {
                "Off: j, k, Ctrl+J and the other keys act instantly; the mouse still animates"
            }
            Item::TitleMotion => "The PR title moves into the sidebar when a review starts",
            Item::TabMotion => "The new tab slides in when you switch tabs",
        }
    }
}

pub struct Panel {
    pub sel: usize,
    /// Interface fonts to cycle through; `None` = the system font.
    pub ui_fonts: Vec<Option<String>>,
    pub code_fonts: Vec<String>,
    /// Installed agents to cycle through: (name, command).
    pub agents: Vec<(&'static str, &'static str)>,
    /// The text row being edited (its field replaces the value).
    pub editing: Option<Item>,
    /// The last save failed: why.
    pub error: Option<String>,
    /// What the search box holds, and whether it is taking keys (T-139).
    pub query: String,
    pub searching: bool,
}

impl Panel {
    /// The panel with the fonts of `installed` and the `agents` it offers.
    pub fn new(installed: &[String], agents: Vec<(&'static str, &'static str)>) -> Self {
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
            agents,
            editing: None,
            error: None,
            query: String::new(),
            searching: false,
        }
    }

    /// Whether `item` answers the search: every word of the query is in its
    /// name, its hint or its value (any case).
    pub fn matches(&self, s: &Settings, item: Item) -> bool {
        let hay = format!("{} {} {}", item.label(), item.hint(), value(s, item)).to_lowercase();
        self.query
            .to_lowercase()
            .split_whitespace()
            .all(|w| hay.contains(w))
    }

    /// The rows the search leaves, as indices into `ITEMS`.
    pub fn visible(&self, s: &Settings) -> Vec<usize> {
        (0..ITEMS.len())
            .filter(|&i| self.matches(s, ITEMS[i]))
            .collect()
    }

    /// The row `d` steps from `sel` among the visible ones (stays put at the ends).
    pub fn step(&self, s: &Settings, d: i32) -> usize {
        let vis = self.visible(s);
        match vis.iter().position(|&i| i == self.sel) {
            Some(p) => vis[(p as i32 + d).clamp(0, vis.len() as i32 - 1) as usize],
            None => vis.first().copied().unwrap_or(self.sel),
        }
    }

    /// After the query changed: keep `sel` on a row that is still shown.
    pub fn keep_selection(&mut self, s: &Settings) {
        let vis = self.visible(s);
        if !vis.contains(&self.sel)
            && let Some(&first) = vis.first()
        {
            self.sel = first;
        }
    }

    pub fn item(&self) -> Item {
        ITEMS[self.sel]
    }

    /// Step `item`'s value by `d` (±1) in `s`. `false` when it cannot
    /// change that way (text rows are edited).
    pub fn change(&self, s: &mut Settings, item: Item, d: i32) -> bool {
        match item {
            Item::Agent => {
                let cmds: Vec<&str> = self.agents.iter().map(|(_, c)| *c).collect();
                if cmds.is_empty() {
                    return false;
                }
                // Compare without the model: switching agents drops it.
                let cur = settings::with_model(&value(s, Item::Agent), "");
                s.agent_cmd = Some(cycle(&cmds, &cur.as_str(), d).to_string());
                true
            }
            Item::Model | Item::Instructions | Item::DescInstructions => false,
            Item::DescStyle => {
                use agent::describe::DescStyle;
                let cur = DescStyle::parse(s.desc_style.as_deref().unwrap_or(""));
                s.desc_style = Some(cycle(&DescStyle::ALL, &cur, d).label().to_ascii_lowercase());
                true
            }
            Item::Explain => {
                let cur = s
                    .explain
                    .as_deref()
                    .and_then(Explain::parse)
                    .unwrap_or_default();
                s.explain = Some(cycle(&Explain::ALL, &cur, d).label().to_ascii_lowercase());
                true
            }
            Item::Strictness => {
                let cur = s
                    .strictness
                    .as_deref()
                    .and_then(Strictness::parse)
                    .unwrap_or_default();
                s.strictness = Some(
                    cycle(&Strictness::ALL, &cur, d)
                        .label()
                        .to_ascii_lowercase(),
                );
                true
            }
            Item::Answers => {
                let detailed = s.answer_style.as_deref() == Some("detailed");
                s.answer_style = Some(if detailed { "concise" } else { "detailed" }.into());
                true
            }
            Item::DiffView => {
                s.diff_view = Some(toggle_view(s.diff_view.as_deref()).into());
                true
            }
            Item::DiffWrap => {
                s.diff_wrap = Some(s.diff_wrap != Some(true));
                true
            }
            Item::AiNotes => {
                s.ai_notes = Some(s.ai_notes == Some(false));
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
            Item::UiSize => {
                let cur = s.ui_size.unwrap_or(settings::UI_SIZE);
                s.ui_size = Some(cycle(&settings::UI_SIZES, &cur, d));
                true
            }
            Item::CodeSize => {
                let cur = s.code_size.unwrap_or(settings::CODE_SIZE);
                s.code_size = Some(cycle(&settings::CODE_SIZES, &cur, d));
                true
            }
            Item::Palette => {
                let all = shell::theme::catalog();
                let cur = all
                    .iter()
                    .position(|p| p.id == settings::palette_id_of(s))
                    .unwrap_or(0);
                let next = (cur as isize + d as isize).rem_euclid(all.len() as isize) as usize;
                let id = all[next].id;
                s.palette = Some(id.to_string());
                // A theme brings its fonts when they are installed here (only
                // OpenMono ships with the app, T-214); otherwise the current
                // fonts stay. Pick others afterwards.
                let (code, ui) = shell::theme::fonts_of(id);
                let code = code.unwrap_or(settings::CODE_FONT);
                if self.code_fonts.iter().any(|f| f == code) {
                    s.code_font = Some(code.to_string());
                }
                match ui {
                    Some(f) if self.ui_fonts.iter().any(|u| u.as_deref() == Some(f)) => {
                        s.ui_font = Some(f.to_string());
                    }
                    Some(_) => {}
                    None => s.ui_font = None,
                }
                true
            }
            Item::Glass => {
                let cur = i32::from(s.glass_tint.unwrap_or(crate::chrome::GLASS_TINT));
                s.glass_tint = Some((cur + d * TINT_STEP).clamp(0, 255) as u8);
                true
            }
            Item::Backdrop => {
                let order = ["solid", "glass", "aurora"];
                let cur = order
                    .iter()
                    .position(|n| Some(*n) == s.backdrop.as_deref())
                    .unwrap_or(0) as i32;
                let next = (cur + d.signum()).rem_euclid(order.len() as i32) as usize;
                s.backdrop = Some(order[next].into());
                true
            }
            Item::Motion => {
                let order = [None, Some(true), Some(false)];
                s.reduced_motion = cycle(&order, &s.reduced_motion, d);
                true
            }
            Item::KeyMotion => {
                s.key_motion = Some(!s.key_motion.unwrap_or(false));
                true
            }
            Item::Animations => {
                s.animations = Some(!s.animations.unwrap_or(false));
                true
            }
            Item::TitleMotion => {
                s.title_motion = Some(!s.title_motion.unwrap_or(false));
                true
            }
            Item::TabMotion => {
                s.tab_motion = Some(!s.tab_motion.unwrap_or(false));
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
        Item::Model => {
            settings::model_of(&value(s, Item::Agent)).unwrap_or_else(|| "Agent's default".into())
        }
        Item::Explain => s
            .explain
            .as_deref()
            .and_then(Explain::parse)
            .unwrap_or_default()
            .label()
            .into(),
        Item::Strictness => s
            .strictness
            .as_deref()
            .and_then(Strictness::parse)
            .unwrap_or_default()
            .label()
            .into(),
        Item::Answers => match s.answer_style.as_deref() {
            Some("detailed") => "Detailed".into(),
            _ => "Concise".into(),
        },
        Item::Instructions => s
            .instructions
            .clone()
            .filter(|i| !i.trim().is_empty())
            .unwrap_or_else(|| "None".into()),
        Item::DescStyle => agent::describe::DescStyle::parse(s.desc_style.as_deref().unwrap_or(""))
            .label()
            .into(),
        Item::DescInstructions => s
            .desc_instructions
            .clone()
            .filter(|i| !i.trim().is_empty())
            .unwrap_or_else(|| "None".into()),
        Item::DiffView => match s.diff_view.as_deref() {
            Some("split") => "Split".into(),
            _ => "Unified".into(),
        },
        Item::DiffWrap => if s.diff_wrap == Some(true) {
            "Wrap"
        } else {
            "Scroll"
        }
        .into(),
        Item::AiNotes => if s.ai_notes == Some(false) {
            "Off"
        } else {
            "On"
        }
        .into(),
        Item::UiFont => s.ui_font.clone().unwrap_or_else(|| "System".into()),
        Item::CodeFont => s.code_font.clone().unwrap_or(settings::CODE_FONT.into()),
        Item::UiSize => format!("{} px", s.ui_size.unwrap_or(settings::UI_SIZE)),
        Item::CodeSize => format!("{} px", s.code_size.unwrap_or(settings::CODE_SIZE)),
        Item::Palette => {
            let id = settings::palette_id_of(s);
            shell::theme::catalog()
                .into_iter()
                .find(|c| c.id == id)
                .map_or(id, |c| c.name.to_string())
        }
        Item::Glass => format!(
            "{}%",
            (f32::from(s.glass_tint.unwrap_or(crate::chrome::GLASS_TINT)) / 2.55).round()
        ),
        Item::Backdrop => match s.backdrop.as_deref() {
            Some("aurora") => "Aurora gradient".into(),
            Some("glass") => "Glass".into(),
            _ => "Solid (VS Code)".into(),
        },
        Item::KeyMotion => on_off(s.key_motion),
        Item::Animations => on_off(s.animations),
        Item::TitleMotion => on_off(s.title_motion),
        Item::TabMotion => on_off(s.tab_motion),
        Item::Motion => match s.reduced_motion {
            None => "Follow system".into(),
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
    /// Edit the text row at this index.
    Edit(usize),
    OpenFile,
    /// The first-run checklist (T-111).
    Setup,
    /// Start typing in the search box (`/`).
    Search,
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
        .rounded(px(crate::settings::rr(6.)))
        .cursor_pointer()
        .text_color(rgb(t.colors.faint))
        .hover(|d| {
            d.bg(rgba(t.colors.glass_hover))
                .text_color(rgb(t.colors.ink))
        })
        .on_click(move |_, _, cx| on(ev, cx))
        .child(glyph)
}

/// The panel: a card of rows over a dimmed screen. `field` is the text
/// field of the row being edited (`panel.editing`).
/// A footer key hint that is also a button.
fn footer_btn(
    id: &'static str,
    t: &Theme,
    cap: &str,
    label: &str,
    on: &Handler,
    ev: Event,
) -> gpui::Stateful<gpui::Div> {
    let on = on.clone();
    div()
        .id(id)
        .cursor_pointer()
        .rounded(px(crate::settings::rr(6.)))
        .hover(|d| d.bg(rgba(t.colors.glass_hover)))
        .on_click(move |_, _, cx| on(ev, cx))
        .child(components::hint(t, cap, label))
}

pub fn render(
    t: &Theme,
    panel: &Panel,
    s: &Settings,
    field: Option<gpui::AnyElement>,
    scroll: &gpui::ScrollHandle,
    on: &Handler,
) -> gpui::Div {
    let mut field = field;
    let shown_rows = panel.visible(s);
    let rows = ITEMS
        .iter()
        .enumerate()
        .filter(|(i, _)| shown_rows.contains(i))
        .map(|(i, &item)| {
            let sel = i == panel.sel;
            let select = on.clone();
            let editing = panel.editing == Some(item) && field.is_some();
            let value: gpui::AnyElement = if editing {
                div()
                    .flex_1()
                    .min_w_0()
                    .children(field.take())
                    .into_any_element()
            } else if item.is_text() {
                let mono = !matches!(item, Item::Instructions | Item::DescInstructions);
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child({
                        let shown = value(s, item);
                        div()
                            .id(("set-value", i))
                            .when(shown.chars().count() > 36, |d| {
                                d.tooltip(components::tooltip(t, &shown, None))
                            })
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .when(mono, |d| {
                                d.font_family(crate::diffview::mono())
                                    .text_size(crate::components::fs(13.))
                            })
                            .child(shown)
                    })
                    .when(item == Item::Agent && panel.agents.len() > 1, |d| {
                        d.child(arrow(t, ("set-prev", i), "‹", Event::Change(i, -1), on))
                            .child(arrow(t, ("set-next", i), "›", Event::Change(i, 1), on))
                    })
                    .child(arrow(t, ("set-edit", i), "Edit", Event::Edit(i), on))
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
                .py(px(7.))
                .rounded(px(crate::settings::rr(10.)))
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
                        .child(
                            div()
                                .text_size(crate::components::fs(15.))
                                .child(item.label()),
                        )
                        .child(
                            div()
                                .text_size(crate::components::fs(12.))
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
                        .text_size(crate::components::fs(15.))
                        .text_color(rgb(if sel { t.colors.ink } else { t.colors.muted }))
                        .child(value),
                )
        });
    let close = on.clone();
    let footer = on.clone();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(components::with_alpha(t.colors.sunken, 0xb3)))
        // Clicks do not reach the screen behind the panel (T-132).
        .occlude()
        // Never wider than the window (a 720 pt window cut it on both sides).
        .px(px(16.))
        .child(
            div()
                .w(px(760.))
                .max_w_full()
                .rounded(px(crate::settings::rr(14.)))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                // Solid, so what lies behind never shows through (T-132).
                .bg(rgb(t.colors.surface))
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
                                .text_size(crate::components::fs(22.))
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
                .when(panel.searching || !panel.query.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(14.))
                            .h(px(36.))
                            .rounded(px(crate::settings::rr(10.)))
                            .border_1()
                            .border_color(rgba(if panel.searching {
                                components::with_alpha(t.colors.brand, 0xb0)
                            } else {
                                t.colors.hairline_strong
                            }))
                            .text_size(crate::components::fs(15.))
                            .child(components::icon(Icon::Search, 15., t.colors.muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(format!(
                                        "{}{}",
                                        panel.query,
                                        if panel.searching { "▏" } else { "" }
                                    )),
                            ),
                    )
                })
                .when(shown_rows.is_empty(), |d| {
                    d.child(
                        div()
                            .px(px(14.))
                            .py(px(24.))
                            .text_color(rgb(t.colors.muted))
                            .child(format!("No setting matches “{}”", panel.query)),
                    )
                })
                .child(
                    div()
                        .id("settings-rows")
                        .track_scroll(scroll)
                        .max_h(px(560.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(rows),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(crate::components::fs(13.))
                        .text_color(rgb(t.colors.faint))
                        .child(match &panel.error {
                            Some(e) => div()
                                .text_color(rgb(t.colors.deletion))
                                .child(format!("Could not save: {e}")),
                            None => div(),
                        })
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_end()
                                .gap(px(14.))
                                .child(footer_btn(
                                    "settings-search",
                                    t,
                                    "/",
                                    "search",
                                    &footer,
                                    Event::Search,
                                ))
                                .child(components::hint(t, "j k", "pick"))
                                .child(components::hint(t, "h l", "change"))
                                .child(footer_btn(
                                    "settings-file",
                                    t,
                                    "e",
                                    "edit the file",
                                    &footer,
                                    Event::OpenFile,
                                ))
                                .child(footer_btn(
                                    "settings-setup",
                                    t,
                                    "w",
                                    "setup",
                                    &footer,
                                    Event::Setup,
                                )),
                        ),
                ),
        )
}

/// "On" / "Off" for a switch that is off when unset.
fn on_off(v: Option<bool>) -> String {
    String::from(if v.unwrap_or(false) { "On" } else { "Off" })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings these tests were written against (system UI font,
    /// Menlo 14, the default palette), whatever a new file starts with.
    fn plain() -> Settings {
        Settings {
            palette: None,
            ui_font: None,
            code_font: Some("Menlo".into()),
            code_size: Some(14),
            ui_size: Some(14),
            ..Settings::defaults()
        }
    }

    #[test]
    fn a_theme_font_that_is_not_installed_leaves_the_fonts_alone() {
        let p = Panel::new(&[], Vec::new());
        let mut s = Settings::defaults();
        for _ in 0..shell::theme::catalog().len() {
            p.change(&mut s, Item::Palette, 1);
            assert_eq!(s.code_font.as_deref(), Some(settings::CODE_FONT));
        }
    }

    #[test]
    fn a_new_file_starts_with_cursor_dark_and_openmono() {
        let s = Settings::defaults();
        assert_eq!(value(&s, Item::Palette), "Cursor Dark");
        assert_eq!(s.ui_font.as_deref(), Some("OpenMono"));
        assert_eq!(s.code_font.as_deref(), Some("OpenMono Nerd"));
        assert_eq!((s.ui_size, s.code_size), (Some(13), Some(12)));
    }

    fn panel() -> Panel {
        Panel::new(
            &["Menlo".into(), "JetBrains Mono".into(), "Geist".into()],
            vec![("omp", "omp --mode acp"), ("Codex", "codex-acp")],
        )
    }

    #[test]
    fn the_search_finds_rows_by_name_hint_or_value() {
        let mut p = panel();
        let s = plain();
        p.query = "mod".into();
        let names: Vec<_> = p.visible(&s).iter().map(|&i| ITEMS[i]).collect();
        assert!(names.contains(&Item::Model));
        assert!(!names.contains(&Item::Palette));
        // Words are matched apart, in any case, in the value too.
        p.query = "THEME fili".into();
        assert_eq!(p.visible(&s).len(), 1);
        p.query = "zzz".into();
        assert!(p.visible(&s).is_empty());
        // Stepping stays among the shown rows.
        p.query = "font".into();
        p.keep_selection(&s);
        let first = p.sel;
        assert_eq!(ITEMS[first], Item::UiFont);
        assert_eq!(ITEMS[p.step(&s, 1)], Item::CodeFont);
        assert_eq!(p.step(&s, -1), first);
    }

    #[test]
    fn the_palette_cycles_through_all_of_them() {
        let p = Panel::new(&[], vec![]);
        let mut s = plain();
        assert_eq!(value(&s, Item::Palette), "Fili.VSCode2026 Dark");
        let n = shell::theme::catalog().len();
        let mut seen = vec![value(&s, Item::Palette)];
        for _ in 1..n {
            p.change(&mut s, Item::Palette, 1);
            seen.push(value(&s, Item::Palette));
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), n);
        p.change(&mut s, Item::Palette, 1);
        assert_eq!(value(&s, Item::Palette), "Fili.VSCode2026 Dark", "it wraps");
        p.change(&mut s, Item::Palette, -1);
        assert_eq!(value(&s, Item::Palette), "Rosé Pine Dawn");
    }

    #[test]
    fn offers_only_installed_fonts() {
        let p = panel();
        assert_eq!(p.ui_fonts, vec![None, Some("Geist".into())]);
        assert_eq!(p.code_fonts, vec!["Menlo", "JetBrains Mono"]);
        // Nothing known installed: the bundled code font is still offered.
        assert_eq!(
            Panel::new(&[], Vec::new()).code_fonts,
            vec![settings::CODE_FONT]
        );
    }

    #[test]
    fn values_cycle_both_ways_and_wrap() {
        let p = panel();
        let mut s = plain();
        assert!(p.change(&mut s, Item::CodeFont, 1));
        assert_eq!(s.code_font.as_deref(), Some("JetBrains Mono"));
        p.change(&mut s, Item::CodeFont, 1);
        assert_eq!(s.code_font.as_deref(), Some("Menlo"));
        p.change(&mut s, Item::CodeFont, -1);
        assert_eq!(s.code_font.as_deref(), Some("JetBrains Mono"));

        p.change(&mut s, Item::UiFont, 1);
        assert_eq!(s.ui_font.as_deref(), Some("Geist"));
        p.change(&mut s, Item::UiFont, 1);
        assert_eq!(s.ui_font, None);

        p.change(&mut s, Item::CodeSize, 1);
        assert_eq!(s.code_size, Some(15));
        p.change(&mut s, Item::UiSize, 1);
        assert_eq!(s.ui_size, Some(15));
        assert_eq!(value(&s, Item::UiSize), "15 px");
        p.change(&mut s, Item::Motion, 1);
        assert_eq!(s.reduced_motion, Some(true));
        p.change(&mut s, Item::Backdrop, 1);
        assert_eq!(s.backdrop.as_deref(), Some("glass"));
        p.change(&mut s, Item::Backdrop, 1);
        assert_eq!(s.backdrop.as_deref(), Some("aurora"));
        for item in [Item::TitleMotion, Item::TabMotion] {
            assert_eq!(value(&s, item), "Off");
            p.change(&mut s, item, 1);
            assert_eq!(value(&s, item), "On");
        }
        assert_eq!((s.title_motion, s.tab_motion), (Some(true), Some(true)));
        p.change(&mut s, Item::KeyMotion, 1);
        assert_eq!(value(&s, Item::KeyMotion), "On");
        p.change(&mut s, Item::KeyMotion, 1);
        assert_eq!(value(&s, Item::KeyMotion), "Off");
        assert!(!p.change(&mut s, Item::Model, 1));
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

    #[test]
    fn agent_presets_model_and_review_style() {
        let p = panel();
        let mut s = Settings::defaults();
        s.agent_cmd = Some("omp --mode acp --model kimi".into());
        assert_eq!(value(&s, Item::Model), "kimi");
        // Switching agents drops the model.
        p.change(&mut s, Item::Agent, 1);
        assert_eq!(s.agent_cmd.as_deref(), Some("codex-acp"));
        assert_eq!(value(&s, Item::Model), "Agent's default");
        Item::Model.set_text(&mut s, "gpt-5");
        assert_eq!(s.agent_cmd.as_deref(), Some("codex-acp --model gpt-5"));
        assert_eq!(Item::Model.text(&s), "gpt-5");

        p.change(&mut s, Item::Strictness, 1);
        assert_eq!(value(&s, Item::Strictness), "Strict");
        p.change(&mut s, Item::Answers, 1);
        assert_eq!(value(&s, Item::Answers), "Detailed");
        Item::Instructions.set_text(&mut s, "  Write in Polish ");
        assert_eq!(s.instructions.as_deref(), Some("Write in Polish"));
        Item::Instructions.set_text(&mut s, " ");
        assert_eq!(value(&s, Item::Instructions), "None");
    }
}
