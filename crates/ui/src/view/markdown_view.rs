use super::*;

impl AppView {
    /// `text` with its highlights, and every `path:line` into a file of the
    /// diff underlined and clickable (T-074); optionally drawn as runs so inline
    /// code can be monospaced (T-122): `look` is the block's base colour and
    /// weight plus the byte ranges set in the code font.
    pub(super) fn linked_text(
        &self,
        text: String,
        hl: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)>,
        look: Option<TextLook>,
    ) -> gpui::AnyElement {
        let t = &self.theme;
        let links: Vec<crate::refs::Ref> = crate::refs::find(&text)
            .into_iter()
            .filter(|r| {
                self.s
                    .hunks
                    .iter()
                    .any(|h| crate::refs::same_file(&h.path, &r.path))
            })
            .collect();
        let on_ref = self.ref_handler.clone().filter(|_| !links.is_empty());
        if on_ref.is_none() && look.is_none() {
            return gpui::StyledText::new(text)
                .with_highlights(hl)
                .into_any_element();
        }
        let link_style = gpui::HighlightStyle {
            color: Some(rgb(t.colors.brand).into()),
            underline: Some(gpui::UnderlineStyle {
                thickness: px(1.),
                color: Some(rgba(components::with_alpha(t.colors.brand, 0x80)).into()),
                wavy: false,
            }),
            ..Default::default()
        };
        // Cut the text where a run or a link starts or ends, then style
        // each piece with its run and, inside a link, the link on top.
        let mut cuts: Vec<usize> = vec![0, text.len()];
        cuts.extend(hl.iter().flat_map(|(r, _)| [r.start, r.end]));
        cuts.extend(links.iter().flat_map(|l| [l.range.start, l.range.end]));
        cuts.sort_unstable();
        cuts.dedup();
        if let Some(look) = &look {
            cuts.extend(look.mono.iter().flat_map(|r| [r.start, r.end]));
            cuts.sort_unstable();
            cuts.dedup();
        }
        let pieces: Vec<_> = cuts
            .windows(2)
            .filter_map(|w| {
                let piece = w[0]..w[1];
                let run = hl
                    .iter()
                    .find(|(r, _)| r.start <= piece.start && piece.end <= r.end)
                    .map(|(_, st)| *st);
                let linked = links
                    .iter()
                    .any(|l| l.range.start <= piece.start && piece.end <= l.range.end);
                match (run, linked) {
                    // Runs must cover every byte; highlights only the styled.
                    (None, false) if look.is_some() => Some((piece, Default::default())),
                    (None, false) => None,
                    (Some(st), false) => Some((piece, st)),
                    (run, true) => Some((piece, run.unwrap_or_default().highlight(link_style))),
                }
            })
            .collect();
        let id = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            gpui::ElementId::Name(format!("md-links-{:x}", h.finish()).into())
        };
        let styled = match &look {
            Some(look) => {
                let runs = pieces
                    .iter()
                    .filter(|(r, _)| !r.is_empty())
                    .map(|(r, st)| {
                        let mono = look
                            .mono
                            .iter()
                            .any(|m| m.start <= r.start && r.end <= m.end);
                        gpui::TextRun {
                            len: r.len(),
                            font: gpui::Font {
                                weight: st.font_weight.unwrap_or(look.weight),
                                style: st.font_style.unwrap_or_default(),
                                ..gpui::font(if mono {
                                    diffview::mono()
                                } else {
                                    crate::settings::ui_font()
                                        .unwrap_or_else(|| ".SystemUIFont".to_string())
                                        .into()
                                })
                            },
                            color: st.color.unwrap_or_else(|| rgb(look.color).into()),
                            background_color: st.background_color,
                            underline: st.underline,
                            strikethrough: None,
                        }
                    })
                    .collect();
                gpui::StyledText::new(text).with_runs(runs)
            }
            None => gpui::StyledText::new(text).with_highlights(pieces),
        };
        let Some(on_ref) = on_ref else {
            return styled.into_any_element();
        };
        let ranges = links.iter().map(|l| l.range.clone()).collect();
        gpui::InteractiveText::new(id, styled)
            .on_click(ranges, move |i, _window, cx| {
                let l = &links[i];
                on_ref(l.path.clone(), l.line, cx);
            })
            .into_any_element()
    }

    /// Follow a `path:line` reference: its line in the diff, or the nearest
    /// change of that file (T-074).
    pub(super) fn goto_ref(&mut self, path: &str, line: u32, cx: &mut Context<Self>) {
        let Some(target) = crate::refs::resolve(&self.s.hunks, path, line) else {
            return self.show_toast(format!("{path} is not part of this diff"), cx);
        };
        let Some(step) = self
            .s
            .steps
            .iter()
            .position(|s| s.hunks.contains(&target.hunk))
        else {
            return;
        };
        if !matches!(self.nav.screen, Screen::Workspace { .. }) {
            return;
        }
        self.nav.set_tab(Tab::Changes);
        if step != self.nav.step {
            self.go_step(step as isize - self.nav.step as isize);
        }
        let id = self.s.hunks[target.hunk].id.clone();
        if self.collapsed(target.hunk) {
            self.unfolded.insert(id);
        }
        self.visual = None;
        self.hunk_cur = self
            .step_hunks()
            .iter()
            .position(|&k| k == target.hunk)
            .unwrap_or(0);
        self.line_cur = target.line;
        self.ext_cur = None;
        self.follow = true;
        if !target.exact {
            self.show_toast(
                format!("Line {line} is outside the diff: the nearest change of {path}"),
                cx,
            );
        }
        cx.notify();
    }

    /// An agent note's text. In full: the markdown blocks. Folded: one
    /// paragraph of styled text (bold, italic, code, links) that the caller
    /// clamps to two lines.
    pub(super) fn note_markdown(&self, text: &str, full: bool) -> gpui::AnyElement {
        use markdown::{Block, Run, Style};
        let blocks = markdown::parse(text);
        let ink = self.theme.colors.ink;
        if full {
            return self
                .render_markdown_with(&blocks, ink, |_| 1.)
                .into_any_element();
        }
        let plain = |s: String| Run {
            text: s,
            style: Style::default(),
        };
        let mut runs: Vec<Run> = Vec::new();
        for b in &blocks {
            if !runs.is_empty() {
                runs.push(plain(" ".into()));
            }
            match b {
                Block::Paragraph(r) | Block::Quote(r) => runs.extend(r.iter().cloned()),
                Block::Heading { runs: r, .. } => runs.extend(r.iter().cloned().map(|mut x| {
                    x.style.bold = true;
                    x
                })),
                Block::Item {
                    ordinal, runs: r, ..
                } => {
                    runs.push(plain(
                        ordinal.map_or("• ".to_string(), |n| format!("{n}. ")),
                    ));
                    runs.extend(r.iter().cloned());
                }
                Block::Code(code) => runs.push(Run {
                    text: code.split_whitespace().collect::<Vec<_>>().join(" "),
                    style: Style {
                        code: true,
                        ..Style::default()
                    },
                }),
                Block::Table { header, rows } => {
                    let cells = std::iter::once(header).chain(rows).flatten();
                    runs.push(plain(
                        cells
                            .map(|c| markdown::plain(c))
                            .collect::<Vec<_>>()
                            .join(" | "),
                    ));
                }
                Block::Rule => {
                    runs.pop();
                }
            }
        }
        self.render_markdown_with(&[Block::Paragraph(runs)], ink, |_| 1.)
            .into_any_element()
    }

    pub(super) fn render_markdown(&self, blocks: &[markdown::Block]) -> gpui::Div {
        self.render_markdown_with(blocks, self.theme.colors.muted, |_| 1.)
    }

    /// Markdown whose block `i` shows at `alpha(i)` (fading in from a
    /// little below).
    pub(super) fn render_markdown_with(
        &self,
        blocks: &[markdown::Block],
        prose_color: u32,
        alpha: impl Fn(usize) -> f32,
    ) -> gpui::Div {
        use markdown::Block;
        let t = &self.theme;
        // Inline code is monospaced and brighter than the prose. No tint:
        // GPUI fills a run's whole line height, which read as blocks (T-122).
        let styled = |runs: &[markdown::Run], color: u32, weight: gpui::FontWeight| {
            let mut text = String::new();
            let mut hl = Vec::new();
            let mut mono = Vec::new();
            for r in runs {
                let start = text.len();
                text.push_str(&r.text);
                if r.style.code {
                    mono.push(start..text.len());
                }
                let st = &r.style;
                if st.bold || st.italic || st.code || st.link {
                    hl.push((
                        start..text.len(),
                        gpui::HighlightStyle {
                            font_weight: st.bold.then_some(gpui::FontWeight::BOLD),
                            font_style: st.italic.then_some(gpui::FontStyle::Italic),
                            color: if st.link {
                                Some(rgb(t.colors.brand).into())
                            } else if st.code {
                                Some(rgb(t.colors.ink).into())
                            } else {
                                None
                            },
                            ..Default::default()
                        },
                    ));
                }
            }
            self.linked_text(
                text,
                hl,
                Some(TextLook {
                    color,
                    weight,
                    mono,
                }),
            )
        };
        let body = (prose_color, gpui::FontWeight::NORMAL);
        let block = |b: &Block| -> gpui::Div {
            match b {
                // H1/H2 get a hairline under them, as on GitHub.
                Block::Heading { level, runs } => div()
                    .pt(px(if *level <= 2 { 12. } else { 6. }))
                    .when(*level <= 2, |d| {
                        d.pb(px(6.))
                            .border_b_1()
                            .border_color(rgba(t.colors.hairline_strong))
                    })
                    .text_size(crate::components::fs(match level {
                        1 => 21.,
                        2 => 18.,
                        _ => 16.,
                    }))
                    .line_height(crate::components::fs(match level {
                        1 => 27.,
                        2 => 23.,
                        _ => 21.,
                    }))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(t.colors.ink))
                    .child(styled(runs, t.colors.ink, gpui::FontWeight::BOLD)),
                Block::Paragraph(runs) => div().child(styled(runs, body.0, body.1)),
                Block::Item {
                    depth,
                    ordinal,
                    runs,
                } => {
                    // `- [ ] task` / `- [x] done` (the parser leads with
                    // ☐/☑): the checkbox replaces the bullet.
                    let text = markdown::plain(runs);
                    let task = ["☐ ", "☑ "]
                        .iter()
                        .find(|p| text.starts_with(**p))
                        .map(|p| p.len());
                    let (marker, color, runs) = match task {
                        Some(n) => {
                            let done = text.starts_with('☑');
                            let mut rest = runs.clone();
                            if let Some(first) = rest.first_mut() {
                                first.text = first.text.get(n..).unwrap_or("").to_string();
                            }
                            (
                                if done { "☑" } else { "☐" }.to_string(),
                                if done {
                                    t.colors.success
                                } else {
                                    t.colors.faint
                                },
                                rest,
                            )
                        }
                        None => (
                            ordinal.map_or("•".to_string(), |n| format!("{n}.")),
                            t.colors.faint,
                            runs.clone(),
                        ),
                    };
                    div()
                        .flex()
                        .gap(px(10.))
                        .pl(px(6. + *depth as f32 * 22.))
                        .child(
                            div()
                                .flex_none()
                                .min_w(px(14.))
                                .text_color(rgb(color))
                                .child(marker),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(styled(&runs, body.0, body.1)),
                        )
                }
                Block::Code(code) => div()
                    .rounded(px(crate::settings::rr(10.)))
                    .bg(rgba(t.colors.glass_subtle))
                    .border_1()
                    .border_color(rgba(t.colors.hairline))
                    .px(px(14.))
                    .py(px(10.))
                    .font_family(diffview::mono())
                    .text_size(crate::components::fs(14.))
                    .line_height(crate::components::fs(20.))
                    .text_color(rgb(t.diff.text))
                    .children(code.lines().map(|l| div().child(l.to_string()))),
                Block::Quote(runs) => div()
                    .pl(px(14.))
                    .border_l_2()
                    .border_color(rgba(t.colors.hairline_strong))
                    .text_color(rgb(t.colors.muted))
                    .child(styled(runs, body.0, body.1)),
                Block::Rule => div()
                    .my(px(4.))
                    .h(px(1.))
                    .bg(rgba(t.colors.hairline_strong)),
                // T-124: columns share the width equally; cells wrap.
                Block::Table { header, rows } => {
                    let cell = |runs: &[markdown::Run], head: bool| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(12.))
                            .py(px(7.))
                            .text_size(crate::components::fs(15.))
                            .line_height(crate::components::fs(21.))
                            .child(if head {
                                styled(runs, t.colors.ink, gpui::FontWeight::BOLD)
                            } else {
                                styled(runs, body.0, body.1)
                            })
                    };
                    let line = |cells: &[Vec<markdown::Run>], head: bool| {
                        div()
                            .flex()
                            .when(head, |d| d.bg(rgba(t.colors.glass_subtle)))
                            .children(cells.iter().map(|c| cell(c, head)))
                    };
                    div()
                        .rounded(px(crate::settings::rr(10.)))
                        .border_1()
                        .border_color(rgba(t.colors.hairline_strong))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(line(header, true))
                        .children(rows.iter().map(|r| {
                            line(r, false)
                                .border_t_1()
                                .border_color(rgba(t.colors.hairline))
                        }))
                }
            }
        };
        // Consecutive list items form one tight list.
        let mut groups: Vec<gpui::Div> = Vec::new();
        let mut list: Option<gpui::Div> = None;
        for (i, b) in blocks.iter().enumerate() {
            let a = alpha(i);
            let el = if a < 1. {
                block(b).relative().top(px(6. * (1. - a))).opacity(a)
            } else {
                block(b)
            };
            if matches!(b, Block::Item { .. }) {
                let l = list
                    .take()
                    .unwrap_or_else(|| div().flex().flex_col().gap(px(4.)));
                list = Some(l.child(el));
            } else {
                groups.extend(list.take());
                groups.push(el);
            }
        }
        groups.extend(list);
        // A readable measure (~80 characters) however wide the sheet (T-122).
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .max_w(px(720.))
            .text_color(rgb(t.colors.muted))
            .children(groups)
    }
}
