use super::*;

impl AppView {
    /// How many of the agent's notes sit in step `i`.
    pub(super) fn step_notes(&self, i: usize) -> usize {
        let Some(st) = self.s.steps.get(i) else {
            return 0;
        };
        if !crate::settings::ai_notes() {
            return 0;
        }
        self.s
            .notes
            .iter()
            .filter_map(|n| self.s.note_pos(n))
            .filter(|(k, _)| st.hunks.contains(k))
            .count()
    }

    /// Every agent note in review order: (note, step, hunk in the step, line).
    pub(super) fn notes_in_order(&self) -> Vec<(usize, usize, usize, usize)> {
        if !crate::settings::ai_notes() {
            return Vec::new();
        }
        let mut v: Vec<_> = (self.s.notes.iter().enumerate())
            .filter_map(|(i, n)| {
                let (k, line) = self.s.note_pos(n)?;
                let (step, h) =
                    self.s.steps.iter().enumerate().find_map(|(si, st)| {
                        st.hunks.iter().position(|&x| x == k).map(|h| (si, h))
                    })?;
                Some((i, step, h, line))
            })
            .collect();
        v.sort_by_key(|&(_, s, h, l)| (s, h, l));
        v
    }

    /// A note card's button: "Comment with this" holds the note's text as a
    /// review comment on its line; both it and "Dismiss" drop the note.
    pub(super) fn note_action(&mut self, idx: usize, comment: bool, cx: &mut Context<Self>) {
        let Some(n) = self.s.notes.get(idx).cloned() else {
            return;
        };
        if comment && let Some((k, line)) = self.s.note_pos(&n) {
            let l = self.s.hunks[k].lines[line].clone();
            let msg = match self.s.add_draft(k, &l, &n.text) {
                Ok(()) => "The note is now a comment in your review".to_string(),
                Err(e) => format!("Could not hold the comment: {e}"),
            };
            self.show_toast(msg, cx);
        }
        self.s.dismiss_note(idx);
        cx.notify();
    }

    pub(super) fn go_step(&mut self, d: isize) {
        self.side_overlay = false;
        // A step is code: from Comments or Submit, picking one (a click, ⌘J,
        // ⌘K) goes to the Code tab at that step (T-124).
        if let Screen::Workspace { tab, .. } = self.nav.screen
            && tab != Tab::Changes
        {
            self.nav.set_tab(Tab::Changes);
        }
        let before = self.nav.step;
        self.nav.go_step(d);
        if self.nav.step != before {
            self.fx.step_change = Some((before, Instant::now()));
            self.fx.step_enter = Some(Instant::now());
            self.fx.step_exit = Some((before, Instant::now()));
            self.fx.focus = None;
            self.hscroll.set(0.);
        }
        self.s.save_step(self.nav.step);
        self.steps_scroll.scroll_to_item(self.nav.step);
        self.reset_cursor();
    }

    pub(super) fn step_hunks(&self) -> &[usize] {
        self.s
            .steps
            .get(self.nav.step)
            .map_or(&[], |s| s.hunks.as_slice())
    }

    pub(super) fn current_hunk(&self) -> Option<&Hunk> {
        self.step_hunks()
            .get(self.hunk_cur)
            .map(|&i| &self.s.hunks[i])
    }

    /// Lines shown above hunk `k`: what the user expanded, else the automatic
    /// function context (a near signature is pulled into view, C.3a).
    pub(super) fn revealed(&self, k: usize) -> u32 {
        let h = &self.s.hunks[k];
        let max = self.max_above(k);
        let auto = match self.s.context(k) {
            Some(diff::HunkContext::Inline { new_start }) => h.new.start - new_start,
            _ => 0,
        };
        self.expand.get(&h.id).copied().unwrap_or(auto).min(max)
    }

    /// How many lines can be revealed above hunk `k`: up to the end of the
    /// previous hunk of the same file, else to the top of the file.
    pub(super) fn max_above(&self, k: usize) -> u32 {
        let h = &self.s.hunks[k];
        let floor = self.s.neighbors(k).above.unwrap_or(0);
        h.new.start.saturating_sub(1).saturating_sub(floor)
    }

    /// How many lines can be revealed below hunk `k`: up to the next hunk of
    /// the same file, else to the end of the file.
    pub(super) fn max_below(&self, k: usize) -> u32 {
        let h = &self.s.hunks[k];
        match self.s.neighbors(k).below {
            Some(start) => start.saturating_sub(h.new.end),
            None => (self.s.file(&h.path).len() as u32 + 1).saturating_sub(h.new.end),
        }
    }

    pub(super) fn revealed_below(&self, k: usize) -> u32 {
        let h = &self.s.hunks[k];
        self.expand_below
            .get(&h.id)
            .copied()
            .unwrap_or(0)
            .min(self.max_below(k))
    }

    /// `]` reveals `n` more lines below the focused hunk.
    pub(super) fn expand_below_current(&mut self, n: u32) {
        let Some(&k) = self.step_hunks().get(self.hunk_cur) else {
            return;
        };
        let cur = self.revealed_below(k);
        let target = (cur + n).min(self.max_below(k));
        let id = self.s.hunks[k].id.clone();
        if target > cur {
            self.fx
                .reveal
                .insert(id.clone(), (0, (target - cur) as usize, Instant::now()));
        }
        self.expand_below.insert(id, target);
    }

    /// `[` / `\` reveal `n` more lines above the focused hunk; `{` (None)
    /// reveals up to the enclosing function's signature (or everything).
    pub(super) fn expand_current(&mut self, n: Option<u32>) {
        let Some(&k) = self.step_hunks().get(self.hunk_cur) else {
            return;
        };
        let h = &self.s.hunks[k];
        let (id, start) = (h.id.clone(), h.new.start);
        let max = self.max_above(k);
        let cur = self.revealed(k);
        let target = match n {
            Some(n) => (cur + n).min(max),
            None => match self.s.context(k) {
                Some(diff::HunkContext::Scope(row)) => (start - row.func_start).min(max),
                _ => max,
            },
        };
        let target = target.max(cur);
        if target > cur {
            let below = self.fx.reveal.get(&id).map_or(0, |r| r.1);
            self.fx
                .reveal
                .insert(id.clone(), ((target - cur) as usize, below, Instant::now()));
        }
        self.expand.insert(id, target);
        // Lines appear above the cursor: keep the cursor line where it is.
        self.smooth
            .anchor(&self.scroll, (target - cur) as f32 * rows::LINE_H);
    }

    pub(super) fn reset_cursor(&mut self) {
        self.visual = None;
        self.hunk_cur = 0;
        self.line_cur = 0;
        self.ext_cur = None;
        // The very top, not `scroll_to_item(0)`: that puts the first card's
        // top at the viewport's, under the floating step header (T-118).
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
    }

    /// j/k walk lines inside a hunk, then spill into the neighbouring hunk of the step.
    /// Cursor stops in the step's hunk `i`: its lines, or one for a
    /// collapsed hunk (its header row).
    pub(super) fn stops(&self, i: usize) -> usize {
        self.step_hunks().get(i).map_or(0, |&k| {
            if self.collapsed(k) {
                1
            } else {
                self.s.hunks[k].lines.len()
            }
        })
    }

    /// The revealed context line the cursor stands on, if any.
    pub(super) fn cursor_reveal(&self) -> Option<rows::Reveal> {
        let (step, h, line, r) = self.ext_cur?;
        (step == self.nav.step && h == self.hunk_cur && line == self.line_cur).then_some(r)
    }

    /// The stop the cursor is on now.
    pub(super) fn cursor_stop(&self) -> rows::Stop {
        match self.cursor_reveal() {
            Some(r) => rows::Stop::Rev(r),
            None => rows::Stop::Body(self.line_cur),
        }
    }

    /// Put the cursor on a stop of the step's hunk `h`. A revealed line keeps
    /// `line_cur` on the hunk line next to it, so the rest of the code
    /// still has a sane line.
    pub(super) fn set_stop(&mut self, h: usize, stop: rows::Stop) {
        self.hunk_cur = h;
        match stop {
            rows::Stop::Body(b) => {
                self.line_cur = b;
                self.ext_cur = None;
            }
            rows::Stop::Rev(r) => {
                let n = self
                    .step_hunks()
                    .get(h)
                    .map_or(0, |&k| self.s.hunks[k].lines.len());
                self.line_cur = match r {
                    rows::Reveal::Above(_) => 0,
                    rows::Reveal::Below(_) => n.saturating_sub(1),
                };
                self.ext_cur = Some((self.nav.step, h, self.line_cur, r));
            }
        }
    }

    /// Whether hunk `k` shows lines it did not change (expanded or the
    /// automatic function context).
    fn shows_context(&self, k: usize) -> bool {
        self.revealed(k) > 0 || self.revealed_below(k) > 0
    }

    /// The cursor's stops in the step's hunk `i`, top to bottom: its lines
    /// and the revealed lines around them (T-168); one for a collapsed hunk.
    pub(super) fn stop_list(&self, i: usize) -> Vec<rows::Stop> {
        let Some(&k) = self.step_hunks().get(i) else {
            return Vec::new();
        };
        if self.collapsed(k) {
            return vec![rows::Stop::Body(0)];
        }
        if !crate::settings::split_view() && !self.shows_context(k) {
            return (0..self.s.hunks[k].lines.len())
                .map(rows::Stop::Body)
                .collect();
        }
        rows::hunk_stops(&self.card_models(self.nav.step), i)
    }

    /// Where the cursor is in `list`.
    fn stop_index(&self, list: &[rows::Stop]) -> usize {
        let here = self.cursor_stop();
        if let Some(i) = list.iter().position(|s| *s == here) {
            return i;
        }
        // Split view: the cursor may be on the other side of a row.
        if let rows::Stop::Body(b) = here
            && crate::settings::split_view()
        {
            let cards = self.card_models(self.nav.step);
            if let Some((_, Some(other))) = rows::split_place(&cards, self.hunk_cur, b)
                && let Some(i) = list.iter().position(|s| *s == rows::Stop::Body(other))
            {
                return i;
            }
        }
        0
    }

    /// j/k: one stop up or down, spilling into the next hunk of the step at
    /// the ends (side by side, one row at a time, T-117).
    pub(super) fn move_cursor(&mut self, d: isize) {
        if self.current_hunk().is_none() {
            return;
        }
        let list = self.stop_list(self.hunk_cur);
        let next = self.stop_index(&list) as isize + d;
        if next >= 0 && (next as usize) < list.len() {
            self.set_stop(self.hunk_cur, list[next as usize]);
            return;
        }
        let n = self.step_hunks().len();
        let to = if next < 0 {
            self.hunk_cur.checked_sub(1)
        } else {
            Some(self.hunk_cur + 1).filter(|&h| h < n)
        };
        let Some(h) = to else {
            return;
        };
        let list = self.stop_list(h);
        let stop = if next < 0 { list.last() } else { list.first() };
        self.set_stop(h, stop.copied().unwrap_or(rows::Stop::Body(0)));
    }

    /// ← / → in split view: the line on the other side of the cursor row.
    pub(super) fn switch_side(&mut self) {
        if !crate::settings::split_view() {
            return;
        }
        let cards = self.card_models(self.nav.step);
        if let Some((_, Some(other))) = rows::split_place(&cards, self.hunk_cur, self.line_cur) {
            self.line_cur = other;
        }
    }

    pub(super) fn approve_current(&mut self) {
        let Some(id) = self.current_hunk().map(|h| h.id.clone()) else {
            return;
        };
        // Already "Looks good": no second collapse (it replayed the M6
        // animation, so the card flashed open and shut).
        let step = self.nav.step;
        let before = self.step_fraction(step);
        if self.approved.insert(id.clone()) {
            let now = Instant::now();
            self.unfolded.remove(&id);
            self.s.set_approved(&id, true);
            self.fx.collapse.insert(id.clone(), (true, now));
            self.fx.approved_at.insert(id, now);
            self.fx.bar_from.insert(step, (before, now));
            let (done, total) = self.step_done(step);
            if done == total && total > 0 {
                self.fx.all_good = Some((step, now));
            }
        }
        let next = self
            .step_hunks()
            .iter()
            .position(|&k| !self.approved.contains(&self.s.hunks[k].id));
        if let Some(i) = next {
            self.hunk_cur = i;
            self.line_cur = 0;
            self.ext_cur = None;
        }
    }

    /// Share of step `i`'s hunks approved.
    pub(super) fn step_fraction(&self, i: usize) -> f32 {
        let (done, total) = self.step_done(i);
        if total == 0 {
            0.
        } else {
            done as f32 / total as f32
        }
    }

    pub(super) fn total_hunks(&self) -> u64 {
        self.s.hunks.len() as u64
    }

    pub(super) fn progress(&self) -> Progress {
        Progress::new(self.approved.len() as u64, self.total_hunks())
    }

    pub(super) fn step_done(&self, i: usize) -> (u32, u32) {
        let hs = self.s.steps.get(i).map_or(&[][..], |s| s.hunks.as_slice());
        let done = hs
            .iter()
            .filter(|&&k| self.approved.contains(&self.s.hunks[k].id))
            .count();
        (done as u32, hs.len() as u32)
    }

    /// Changed lines in approved hunks count as "good"; the rest as unseen.
    /// Changed lines approved, seen on screen (T-041), or not seen yet.
    /// Mark the changed lines now inside the diff viewport as seen (T-041).
    /// Runs when the step, the scroll or the cursor moved since last time.
    /// Returns `true` when it has to wait for layout (ask for another frame).
    pub(super) fn track_seen(&mut self) -> bool {
        if !matches!(
            self.nav.screen,
            Screen::Workspace {
                tab: Tab::Changes,
                ..
            }
        ) {
            return false;
        }
        let offset = f32::from(self.scroll.offset().y);
        let view_h = f32::from(self.scroll.bounds().size.height);
        let sig = (
            self.nav.step,
            offset.round() as i32,
            view_h.round() as i32,
            self.hunk_cur,
        );
        // Wait for a laid-out, settled step: cards still sliding in (M7) or
        // not laid out yet would be counted in the wrong place, and the
        // signature would keep a still screen from ever being counted.
        if self.seen_sig == Some(sig) {
            return false;
        }
        if view_h <= 0. || self.fx.step_enter.is_some() {
            return true;
        }
        let cards = self.card_models(self.nav.step);
        let tops: Vec<Option<f32>> = (0..cards.len()).map(|c| self.card_top(c)).collect();
        if tops.iter().any(Option::is_none) {
            return true;
        }
        self.seen_sig = Some(sig);
        let ks = self.step_hunks().to_vec();
        let open: Vec<bool> = cards
            .iter()
            .map(|c| !(c.hunks.len() == 1 && self.collapsed(ks[c.hunks[0]])))
            .collect();
        let visible = rows::visible_lines(&cards, &tops, &open, -offset, -offset + view_h);
        if std::env::var_os("REVIEW_PROFILE").is_some() {
            eprintln!(
                "review: seen pass step={} tops={tops:?} open={open:?} visible={}",
                self.nav.step,
                visible.len()
            );
        }
        self.s.mark_seen(visible.iter().map(|&(i, line)| {
            let h = &self.s.hunks[ks[i]];
            (h.path.as_str(), &h.lines[line])
        }));
        false
    }

    /// The file cards of `step` (T-031): one card per run of hunks of one
    /// file; approved, folded and collapsing hunks stand alone.
    pub(super) fn card_models(&self, step: usize) -> Rc<Vec<rows::CardModel>> {
        self.frame_cards
            .borrow_mut()
            .entry(step)
            .or_insert_with(|| Rc::new(self.build_cards(step)))
            .clone()
    }

    pub(super) fn build_cards(&self, step: usize) -> Vec<rows::CardModel> {
        let ks = self
            .s
            .steps
            .get(step)
            .map_or(&[][..], |st| st.hunks.as_slice());
        let files: Vec<_> = ks
            .iter()
            .map(|&k| self.s.file(&self.s.hunks[k].path))
            .collect();
        let sections: Vec<rows::Section> = ks
            .iter()
            .enumerate()
            .map(|(i, &k)| {
                let h = &self.s.hunks[k];
                let near = self.s.neighbors(k);
                rows::Section {
                    step_i: i,
                    hunk: h,
                    file: &files[i],
                    above: self.revealed(k),
                    below: self.revealed_below(k),
                    max_above: self.max_above(k),
                    max_below: self.max_below(k),
                    prev_in_file: near.above.is_some(),
                    next_in_file: near.below.is_some(),
                    scope_row: match self.s.context(k) {
                        Some(diff::HunkContext::Scope(row)) => Some(row),
                        _ => None,
                    },
                    solo: self.approved.contains(&h.id)
                        || self.fx.collapse.contains_key(&h.id)
                        || self.collapsed(k),
                }
            })
            .collect();
        let mut cards = rows::build(&sections);
        // The diff frame's fixed header shows the first card's (T-120).
        if let Some(first) = cards.first_mut() {
            first.header = false;
        }
        // Held comments and the open composer hang under their lines (T-080).
        let local: HashMap<usize, usize> = ks.iter().enumerate().map(|(i, &k)| (k, i)).collect();
        for d in self.s.drafts() {
            if let (Some((k, line)), Some(id)) = (self.s.draft_pos(&d), d.id)
                && let Some(&i) = local.get(&k)
            {
                rows::insert_under(
                    &mut cards,
                    i,
                    line,
                    rows::Row::Draft {
                        hunk: i,
                        body: line,
                        id,
                        text: d.text.clone(),
                    },
                );
            }
        }
        for (idx, n) in self
            .s
            .notes
            .iter()
            .enumerate()
            .filter(|_| crate::settings::ai_notes())
        {
            if let Some((k, line)) = self.s.note_pos(n)
                && let Some(&i) = local.get(&k)
            {
                rows::insert_under(
                    &mut cards,
                    i,
                    line,
                    rows::Row::Note {
                        hunk: i,
                        body: line,
                        idx,
                        tag: n.tag.clone(),
                        text: n.text.clone(),
                    },
                );
            }
        }
        if let Some((s, i, line)) = self.composer_at
            && s == step
        {
            rows::insert_under(
                &mut cards,
                i,
                line,
                rows::Row::Composer {
                    hunk: i,
                    body: line,
                },
            );
        }
        // T-106: old and new side by side.
        if crate::settings::split_view() {
            let cols = diffview::split_cols(f32::from(self.scroll.bounds().size.width));
            rows::split(&mut cards, cols);
        } else if crate::settings::wrap_lines() {
            let cols = diffview::unified_cols(f32::from(self.scroll.bounds().size.width));
            rows::wrap_lines(&mut cards, cols);
        }
        cards
    }

    /// How far the code can scroll sideways: the longest line less the room
    /// for text (T-124). Nothing when lines wrap, or in split view.
    pub(super) fn max_hscroll(&self, step: usize) -> f32 {
        if crate::settings::wrap_lines() || crate::settings::split_view() {
            return 0.;
        }
        let longest = self
            .card_models(step)
            .iter()
            .flat_map(|c| &c.rows)
            .filter_map(|r| match r {
                rows::Row::Line { line, .. } => Some(
                    line.text
                        .chars()
                        .map(|c| if c == '\t' { 4 } else { 1 })
                        .sum::<usize>(),
                ),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let char_w = f32::from(diffview::code_px()) * 0.6;
        let room = diffview::unified_cols(f32::from(self.scroll.bounds().size.width)) as f32;
        ((longest as f32 - room + 2.) * char_w).max(0.)
    }

    /// Scroll the code sideways by `dx` px, within the lines' width.
    pub(super) fn scroll_code_x(&self, dx: f32) {
        let max = self.max_hscroll(self.nav.step);
        self.hscroll.set((self.hscroll.get() + dx).clamp(0., max));
    }

    /// A hunk shown as its one-line header: approved, or filed under a
    /// category by the agent, and not unfolded with `space` (T-033).
    pub(super) fn collapsed(&self, k: usize) -> bool {
        let id = &self.s.hunks[k].id;
        (self.approved.contains(id) || self.s.category(k).is_some()) && !self.unfolded.contains(id)
    }

    /// The file cards of `step`; `cur` is the focused hunk (None while the
    /// step is leaving), `enter` the M7 entry progress.
    pub(super) fn step_cards(
        &self,
        step: usize,
        cur: Option<usize>,
        enter: f32,
        now: Instant,
    ) -> StepCards {
        let t = &self.theme;
        let ks = self
            .s
            .steps
            .get(step)
            .map_or(&[][..], |st| st.hunks.as_slice());
        let cur_i = cur.unwrap_or(usize::MAX);
        let agent = agent_name();
        let states: Vec<diffview::HunkState> = ks
            .iter()
            .enumerate()
            .map(|(i, &k)| {
                let h = &self.s.hunks[k];
                let (above_new, below_new, reveal_p) = match self.fx.reveal.get(&h.id) {
                    Some(&(a, b, start)) => (a, b, eased(start, motion::dur::CONTENT, now)),
                    None => (0, 0, 1.),
                };
                diffview::HunkState {
                    k,
                    new_since: self.is_new_since(&h.id),
                    approved: self.approved.contains(&h.id),
                    category: self.s.category(k),
                    collapsed: self.collapsed(k),
                    focus_mix: match self.fx.focus {
                        Some((prev, start)) => {
                            let p = eased(start, motion::dur::MICRO, now);
                            if i == cur_i {
                                p
                            } else if i == prev {
                                1. - p
                            } else {
                                0.
                            }
                        }
                        None => f32::from(u8::from(i == cur_i)),
                    },
                    above_new,
                    below_new,
                    reveal_p,
                    body: self.fx.collapse.get(&h.id).map(|&(approving, start)| {
                        let p = eased(start, COLLAPSE, now);
                        if approving { 1. - p } else { p }
                    }),
                }
            })
            .collect();
        let cx = diffview::Ctx {
            s: &self.s,
            hunks: &states,
            cursor: cur.map(|h| {
                // On a revealed line the arrow is on that row, not on a hunk line.
                (
                    h,
                    if self.cursor_reveal().is_some() {
                        usize::MAX
                    } else {
                        self.line_cur
                    },
                )
            }),
            cursor_reveal: cur.zip(self.cursor_reveal()),
            selection: self
                .visual
                .filter(|_| cur.is_some())
                .map(|a| (a, (self.hunk_cur, self.line_cur))),
            composer: self.comment_field.as_ref(),
            hscroll: self.hscroll.get().min(self.max_hscroll(step)),
            agent: &agent,
            on_note: self.note_handler.clone(),
            on_row: self.row_handler.clone(),
            typing: self.composing.is_some(),
            // Closing plays the opening backwards (T-116: `1 - eased`
            // dropped fast first and felt abrupt).
            composer_open: match (self.fx.composer_in, self.fx.composer_out) {
                (_, Some(s)) => {
                    let t = (now.saturating_duration_since(s).as_secs_f32()
                        / motion::dur::CONTENT.as_secs_f32())
                    .clamp(0., 1.);
                    motion::ease_out_quint(1. - t)
                }
                (Some(s), _) => eased(s, motion::dur::CONTENT, now),
                _ => 1.,
            },
        };
        let cards = self.card_models(step);
        // Only the rows near the viewport are built (T-092): the current
        // step scrolls, a leaving one is pinned at the top.
        let scrolling = cur.is_some();
        let (view_top, view_h) = if scrolling {
            (
                -f32::from(self.scroll.offset().y),
                f32::from(self.scroll.bounds().size.height),
            )
        } else {
            (0., 0.)
        };
        // Not laid out yet: assume a tall window.
        // A frame that fitted its short content reports a small viewport: rows
        // must still be drawn for the frame that grows back (T-125).
        let view_h = view_h.max(1600.);
        let margin = view_h;
        let mut model_top = 0.;
        let windows: Vec<std::ops::Range<f32>> = cards
            .iter()
            .enumerate()
            .map(|(c, card)| {
                let top = scrolling
                    .then(|| self.card_top(c))
                    .flatten()
                    .unwrap_or(model_top);
                model_top = top + card.header_h() + card.body_height();
                let body_top = top + card.header_h();
                (view_top - margin - body_top)..(view_top + view_h + margin - body_top)
            })
            .collect();
        // How bright a card is depends on its status and on whether it is
        // selected, never on where the cursor is (T-130): an approved, folded
        // row is grey until selected; everything else is bright.
        let status_dim = |card: &rows::CardModel| -> f32 {
            let Some(h) = (card.hunks.len() == 1)
                .then(|| states.get(card.hunks[0]))
                .flatten()
            else {
                return 1.;
            };
            if h.approved && h.collapsed {
                motion::lerp(APPROVED_DIM, 1., h.focus_mix)
            } else {
                1.
            }
        };
        // The frame's fixed header names the file at the top of the view:
        // the last one whose own header has scrolled out of sight (T-120).
        let top_card = if scrolling {
            (1..cards.len())
                .rev()
                .find(|&c| {
                    self.card_top(c)
                        .is_some_and(|y| y + cards[c].header_h() <= view_top + 0.5)
                })
                .unwrap_or(0)
        } else {
            0
        };
        let head = cards
            .get(top_card)
            .map(|card| diffview::header(t, card, &cx).opacity(enter * status_dim(card)));
        // A folded row outlines itself (T-124); the frame around the table
        // must not outline too, or the two borders overlap (T-129).
        let focus = cards.get(top_card).map_or(0., |card| {
            if card.hunks.len() == 1
                && states
                    .get(card.hunks[0])
                    .is_some_and(|h| h.collapsed && h.body.is_none())
            {
                return 0.;
            }
            card.hunks
                .iter()
                .filter_map(|&i| cx.hunks.get(i))
                .map(|h| h.focus_mix)
                .fold(0., f32::max)
        });
        let height = cards
            .iter()
            .map(|card| diffview::card_height(card, &states))
            .sum();
        let cards = cards
            .iter()
            .enumerate()
            .map(|(c, card)| {
                let dim = status_dim(card);
                div()
                    .relative()
                    .top(px((1. - enter) * 48.))
                    .opacity(enter * dim)
                    .child(diffview::file_card(t, card, &cx, windows[c].clone()))
            })
            .collect();
        StepCards {
            cards,
            head,
            focus,
            height,
        }
    }

    pub(super) fn render_changes(&self, step: usize, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let now = Instant::now();
        // M7: the step's content rises and fades in after a short beat.
        let enter = self.fx.step_enter.map_or(1., |start| {
            let since = now.saturating_duration_since(start);
            if since < STEP_ENTER_DELAY {
                0.
            } else {
                eased(start + STEP_ENTER_DELAY, STEP_ENTER, now)
            }
        });
        let header_in = self
            .fx
            .step_enter
            .map_or(1., |start| eased(start, motion::dur::MICRO, now));
        let focus_p = self
            .fx
            .focus
            .map(|(prev, start)| (prev, eased(start, motion::dur::MICRO, now)));
        let Some(st) = self.s.steps.get(step) else {
            return self
                .card()
                .p_4()
                .child("Nothing to review — the diff is empty.");
        };
        let (done, total) = self.step_done(step);
        let cards = self.step_cards(step, Some(self.hunk_cur), enter, now);
        // M7: the previous step's cards fade out over the new ones.
        let leaving = self.fx.step_exit.and_then(|(prev, start)| {
            let p = eased(start, STEP_ENTER_DELAY, now);
            (p < 1.).then_some((prev, 1. - p))
        });
        let dots = self.step_hunks().iter().enumerate().map(|(i, &k)| {
            let approved = self.approved.contains(&self.s.hunks[k].id);
            let cur = i == self.hunk_cur;
            // M4: the focused dot grows, the previous one shrinks back.
            let wide = match focus_p {
                Some((_, p)) if cur => motion::lerp(6., 9., p),
                Some((prev, p)) if i == prev => motion::lerp(9., 6., p),
                _ if cur => 9.,
                _ => 6.,
            };
            // M6: a newly approved dot turns green (cross-fade).
            let id = &self.s.hunks[k].id;
            let green = match self.fx.approved_at.get(id) {
                Some(&start) if approved => eased(start, motion::dur::MICRO, now),
                _ => f32::from(u8::from(approved)),
            };
            let base = if cur {
                (t.colors.ink << 8) | 0xff
            } else {
                (t.colors.faint << 8) | 0x80
            };
            div()
                .h(px(wide))
                .w(px(wide))
                .rounded_full()
                .bg(rgba(diffview::mix_rgba(
                    base,
                    (t.colors.success << 8) | 0xff,
                    green,
                )))
        });
        let all_good = done == total && total > 0;
        // M6: "all good" slides in from the right, then "Next step".
        let (_, next_in) = match self.fx.all_good {
            Some((s, start)) if s == step => (
                eased(start, motion::dur::CONTENT, now),
                eased_after(start, NEXT_STEP_DELAY, motion::dur::CONTENT, now),
            ),
            _ => (1., 1.),
        };
        let StepCards {
            cards,
            head,
            focus,
            height: content_h,
        } = cards;
        // T-128: the frame is as tall as its code, up to the window (flex
        // basis auto, may shrink): the layout alone decides, nothing is
        // measured. T-124 measured last frame's viewport to decide, and that
        // feedback loop flickered. Only the bottom edge's *style* depends on
        // the size, and only roughly: short code gets a closed, rounded frame.
        let fit = leaving.is_none() && content_h < 520.;
        // T-120: one fixed frame under the step header. Its top row names
        // the file at the top of the view; only the code below it scrolls,
        // so nothing shows through the frame's rounded corners.
        let frame_border = diffview::mix_rgba(
            t.colors.hairline_strong,
            components::with_alpha(t.colors.accent_border, 0xff),
            focus,
        );
        let root = div().relative().flex().flex_col().size_full().min_w_0();
        root
            // T-120: the step header sits above the diff frame; nothing
            // scrolls under it any more.
            .child(
                self.card()
                    .flex_none()
                    .w_full()
                    .overflow_hidden()
                    .bg(rgba(t.colors.glass_strong | 0xff))
                    .px(px(16.))
                    .py(px(8.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_4()
                                    .h(px(32.))
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_size(crate::components::fs(12.))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(t.colors.brand))
                                            .child(format!(
                                                "Step {} of {}",
                                                step + 1,
                                                self.nav.total_steps
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(12.))
                                            // T-156: with the Ask panel open the header is
                                            // narrow: the count gives way (it is cut with an
                                            // ellipsis), the Next step button never leaves its card.
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.))
                                                    .min_w_0()
                                                    .children(dots)
                                                    .child(
                                                        div()
                                                            .ml(px(6.))
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_size(crate::components::fs(14.))
                                                            .text_color(rgb(t.colors.muted))
                                                            // T-119: say what is counted. No "all good"
                                                            // label: the green dots and the Next step
                                                            // button already say it.
                                                            .child(format!(
                                                                "{done} of {total} changes reviewed"
                                                            )),
                                                    ),
                                            )
                                            .when(
                                                all_good && step + 1 < self.nav.total_steps,
                                                |d| {
                                                    d.child(
                                                        div()
                                                            .flex_none()
                                                            .relative()
                                                            .left(px(12. * (1. - next_in)))
                                                            .opacity(next_in)
                                                            .child(
                                                                components::button(
                                                                    t,
                                                                    "next-step",
                                                                    ButtonKind::Primary,
                                                                    Some(Icon::ArrowRight),
                                                                    "Next step",
                                                                    Some(
                                                                        &self.kl(
                                                                            KeyAction::NextStep,
                                                                        ),
                                                                    ),
                                                                )
                                                                .on_click(cx.listener(
                                                                    |this, _, _, cx| {
                                                                        this.go_step(1);
                                                                        cx.notify();
                                                                    },
                                                                )),
                                                            ),
                                                    )
                                                },
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(crate::components::fs(19.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .opacity(header_in)
                                    .child(step_title(&st.title)),
                            )
                            .child(
                                // Four lines; the whole text on hover (T-126). The
                                // fallback plan's sentence says nothing new: hidden.
                                div()
                                    .id("step-instruction")
                                    .when(is_fallback_instruction(&st.instruction), |d| {
                                        d.h_0().overflow_hidden()
                                    })
                                    .when(st.instruction.chars().count() > 200, |d| {
                                        d.tooltip(components::tooltip(
                                            t,
                                            &queue::plain_title(&st.instruction),
                                            None,
                                        ))
                                    })
                                    .pt(px(3.))
                                    .text_size(crate::components::fs(16.))
                                    .line_height(crate::components::fs(23.))
                                    // About four lines (tall enough for a
                                    // paragraph), the rest on hover.
                                    .max_h(px(23. * 4. + 2.))
                                    .overflow_hidden()
                                    .text_color(rgb(t.colors.muted))
                                    .opacity(header_in)
                                    // The agent writes Markdown: code spans,
                                    // bold, lists (T-132).
                                    .child(self.render_markdown(&markdown::parse(&st.instruction))),
                            ),
                    ),
            )
            .child(div().h(px(CARD_GAP)).flex_none())
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_initial()
                            .when(fit, |d| {
                                d.rounded_b(px(crate::settings::rr(scale::RADIUS_2XL)))
                            })
                            .min_h_0()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .rounded_t(px(crate::settings::rr(scale::RADIUS_2XL)))
                            .border_1()
                            .when(!fit, |d| d.border_b_0())
                            .border_color(rgba(frame_border))
                            .bg(rgba(t.colors.card))
                            .children(head)
                            .child(
                                div()
                                    .relative()
                                    .flex_initial()
                                    .min_h_0()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .id("diff")
                                            .track_scroll(&self.scroll)
                                            // A sideways swipe scrolls the code (T-124).
                                            .on_scroll(cx.listener(
                                                |this, ev: &gpui::ScrollEvent, _, cx| {
                                                    let d = ev.delta.pixel_delta(px(20.));
                                                    if f32::from(d.x).abs() > f32::from(d.y).abs() {
                                                        this.scroll_code_x(-f32::from(d.x));
                                                        cx.notify();
                                                    }
                                                },
                                            ))
                                            .flex_initial()
                                            // Without this a flex child grows to its content and never scrolls.
                                            .min_h_0()
                                            .min_w_0()
                                            .overflow_y_scroll()
                                            .flex()
                                            .flex_col()
                                            .children(cards)
                                            // Every change reviewed: a summary and the way on (T-171).
                                            .when_some(
                                                self.render_step_done(step, next_in, cx),
                                                |d, s| d.child(s),
                                            )
                                            // Room under the last card for the floating bars
                                            // (T-167); a frame that fits its content is
                                            // short and clear of them.
                                            .when(!fit, |d| d.child(div().h(px(64.)).flex_none())),
                                    )
                                    .when_some(leaving, |d, (prev, alpha)| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .left_0()
                                                .size_full()
                                                .overflow_hidden()
                                                .flex()
                                                .flex_col()
                                                .opacity(alpha)
                                                .children(
                                                    self.step_cards(prev, None, 1., now).cards,
                                                ),
                                        )
                                    }),
                            ),
                    )
                    // The keys the diff answers to, as they are bound now (T-136).
                    .when(self.win_w >= 1100. && self.visual.is_none(), |d| {
                        let k = |a: KeyAction| self.keymap.label(a);
                        d.child(
                            div().absolute().bottom(px(16.)).left(px(16.)).child(
                                components::glass_bar(t)
                                    .gap(px(14.))
                                    .py(px(6.))
                                    .text_size(crate::components::fs(14.))
                                    .child(self.hint(
                                        &format!(
                                            "{} {}",
                                            k(KeyAction::MoveDown),
                                            k(KeyAction::MoveUp)
                                        ),
                                        "move",
                                    ))
                                    .child(self.key_btn(
                                        "bar-approve",
                                        &k(KeyAction::Approve),
                                        "reviewed",
                                        KeyAction::Approve,
                                        cx,
                                    ))
                                    .child(self.key_btn(
                                        "bar-comment",
                                        &k(KeyAction::Comment),
                                        "comment",
                                        KeyAction::Comment,
                                        cx,
                                    ))
                                    .when(self.agent_available(), |d| {
                                        d.child(self.key_btn(
                                            "bar-ask",
                                            &k(KeyAction::AskAgent),
                                            "ask",
                                            KeyAction::AskAgent,
                                            cx,
                                        ))
                                    })
                                    .child(self.key_btn(
                                        "bar-next-step",
                                        &k(KeyAction::NextStep),
                                        "next step",
                                        KeyAction::NextStep,
                                        cx,
                                    ))
                                    .child(self.key_btn(
                                        "bar-keys",
                                        &k(KeyAction::Help),
                                        "all keys",
                                        KeyAction::Help,
                                        cx,
                                    )),
                            ),
                        )
                    })
                    .when(
                        self.agent_available() && !self.ask_open && self.fx.ask_dock.is_none(),
                        |d| {
                            d.child(
                                div().absolute().bottom(px(16.)).right(px(16.)).child(
                                    components::glass_bar(t)
                                        .relative()
                                        .child(crate::transitions::probe(&self.pill_spot))
                                        .id("ask-pill")
                                        .cursor_pointer()
                                        .py(px(6.))
                                        .text_size(crate::components::fs(15.))
                                        .child(components::agent_icon(t, &agent_name(), 18.))
                                        .child(format!("Ask {}", agent_name()))
                                        .child(components::keycap(
                                            t,
                                            self.keymap.label(KeyAction::AskAgent),
                                        ))
                                        .on_click(|_, w, cx| {
                                            w.dispatch_action(Box::new(OpenAsk), cx)
                                        }),
                                ),
                            )
                        },
                    )
                    .when_some(self.bottom_pill(now), |d, pill| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(16.))
                                .left_0()
                                .w_full()
                                .flex()
                                .justify_center()
                                .child(pill),
                        )
                    }),
            )
    }

    /// "VISUAL LINE · y copies · esc" (v1-12) or a fresh toast.
    pub(super) fn bottom_pill(&self, now: Instant) -> Option<gpui::Div> {
        let t = &self.theme;
        let bar = || {
            components::glass_bar(t)
                .py(px(6.))
                .text_size(crate::components::fs(15.))
        };
        if self.visual.is_some() {
            // M11: the pill fades and rises in.
            let p = self
                .fx
                .visual_in
                .map_or(1., |s| eased(s, motion::dur::MICRO, now));
            return Some(
                bar()
                    .relative()
                    .top(px(6. * (1. - p)))
                    .opacity(p)
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(t.colors.brand))
                            .child("VISUAL LINE"),
                    )
                    .child(
                        self.act_btn("visual-copy", &self.kl(KeyAction::Yank), "copies", || {
                            Box::new(VisualYankAct)
                        }),
                    )
                    .child(self.act_btn("visual-esc", "esc", "", || Box::new(VisualEscAct))),
            );
        }
        let (text, at) = self.toast.as_ref()?;
        let (icon, color, up) = if self.toast_error {
            (Icon::X, t.colors.deletion, TOAST_ERROR)
        } else {
            (Icon::Check, t.colors.success, TOAST)
        };
        let since = now.saturating_duration_since(*at);
        // In: 140 ms rise and fade. Out: the last 150 ms fade (T-127).
        let enter = eased(*at, motion::dur::MICRO, now);
        let left = up.saturating_sub(since);
        let exit = if motion::reduced_motion() {
            1.
        } else {
            (left.as_secs_f32() / 0.15).min(1.)
        };
        (since < up).then(|| {
            bar()
                .relative()
                .top(px(6. * (1. - enter)))
                .opacity(enter * exit)
                .max_w(px(720.))
                .child(components::icon(icon, 15., color))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(text.clone()),
                )
        })
    }

    /// Content-space top of the cursor line inside the focused card.
    /// Top of the cursor line in the diff column's content (unscrolled) px.
    pub(super) fn cursor_line_top(&self) -> Option<f32> {
        let cards = self.card_models(self.nav.step);
        let (c, y) = rows::cursor_offset_at(&cards, self.hunk_cur, self.cursor_stop())?;
        // A collapsed hunk is drawn as its header only: the cursor is the card.
        let collapsed = self.step_hunks().get(self.hunk_cur).is_some_and(|&k| {
            self.collapsed(k) && !self.fx.collapse.contains_key(&self.s.hunks[k].id)
        });
        Some(self.card_top(c)? + if collapsed { 0. } else { y })
    }

    /// A card's top in content px. GPUI records child bounds before the
    /// scroll offset is applied, so they must not be shifted by it again
    /// (doing so ran the view ahead of a held `j`, FIX-002).
    pub(super) fn card_top(&self, c: usize) -> Option<f32> {
        let card = self.scroll.bounds_for_item(c)?;
        Some(f32::from(card.top() - self.scroll.bounds().top()))
    }
}
