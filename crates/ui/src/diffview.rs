//! File card rendering (T-031, C.3a): one card per file with the step's
//! hunks stacked, gap rows between them, dual gutters, change bars,
//! tree-sitter syntax and changed-token highlights, the cursor line.

use crate::assets::Icon;
use crate::components;
use crate::rows::{self, CardModel, GAP_H, GapPlace, HEADER_H, LINE_H, Reveal, Row};
use crate::session::Session;
use diff::{FileStatus, LineKind};
use gpui::{FontWeight, HighlightStyle, StyledText, div, prelude::*, px, rgb, rgba};
use shell::Theme;
use shell::theme::scale;
use std::collections::HashMap;
use std::ops::Range;

thread_local! {
    /// The diff font and size from the settings, refreshed once per frame
    /// by [`load_fonts`] (rows ask for them many times per frame).
    static CODE_FONT: std::cell::RefCell<(gpui::SharedString, f32)> =
        std::cell::RefCell::new((crate::settings::CODE_FONT.into(), crate::settings::CODE_SIZE as f32));
}

/// Take the code font and size from the settings (start of each frame).
pub fn load_fonts() {
    let font = crate::settings::code_font();
    let size = f32::from(crate::settings::code_size());
    CODE_FONT.with(|f| {
        let mut f = f.borrow_mut();
        if f.0 != font.as_str() {
            f.0 = font.into();
        }
        f.1 = size;
    });
}

/// The monospace font of the diff and code blocks.
pub fn mono() -> gpui::SharedString {
    CODE_FONT.with(|f| f.borrow().0.clone())
}

/// The diff's text size.
pub fn code_px() -> gpui::Pixels {
    px(CODE_FONT.with(|f| f.borrow().1))
}

// The comment composer's buttons (handled by the view, T-080).
gpui::actions!(composer, [AddToReview, CommentNow, CancelComment]);
/// Width of one line-number gutter.
const GUTTER_W: f32 = 36.;
/// The slot left of the line numbers that holds the cursor arrow.
/// The slot before the line numbers: the cursor's arrow, or the mark of a
/// hidden note or comment (wider since 2026-12-07: the mark was too small
/// to notice).
const CURSOR_W: f32 = 22.;

/// Characters that fit a unified row in a diff column `width` px wide
/// (T-124). Monospace advance is ~0.6 em.
pub fn unified_cols(width: f32) -> usize {
    // Two gutters, the bar, the marker, the gaps and the padding.
    let text = width - 2. * GUTTER_W - CURSOR_W - 3. - 10. - 5. * 8. - 12.;
    let char_w = f32::from(code_px()) * 0.6;
    if width <= 0. || text <= char_w {
        return 0;
    }
    (text / char_w).floor() as usize
}

/// Characters that fit one side of a split row in a diff column `width`
/// px wide (T-117): the half, less gutter, bar, marker, gaps and padding.
/// Monospace advance is ~0.6 em.
pub fn split_cols(width: f32) -> usize {
    let text = (width - 3.) / 2. - GUTTER_W - CURSOR_W - 3. - 10. - 4. * 8. - 12.;
    let char_w = f32::from(code_px()) * 0.6;
    if width <= 0. || text <= char_w {
        return 0;
    }
    (text / char_w).floor() as usize
}
/// Opacity of revealed context lines (C.3a "rendered dimmer").
const DIM: f32 = 0.55;

/// Draws a note's text as markdown: the source, and whether to show all of it.
pub type NoteBody<'a> = &'a dyn Fn(&str, bool) -> gpui::AnyElement;

/// The keys shown on a note's buttons, as the keymap (and `?`) spell them.
#[derive(Debug, Clone, Default)]
pub struct NoteKeys {
    pub hide: String,
    pub expand: String,
}

/// The keys a change's header shows on its buttons, as they are bound now
/// (the header used to print `l` while the key was `⇧L`).
pub struct RowKeys {
    pub approve: String,
    pub undo: String,
    pub comment: String,
    pub fold: String,
}

/// What a note card shows: text lines, whether it can grow, whether the
/// buttons have room for key hints.
#[derive(Debug, Clone, Copy)]
struct NoteShape {
    lines: u8,
    long: bool,
    narrow: bool,
}

/// What a click does to an agent note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteAct {
    /// Hide this note; a mark beside its line brings it back.
    Hide,
    Show,
    /// Show the whole text, or fold it back to two lines.
    Expand,
}

/// A note card's button handler: (note index, what to do).
pub type NoteHandler = std::rc::Rc<dyn Fn(usize, NoteAct, &mut gpui::App)>;

/// A GitHub user's picture at a size, as the view draws it.
pub type AvatarFn<'a> = dyn Fn(&str, f32) -> gpui::Div + 'a;

/// A comment card's button handler: (the card's key, what to do).
pub type CommentHandler = std::rc::Rc<dyn Fn(&str, NoteAct, &mut gpui::App)>;

/// What a click on a row of the diff asks for (T-156): the same as the key
/// shown on it. The numbers are step-local hunk indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Approve(usize),
    Undo(usize),
    Comment(usize),
    /// Fold or expand the change.
    Toggle(usize),
    /// Show more lines of a gap: 20 above the hunk below it, or 20 below the
    /// hunk above it.
    GapAbove(usize),
    GapBelow(usize),
}

pub type RowHandler = std::rc::Rc<dyn Fn(RowAction, &mut gpui::App)>;

/// View state of one hunk of the step (indexed by its step index).
pub struct HunkState<'a> {
    /// Index into `Session::hunks`.
    pub k: usize,
    pub approved: bool,
    /// Agent category ("Plumbing"), folded by default.
    pub category: Option<&'a str>,
    /// Shown as its one-line header (approved or categorised, not unfolded).
    pub collapsed: bool,
    /// M4: how far the focus border has faded in (0..=1).
    pub focus_mix: f32,
    /// M5: the newest `above_new` / `below_new` revealed lines fade in to
    /// their dimmed opacity with progress `reveal_p`.
    pub above_new: usize,
    pub below_new: usize,
    pub reveal_p: f32,
    /// M6: body height factor while collapsing into / out of "Looks good"
    /// (1 = full card, 0 = header only). `None` = at rest.
    pub body: Option<f32>,
    /// Changed since your last review (T-117).
    pub new_since: bool,
}

/// Everything the cards of one step share.
pub struct Ctx<'a> {
    pub s: &'a Session,
    pub hunks: &'a [HunkState<'a>],
    /// Step-local hunk and line of the cursor; `None` while the step leaves.
    pub cursor: Option<(usize, usize)>,
    /// The cursor stands on a revealed context line: hunk and which (T-168).
    pub cursor_reveal: Option<(usize, Reveal)>,
    /// Visual line mode: the anchor and the cursor (T-032).
    pub selection: Option<(crate::yank::Pos, crate::yank::Pos)>,
    /// The inline comment composer's text field, when open (T-080).
    pub composer: Option<&'a gpui::Entity<gpui_component::input::TextareaState>>,
    /// The agent's name on note cards (`omp`).
    pub agent: &'a str,
    /// A note card's buttons and the hidden-note marks.
    pub on_note: Option<NoteHandler>,
    /// Hidden notes by their line: (`Session::hunks` index, line index) →
    /// note index. Their lines get a mark that shows the note again.
    pub hidden_notes: HashMap<(usize, usize), usize>,
    /// A click on a row's key (approve, comment, show more lines, …).
    pub on_row: Option<RowHandler>,
    /// M10: how far the composer has opened (0…1); lines below move down.
    pub composer_open: f32,
    /// The unified view's sideways scroll, px (T-124).
    pub hscroll: f32,
    /// A text field has the keys: the note keys (x, ⇧N) don't work then.
    pub typing: bool,
    /// A note's text drawn as markdown: its source and whether it is shown
    /// in full (else folded to two lines of styled text).
    pub note_body: Option<NoteBody<'a>>,
    pub note_keys: NoteKeys,
    pub row_keys: RowKeys,
    /// A comment card's buttons and the hidden-comment marks.
    pub on_comment: Option<CommentHandler>,
    /// Hidden comments by their line, like `hidden_notes`: → the card's key.
    pub hidden_comments: HashMap<(usize, usize), String>,
    /// A GitHub user's picture (or their letter until it is downloaded).
    pub avatar: Option<&'a AvatarFn<'a>>,
}

/// The colour of a file status badge.
pub fn status_color(t: &Theme, s: FileStatus) -> u32 {
    match s {
        FileStatus::Modified => t.colors.note_fg,
        FileStatus::Added => t.colors.success,
        FileStatus::Deleted => t.colors.deletion,
        FileStatus::Renamed => t.colors.brand,
    }
}

fn badge(s: FileStatus) -> &'static str {
    match s {
        FileStatus::Modified => "M",
        FileStatus::Added => "A",
        FileStatus::Deleted => "D",
        FileStatus::Renamed => "R",
    }
}

/// Blend two RGBA colors (`0xRRGGBBAA`) by `t`.
pub(crate) fn mix_rgba(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, s: u32| ((c >> s) & 0xff) as f32;
    let m = |s: u32| {
        (ch(a, s) + (ch(b, s) - ch(a, s)) * t)
            .round()
            .clamp(0., 255.) as u32
    };
    (m(24) << 24) | (m(16) << 16) | (m(8) << 8) | m(0)
}

/// What a collapsed hunk's category reads as. Plans made before the
/// rename say "Plumbing"; the user chose "Low risk" (2026-11-27).
pub fn category_label(cat: &str) -> String {
    if cat.eq_ignore_ascii_case("plumbing") {
        "Low risk".into()
    } else {
        cat.to_string()
    }
}

/// The `..  ..` gutters of gap and scope rows.
fn dots_gutter(t: &Theme) -> [gpui::Div; 2] {
    [0, 1].map(|_| {
        div()
            .w(px(GUTTER_W))
            .flex_none()
            .text_right()
            .font_family(mono())
            .text_size(code_px())
            .text_color(rgb(t.diff.faint))
            .child("..")
    })
}

/// Whether a gap's key is `[` (more lines above the hunk below it) rather
/// than `]`: always for the top gap, never for the bottom one, and between
/// two hunks when the one below has the cursor.
fn key_is_above(place: &GapPlace, below: Option<usize>, cursor_hunk: Option<usize>) -> bool {
    match place {
        GapPlace::Top => true,
        GapPlace::Bottom => false,
        GapPlace::Between => below.is_some() && below == cursor_hunk,
    }
}

/// `⌃ [ read file above`, `⇕ ] 172 lines collapsed`, `⌄ ] read file below` (v2-02).
fn gap_row(
    t: &Theme,
    row: &Row,
    cursor_hunk: Option<usize>,
    on_row: Option<&RowHandler>,
) -> gpui::AnyElement {
    let Row::Gap {
        place,
        hidden,
        collapsed,
        below,
        above,
    } = row
    else {
        return div().into_any_element();
    };
    // What a click does: the key shown on the row.
    let click = match (place, key_is_above(place, *below, cursor_hunk)) {
        (_, true) => below.map(RowAction::GapAbove),
        (_, false) => above.map(RowAction::GapBelow),
    };
    let (glyph, key) = match place {
        GapPlace::Top => ("⌃", "["),
        GapPlace::Bottom => ("⌄", "]"),
        // `[` grows the hunk below the gap when it has the cursor.
        GapPlace::Between if key_is_above(place, *below, cursor_hunk) => ("⇕", "["),
        GapPlace::Between => ("⇕", "]"),
    };
    let id = (
        "gap",
        above.unwrap_or(9999) * 10_000 + below.unwrap_or(9999),
    );
    let text = match place {
        GapPlace::Top if !collapsed => "read file above".to_string(),
        GapPlace::Bottom if !collapsed => "read file below".to_string(),
        _ if *hidden == 1 => "1 line collapsed".to_string(),
        _ => format!("{hidden} lines collapsed"),
    };
    let on = on_row.cloned();
    div()
        .id(id)
        .h(px(GAP_H))
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .pr_3()
        .bg(rgb(t.diff.hunk_bg))
        .when(click.is_some() && on.is_some(), |d| {
            d.cursor_pointer()
                .hover(|d| d.bg(rgba(t.colors.glass_hover)))
        })
        .children(dots_gutter(t))
        .child(div().w(px(13.)).flex_none())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(scale::text("md").0))
                .text_color(rgb(t.diff.faint))
                .child(glyph)
                .child(components::keycap(t, key))
                .child(text),
        )
        .on_click(move |_, _, app| {
            if let (Some(on), Some(a)) = (&on, click) {
                on(a, app);
            }
        })
        .into_any_element()
}

/// The enclosing function's signature with "read 20" / "all N lines" (C.3a).
fn scope_row(t: &Theme, row: &diff::ScopeRow) -> gpui::Div {
    div()
        .h(px(GAP_H))
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .pr_3()
        .bg(rgb(t.diff.hunk_bg))
        .font_family(mono())
        .text_size(code_px())
        .children(dots_gutter(t))
        .child(div().w(px(13.)).flex_none())
        .child(div().text_color(rgb(t.diff.faint)).child("⌃"))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(rgb(t.diff.text))
                .child(row.signature.clone()),
        )
        .child(components::hint(t, "[", &format!("read {}", row.read20())))
        .child(components::hint(
            t,
            "{",
            &format!("all {} lines", row.all()),
        ))
}

/// One code line: gutters, change bar, marker, highlighted text.
/// Which line numbers a line shows: both (unified) or one side (split).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gutter {
    Both,
    Old,
    New,
}

fn line_row(t: &Theme, cx: &Ctx, row: &Row) -> gpui::Div {
    let Row::Line {
        hunk,
        line,
        body,
        reveal,
        wrap,
    } = row
    else {
        return div();
    };
    line_cell(t, cx, *hunk, line, *body, *reveal, Gutter::Both, *wrap)
}

/// Split view (T-106): the old side and the new side next to each other;
/// a missing side is a blank, faintly hatched cell.
fn split_row(t: &Theme, cx: &Ctx, row: &Row) -> gpui::Div {
    let Row::Split {
        hunk,
        left,
        right,
        reveal,
        wrap,
    } = row
    else {
        return div();
    };
    let h = LINE_H * f32::from((*wrap).max(1));
    // Each side is exactly half (T-117: `flex_1` let a long line widen its
    // side, so the divider wandered from row to row).
    let half = |side: &Option<(diff::Line, Option<usize>)>, gutter: Gutter| {
        div()
            .w(gpui::relative(0.5))
            .flex_none()
            .h(px(h))
            .overflow_hidden()
            .map(|d| match side {
                Some((line, body)) => {
                    d.child(line_cell(t, cx, *hunk, line, *body, *reveal, gutter, *wrap))
                }
                None => d.bg(rgba(t.colors.glass_subtle)),
            })
    };
    div()
        .relative()
        .h(px(h))
        .flex_none()
        .flex()
        .child(half(left, Gutter::Old))
        .child(half(right, Gutter::New))
        .child(
            div()
                .absolute()
                .top_0()
                .left(gpui::relative(0.5))
                .w(px(1.))
                .h_full()
                .bg(rgba(t.colors.hairline_strong)),
        )
}

/// One code line: gutters, change bar, marker and the highlighted text.
#[allow(clippy::too_many_arguments)]
fn line_cell(
    t: &Theme,
    cx: &Ctx,
    hunk: usize,
    line: &diff::Line,
    body: Option<usize>,
    reveal: Option<Reveal>,
    gutter: Gutter,
    wrap: u8,
) -> gpui::Div {
    let (hunk, body, reveal) = (&hunk, &body, &reveal);
    let rows_h = LINE_H * f32::from(wrap.max(1));
    let st = &cx.hunks[*hunk];
    let h = &cx.s.hunks[st.k];
    let (line_bg, word_bg, bar, marker) = match line.kind {
        LineKind::Del => (
            Some(t.diff.del_bg),
            t.diff.del_word_bg,
            Some(t.diff.del_rail),
            "−",
        ),
        LineKind::Add => (
            Some(t.diff.add_bg),
            t.diff.add_word_bg,
            Some(t.diff.add_rail),
            "+",
        ),
        LineKind::Context => (None, 0, None, " "),
    };
    let at_cursor = (body.is_some() && cx.cursor == Some((*hunk, body.unwrap_or(usize::MAX))))
        || (body.is_none() && reveal.is_some() && cx.cursor_reveal == reveal.map(|r| (*hunk, r)));
    let selected = body.is_some_and(|k| {
        cx.selection
            .is_some_and(|(a, b)| crate::yank::contains(a, b, (*hunk, k)))
    });
    let text = line.text.clone();
    let words = body
        .map(|k| cx.s.word_spans(st.k)[k].clone())
        .unwrap_or_default();
    let syntax = cx.s.line_syntax(&h.path, line);
    // In split view a context line shows twice: the arrow sits on the right.
    let arrow = at_cursor && !(gutter == Gutter::Old && line.kind == LineKind::Context);
    let highlights: Vec<_> = crate::rows::runs(&text, &syntax, &words, None)
        .into_iter()
        .map(|r| {
            let style = if r.cursor {
                HighlightStyle {
                    color: Some(rgb(t.colors.surface).into()),
                    background_color: Some(rgb(t.colors.ink).into()),
                    ..Default::default()
                }
            } else {
                HighlightStyle {
                    color: r.role.map(|role| rgb(t.syntax(role)).into()),
                    background_color: r.changed.then(|| rgb(word_bg).into()),
                    ..Default::default()
                }
            };
            (r.range, style)
        })
        .collect();
    let num = |n: Option<u32>| {
        div()
            .w(px(GUTTER_W))
            .flex_none()
            .text_right()
            .text_color(rgb(if at_cursor {
                t.colors.ink
            } else {
                t.diff.faint
            }))
            .child(n.map(|n| n.to_string()).unwrap_or_default())
    };
    let opacity = match reveal {
        Some(Reveal::Above(rank)) if *rank < st.above_new => DIM * st.reveal_p,
        Some(Reveal::Below(rank)) if *rank < st.below_new => DIM * st.reveal_p,
        Some(_) => DIM,
        None => 1.,
    };
    div()
        .h(px(rows_h))
        .flex_none()
        .flex()
        .when(wrap <= 1, |d| d.items_center())
        .when(wrap > 1, |d| d.items_start())
        .font_family(mono())
        .text_size(code_px())
        .line_height(px(LINE_H))
        .gap_2()
        .pr_3()
        .when_some(line_bg, |d, c| d.bg(rgb(c)))
        .when(selected, |d| {
            d.bg(rgba(components::with_alpha(t.colors.accent, 0x59)))
        })
        // The theme's own "selected row" colour: visible on every theme
        // (a tint of the focus outline vanished on Cursor Dark).
        .when(at_cursor && !selected, |d| d.bg(rgba(t.colors.glass_hover)))
        // The cursor is a small arrow before the line number; the text
        // itself stays untouched.
        .child({
            // A hidden note shows as a mark here; a click brings it back.
            let hidden = body
                .and_then(|k| cx.hidden_notes.get(&(st.k, k)).copied())
                .filter(|_| !(gutter == Gutter::Old && line.kind == LineKind::Context));
            let slot = div()
                .w(px(CURSOR_W))
                .h(px(LINE_H))
                .flex_none()
                .flex()
                .items_center()
                .justify_center();
            let hidden_comment = body
                .and_then(|k| cx.hidden_comments.get(&(st.k, k)).cloned())
                .filter(|_| !(gutter == Gutter::Old && line.kind == LineKind::Context));
            // A tinted chip, not a bare 11 px icon: it has to be seen.
            let mark = |icon: Icon| {
                let c = if at_cursor {
                    t.colors.brand
                } else {
                    t.colors.note_fg
                };
                div()
                    .size(px(18.))
                    .rounded(px(crate::settings::rr(5.)))
                    .bg(rgba(components::with_alpha(c, 0x33)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(components::icon(icon, 13., c))
            };
            match (hidden, hidden_comment) {
                (Some(idx), _) => {
                    let on = cx.on_note.clone();
                    slot.id(("note-show", idx))
                        .cursor_pointer()
                        .tooltip(components::tooltip(
                            t,
                            "Show the hidden note",
                            Some(&cx.note_keys.hide),
                        ))
                        .child(mark(Icon::Sparkles))
                        .on_click(move |_, _, app| {
                            if let Some(on) = &on {
                                on(idx, NoteAct::Show, app);
                            }
                        })
                        .into_any_element()
                }
                (None, Some(key)) => {
                    let on = cx.on_comment.clone();
                    slot.id(gpui::ElementId::Name(format!("comment-show-{key}").into()))
                        .cursor_pointer()
                        .tooltip(components::tooltip(
                            t,
                            "Show the hidden comment",
                            Some(&cx.note_keys.hide),
                        ))
                        .child(mark(Icon::MessageSquare))
                        .on_click(move |_, _, app| {
                            if let Some(on) = &on {
                                on(&key, NoteAct::Show, app);
                            }
                        })
                        .into_any_element()
                }
                (None, None) => slot
                    .when(arrow, |d| {
                        d.child(components::icon(Icon::ChevronRight, 12., t.colors.brand))
                    })
                    .into_any_element(),
            }
        })
        .child(
            div()
                .flex()
                .gap_2()
                .h(px(LINE_H))
                .items_center()
                .opacity(opacity)
                .when(gutter != Gutter::New, |d| d.child(num(line.old_no)))
                .when(gutter != Gutter::Old, |d| d.child(num(line.new_no))),
        )
        .child(
            div()
                .w(px(3.))
                .flex_none()
                .h(px(rows_h))
                .when_some(bar, |d, c| d.bg(rgb(c))),
        )
        .child(div().w(px(10.)).flex_none().child(marker))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(rows_h))
                .overflow_hidden()
                .when(wrap <= 1, |d| d.whitespace_nowrap())
                .text_color(rgb(t.diff.text))
                .opacity(opacity)
                .child(
                    div()
                        .relative()
                        .when(cx.hscroll > 0.5 && gutter == Gutter::Both, |d| {
                            d.left(px(-cx.hscroll))
                        })
                        .child(StyledText::new(text).with_highlights(highlights)),
                ),
        )
}

/// A key chip next to its icon; unfocused hunks show the icon only (C.3).
/// `focus` (0…1) fades the key chip in and out as focus moves (M4). A click
/// does what the key does (T-156).
fn action(
    t: &Theme,
    icon: Icon,
    color: u32,
    key: &str,
    focus: f32,
    tint: bool,
    click: (&'static str, usize, Option<RowAction>, Option<RowHandler>),
) -> gpui::Stateful<gpui::Div> {
    let (id, idx, act, on) = click;
    div()
        .id((id, idx))
        .flex()
        .items_center()
        .gap_1()
        .px(px(6.))
        .py(px(2.))
        .rounded(px(crate::settings::rr(8.)))
        .when(tint, |d| d.bg(rgba(components::with_alpha(color, 0x40))))
        .when(act.is_some() && on.is_some(), |d| {
            d.cursor_pointer()
                .hover(|d| d.bg(rgba(t.colors.glass_hover)))
        })
        .child(components::icon(icon, 13., color))
        .when(focus > 0.01, |d| {
            d.child(components::keycap(t, key.to_string()).opacity(focus))
        })
        .on_click(move |_, _, app| {
            if let (Some(on), Some(a)) = (&on, act) {
                on(a, app);
            }
        })
}

/// The inline comment composer under the cursor line (C.5, v1-05).
fn composer_row(t: &Theme, cx: &Ctx) -> gpui::Div {
    let button = |id: &'static str, kind, label: &str, key: Option<&str>| {
        components::button(t, id, kind, None, label, key)
    };
    div()
        .h(px(crate::rows::COMPOSER_H * cx.composer_open))
        .opacity(cx.composer_open)
        .overflow_hidden()
        .flex_none()
        .px(px(14.))
        .py(px(10.))
        .child(
            // A fixed-height card the row reveals and hides like a drawer:
            // nothing inside squashes while it opens or closes (T-116).
            div()
                .flex_none()
                .h(px(crate::rows::COMPOSER_H - 20.))
                .rounded(px(crate::settings::rr(12.)))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_subtle))
                .p(px(10.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(
                    cx.composer
                        .map(|c| gpui_component::input::Textarea::new(c).h(px(64.))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .justify_end()
                        .child(
                            button(
                                "comment-cancel",
                                components::ButtonKind::Ghost,
                                "Cancel",
                                Some("esc"),
                            )
                            .on_click(|_, w, cx| {
                                crate::chrome::send(w, Box::new(CancelComment), cx)
                            }),
                        )
                        // T-118: post this one comment at once (pull requests only).
                        .when(cx.s.pr.is_some(), |d| {
                            d.child(
                                button(
                                    "comment-now",
                                    components::ButtonKind::Secondary,
                                    "Comment now",
                                    Some("⌥⌘↵"),
                                )
                                .on_click(|_, w, cx| {
                                    crate::chrome::send(w, Box::new(CommentNow), cx)
                                }),
                            )
                        })
                        .child(
                            button(
                                "comment-add",
                                components::ButtonKind::Primary,
                                "Add to review",
                                Some("⌘↵"),
                            )
                            .on_click(|_, w, cx| crate::chrome::send(w, Box::new(AddToReview), cx)),
                        ),
                ),
        )
}

/// The agent's note under its line (C.4, v1-06): name, tag, "Only you see
/// this", the text as markdown (two lines, or all of it when expanded),
/// "Hide" and "Show more", and "Hide all" in the header.
fn note_row(t: &Theme, cx: &Ctx, idx: usize, tag: &str, text: &str, shape: NoteShape) -> gpui::Div {
    let NoteShape {
        lines,
        long,
        narrow,
    } = shape;
    let tag_color = match tag {
        "Risk" => t.colors.deletion,
        "Question" => t.colors.note_fg,
        _ => t.colors.success,
    };
    // No room: the buttons lose their key hints rather than leave the card.
    let hints = !cx.typing && !narrow;
    let action = |id: &'static str, label: &str, key: Option<&str>, icon: Option<Icon>, act| {
        let on = cx.on_note.clone();
        components::button(
            t,
            (id, idx),
            components::ButtonKind::Card,
            icon,
            label,
            key.filter(|_| hints),
        )
        .h(px(24.))
        .on_click(move |_, _, app| {
            if let Some(on) = &on {
                on(idx, act, app);
            }
        })
    };
    let expanded = lines > 2;
    div()
        .h(px(crate::rows::note_height(lines)))
        .flex_none()
        .px(px(14.))
        .py(px(8.))
        .child(
            div()
                .size_full()
                .rounded(px(crate::settings::rr(12.)))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_subtle))
                .px(px(14.))
                .py(px(10.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .h(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(components::agent_icon(t, cx.agent, 16.))
                        .child(
                            div()
                                .id(("note-by", idx))
                                .tooltip(components::tooltip(t, "Only you see this", None))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(cx.agent.to_string()),
                        )
                        .child(
                            div()
                                .px(px(7.))
                                .rounded(px(crate::settings::rr(6.)))
                                .bg(rgba(components::with_alpha(tag_color, 0x2e)))
                                .text_color(rgb(tag_color))
                                .text_size(components::fs(13.))
                                .child(tag.to_string()),
                        )
                        // "Hide all" lives in the key bar under the diff
                        // (⇧N), not on every note (user, 2026-12-06).
                        .child(div().flex_1()),
                )
                .child(
                    // Fixed heights, so the two text lines never yield to
                    // the actions row (FIX-008).
                    div()
                        .h(px(crate::rows::NOTE_LINE_H * f32::from(lines.max(2))))
                        .flex_none()
                        .overflow_hidden()
                        .text_size(components::fs(15.))
                        .line_height(px(crate::rows::NOTE_LINE_H))
                        .when(!expanded, |d| d.line_clamp(2).text_ellipsis())
                        .child(match cx.note_body {
                            Some(body) => body(text, expanded),
                            None => text.to_string().into_any_element(),
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(action(
                            "note-hide",
                            "Hide",
                            Some(&cx.note_keys.hide),
                            None,
                            NoteAct::Hide,
                        ))
                        .when(long, |d| {
                            d.child(action(
                                "note-expand",
                                if expanded { "Show less" } else { "Show more" },
                                Some(&cx.note_keys.expand),
                                Some(Icon::ChevronsUpDown),
                                NoteAct::Expand,
                            ))
                        }),
                ),
        )
}

/// A comment under its line, drawn like the agent's notes (user,
/// 2026-12-07): the author's picture and name (a bot marked as one), when,
/// the text as markdown (two lines, or all of it with its replies when
/// expanded), "Hide" and "Show more".
fn comment_row(
    t: &Theme,
    cx: &Ctx,
    card: &crate::rows::CommentCard,
    shape: NoteShape,
) -> gpui::Div {
    let NoteShape {
        lines,
        long,
        narrow,
    } = shape;
    let hints = !cx.typing && !narrow;
    let key = card.key.clone();
    let action = |id: &'static str, label: &str, hint: Option<&str>, icon: Option<Icon>, act| {
        let on = cx.on_comment.clone();
        let key = key.clone();
        components::button(
            t,
            gpui::ElementId::Name(format!("{id}-{key}").into()),
            components::ButtonKind::Card,
            icon,
            label,
            hint.filter(|_| hints),
        )
        .h(px(24.))
        .on_click(move |_, _, app| {
            if let Some(on) = &on {
                on(&key, act, app);
            }
        })
    };
    let expanded = lines > 2;
    let muted = |s: String| {
        div()
            .flex_none()
            .text_size(components::fs(13.))
            .text_color(rgb(t.colors.muted))
            .child(s)
    };
    let label = |text: &'static str, color: u32| {
        div()
            .flex_none()
            .px(px(7.))
            .rounded(px(crate::settings::rr(6.)))
            .bg(rgba(components::with_alpha(color, 0x2e)))
            .text_color(rgb(color))
            .text_size(components::fs(13.))
            .child(text)
    };
    div()
        .h(px(crate::rows::note_height(lines)))
        .flex_none()
        .px(px(14.))
        .py(px(8.))
        .child(
            div()
                .size_full()
                .rounded(px(crate::settings::rr(12.)))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_subtle))
                .px(px(14.))
                .py(px(10.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .h(px(24.))
                        .flex_none()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .children(cx.avatar.map(|avatar| avatar(&card.author, 18.)))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(card.author.clone()),
                        )
                        .when(card.bot, |d| d.child(label("bot", t.colors.note_fg)))
                        .when(card.pending, |d| {
                            d.child(label("Pending", t.colors.brand))
                                .child(muted("sent with your verdict".into()))
                        })
                        .when(!card.pending && !card.when.is_empty(), |d| {
                            d.child(muted(card.when.clone()))
                        })
                        .child(div().flex_1())
                        .when(card.replies > 0, |d| {
                            d.child(muted(match card.replies {
                                1 => "1 reply".to_string(),
                                n => format!("{n} replies"),
                            }))
                        }),
                )
                .child(
                    div()
                        .h(px(crate::rows::NOTE_LINE_H * f32::from(lines.max(2))))
                        .flex_none()
                        .overflow_hidden()
                        .text_size(components::fs(15.))
                        .line_height(px(crate::rows::NOTE_LINE_H))
                        .when(!expanded, |d| d.line_clamp(2).text_ellipsis())
                        .child(match cx.note_body {
                            Some(body) => body(&card.text, expanded),
                            None => card.text.clone().into_any_element(),
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(action(
                            "comment-hide",
                            "Hide",
                            Some(&cx.note_keys.hide),
                            None,
                            NoteAct::Hide,
                        ))
                        .when(long, |d| {
                            d.child(action(
                                "comment-expand",
                                if expanded { "Show less" } else { "Show more" },
                                Some(&cx.note_keys.expand),
                                Some(Icon::ChevronsUpDown),
                                NoteAct::Expand,
                            ))
                        }),
                ),
        )
}

/// The card header: badge, path, scope or hunk count, and the hunk's state
/// (v1-03, v1-07): a folded category row, the approved "Looks good" row,
/// or the comment/approve actions.
/// A file card's header row: status, path, scope and the card's actions.
pub fn header(t: &Theme, card: &CardModel, cx: &Ctx) -> gpui::Div {
    let (dir, file) = card
        .path
        .rsplit_once('/')
        .map(|(d, f)| (format!("{d}/"), f.to_string()))
        .unwrap_or((String::new(), card.path.clone()));
    let only = (card.hunks.len() == 1).then(|| &cx.hunks[card.hunks[0]]);
    // The card's focus, eased (M4): its key chips fade with it.
    let focused = card
        .hunks
        .iter()
        .map(|&i| cx.hunks[i].focus_mix)
        .fold(0., f32::max);
    // The change the card's buttons act on: its only one, else the one
    // under the cursor.
    let target = cx
        .cursor
        .map(|(h, _)| h)
        .filter(|h| card.hunks.contains(h))
        .or_else(|| card.hunks.first().copied())
        .unwrap_or(0);
    let approved = only.is_some_and(|s| s.approved);
    let collapsed = only.is_some_and(|s| s.collapsed);
    let category = only
        .filter(|s| s.collapsed && !s.approved)
        .and_then(|s| s.category);
    // T-124: a folded row (approved, low risk) has no code to carry the
    // cursor, so the row itself takes a mint outline and tint while focused.
    let row_focus = if collapsed { focused } else { 0. };
    div()
        .relative()
        .h(px(HEADER_H))
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        // A folded row opens when you click it (its key is space); the
        // buttons after it sit on top of this.
        .when_some(cx.on_row.clone().filter(|_| collapsed), |d, on| {
            d.child(
                div()
                    .id(("hdr-toggle", target))
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .cursor_pointer()
                    .on_click(move |_, _, app| on(RowAction::Toggle(target), app)),
            )
        })
        .when(row_focus > 0.01, |d| {
            // One curve with the frame around the row (minus its border), so
            // the outline and the tint do not show two different corners.
            d.rounded(px(crate::settings::rr(scale::RADIUS_2XL) - 1.))
                .bg(rgba(mix_rgba(
                    0,
                    components::with_alpha(t.colors.accent_border, 0x26),
                    row_focus,
                )))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(crate::settings::rr(scale::RADIUS_2XL) - 1.))
                        .border_1()
                        .border_color(rgba(mix_rgba(
                            0,
                            components::with_alpha(t.colors.accent_border, 0xff),
                            row_focus,
                        ))),
                )
        })
        .when(approved && collapsed, |d| {
            d.child(components::icon(Icon::CircleCheck, 16., t.colors.success))
        })
        // The file's status in the colour git readers expect: amber changed,
        // green added, red deleted, accent renamed (T-135).
        .child({
            let c = status_color(t, card.status);
            div()
                .px_1p5()
                .rounded(px(crate::settings::rr(4.)))
                .bg(rgba(components::with_alpha(c, 0x1f)))
                .text_color(rgb(c))
                .font_weight(FontWeight::SEMIBOLD)
                .text_xs()
                .child(badge(card.status))
        })
        // A deep path gives up its folders (cut in the middle) before the
        // file name, and never pushes the card's actions away (T-123).
        .child(
            div()
                .font_family(mono())
                .text_sm()
                .flex()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(rgb(t.colors.muted))
                        .child(crate::queue::middle(&dir, 44)),
                )
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(file),
                ),
        )
        // T-117: changed since your last review.
        .when(card.hunks.iter().any(|&i| cx.hunks[i].new_since), |d| {
            d.child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .px(px(7.))
                    .rounded(px(crate::settings::rr(6.)))
                    .border_1()
                    .border_color(rgba(components::with_alpha(t.colors.brand, 0x80)))
                    .text_xs()
                    .text_color(rgb(t.colors.brand))
                    .child("Changed since your review"),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_xs()
                .text_color(rgb(t.colors.muted))
                // A single change shows only the path: the scope text that
                // used to follow it read as the file's first line (T-156).
                .child(match only {
                    Some(_) => String::new(),
                    None => format!("{} changes", card.hunks.len()),
                }),
        )
        .when_some(category, |d, cat| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .text_xs()
                    .text_color(rgb(t.colors.muted))
                    // The category is a label of its own; the key hint is a
                    // separate group, so "space" does not read as part of it
                    // (T-132).
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(1.))
                            .rounded(px(crate::settings::pill()))
                            .border_1()
                            .border_color(rgba(components::with_alpha(t.colors.brand, 0x66)))
                            .text_color(rgb(t.colors.brand))
                            .child(category_label(cat)),
                    )
                    // Only on the row the cursor is on (it was shown on every
                    // folded row while another change had the focus).
                    .when(focused > 0.5, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(components::keycap(t, cx.row_keys.fold.clone()))
                                .child("expand"),
                        )
                    }),
            )
        })
        .when(approved, |d| {
            d.child(
                div()
                    .font_family(mono())
                    .text_size(crate::components::fs(12.))
                    .text_color(rgb(t.colors.muted))
                    .child("Reviewed"),
            )
            .child(action(
                t,
                Icon::Undo2,
                t.colors.muted,
                &cx.row_keys.undo,
                focused,
                false,
                (
                    "hdr-undo",
                    target,
                    Some(RowAction::Undo(target)),
                    cx.on_row.clone(),
                ),
            ))
        })
        .when(!approved, |d| {
            // A change folded with `space` (no category label to carry the
            // hint): the key that opens it again.
            d.when(collapsed && category.is_none() && focused > 0.5, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(rgb(t.colors.muted))
                        .child(components::keycap(t, cx.row_keys.fold.clone()))
                        .child("expand"),
                )
            })
            // Fold this change (the one under the cursor in a card of
            // several) to its header row (`space`, user 2026-12-07).
            .when(!collapsed, |d| {
                d.child(action(
                    t,
                    Icon::ChevronsUpDown,
                    t.colors.muted,
                    &cx.row_keys.fold,
                    focused,
                    false,
                    (
                        "hdr-fold",
                        target,
                        Some(RowAction::Toggle(target)),
                        cx.on_row.clone(),
                    ),
                ))
            })
            .when(!collapsed, |d| {
                d.child(action(
                    t,
                    Icon::MessageSquare,
                    t.colors.muted,
                    &cx.row_keys.comment,
                    focused,
                    false,
                    (
                        "hdr-comment",
                        target,
                        Some(RowAction::Comment(target)),
                        cx.on_row.clone(),
                    ),
                ))
            })
            .child(action(
                t,
                Icon::Check,
                t.colors.success,
                &cx.row_keys.approve,
                focused,
                true,
                (
                    "hdr-approve",
                    target,
                    Some(RowAction::Approve(target)),
                    cx.on_row.clone(),
                ),
            ))
        })
}

/// Render one file of the step inside the diff frame (T-120): a flat
/// section, not a rounded card. Its header row (when it has one) opens it
/// with a hairline; the frame's fixed header stands in for the first's.
/// `window` is the part of the card's rows (px below its header) to build;
/// the rest is kept as empty space of the same height (T-092).
/// The height `file_card` draws for `card`: its header plus the body, which a
/// folded or collapsing hunk shrinks (T-124).
pub fn card_height(card: &CardModel, hunks: &[HunkState]) -> f32 {
    let only = (card.hunks.len() == 1).then(|| &hunks[card.hunks[0]]);
    let body = match only {
        Some(s) if s.collapsed && s.body.is_none() => 0.,
        Some(HunkState { body: Some(f), .. }) => card.body_height() * f,
        _ => card.body_height(),
    };
    card.header_h() + body
}

pub fn file_card(t: &Theme, card: &CardModel, cx: &Ctx, window: Range<f32>) -> gpui::Div {
    let shell = div()
        .flex()
        .flex_col()
        .min_w_0()
        .flex_none()
        .when(card.header, |d| {
            d.child(
                header(t, card, cx)
                    .border_t_1()
                    .border_color(rgba(t.colors.hairline_strong)),
            )
        });
    let only = (card.hunks.len() == 1).then(|| &cx.hunks[card.hunks[0]]);
    let folded = only.is_some_and(|s| s.collapsed && s.body.is_none());
    if folded {
        return shell;
    }
    let cursor_hunk = cx.cursor.map(|(h, _)| h);
    let (shown, before, after) = rows::window(&card.rows, window.start, window.end);
    let body = div()
        .flex()
        .flex_col()
        .when(before > 0., |d| d.child(div().flex_none().h(px(before))))
        .children({
            card.rows[shown].iter().map(move |row| match row {
                Row::Gap { .. } => gap_row(t, row, cursor_hunk, cx.on_row.as_ref()),
                Row::Scope { row, .. } => scope_row(t, row).into_any_element(),
                Row::Line { .. } => line_row(t, cx, row).into_any_element(),
                Row::Split { .. } => split_row(t, cx, row).into_any_element(),
                Row::Composer { .. } => composer_row(t, cx).into_any_element(),
                Row::Comment {
                    card,
                    lines,
                    long,
                    narrow,
                    ..
                } => {
                    let shape = NoteShape {
                        lines: *lines,
                        long: *long,
                        narrow: *narrow,
                    };
                    comment_row(t, cx, card, shape).into_any_element()
                }
                Row::Note {
                    idx,
                    tag,
                    text,
                    lines,
                    long,
                    narrow,
                    ..
                } => {
                    let shape = NoteShape {
                        lines: *lines,
                        long: *long,
                        narrow: *narrow,
                    };
                    note_row(t, cx, *idx, tag, text, shape).into_any_element()
                }
            })
        })
        .when(after > 0., |d| d.child(div().flex_none().h(px(after))));
    match only.and_then(|s| s.body) {
        Some(f) => shell.child(
            div()
                .h(px(card.body_height() * f))
                .overflow_hidden()
                .opacity(f)
                .child(body),
        ),
        None => shell.child(body),
    }
}
