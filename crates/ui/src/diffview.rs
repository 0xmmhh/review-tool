//! Hunk card rendering: dual gutters, change bar, word-level spans, cursor.

use crate::assets::Icon;
use crate::components;
use crate::syntax::{self, Seg, Tok};
use diff::{FileStatus, Hunk, LineKind, diff_spans};
use gpui::{FontWeight, HighlightStyle, Rgba, StyledText, div, prelude::*, px, rgb, rgba};
use shell::theme::scale;
use shell::{SyntaxRole, Theme};
use std::ops::Range;

pub const MONO: &str = "Menlo";

/// Per-line word-level spans: Del/Add runs are paired positionally.
fn word_spans(h: &Hunk) -> Vec<Vec<Range<usize>>> {
    let mut out = vec![Vec::new(); h.lines.len()];
    let mut i = 0;
    while i < h.lines.len() {
        if h.lines[i].kind != LineKind::Del {
            i += 1;
            continue;
        }
        let ds = i;
        while i < h.lines.len() && h.lines[i].kind == LineKind::Del {
            i += 1;
        }
        let as_ = i;
        while i < h.lines.len() && h.lines[i].kind == LineKind::Add {
            i += 1;
        }
        for k in 0..(as_ - ds).min(i - as_) {
            let (o, n) = diff_spans(&h.lines[ds + k].text, &h.lines[as_ + k].text);
            out[ds + k] = o.iter().map(|s| s.start..s.end).collect();
            out[as_ + k] = n.iter().map(|s| s.start..s.end).collect();
        }
    }
    out
}

fn badge(s: FileStatus) -> &'static str {
    match s {
        FileStatus::Modified => "M",
        FileStatus::Added => "A",
        FileStatus::Deleted => "D",
        FileStatus::Renamed => "R",
    }
}

/// Fixed row heights, so the view can place the cursor line exactly
/// (cursor-follow scrolling and scroll anchoring).
pub const HEADER_H: f32 = 40.;
pub const GAP_H: f32 = 26.;
pub const LINE_H: f32 = 20.;

/// Everything a card needs besides the hunk itself.
pub struct Card<'a> {
    pub scope: &'a str,
    pub focused: bool,
    pub cursor: usize,
    pub approved: bool,
    /// Agent category ("Plumbing") when the hunk is collapsed by default.
    pub category: Option<&'a str>,
    /// Context lines revealed above the hunk (dimmed).
    pub above: Vec<diff::Line>,
    /// Lines still hidden above the hunk.
    pub hidden_above: u32,
    /// The enclosing function starts far above: show its signature as a
    /// scope row with "read 20" / "all N lines" (C.3a).
    pub scope_row: Option<diff::ScopeRow>,
    /// Context lines revealed below the hunk (dimmed) and how many remain.
    pub below: Vec<diff::Line>,
    pub hidden_below: u32,
    /// The hidden lines above/below sit between two hunks of the same file
    /// ("N lines collapsed") rather than at the file's edge ("the file above").
    pub gap_above: bool,
    pub gap_below: bool,
    /// Motion (MOTION.md): how far the focus border has faded in (0..=1).
    pub focus_mix: f32,
    /// M5: the first `n` lines of `above` / last `n` of `below` are new and
    /// fade in to their dimmed opacity with progress `p`.
    pub above_new: usize,
    pub below_new: usize,
    pub reveal_p: f32,
    /// M6: body height factor while collapsing into / expanding out of the
    /// "Looks good" row (1 = full card, 0 = header only). `None` = at rest.
    pub body: Option<f32>,
}

/// Blend two RGBA colors (`0xRRGGBBAA`) by `t`.
fn mix_rgba(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, s: u32| ((c >> s) & 0xff) as f32;
    let m = |s: u32| {
        (ch(a, s) + (ch(b, s) - ch(a, s)) * t)
            .round()
            .clamp(0., 255.) as u32
    };
    (m(24) << 24) | (m(16) << 16) | (m(8) << 8) | m(0)
}

/// A gap row as in the videos: `↑ the file above [` or `⇕ 172 lines collapsed ]`.
fn gap_row(t: &Theme, arrow: &str, text: String, key: &str) -> gpui::Div {
    div()
        .h(px(GAP_H))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .text_size(px(scale::text("md").0))
        .text_color(rgb(t.diff.faint))
        .child(arrow.to_string())
        .child(text)
        .child(components::keycap(t, key.to_string()))
}

fn tok_color(t: &Theme, k: Tok) -> Rgba {
    let role = match k {
        Tok::Keyword => SyntaxRole::Keyword,
        Tok::String => SyntaxRole::String,
        Tok::Number => SyntaxRole::Number,
        Tok::Comment => SyntaxRole::Comment,
        Tok::Type => SyntaxRole::TypeName,
    };
    rgb(t.syntax(role))
}

/// Render one hunk card (file-card header + gap separator + lines).
pub fn hunk_card(t: &Theme, h: &Hunk, c: &Card) -> gpui::Div {
    let (focused, approved) = (c.focused, c.approved);
    let (dir, file) = h
        .path
        .rsplit_once('/')
        .map(|(d, f)| (format!("{d}/"), f.to_string()))
        .unwrap_or((String::new(), h.path.clone()));
    let header = div()
        .h(px(HEADER_H))
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .when(c.category.is_some(), |d| {
            d.child(div().text_color(rgb(t.colors.muted)).child("⌄"))
        })
        .child(
            div()
                .px_1p5()
                .rounded(px(4.))
                .bg(rgba(t.colors.glass_hover))
                .text_xs()
                .child(badge(h.status)),
        )
        .child(
            div().font_family(MONO).text_sm().child(
                div()
                    .flex()
                    .child(div().text_color(rgb(t.colors.muted)).child(dir))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(file)),
            ),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(rgb(t.colors.muted))
                .child(c.scope.to_string()),
        )
        .when_some(c.category, |d, cat| {
            d.child(
                div()
                    .flex()
                    .gap_2()
                    .text_xs()
                    .text_color(rgb(t.colors.muted))
                    .child(cat.to_string())
                    .child("space unfold"),
            )
        })
        .when(approved, |d| {
            d.child(
                div()
                    .text_color(rgb(t.colors.success))
                    .child("✓ Looks good"),
            )
        })
        .when(!approved && focused && c.category.is_none(), |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(8.))
                    .bg(rgba(components::with_alpha(t.colors.success, 0x40)))
                    .child(components::icon(Icon::Check, 13., t.colors.success))
                    .child(components::keycap(t, "L")),
            )
        });

    let card = div()
        .flex()
        .flex_col()
        .min_w_0()
        .flex_none()
        .rounded(px(scale::RADIUS_2XL))
        .overflow_hidden()
        .bg(rgba(t.colors.card))
        .border_1()
        .border_color(rgba(mix_rgba(
            t.colors.hairline_strong,
            components::with_alpha(t.colors.accent_border, 0xff),
            c.focus_mix,
        )))
        .child(header);
    if c.category.is_some() || (approved && c.body.is_none()) {
        return card;
    }
    let full_card = card;
    let mut card = div().flex().flex_col();

    // Gap separator: instant, dim, with the keys that reveal more.
    if let Some(row) = &c.scope_row {
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pr_3()
                .h(px(GAP_H))
                .bg(rgb(t.diff.hunk_bg))
                .text_color(rgb(t.diff.faint))
                .child(div().w(px(36.)).text_right().text_sm().child(".."))
                .child(div().w(px(36.)).text_right().text_sm().child(".."))
                .child(div().w(px(3.)))
                .child(components::icon(
                    Icon::ChevronsUpDown,
                    scale::ICON_SM,
                    t.diff.faint,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(MONO)
                        .text_sm()
                        .text_color(rgb(t.diff.text))
                        .child(row.signature.clone()),
                )
                .child(components::hint(t, "[", &format!("read {}", row.read20())))
                .child(components::hint(
                    t,
                    "{",
                    &format!("all {} lines", row.all()),
                )),
        );
    } else if c.hidden_above > 0 {
        card = card.child(if c.gap_above {
            gap_row(t, "⇕", format!("{} lines collapsed", c.hidden_above), "[")
        } else {
            gap_row(t, "↑", "the file above".to_string(), "[")
        });
    }

    let texts: Vec<&str> = c
        .above
        .iter()
        .map(|l| l.text.as_str())
        .chain(h.lines.iter().map(|l| l.text.as_str()))
        .chain(c.below.iter().map(|l| l.text.as_str()))
        .collect();
    let syn = syntax::highlight_lines(&texts);
    let words = word_spans(h);
    let (del_bg, add_bg): (Rgba, Rgba) = (rgb(t.diff.del_bg), rgb(t.diff.add_bg));
    let n_above = c.above.len();
    for (i, l) in c
        .above
        .iter()
        .chain(h.lines.iter())
        .chain(c.below.iter())
        .enumerate()
    {
        // Index into h.lines; None for revealed context above/below.
        let hi = i.checked_sub(n_above).filter(|&k| k < h.lines.len());
        let (line_bg, word_bg, bar) = match l.kind {
            LineKind::Del => (Some(del_bg), rgb(t.diff.del_word_bg), Some(t.diff.del_rail)),
            LineKind::Add => (Some(add_bg), rgb(t.diff.add_word_bg), Some(t.diff.add_rail)),
            LineKind::Context => (None, rgba(0), None),
        };
        let marker = match l.kind {
            LineKind::Del => "−",
            LineKind::Add => "+",
            LineKind::Context => " ",
        };
        let w: &[Range<usize>] = hi.map(|k| words[k].as_slice()).unwrap_or(&[]);
        let hl = syntax::merge(l.text.len(), &syn[i], w)
            .into_iter()
            .map(|(r, Seg { tok, changed })| {
                (
                    r,
                    HighlightStyle {
                        color: tok.map(|k| tok_color(t, k).into()),
                        background_color: changed.then(|| word_bg.into()),
                        ..Default::default()
                    },
                )
            })
            .collect::<Vec<_>>();
        let num = |n: Option<u32>| {
            div()
                .w(px(36.))
                .text_right()
                .text_color(rgb(t.diff.faint))
                .child(n.map(|n| n.to_string()).unwrap_or_default())
        };
        card = card.child(
            div()
                .h(px(LINE_H))
                .flex_none()
                .items_center()
                .flex()
                .font_family(MONO)
                .text_sm()
                .gap_2()
                .pr_3()
                .when_some(line_bg, |d, c| d.bg(c))
                .when(focused && hi == Some(c.cursor), |d| {
                    d.bg(rgba(components::with_alpha(t.colors.accent_border, 0x40)))
                })
                .child(num(l.old_no))
                .child(num(l.new_no))
                .child(div().w(px(3.)).h_full().when_some(bar, |d, c| d.bg(rgb(c))))
                .child(div().w(px(10.)).child(marker))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_color(rgb(t.diff.text))
                        .child(StyledText::new(l.text.clone()).with_highlights(hl)),
                )
                .when(l.dim, |d| {
                    let fresh = i < c.above_new
                        || (hi.is_none()
                            && i >= n_above + h.lines.len() + c.below.len() - c.below_new);
                    d.opacity(if fresh { 0.55 * c.reveal_p } else { 0.55 })
                }),
        );
    }
    if c.hidden_below > 0 {
        card = card.child(if c.gap_below {
            gap_row(t, "⇕", format!("{} lines collapsed", c.hidden_below), "]")
        } else {
            gap_row(t, "↓", "the file below".to_string(), "]")
        });
    }
    let body_h = (c.above.len() + h.lines.len() + c.below.len()) as f32 * LINE_H
        + if c.scope_row.is_some() || c.hidden_above > 0 {
            GAP_H
        } else {
            0.
        }
        + if c.hidden_below > 0 { GAP_H } else { 0. };
    match c.body {
        Some(f) => full_card.child(
            div()
                .h(px(body_h * f))
                .overflow_hidden()
                .opacity(f)
                .child(card),
        ),
        None => full_card.child(card),
    }
}
