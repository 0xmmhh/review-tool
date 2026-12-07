//! The step's diff as file cards made of fixed-height rows (T-031, PROMPT
//! C.3a, v2-02). Pure: `view/` gathers the per-hunk state into
//! [`Section`]s, [`build`] lays the cards out, `diffview.rs` draws them and
//! [`cursor_offset`] tells cursor-follow where the cursor line sits.

use diff::{FileStatus, Hunk, Line, LineKind, ScopeRow};
use shell::SyntaxRole;
use std::ops::Range;

/// Fixed row heights, so the cursor line can be placed exactly.
pub const HEADER_H: f32 = 40.;
pub const GAP_H: f32 = 26.;
pub const LINE_H: f32 = 20.;
/// The inline comment composer under a line (C.5, v1-05).
pub const COMPOSER_H: f32 = 150.;
/// An agent note card under its line (C.4, v1-06).
pub const NOTE_H: f32 = 140.;
/// Width of a character of a note's 15 px text, px, ×100. Measured from the
/// real font by the view (`set_body_em`); until then the monospace guess.
static BODY_EM_X100: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(850);

/// Tell the note layout how wide the average character of the body text is.
pub fn set_body_em(px: f32) {
    if px > 3. {
        BODY_EM_X100.store(
            (px * 100.).round() as u32,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

fn body_em() -> f32 {
    BODY_EM_X100.load(std::sync::atomic::Ordering::Relaxed) as f32 / 100.
}

/// Slack on the measured width so a card is never short: words wrap before
/// the last column, and bold and code runs are wider.
const BODY_SLACK: f32 = 1.04;

/// One text line of a note card.
pub const NOTE_LINE_H: f32 = 21.;

/// A comment card: its header row (name, when, Hide, Show more) and the
/// `lines` lines of text it shows, nothing else (user, 2026-12-07: the note
/// layout left empty space between the text and its buttons).
pub fn comment_height(lines: u8) -> f32 {
    // Outer 12 + inner 16 padding, the 24 px header, a 4 px gap, borders.
    12. + 16. + 24. + 4. + 2. + NOTE_LINE_H * f32::from(lines.max(1))
}

/// A note card showing `lines` lines of its text (`NOTE_H` holds two).
pub fn note_height(lines: u8) -> f32 {
    NOTE_H + NOTE_LINE_H * (f32::from(lines.max(2)) - 2.)
}

/// About how many `NOTE_LINE_H` lines the markdown `text` fills in a note
/// card of a diff column `width` px wide, drawn in full (proportional 15 px
/// text, ~0.5 em a character; rounded up so the card is never short). The
/// block heights follow `AppView::render_markdown_with`.
pub fn note_md_lines(text: &str, width: f32) -> usize {
    md_lines(text, width, body_em() * BODY_SLACK)
}

/// Whether `text` fills more than the two lines a folded note shows. Judged
/// on the measured width without slack, so "Show more" is not offered for a
/// note that already fits.
pub fn note_overflows(text: &str, width: f32) -> bool {
    md_lines(text, width, body_em()) > 2
}

fn md_lines(text: &str, width: f32, body_em: f32) -> usize {
    use crate::markdown::{Block, parse, plain};
    // The renderer's measure is at most 720 px.
    let room = (width - 70.).clamp(100., 720.);
    let wrap = |s: &str, room: f32, em: f32| -> f32 {
        let cols = (room / em).floor().max(10.) as usize;
        s.lines()
            .map(|l| l.chars().count().div_ceil(cols).max(1))
            .sum::<usize>()
            .max(1) as f32
    };
    let mut height = 0.;
    let mut groups = 0;
    let mut in_list = false;
    for b in parse(text) {
        let item = matches!(b, Block::Item { .. });
        if item && in_list {
            height += 4.;
        } else {
            height += if groups > 0 { 12. } else { 0. };
            groups += 1;
        }
        in_list = item;
        height += match &b {
            Block::Paragraph(r) => wrap(&plain(r), room, body_em) * NOTE_LINE_H,
            Block::Quote(r) => wrap(&plain(r), room - 16., body_em) * NOTE_LINE_H,
            Block::Item { depth, runs, .. } => {
                let indent = 6. + *depth as f32 * 22. + 24.;
                wrap(&plain(runs), room - indent, body_em) * NOTE_LINE_H
            }
            // 21/18/16 px headings on 27/23/21 px lines, with space above
            // and, for the first two levels, a rule below.
            Block::Heading { level, runs } => match level {
                1 => wrap(&plain(runs), room, 12.) * 27. + 19.,
                2 => wrap(&plain(runs), room, 10.) * 23. + 19.,
                _ => wrap(&plain(runs), room, 9.5) * 21. + 6.,
            },
            Block::Code(code) => wrap(code.trim_end(), room - 30., 8.5) * 20. + 22.,
            Block::Rule => 9.,
            Block::Table { rows, .. } => (rows.len() + 1) as f32 * 36. + 2.,
        };
    }
    ((height / NOTE_LINE_H).ceil() as usize).max(1)
}

/// One hunk of the step with everything the layout needs.
pub struct Section<'a> {
    /// The hunk's index within the step.
    pub step_i: usize,
    pub hunk: &'a Hunk,
    /// Lines of the head version of the file (1-based numbers index `n - 1`).
    pub file: &'a [String],
    /// Context lines revealed above / below.
    pub above: u32,
    pub below: u32,
    /// How many lines could be revealed above / below at most.
    pub max_above: u32,
    pub max_below: u32,
    /// Another hunk of this file lies above / below (outside this card or
    /// not): the hidden lines are "collapsed" rather than "the file above".
    pub prev_in_file: bool,
    pub next_in_file: bool,
    /// Far function start: a signature row instead of the top gap row.
    pub scope_row: Option<ScopeRow>,
    /// Approved, folded or animating: its own card, never grouped.
    pub solo: bool,
}

/// Where a gap row sits in its card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapPlace {
    /// Above the card's first hunk.
    Top,
    /// Between two hunks of the card.
    Between,
    /// Below the card's last hunk.
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// `↑ [ read file above`, `⇕ ] 172 lines collapsed`, `↓ ] read file below`.
    Gap {
        place: GapPlace,
        hidden: u32,
        /// The hidden lines border other code of the same file.
        collapsed: bool,
        /// Step indices of the hunks above / below the gap in this card.
        above: Option<usize>,
        below: Option<usize>,
    },
    /// The enclosing function's signature, far above the hunk.
    Scope { hunk: usize, row: ScopeRow },
    Line {
        hunk: usize,
        line: Line,
        /// Index into `hunk.lines`; `None` for revealed context.
        body: Option<usize>,
        /// Revealed context, and where: a reveal fades in only its new lines.
        reveal: Option<Reveal>,
        /// Text rows the line wraps to when long lines wrap (T-124; 1 = one).
        wrap: u8,
    },
    /// Split view (T-106): the old side on the left, the new on the right.
    /// Context shows on both sides; a deleted line pairs with the added one
    /// at the same place in its run. `body` indexes `hunk.lines` (`None` for
    /// revealed context).
    Split {
        hunk: usize,
        left: Option<(Line, Option<usize>)>,
        right: Option<(Line, Option<usize>)>,
        reveal: Option<Reveal>,
        /// Text rows the longer side wraps to (T-117; 1 = one line).
        wrap: u8,
    },
    /// The open comment composer, under hunk line `body`.
    Composer { hunk: usize, body: usize },
    /// The agent's note `idx` (into `Session::notes`), under its line.
    Note {
        hunk: usize,
        body: usize,
        idx: usize,
        tag: String,
        text: String,
        /// Text lines shown: 2 folded, more when expanded.
        lines: u8,
        /// The text needs more than two lines, so it can be expanded.
        long: bool,
        /// Too narrow for the buttons' key hints.
        narrow: bool,
    },
    /// A comment under its line: yours held for the review, or one posted
    /// on GitHub (yours, a reviewer's, a bot's), drawn like a note.
    Comment {
        hunk: usize,
        body: usize,
        card: CommentCard,
        /// Text lines shown: 2 folded, more when expanded.
        lines: u8,
        /// The text needs more than two lines, so it can be expanded.
        long: bool,
        /// Too narrow for the buttons' key hints.
        narrow: bool,
        /// Shown whole ("Show more" pressed).
        expanded: bool,
    },
}

/// What a comment card shows.
#[derive(Debug, Clone, PartialEq)]
pub struct CommentCard {
    /// Stable id for hiding / expanding: `draft<id>` or `gh<id>`.
    pub key: String,
    pub author: String,
    /// Written by a bot account.
    pub bot: bool,
    /// Written by you.
    pub mine: bool,
    /// Held for the review (sent with your verdict), not on GitHub yet.
    pub pending: bool,
    /// "3h ago", or empty.
    pub when: String,
    /// The comment, then its replies, as markdown.
    pub text: String,
    pub replies: usize,
}

/// A revealed context line above or below its hunk, ranked from the outer
/// edge (0 = farthest from the hunk = the most recently revealed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal {
    Above(usize),
    Below(usize),
}

impl Row {
    /// The hunk lines this row shows: (step-local hunk, index into
    /// `hunk.lines`); a split row can show two.
    pub fn bodies(&self) -> Vec<(usize, usize)> {
        match self {
            Row::Line {
                hunk,
                body: Some(k),
                ..
            } => vec![(*hunk, *k)],
            Row::Split {
                hunk, left, right, ..
            } => {
                let mut v: Vec<(usize, usize)> = [left, right]
                    .into_iter()
                    .filter_map(|side| side.as_ref().and_then(|(_, b)| *b))
                    .map(|k| (*hunk, k))
                    .collect();
                v.dedup();
                v
            }
            _ => Vec::new(),
        }
    }

    pub fn height(&self) -> f32 {
        match self {
            Row::Gap { .. } | Row::Scope { .. } => GAP_H,
            Row::Line { wrap, .. } => LINE_H * f32::from((*wrap).max(1)),
            Row::Split { wrap, .. } => LINE_H * f32::from((*wrap).max(1)),
            Row::Composer { .. } => COMPOSER_H,
            Row::Note { lines, .. } => note_height(*lines),
            Row::Comment { lines, .. } => comment_height(*lines),
        }
    }
}

/// One file card: a header plus rows.
#[derive(Debug, Clone, PartialEq)]
pub struct CardModel {
    pub path: String,
    pub status: FileStatus,
    /// Step indices of the hunks in this card, in order.
    pub hunks: Vec<usize>,
    pub rows: Vec<Row>,
    /// Whether the card draws its own header row. The step's first card
    /// doesn't: the diff frame's fixed header shows it (T-120).
    pub header: bool,
}

impl CardModel {
    /// Height of the rows under the header.
    pub fn body_height(&self) -> f32 {
        self.rows.iter().map(Row::height).sum()
    }

    /// Height of the card's own header row (0 without one).
    pub fn header_h(&self) -> f32 {
        if self.header { HEADER_H } else { 0. }
    }
}

fn context(file: &[String], n: u32, shift: i64) -> Line {
    Line {
        kind: LineKind::Context,
        old_no: u32::try_from(i64::from(n) + shift).ok(),
        new_no: Some(n),
        text: file
            .get((n as usize).wrapping_sub(1))
            .cloned()
            .unwrap_or_default(),
        dim: true,
    }
}

/// Lay out the step: consecutive hunks of one file (in step order, going
/// down the file) share a card; solo hunks get their own.
pub fn build(sections: &[Section]) -> Vec<CardModel> {
    let mut cards: Vec<CardModel> = Vec::new();
    // Revealed-below count of the previous hunk in the open card.
    let mut prev_below = 0u32;
    for (i, s) in sections.iter().enumerate() {
        let h = s.hunk;
        // Lines above are unchanged, so both sides share the offset.
        let shift = i64::from(h.old.start) - i64::from(h.new.start);
        let joins = i > 0 && {
            let p = &sections[i - 1];
            !s.solo && !p.solo && p.hunk.path == h.path && p.hunk.new.end <= h.new.start
        };
        let mut above = s.above.min(s.max_above);
        if joins {
            let p = &sections[i - 1];
            let gap = h.new.start - p.hunk.new.end;
            above = above.min(gap.saturating_sub(prev_below));
            let card = cards.last_mut().expect("a joined hunk follows a card");
            let hidden = gap.saturating_sub(prev_below + above);
            if hidden > 0 {
                card.rows.push(Row::Gap {
                    place: GapPlace::Between,
                    hidden,
                    collapsed: true,
                    above: Some(p.step_i),
                    below: Some(s.step_i),
                });
            }
            card.hunks.push(s.step_i);
        } else {
            cards.push(CardModel {
                path: h.path.clone(),
                status: h.status,
                hunks: vec![s.step_i],
                rows: Vec::new(),
                header: true,
            });
        }
        let rows = &mut cards.last_mut().expect("pushed above").rows;
        let first_line = h.new.start - above;
        match &s.scope_row {
            Some(row) if first_line > row.func_start => rows.push(Row::Scope {
                hunk: s.step_i,
                row: row.clone(),
            }),
            _ if !joins && s.max_above > above => rows.push(Row::Gap {
                place: GapPlace::Top,
                hidden: s.max_above - above,
                collapsed: s.prev_in_file,
                above: None,
                below: Some(s.step_i),
            }),
            _ => {}
        }
        rows.extend((first_line..h.new.start).map(|n| Row::Line {
            hunk: s.step_i,
            line: context(s.file, n, shift),
            body: None,
            reveal: Some(Reveal::Above((n - first_line) as usize)),
            wrap: 1,
        }));
        rows.extend(h.lines.iter().enumerate().map(|(k, l)| Row::Line {
            hunk: s.step_i,
            line: l.clone(),
            body: Some(k),
            reveal: None,
            wrap: 1,
        }));
        // Below: into the gap only as far as the next hunk of this card.
        let joins_next = sections.get(i + 1).is_some_and(|n| {
            !s.solo && !n.solo && n.hunk.path == h.path && h.new.end <= n.hunk.new.start
        });
        let below = s.below.min(s.max_below);
        rows.extend((h.new.end..h.new.end + below).map(|n| Row::Line {
            hunk: s.step_i,
            line: context(s.file, n, shift),
            body: None,
            reveal: Some(Reveal::Below((h.new.end + below - 1 - n) as usize)),
            wrap: 1,
        }));
        if !joins_next && s.max_below > below {
            rows.push(Row::Gap {
                place: GapPlace::Bottom,
                hidden: s.max_below - below,
                collapsed: s.next_in_file,
                above: Some(s.step_i),
                below: None,
            });
        }
        prev_below = below;
    }
    cards
}

/// Put `row` right under the line `body` of the step's hunk `hunk` (after
/// any rows already hanging there). No-op when that line is not drawn.
pub fn insert_under(cards: &mut [CardModel], hunk: usize, body: usize, row: Row) {
    for card in cards.iter_mut().filter(|c| c.hunks.contains(&hunk)) {
        let Some(mut at) = card.rows.iter().position(
            |r| matches!(r, Row::Line { hunk: h, body: Some(k), .. } if *h == hunk && *k == body),
        ) else {
            continue;
        };
        at += 1;
        while matches!(
            card.rows.get(at),
            Some(Row::Comment { .. } | Row::Composer { .. } | Row::Note { .. })
        ) {
            at += 1;
        }
        card.rows.insert(at, row);
        return;
    }
}

/// Turn each card's line rows into split rows (T-106): context on both
/// sides, and within each change run the n-th deleted line beside the n-th
/// added one (the longer side gets blank partners). Other rows stay.
/// Most text rows one split line wraps to; longer lines are cut.
pub const MAX_WRAP: u8 = 8;

/// Text rows `text` needs at `cols` characters per row (0 = no wrapping).
pub fn wrap_rows(text: &str, cols: usize) -> u8 {
    if cols == 0 {
        return 1;
    }
    // GPUI wraps at spaces and breaks only words longer than a row, so a
    // plain `len / cols` comes out short; play the same greedy wrap (with a
    // column to spare for rounding).
    let cols = cols.saturating_sub(1).max(1);
    let width = |w: &str| -> usize { w.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum() };
    let (mut rows, mut col) = (1usize, 0usize);
    for word in text.split_inclusive(' ') {
        let (full, ink) = (width(word), width(word.trim_end_matches(' ')));
        if col > 0 && col + ink > cols {
            rows += 1;
            col = 0;
        }
        if col == 0 && ink > cols {
            rows += (ink - 1) / cols;
            col = ink % cols;
        } else {
            col += full;
        }
    }
    u8::try_from(rows).unwrap_or(MAX_WRAP).clamp(1, MAX_WRAP)
}

/// Long lines wrap in the unified view (T-124): each line row gets the
/// text rows it needs at `cols` characters per row (0 = never wraps).
pub fn wrap_lines(cards: &mut [CardModel], cols: usize) {
    for row in cards.iter_mut().flat_map(|c| c.rows.iter_mut()) {
        if let Row::Line { line, wrap, .. } = row {
            *wrap = wrap_rows(&line.text, cols);
        }
    }
}

/// Lay `cards` out side by side: old lines on the left, new on the right,
/// a run of deletions paired with the additions after it. Lines longer
/// than `cols` characters wrap (0 = never).
pub fn split(cards: &mut [CardModel], cols: usize) {
    let wrap_of = |l: &Option<(Line, Option<usize>)>, r: &Option<(Line, Option<usize>)>| {
        [l, r]
            .into_iter()
            .flatten()
            .map(|(line, _)| wrap_rows(&line.text, cols))
            .max()
            .unwrap_or(1)
    };
    for card in cards {
        let mut out = Vec::with_capacity(card.rows.len());
        let mut dels: Vec<(usize, Line, Option<usize>)> = Vec::new();
        let mut adds: Vec<(usize, Line, Option<usize>)> = Vec::new();
        let flush = |out: &mut Vec<Row>, dels: &mut Vec<_>, adds: &mut Vec<_>| {
            let n = dels.len().max(adds.len());
            let mut d = std::mem::take(dels).into_iter();
            let mut a = std::mem::take(adds).into_iter();
            for _ in 0..n {
                let (l, r): (Option<(usize, Line, Option<usize>)>, _) = (d.next(), a.next());
                let hunk = l.as_ref().or(r.as_ref()).map_or(0, |x| x.0);
                let (left, right) = (
                    l.map(|(_, line, b)| (line, b)),
                    r.map(|(_, line, b)| (line, b)),
                );
                let wrap = wrap_of(&left, &right);
                out.push(Row::Split {
                    hunk,
                    left,
                    right,
                    reveal: None,
                    wrap,
                });
            }
        };
        for row in std::mem::take(&mut card.rows) {
            match row {
                Row::Line {
                    hunk,
                    line,
                    body,
                    reveal,
                    ..
                } => match line.kind {
                    // A deletion after additions starts a new run.
                    LineKind::Del => {
                        if !adds.is_empty() {
                            flush(&mut out, &mut dels, &mut adds);
                        }
                        dels.push((hunk, line, body));
                    }
                    LineKind::Add => adds.push((hunk, line, body)),
                    LineKind::Context => {
                        flush(&mut out, &mut dels, &mut adds);
                        let wrap = wrap_rows(&line.text, cols);
                        out.push(Row::Split {
                            hunk,
                            left: Some((line.clone(), body)),
                            right: Some((line, body)),
                            reveal,
                            wrap,
                        });
                    }
                },
                other => {
                    flush(&mut out, &mut dels, &mut adds);
                    out.push(other);
                }
            }
        }
        flush(&mut out, &mut dels, &mut adds);
        card.rows = out;
    }
}

/// The cursor's stops in step hunk `hunk` of a split layout, top to
/// bottom: one per row, the new side when it has a line (T-117: walking
/// the hunk's own line order jumped left and right, and up again).
pub fn split_order(cards: &[CardModel], hunk: usize) -> Vec<usize> {
    let mut v: Vec<usize> = Vec::new();
    for row in cards.iter().flat_map(|c| &c.rows) {
        if let Row::Split {
            hunk: h,
            left,
            right,
            ..
        } = row
            && *h == hunk
        {
            let pick = right
                .as_ref()
                .and_then(|(_, b)| *b)
                .or_else(|| left.as_ref().and_then(|(_, b)| *b));
            if let Some(b) = pick
                && !v.contains(&b)
            {
                v.push(b);
            }
        }
    }
    v
}

/// The split row holding line `body` of step hunk `hunk`: its stop in
/// [`split_order`] and the line on the other side, if any.
pub fn split_place(
    cards: &[CardModel],
    hunk: usize,
    body: usize,
) -> Option<(usize, Option<usize>)> {
    let order = split_order(cards, hunk);
    for row in cards.iter().flat_map(|c| &c.rows) {
        if let Row::Split {
            hunk: h,
            left,
            right,
            ..
        } = row
            && *h == hunk
        {
            let (l, r) = (
                left.as_ref().and_then(|(_, b)| *b),
                right.as_ref().and_then(|(_, b)| *b),
            );
            if l == Some(body) || r == Some(body) {
                let stop = r.or(l)?;
                let other = if l == Some(body) { r } else { l }.filter(|o| *o != body);
                return Some((order.iter().position(|&b| b == stop)?, other));
            }
        }
    }
    None
}

/// A place the cursor can stand in a hunk: one of its own lines, or a
/// revealed context line above or below it (T-168).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Body(usize),
    Rev(Reveal),
}

/// The cursor's stops in step hunk `hunk`, top to bottom, as laid out:
/// revealed lines above, the hunk's lines (one per row in split view, the
/// new side when it has a line), revealed lines below.
pub fn hunk_stops(cards: &[CardModel], hunk: usize) -> Vec<Stop> {
    let mut v: Vec<Stop> = Vec::new();
    for row in cards.iter().flat_map(|c| &c.rows) {
        let stop = match row {
            Row::Line {
                hunk: h,
                body,
                reveal,
                ..
            } if *h == hunk => body.map(Stop::Body).or(reveal.map(Stop::Rev)),
            Row::Split {
                hunk: h,
                left,
                right,
                reveal,
                ..
            } if *h == hunk => right
                .as_ref()
                .and_then(|(_, b)| *b)
                .or_else(|| left.as_ref().and_then(|(_, b)| *b))
                .map(Stop::Body)
                .or(reveal.map(Stop::Rev)),
            _ => None,
        };
        if let Some(s) = stop
            && !v.contains(&s)
        {
            v.push(s);
        }
    }
    v
}

/// [`cursor_offset`] for any stop, revealed context lines included.
pub fn cursor_offset_at(cards: &[CardModel], hunk: usize, stop: Stop) -> Option<(usize, f32)> {
    let Stop::Rev(r) = stop else {
        let Stop::Body(line) = stop else {
            return None;
        };
        return cursor_offset(cards, hunk, line);
    };
    let c = cards.iter().position(|c| c.hunks.contains(&hunk))?;
    let mut y = cards[c].header_h();
    for row in &cards[c].rows {
        let here = match row {
            Row::Line {
                hunk: h,
                body: None,
                reveal,
                ..
            }
            | Row::Split {
                hunk: h, reveal, ..
            } => *h == hunk && *reveal == Some(r),
            _ => false,
        };
        if here {
            return Some((c, y));
        }
        y += row.height();
    }
    Some((c, 0.))
}

/// Card index and y offset (from the card's top, header included) of the
/// cursor on line `line` of the step's hunk `hunk`. A hunk without that line
/// (collapsed) reports its card's top.
pub fn cursor_offset(cards: &[CardModel], hunk: usize, line: usize) -> Option<(usize, f32)> {
    let c = cards.iter().position(|c| c.hunks.contains(&hunk))?;
    let mut y = cards[c].header_h();
    for row in &cards[c].rows {
        if row.bodies().contains(&(hunk, line)) {
            return Some((c, y));
        }
        y += row.height();
    }
    Some((c, 0.))
}

/// The rows that overlap `top..bottom` (px from the first row) and the
/// heights of the rows before and after them, which are drawn as spacers:
/// only what is near the viewport is built (T-092).
pub fn window(rows: &[Row], top: f32, bottom: f32) -> (Range<usize>, f32, f32) {
    let (mut y, mut before, mut after) = (0., 0., 0.);
    let mut skipped = 0;
    let mut end = 0;
    for row in rows {
        let h = row.height();
        if y + h <= top {
            before += h;
            skipped += 1;
            end = skipped;
        } else if y >= bottom {
            after += h;
        } else {
            end += 1;
        }
        y += h;
    }
    (skipped..end, before, after)
}

/// Hunk lines (step-local hunk, index into `hunk.lines`) that lie fully
/// inside `top..bottom` (content px), given each card's top (`None` = not
/// laid out). Only a card's own rows count: collapsed cards pass `false` in
/// `open` and contribute nothing (their rows are not drawn).
pub fn visible_lines(
    cards: &[CardModel],
    tops: &[Option<f32>],
    open: &[bool],
    top: f32,
    bottom: f32,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (c, card) in cards.iter().enumerate() {
        let (Some(Some(card_top)), Some(true)) = (tops.get(c), open.get(c)) else {
            continue;
        };
        let mut y = card_top + card.header_h();
        for row in &card.rows {
            let h = row.height();
            if y >= top && y + h <= bottom {
                out.extend(row.bodies());
            }
            y += h;
        }
    }
    out
}

/// One styled run of a line: syntax role, whether it is a changed token,
/// and whether the block cursor sits on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub range: Range<usize>,
    pub role: Option<SyntaxRole>,
    pub changed: bool,
    pub cursor: bool,
}

/// Split `text` into runs at every syntax, changed-token and cursor
/// boundary. Ranges outside the text or inside a UTF-8 character are dropped.
pub fn runs(
    text: &str,
    syntax: &[(Range<usize>, SyntaxRole)],
    changed: &[Range<usize>],
    block: Option<Range<usize>>,
) -> Vec<Run> {
    let ok = |r: &Range<usize>| {
        r.start < r.end
            && r.end <= text.len()
            && text.is_char_boundary(r.start)
            && text.is_char_boundary(r.end)
    };
    let syntax: Vec<_> = syntax.iter().filter(|(r, _)| ok(r)).collect();
    let changed: Vec<_> = changed.iter().filter(|r| ok(r)).collect();
    let mut cuts: Vec<usize> = vec![0, text.len()];
    for (r, _) in &syntax {
        cuts.extend([r.start, r.end]);
    }
    for r in &changed {
        cuts.extend([r.start, r.end]);
    }
    let block = block.filter(|r| ok(r));
    if let Some(r) = &block {
        cuts.extend([r.start, r.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|w| {
            let at = w[0];
            Run {
                range: w[0]..w[1],
                role: syntax
                    .iter()
                    .find(|(r, _)| r.contains(&at))
                    .map(|(_, role)| *role),
                changed: changed.iter().any(|r| r.contains(&at)),
                cursor: block.as_ref().is_some_and(|r| r.contains(&at)),
            }
        })
        .filter(|r| r.role.is_some() || r.changed || r.cursor)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use diff::HunkId;

    fn hunk(id: &str, path: &str, new: Range<u32>, lines: usize) -> Hunk {
        Hunk {
            id: HunkId(id.into()),
            path: path.into(),
            status: FileStatus::Modified,
            old: new.clone(),
            new: new.clone(),
            lines: (0..lines)
                .map(|k| Line {
                    kind: LineKind::Context,
                    old_no: Some(new.start + k as u32),
                    new_no: Some(new.start + k as u32),
                    text: format!("l{}", new.start + k as u32),
                    dim: false,
                })
                .collect(),
        }
    }

    fn section<'a>(i: usize, h: &'a Hunk, file: &'a [String]) -> Section<'a> {
        Section {
            step_i: i,
            hunk: h,
            file,
            above: 0,
            below: 0,
            max_above: 0,
            max_below: 0,
            prev_in_file: false,
            next_in_file: false,
            scope_row: None,
            solo: false,
        }
    }

    fn file(n: u32) -> Vec<String> {
        (1..=n).map(|k| format!("l{k}")).collect()
    }

    fn kinds(c: &CardModel) -> Vec<String> {
        c.rows
            .iter()
            .map(|r| match r {
                Row::Gap { place, hidden, .. } => format!("{place:?}{hidden}"),
                Row::Scope { .. } => "scope".into(),
                Row::Line { line, .. } => format!("{}", line.new_no.unwrap_or(0)),
                Row::Split { left, right, .. } => {
                    let no = |s: &Option<(Line, Option<usize>)>, old: bool| {
                        s.as_ref().map_or("_".to_string(), |(l, _)| {
                            format!("{}", if old { l.old_no } else { l.new_no }.unwrap_or(0))
                        })
                    };
                    format!("{}|{}", no(left, true), no(right, false))
                }
                Row::Composer { .. } => "composer".into(),
                Row::Comment { card, .. } => card.key.clone(),
                Row::Note { idx, .. } => format!("note{idx}"),
            })
            .collect()
    }

    #[test]
    fn one_file_two_hunks_share_a_card_with_a_gap_between() {
        let f = file(100);
        let (a, b) = (hunk("a", "x.rs", 10..12, 2), hunk("b", "x.rs", 50..51, 1));
        let mut sa = section(0, &a, &f);
        sa.max_above = 9;
        sa.max_below = 38;
        sa.below = 3;
        sa.next_in_file = true;
        let mut sb = section(1, &b, &f);
        sb.max_above = 38;
        sb.above = 2;
        sb.max_below = 50;
        sb.prev_in_file = true;
        let cards = build(&[sa, sb]);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].hunks, vec![0, 1]);
        assert_eq!(
            kinds(&cards[0]),
            [
                "Top9",
                "10",
                "11",
                "12",
                "13",
                "14",
                "Between33",
                "48",
                "49",
                "50",
                "Bottom50"
            ]
        );
    }

    #[test]
    fn the_cursor_can_stand_on_revealed_lines_above_and_below() {
        let f = file(100);
        let a = hunk("a", "x.rs", 10..12, 2);
        let mut sa = section(0, &a, &f);
        sa.max_above = 9;
        sa.max_below = 90;
        sa.above = 2;
        sa.below = 2;
        let cards = build(&[sa]);
        // Outer edge first: Above(0) is the farthest line, Below(0) too.
        assert_eq!(
            hunk_stops(&cards, 0),
            [
                Stop::Rev(Reveal::Above(0)),
                Stop::Rev(Reveal::Above(1)),
                Stop::Body(0),
                Stop::Body(1),
                Stop::Rev(Reveal::Below(1)),
                Stop::Rev(Reveal::Below(0)),
            ]
        );
        // They sit one row apart in the card, so follow can place them.
        let y = |s| cursor_offset_at(&cards, 0, s).unwrap().1;
        assert_eq!(
            y(Stop::Rev(Reveal::Above(1))) - y(Stop::Rev(Reveal::Above(0))),
            LINE_H
        );
        assert!(y(Stop::Body(0)) > y(Stop::Rev(Reveal::Above(1))));
        assert!(y(Stop::Rev(Reveal::Below(1))) > y(Stop::Body(1)));
    }

    #[test]
    fn reveals_from_both_sides_never_overlap() {
        let f = file(30);
        let (a, b) = (hunk("a", "x.rs", 1..3, 2), hunk("b", "x.rs", 8..9, 1));
        let mut sa = section(0, &a, &f);
        sa.max_below = 5;
        sa.below = 4;
        let mut sb = section(1, &b, &f);
        sb.max_above = 5;
        sb.above = 5;
        let cards = build(&[sa, sb]);
        // 3..=6 below a, then only line 7 is left for b: no gap row.
        assert_eq!(kinds(&cards[0]), ["1", "2", "3", "4", "5", "6", "7", "8"]);
    }

    #[test]
    fn other_files_and_solo_hunks_get_their_own_cards() {
        let f = file(100);
        let (a, b, c) = (
            hunk("a", "x.rs", 10..11, 1),
            hunk("b", "y.rs", 10..11, 1),
            hunk("c", "y.rs", 30..31, 1),
        );
        let mut sc = section(2, &c, &f);
        sc.solo = true;
        let cards = build(&[section(0, &a, &f), section(1, &b, &f), sc]);
        assert_eq!(cards.len(), 3);
    }

    #[test]
    fn far_function_start_shows_the_scope_row_instead_of_the_top_gap() {
        let f = file(100);
        let a = hunk("a", "x.rs", 60..61, 1);
        let mut s = section(0, &a, &f);
        s.max_above = 59;
        s.scope_row = Some(ScopeRow {
            signature: "fn big() {".into(),
            func_start: 10,
            func_len: 80,
        });
        assert_eq!(kinds(&build(&[s])[0]), ["scope", "60"]);
    }

    #[test]
    fn cursor_offset_counts_rows_above_the_line() {
        let f = file(100);
        let (a, b) = (hunk("a", "x.rs", 10..12, 2), hunk("b", "x.rs", 50..52, 2));
        let mut sa = section(0, &a, &f);
        sa.max_above = 9;
        let cards = build(&[sa, section(1, &b, &f)]);
        // header, top gap, 2 lines of a, the between gap, then b's line 1.
        assert_eq!(
            cursor_offset(&cards, 1, 1),
            Some((0, HEADER_H + GAP_H + 2. * LINE_H + GAP_H + LINE_H))
        );
        assert_eq!(cursor_offset(&cards, 0, 0), Some((0, HEADER_H + GAP_H)));
        assert_eq!(cursor_offset(&cards, 5, 0), None);
    }

    #[test]
    fn runs_split_at_syntax_change_and_cursor_boundaries() {
        let run = |range: Range<usize>, role, changed, cursor| Run {
            range,
            role,
            changed,
            cursor,
        };
        let r = runs(
            "let x = 1;",
            &[(0..3, SyntaxRole::Keyword), (8..9, SyntaxRole::Number)],
            std::slice::from_ref(&(4..9)),
            Some(0..1),
        );
        assert_eq!(
            r,
            vec![
                run(0..1, Some(SyntaxRole::Keyword), false, true),
                run(1..3, Some(SyntaxRole::Keyword), false, false),
                run(4..8, None, true, false),
                run(8..9, Some(SyntaxRole::Number), true, false),
            ]
        );
        // Out of range and mid-character ranges are ignored.
        let none: &[(Range<usize>, SyntaxRole)] = &[(0..1, SyntaxRole::Keyword)];
        assert_eq!(runs("é", none, std::slice::from_ref(&(0..9)), None), vec![]);
    }

    #[test]
    fn visible_lines_are_the_hunk_rows_inside_the_viewport() {
        let f = file(100);
        let a = hunk("a", "x.rs", 10..14, 4);
        let mut s = section(0, &a, &f);
        s.max_above = 9;
        s.above = 1;
        let cards = build(&[s]);
        // header 40, top gap 26, 1 context line, then hunk lines at 86, 106, 126, 146.
        let top = Some(0.);
        assert_eq!(
            visible_lines(&cards, &[top], &[true], 90., 150.),
            vec![(0, 1), (0, 2)]
        );
        assert!(visible_lines(&cards, &[top], &[false], 0., 1000.).is_empty());
        assert!(visible_lines(&cards, &[None], &[true], 0., 1000.).is_empty());
    }

    #[test]
    fn show_more_only_for_notes_that_do_not_fit() {
        assert!(!note_overflows("short", 800.));
        // Two lines of text at 8.5 px a character in a 730 px measure.
        assert!(!note_overflows(&"x".repeat(150), 800.));
        assert!(note_overflows(&"x".repeat(200), 800.));
        // A bullet list of three is four lines.
        assert!(note_overflows("- a\n- b\n- c", 800.));
    }

    #[test]
    fn a_note_grows_by_its_wrapped_lines() {
        assert_eq!(note_height(2), NOTE_H);
        assert_eq!(note_height(0), NOTE_H);
        assert_eq!(note_height(5), NOTE_H + 3. * NOTE_LINE_H);
        // 800 px wide: the measure caps at 720 px, 84 characters a line.
        assert_eq!(note_md_lines("short", 800.), 1);
        assert_eq!(note_md_lines(&"x".repeat(200), 800.), 3);
        // 600 px wide: 62 characters a line, so 66 wrap to two.
        assert_eq!(note_md_lines(&"x".repeat(66), 600.), 2);
        // Two paragraphs: two lines and the 12 px between them.
        assert_eq!(note_md_lines("one\n\ntwo", 800.), 3);
        // A list is tight, a code block adds its lines and padding.
        assert_eq!(note_md_lines("- a\n- b\n- c", 800.), 4);
        assert_eq!(note_md_lines("```\nlet a = 1;\nlet b = 2;\n```", 800.), 3);
        assert!(note_md_lines("# Title\n\ntext", 800.) >= 4);
    }

    #[test]
    fn drafts_and_the_composer_hang_under_their_line() {
        let f = file(100);
        let a = hunk("a", "x.rs", 10..13, 3);
        let mut cards = build(&[section(0, &a, &f)]);
        let draft = |id| Row::Comment {
            hunk: 0,
            body: 1,
            card: CommentCard {
                key: format!("draft{id}"),
                author: "me".into(),
                bot: false,
                mine: true,
                pending: true,
                when: String::new(),
                text: "nit".into(),
                replies: 0,
            },
            lines: 2,
            long: false,
            narrow: false,
            expanded: false,
        };
        insert_under(&mut cards, 0, 1, draft(1));
        insert_under(&mut cards, 0, 1, Row::Composer { hunk: 0, body: 1 });
        insert_under(&mut cards, 0, 9, draft(2)); // no such line: ignored
        assert_eq!(kinds(&cards[0]), ["10", "11", "draft1", "composer", "12"]);
        // The cursor below them moves down by their heights.
        assert_eq!(
            cursor_offset(&cards, 0, 2),
            Some((0, HEADER_H + 2. * LINE_H + comment_height(2) + COMPOSER_H))
        );
    }

    fn plain_rows(n: usize) -> Vec<Row> {
        (0..n)
            .map(|k| Row::Line {
                wrap: 1,
                hunk: 0,
                line: Line {
                    kind: LineKind::Context,
                    old_no: None,
                    new_no: None,
                    text: String::new(),
                    dim: false,
                },
                body: Some(k),
                reveal: None,
            })
            .collect()
    }

    #[test]
    fn window_keeps_only_overlapping_rows_and_their_spacers() {
        let rows = plain_rows(100);
        let (r, before, after) = window(&rows, 205., 410.);
        assert_eq!(r, 10..21);
        assert_eq!(before, 200.);
        assert_eq!(after, 79. * LINE_H);
        assert_eq!(before + after + r.len() as f32 * LINE_H, 100. * LINE_H);
    }

    #[test]
    fn window_everything_and_nothing() {
        let rows = plain_rows(10);
        assert_eq!(
            window(&rows, f32::NEG_INFINITY, f32::INFINITY),
            (0..10, 0., 0.)
        );
        assert_eq!(window(&rows, 1000., 2000.), (10..10, 200., 0.));
        assert_eq!(window(&rows, -500., -1.), (0..0, 0., 200.));
        assert_eq!(window(&[], 0., 100.), (0..0, 0., 0.));
    }

    #[test]
    fn window_with_mixed_heights() {
        let mut rows = plain_rows(3);
        rows.insert(1, Row::Composer { hunk: 0, body: 0 });
        // 0..20 line, 20..170 composer, 170..190, 190..210.
        assert_eq!(window(&rows, 100., 175.), (1..3, 20., 20.));
    }

    #[test]
    fn split_pairs_deletions_with_additions_and_keeps_context_on_both_sides() {
        let line = |kind, old: Option<u32>, new: Option<u32>| Line {
            kind,
            old_no: old,
            new_no: new,
            text: String::new(),
            dim: false,
        };
        let rows = [
            line(LineKind::Context, Some(1), Some(1)),
            line(LineKind::Del, Some(2), None),
            line(LineKind::Del, Some(3), None),
            line(LineKind::Add, None, Some(2)),
            line(LineKind::Context, Some(4), Some(3)),
            line(LineKind::Add, None, Some(4)),
        ]
        .into_iter()
        .enumerate()
        .map(|(k, l)| Row::Line {
            wrap: 1,
            hunk: 0,
            line: l,
            body: Some(k),
            reveal: None,
        })
        .chain([Row::Comment {
            hunk: 0,
            body: 5,
            card: CommentCard {
                key: "draft1".into(),
                author: "me".into(),
                bot: false,
                mine: true,
                pending: true,
                when: String::new(),
                text: String::new(),
                replies: 0,
            },
            lines: 2,
            long: false,
            narrow: false,
            expanded: false,
        }])
        .collect();
        let mut cards = vec![CardModel {
            path: "a.rs".into(),
            status: FileStatus::Modified,
            hunks: vec![0],
            rows,
            header: true,
        }];
        split(&mut cards, 0);
        assert_eq!(
            kinds(&cards[0]),
            ["1|1", "2|2", "3|_", "4|3", "_|4", "draft1"]
        );
        // j/k walk the rows, new side first; the old side is one ← away.
        assert_eq!(split_order(&cards, 0), vec![0, 3, 2, 4, 5]);
        assert_eq!(split_place(&cards, 0, 1), Some((1, Some(3))));
        assert_eq!(split_place(&cards, 0, 3), Some((1, Some(1))));
        assert_eq!(split_place(&cards, 0, 0), Some((0, None)));
        // The cursor finds a line on either side; both sides count as seen.
        assert_eq!(cursor_offset(&cards, 0, 3), Some((0, HEADER_H + LINE_H)));
        assert_eq!(cards[0].rows[1].bodies(), vec![(0, 1), (0, 3)]);
        assert_eq!(cards[0].rows[0].bodies(), vec![(0, 0)]);
    }

    #[test]
    fn long_lines_wrap_to_more_rows() {
        assert_eq!(wrap_rows("short", 41), 1);
        assert_eq!(wrap_rows(&"x".repeat(81), 41), 3);
        // Words move whole to the next row, as GPUI wraps them.
        assert_eq!(wrap_rows("aaaa bbbb cccc", 11), 2);
        assert_eq!(wrap_rows("aaaa bbbbbb cccc", 11), 3);
        assert_eq!(wrap_rows(&"x".repeat(5000), 41), MAX_WRAP);
        assert_eq!(wrap_rows(&"x".repeat(500), 0), 1);
    }
}
