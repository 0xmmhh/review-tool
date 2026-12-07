use super::*;

impl AppView {
    /// Which keymap mode owns the keyboard right now.
    pub(super) fn mode(&self) -> Mode {
        if self.help {
            Mode::Overlay
        } else if self.composing.is_some() {
            Mode::Insert
        } else if self.visual.is_some() && matches!(self.nav.screen, Screen::Workspace { .. }) {
            Mode::VisualLine
        } else {
            Mode::Normal
        }
    }

    pub(super) fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Time spent on the review open now.
    pub(super) fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let ev = self.pc_keys(ev);
        motion::for_key(|| self.on_key_inner(&ev, cx));
    }

    /// Off a Mac, a Ctrl key that stands for ⌘ arrives as ⌘ (T-176,
    /// [`shell::Keymap::ctrl_means_cmd`]), so every `modifiers.platform`
    /// check and `cmd-` binding below works with Ctrl on Windows and Linux.
    pub(super) fn pc_keys<'a>(&self, ev: &'a KeyDownEvent) -> std::borrow::Cow<'a, KeyDownEvent> {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        if cfg!(target_os = "macos") || !m.control || m.platform {
            return std::borrow::Cow::Borrowed(ev);
        }
        let key = Key::from_platform(&k.key, k.key_char.as_deref(), true, m.alt, m.shift, false);
        if !self.keymap.ctrl_means_cmd(&key) {
            return std::borrow::Cow::Borrowed(ev);
        }
        let mut ev = ev.clone();
        ev.keystroke.modifiers.control = false;
        ev.keystroke.modifiers.platform = true;
        std::borrow::Cow::Owned(ev)
    }

    pub(super) fn on_key_inner(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        self.note_activity();
        if std::env::var_os("REVIEW_PROFILE").is_some() {
            eprintln!(
                "review: key {:?} char {:?} mode {:?}",
                ev.keystroke.key,
                ev.keystroke.key_char,
                self.mode()
            );
        }
        if self.help && self.help_key(ev, cx) {
            return;
        }
        if self.settings.is_some() && self.composing.is_none() && self.settings_key(ev, cx) {
            return;
        }
        // The setup checklist takes the keys (T-113).
        if let Some(st) = self.setup.as_ref() {
            if let Some(e) = crate::setup::key(st, &ev.keystroke.key) {
                self.setup_event(e, cx);
            }
            return;
        }
        // ⌘↵ saves the description draft from its Preview too (T-115).
        if ev.keystroke.key == "enter"
            && ev.keystroke.modifiers.platform
            && matches!(self.nav.screen, Screen::Description { .. })
            && self.desc_draft.is_some()
        {
            self.save_description(cx);
            return cx.notify();
        }
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let key = Key::from_platform(
            &k.key,
            k.key_char.as_deref(),
            m.control,
            m.alt,
            m.shift,
            m.platform,
        );
        let fed = self.keymap.feed(self.mode(), &key, self.now_ms());
        match fed {
            Feed::Actions(actions) => {
                for action in actions {
                    self.dispatch(action, cx);
                }
            }
            // A prefix (`g`, `[`, `]`, `z`): resolve it on its own if no
            // second key arrives in time.
            Feed::Pending => {
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(SEQUENCE_TIMEOUT_MS + 10))
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        if let Some(action) = view.keymap.tick(view.now_ms()) {
                            view.dispatch(action, cx);
                        }
                    });
                })
                .detach();
            }
            Feed::Unbound => {}
        }
    }

    /// Help, setup or Settings on top: keys belong to it, not to the screen below.
    pub(super) fn overlay_open(&self) -> bool {
        self.help || self.setup.is_some() || self.settings.is_some()
    }

    pub(super) fn dispatch(&mut self, action: KeyAction, cx: &mut Context<Self>) {
        if self.help {
            if matches!(action, KeyAction::Help | KeyAction::Cancel) {
                self.help = false;
            }
            return cx.notify();
        }
        if self.overlay_open() && matches!(action, KeyAction::NextTab | KeyAction::PrevTab) {
            return;
        }
        if action == KeyAction::Help {
            self.help = true;
            return cx.notify();
        }
        if action == KeyAction::Settings {
            self.open_settings(cx);
            return cx.notify();
        }
        if action == KeyAction::StopAsk {
            if self.ask_running() {
                self.stop_ask();
            } else {
                self.show_toast("The agent is not answering".into(), cx);
            }
            return cx.notify();
        }
        // ⌥⌘← / ⌥⌘→: the keys go to the diff or to the Ask field; the
        // panel stays open either way (user, 2026-12-07).
        if matches!(action, KeyAction::FocusDiff | KeyAction::FocusAsk) {
            if matches!(self.nav.screen, Screen::Workspace { .. }) && !self.overlay_open() {
                if action == KeyAction::FocusAsk {
                    self.open_ask(cx);
                } else if self.composing == Some(Field::Ask) {
                    self.composing = None;
                    self.focus_field = Some(None);
                }
            }
            return cx.notify();
        }
        if action == KeyAction::OpenLocal {
            if matches!(self.nav.screen, Screen::Queue) && !self.overlay_open() {
                self.pick_local_repository(cx);
            }
            return cx.notify();
        }
        // "Help" in the sidebar: the key bar under the diff, at once.
        if action == KeyAction::ToggleKeyBar {
            self.key_bar = Some(!self.key_bar_shown());
            return cx.notify();
        }
        if action == KeyAction::OpenPrLink {
            if matches!(self.nav.screen, Screen::Queue) && !self.overlay_open() && self.github {
                self.open_pr_link(cx);
            }
            return cx.notify();
        }
        if action == KeyAction::RetryAgent {
            self.retry_agent(cx);
            return cx.notify();
        }
        if action == KeyAction::DraftDescription {
            self.draft_description(cx);
            return cx.notify();
        }
        // `o`: the selected (queue) or open PR in the browser.
        if action == KeyAction::OpenOnGithub {
            let target = match self.nav.screen {
                Screen::Queue => self.queue.target(),
                _ => self.open.clone(),
            };
            match target {
                Some(Target::Pr(pr)) => cx.open_url(&pr_url(&pr)),
                _ => self.show_toast("A local review has no GitHub page".into(), cx),
            }
            return cx.notify();
        }
        if self.side_overlay && action == KeyAction::Cancel {
            self.side_overlay = false;
            return cx.notify();
        }
        match self.nav.screen.clone() {
            Screen::Queue => match action {
                // Any move keeps the selected row on screen (T-124).
                KeyAction::MoveDown
                | KeyAction::MoveUp
                | KeyAction::HalfPageDown
                | KeyAction::HalfPageUp
                | KeyAction::GoTop
                | KeyAction::GoBottom => {
                    match action {
                        KeyAction::MoveDown => self.queue.move_selection(1),
                        KeyAction::MoveUp => self.queue.move_selection(-1),
                        KeyAction::HalfPageDown => self.queue.move_selection(5),
                        KeyAction::HalfPageUp => self.queue.move_selection(-5),
                        KeyAction::GoTop => self.queue.move_selection(isize::MIN / 2),
                        _ => self.queue.move_selection(isize::MAX / 2),
                    }
                    self.queue_follow_selection();
                }
                KeyAction::Confirm => {
                    if let Some(target) = self.queue.target() {
                        self.open_target(target, cx);
                    } else if self.queue_needs_setup() {
                        // The empty queue's "Sign in with GitHub" (↵).
                        self.open_setup(cx);
                    }
                }
                KeyAction::ReviewFirst => {
                    if let Some(target) = self.queue.select_first_waiting() {
                        self.open_target(target, cx);
                    }
                }
                KeyAction::Refresh => self.refresh_queue(cx),
                // `/` filters the queue; esc drops the filter (T-117).
                KeyAction::Filter => {
                    self.composing = Some(Field::Filter);
                    self.focus_field = Some(Some(Field::Filter));
                }
                KeyAction::Cancel if !self.queue.filter.is_empty() => self.drop_filter(),
                KeyAction::BackToQueue => cx.quit(),
                _ => {}
            },
            Screen::Description { .. } => match action {
                // With a draft: ↵ edits it, esc throws it away.
                KeyAction::Confirm if self.desc_draft.as_ref().is_some_and(|d| !d.writing) => {
                    self.desc_to_write();
                }
                KeyAction::NextTab | KeyAction::PrevTab
                    if self.desc_draft.as_ref().is_some_and(|d| !d.writing) =>
                {
                    self.desc_to_write();
                }
                KeyAction::MoveDown
                | KeyAction::MoveUp
                | KeyAction::HalfPageDown
                | KeyAction::HalfPageUp
                | KeyAction::GoTop
                | KeyAction::GoBottom
                    if self.desc_draft.is_some() =>
                {
                    scroll_by(&self.desc_scroll, action)
                }
                KeyAction::Cancel if self.desc_draft.is_some() => self.discard_description(),
                KeyAction::Refresh => self.refresh_requested = true,
                KeyAction::Confirm => self.confirm_description(),
                KeyAction::MoveDown
                | KeyAction::MoveUp
                | KeyAction::HalfPageDown
                | KeyAction::HalfPageUp
                | KeyAction::GoTop
                | KeyAction::GoBottom => scroll_by(&self.desc_scroll, action),
                KeyAction::BackToQueue | KeyAction::Cancel => self.nav.back(),
                _ => {}
            },
            Screen::Workspace { .. } if self.composing.is_some() => {
                if action == KeyAction::Cancel && self.composing == Some(Field::Comment) {
                    self.cancel_composer();
                } else if action == KeyAction::Cancel && self.ask_open {
                    // esc in the Ask field closes the panel at once.
                    self.composing = None;
                    self.focus_field = Some(None);
                    self.ask_open = false;
                    self.fx.ask_dock = Some((false, Instant::now()));
                } else if action == KeyAction::Cancel {
                    self.composing = None;
                    self.focus_field = Some(None);
                } else if action == KeyAction::AskAgent && self.ask_open {
                    // ⌘I in a field: closes Ask like it opened it.
                    self.composing = None;
                    self.focus_field = Some(None);
                    self.ask_open = false;
                    self.fx.ask_dock = Some((false, Instant::now()));
                } else if action == KeyAction::AskAgent {
                    self.open_ask(cx);
                }
            }
            Screen::Workspace {
                tab: Tab::Verdict, ..
            } if self.verdict_key(action, cx) => {}
            Screen::Workspace {
                tab: Tab::Conversation,
                ..
            } if self.conversation_key(action, cx) => {}
            Screen::Workspace { .. } if self.visual_key(action, cx) => {}
            Screen::Workspace {
                tab: Tab::Changes, ..
            } if self.note_key(action, cx) => {}
            Screen::Workspace { .. } => {
                let (before, step) = (self.hunk_cur, self.nav.step);
                // `⌘I` opens and closes the Ask panel, like `d` the sidebar.
                if action == KeyAction::AskAgent && self.ask_open {
                    self.ask_open = false;
                    self.composing = None;
                    self.focus_field = Some(None);
                    self.fx.ask_dock = Some((false, Instant::now()));
                } else if action == KeyAction::AskAgent {
                    self.open_ask(cx);
                } else if matches!(action, KeyAction::Comment | KeyAction::VisualLine)
                    && self.cursor_reveal().is_some()
                {
                    // Revealed lines are not in the pull request's diff.
                    self.show_toast(
                        "Only changed lines can be commented on or selected".into(),
                        cx,
                    );
                } else {
                    self.workspace_key(action);
                }
                if self.hunk_cur != before && self.nav.step == step {
                    self.fx.focus = Some((before, Instant::now()));
                }
            }
        }
        if std::mem::take(&mut self.replan) {
            let level = self.s.importance().label();
            self.s.planned_by_agent = false;
            match plan_job(&mut self.s) {
                Some(job) => {
                    self.show_toast(format!("Marked {level}, planning again"), cx);
                    self.spawn_planning(job, cx);
                }
                None => self.show_toast(format!("Marked {level}"), cx),
            }
        }
        if std::mem::take(&mut self.refresh_requested) {
            self.refresh_open_pr(true, cx);
        }
        if std::mem::take(&mut self.conv_refresh) {
            self.load_conversation(cx);
        }
        cx.notify();
    }

    /// Keys of the Verdict tab: `j/k` scroll, `↵` writes the verdict,
    /// `Y` copies the review for an agent.
    pub(super) fn verdict_key(&mut self, action: KeyAction, cx: &mut Context<Self>) -> bool {
        if let Some(sent) = self.sent_view() {
            match action {
                // One level back: the code, not the queue (user, 2026-12-07).
                KeyAction::BackToQueue => {
                    self.nav.set_tab(Tab::Changes);
                    return true;
                }
                KeyAction::Confirm if sent.new > 0 => {
                    self.go_first_new();
                    return true;
                }
                KeyAction::Confirm => {
                    self.review_again();
                    return true;
                }
                _ => {}
            }
        }
        if action == KeyAction::Cancel && !self.ask_open {
            self.nav.set_tab(Tab::Changes);
            return true;
        }
        if matches!(action, KeyAction::GoTop | KeyAction::GoBottom) {
            scroll_by(&self.verdict_scroll, action);
            return true;
        }
        let step = match action {
            KeyAction::MoveDown => 80.,
            KeyAction::MoveUp => -80.,
            KeyAction::HalfPageDown => 400.,
            KeyAction::HalfPageUp => -400.,
            KeyAction::Confirm => {
                self.composing = Some(Field::Verdict);
                self.focus_field = Some(Some(Field::Verdict));
                return true;
            }
            KeyAction::CopyForAgent => {
                let text = self.agent_handoff(cx);
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                // "…on the clipboard, and off this review" (v1-15).
                self.s.clear_drafts();
                self.show_toast("Copied the review for an agent".into(), cx);
                return true;
            }
            _ => return false,
        };
        let max = f32::from(self.verdict_scroll.max_offset().y);
        if std::env::var_os("REVIEW_PROFILE").is_some() {
            let b = self.verdict_scroll.bounds();
            let kids: Vec<String> = (0..4)
                .filter_map(|i| self.verdict_scroll.bounds_for_item(i))
                .map(|c| {
                    format!(
                        "{:.0}+{:.0}",
                        f32::from(c.top() - b.top()),
                        f32::from(c.size.height)
                    )
                })
                .collect();
            eprintln!(
                "review: verdict scroll h={:.0} max={max:.0} children={kids:?}",
                f32::from(b.size.height)
            );
        }
        let y = (-f32::from(self.verdict_scroll.offset().y) + step).clamp(0., max);
        self.verdict_scroll.set_offset(gpui::point(px(0.), px(-y)));
        true
    }

    /// ⌘↵ posts the reply, esc leaves the composer; `true` when handled.
    pub(super) fn composer_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        match k.key.as_str() {
            // The Ask field: ↵ asks, ⇧↵ is a new line (v1-10).
            "enter" if self.composing == Some(Field::Ask) && !k.modifiers.shift => {
                self.submit_ask(cx)
            }
            // The agent command is one line: ↵ saves it.
            "enter" if self.composing == Some(Field::Agent) => self.save_agent_cmd(cx),
            // ⌘⇧↵ requests changes, ⌥⌘↵ only comments (T-113).
            "enter"
                if k.modifiers.platform
                    && (k.modifiers.shift || k.modifiers.alt)
                    && self.composing == Some(Field::Verdict) =>
            {
                let own = self.s.pr.as_ref().is_some_and(|d| d.viewer_is_author);
                let verdict = if k.modifiers.shift && !own {
                    git::Verdict::RequestChanges
                } else {
                    git::Verdict::Comment
                };
                self.submit_review(verdict, cx)
            }
            // ⌥⌘↵ in the line composer posts the comment at once (T-118).
            "enter"
                if k.modifiers.platform
                    && k.modifiers.alt
                    && self.composing == Some(Field::Comment)
                    && self.s.pr.is_some() =>
            {
                self.comment_now(cx)
            }
            "enter" if k.modifiers.platform => match self.composing {
                Some(Field::Reply) => self.post_reply(cx),
                Some(Field::Comment) => self.add_to_review(cx),
                Some(Field::Ask) => self.submit_ask(cx),
                Some(Field::Agent) => self.save_agent_cmd(cx),
                Some(Field::Description) => self.save_description(cx),
                Some(Field::Filter) => return false,
                // The primary verdict: approve, or comment on your own PR.
                Some(Field::Verdict) => {
                    let own = self.s.pr.as_ref().is_some_and(|d| d.viewer_is_author);
                    self.submit_review(
                        if own {
                            git::Verdict::Comment
                        } else {
                            git::Verdict::Approve
                        },
                        cx,
                    )
                }
                None => return false,
            },
            "escape" if self.composing == Some(Field::Comment) => self.cancel_composer(),
            "escape" if self.composing == Some(Field::Filter) => self.drop_filter(),
            // esc or ⇧⌘P (as on GitHub) from Write back to Preview.
            "escape" if self.composing == Some(Field::Description) => self.desc_to_preview(cx),
            "p" if self.composing == Some(Field::Description)
                && k.modifiers.platform
                && k.modifiers.shift =>
            {
                self.desc_to_preview(cx)
            }
            // esc in the Ask field closes the whole panel.
            "escape" if self.composing == Some(Field::Ask) && self.ask_open => {
                self.composing = None;
                self.focus_field = Some(None);
                self.ask_open = false;
                self.fx.ask_dock = Some((false, Instant::now()));
            }
            "escape" => {
                self.composing = None;
                self.focus_field = Some(None);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// `]n` / `[n` jump between the agent's notes, `⇧M` and `x` act on the
    /// one under the cursor (T-113); `true` when handled.
    pub(super) fn note_key(&mut self, a: KeyAction, cx: &mut Context<Self>) -> bool {
        let here = (self.nav.step, self.hunk_cur, self.line_cur);
        // `x` / `e` on a line with a comment and no shown agent note act on
        // the comment (user, 2026-12-07: comments hide and grow like notes).
        if matches!(a, KeyAction::NoteDismiss | KeyAction::ToggleNoteText)
            && (self.notes_hidden
                || !self
                    .notes_in_order()
                    .iter()
                    .any(|n| (n.1, n.2, n.3) == here))
            && let Some((key, hidden)) = self.comment_at_cursor()
        {
            let act = match (a, hidden) {
                (KeyAction::NoteDismiss, true) => diffview::NoteAct::Show,
                (KeyAction::NoteDismiss, false) => diffview::NoteAct::Hide,
                _ => diffview::NoteAct::Expand,
            };
            self.comment_action(&key, act, cx);
            return true;
        }
        match a {
            KeyAction::ToggleNotes => self.toggle_notes(cx),
            KeyAction::NoteDismiss | KeyAction::ToggleNoteText if self.notes_hidden => {
                self.show_toast(
                    format!(
                        "AI notes are hidden, {} shows them",
                        self.keymap.label(KeyAction::ToggleNotes)
                    ),
                    cx,
                );
            }
            KeyAction::NextNote | KeyAction::PrevNote => {
                // Going to a note brings the notes back.
                self.show_notes();
                let notes = self.notes_in_order();
                let target = if a == KeyAction::NextNote {
                    notes.iter().find(|n| (n.1, n.2, n.3) > here)
                } else {
                    notes.iter().rev().find(|n| (n.1, n.2, n.3) < here)
                };
                let Some(&(_, step, h, line)) = target else {
                    let msg = if notes.is_empty() {
                        "The agent left no notes"
                    } else {
                        "No more notes this way"
                    };
                    self.show_toast(msg.into(), cx);
                    return true;
                };
                self.jump_to_note(step, h, line);
            }
            KeyAction::ToggleNoteText => {
                match (self.notes_in_order().into_iter()).find(|n| (n.1, n.2, n.3) == here) {
                    Some((i, ..)) => self.note_action(i, diffview::NoteAct::Expand, cx),
                    None => self.show_toast(
                        "No agent note on this line, ]n jumps to the next one".into(),
                        cx,
                    ),
                }
            }
            KeyAction::NoteDismiss => {
                let at = self
                    .notes_in_order()
                    .into_iter()
                    .find(|n| (n.1, n.2, n.3) == here);
                // `x` on the line of a hidden note shows it again.
                let hidden = self
                    .hidden_notes_in_order()
                    .into_iter()
                    .find(|n| (n.1, n.2, n.3) == here);
                match (at, hidden) {
                    (Some((i, ..)), _) => self.note_action(i, diffview::NoteAct::Hide, cx),
                    (None, Some((i, ..))) => self.note_action(i, diffview::NoteAct::Show, cx),
                    (None, None) => self.show_toast(
                        "No agent note on this line, ]n jumps to the next one".into(),
                        cx,
                    ),
                }
            }
            _ => return false,
        }
        true
    }

    /// Keys of the Conversation tab: `j/k` scroll, `↵` writes a reply.
    pub(super) fn conversation_key(&mut self, action: KeyAction, _cx: &mut Context<Self>) -> bool {
        if matches!(action, KeyAction::GoTop | KeyAction::GoBottom) {
            scroll_by(&self.conv_scroll, action);
            return true;
        }
        let step = match action {
            KeyAction::MoveDown => 80.,
            KeyAction::MoveUp => -80.,
            KeyAction::HalfPageDown => 400.,
            KeyAction::HalfPageUp => -400.,
            KeyAction::Confirm if self.s.pr.is_some() => {
                self.composing = Some(Field::Reply);
                self.focus_field = Some(Some(Field::Reply));
                return true;
            }
            // `]t` / `[t`: the next / previous thread on a line (T-117).
            KeyAction::NextThread | KeyAction::PrevThread => {
                let places = self.thread_places();
                if places.is_empty() {
                    return true;
                }
                let n = places.len();
                self.thread_sel = Some(match (self.thread_sel, action) {
                    (None, KeyAction::NextThread) => 0,
                    (None, _) => n - 1,
                    (Some(i), KeyAction::NextThread) => (i + 1).min(n - 1),
                    (Some(i), _) => i.saturating_sub(1),
                });
                let offset = usize::from(self.conversation_error.is_some());
                if let Some((item, _, _)) = places.get(self.thread_sel.unwrap_or(0)) {
                    self.conv_scroll.scroll_to_item(*item + offset);
                }
                return true;
            }
            KeyAction::Cancel if self.thread_sel.is_some() => {
                self.thread_sel = None;
                return true;
            }
            _ => return false,
        };
        let max = f32::from(self.conv_scroll.max_offset().y);
        let y = (-f32::from(self.conv_scroll.offset().y) + step).clamp(0., max);
        self.conv_scroll.set_offset(gpui::point(px(0.), px(-y)));
        true
    }

    /// Keys while the settings panel is open; `true` when handled.
    /// Keys while the keys screen is open (T-133): `j k` pick a row, `↵`
    /// waits for a new key, `r` / `⌫` bring the default back. Everything else
    /// is swallowed (nothing reaches the screen behind it); `esc` and `?`
    /// close, or cancel a capture.
    pub(super) fn help_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let mods = (m.control, m.alt, m.shift, m.platform);
        self.help_press(&k.key, k.key_char.as_deref(), mods, cx)
    }

    /// [`help_key`](Self::help_key) from a key name and modifiers
    /// (control, alt, shift, platform), so the dev hooks can drive it too.
    pub(super) fn help_press(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        (control, alt, shift, platform): (bool, bool, bool, bool),
        cx: &mut Context<Self>,
    ) -> bool {
        if self.help_searching {
            match key {
                "escape" => {
                    self.help_query.clear();
                    self.help_searching = false;
                }
                "enter" | "down" => self.help_searching = false,
                "backspace" => {
                    self.help_query.pop();
                }
                _ => {
                    if let Some(text) = key_char.filter(|s| !s.chars().any(char::is_control))
                        && !control
                        && !platform
                        && !alt
                    {
                        self.help_query.push_str(text);
                    }
                }
            }
            self.help_sel = 0;
            self.help_scroll.scroll_to_item(0);
            cx.notify();
            return true;
        }
        let actions: Vec<_> = self
            .help_groups()
            .into_iter()
            .flat_map(|(_, rows)| rows.into_iter().map(|(action, ..)| action))
            .collect();
        let action = actions.get(self.help_sel).copied();
        if self.help_capture && action.is_none() {
            self.help_capture = false;
        }
        if self.help_capture
            && let Some(action) = action
        {
            if key == "escape" {
                self.help_capture = false;
                self.help_msg = None;
            } else {
                let key = Key::from_platform(key, key_char, control, alt, shift, platform);
                match self.keymap.conflict(std::slice::from_ref(&key), action) {
                    Some(other) => {
                        let what = self
                            .keymap
                            .sheet_rows()
                            .into_iter()
                            .flat_map(|(_, rows)| rows)
                            .find(|(a, ..)| *a == other)
                            .map_or("another action", |(_, label, ..)| label);
                        self.help_msg = Some(format!("{} is already used: {what}", key.label()));
                    }
                    None => {
                        self.keymap.set_override(action, vec![key]);
                        self.help_capture = false;
                        self.help_msg = None;
                        self.save_keys();
                        if !self.help_query.is_empty() {
                            self.help_sel = 0;
                            self.help_scroll.scroll_to_item(0);
                        }
                    }
                }
            }
            cx.notify();
            return true;
        }
        match (key, platform) {
            ("escape", _) => {
                self.help = false;
                self.help_msg = None;
            }
            // `?` is Shift + `/`, or its own key, depending on the layout.
            ("?", _) | ("/", false) if key == "?" || shift => {
                self.help = false;
                self.help_msg = None;
            }
            ("/", false) => self.help_searching = true,
            ("j" | "down", false) => {
                self.help_sel = (self.help_sel + 1).min(actions.len().saturating_sub(1));
                self.help_msg = None;
                self.help_scroll_to_selection();
            }
            ("k" | "up", false) => {
                self.help_sel = self.help_sel.saturating_sub(1);
                self.help_msg = None;
                self.help_scroll_to_selection();
            }
            ("enter", false) => {
                if let Some(action) = action {
                    self.start_capture(action);
                }
            }
            ("r" | "backspace" | "delete", false) => {
                if let Some(action) = action
                    && self.keymap.is_custom(action)
                {
                    self.keymap.clear_override(action);
                    self.save_keys();
                    self.help_sel = 0;
                    self.help_scroll.scroll_to_item(0);
                }
                self.help_msg = None;
            }
            _ => {}
        }
        cx.notify();
        true
    }

    /// `↵` / a click on a row of the keys screen: wait for the new key.
    pub(super) fn start_capture(&mut self, action: KeyAction) {
        if shell::keymap::rebindable(action) {
            self.help_capture = true;
            self.help_msg = None;
        } else {
            self.help_msg = Some("This key stays as it is".to_string());
        }
    }

    pub(super) fn save_keys(&mut self) {
        if let Err(e) = crate::settings::set_keys(&self.keymap.saved_overrides()) {
            self.help_msg = Some(format!("Could not save: {e}"));
        }
    }

    /// Bring the selected row into view (the list holds a heading per group).
    pub(super) fn help_scroll_to_selection(&self) {
        let mut idx = 0;
        let mut child = 0;
        for (_, rows) in self.help_groups() {
            child += 1;
            for _ in rows {
                if idx == self.help_sel {
                    self.help_scroll.scroll_to_item(child);
                    return;
                }
                idx += 1;
                child += 1;
            }
        }
    }

    pub(super) fn settings_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        use crate::settings_panel::Event;
        let k = &ev.keystroke;
        let Some(panel) = self.settings.as_ref() else {
            return false;
        };
        let sel = panel.sel;
        let s = crate::settings::get();
        // The search box takes the letters (T-139).
        if panel.searching {
            let m = &k.modifiers;
            let panel = self.settings.as_mut().expect("checked above");
            match k.key.as_str() {
                "escape" => {
                    panel.query.clear();
                    panel.searching = false;
                }
                "enter" | "down" => panel.searching = false,
                "backspace" => {
                    panel.query.pop();
                }
                _ => {
                    if let Some(c) = k.key_char.as_deref()
                        && !m.platform
                        && !m.control
                        && !c.chars().any(char::is_control)
                    {
                        panel.query.push_str(c);
                    }
                }
            }
            panel.keep_selection(&s);
            self.settings_scroll.scroll_to_item(0);
            cx.notify();
            return true;
        }
        let ev = match (k.key.as_str(), k.modifiers.platform) {
            ("/", false) => {
                let panel = self.settings.as_mut().expect("checked above");
                panel.searching = true;
                cx.notify();
                return true;
            }
            ("escape", _) if !panel.query.is_empty() => {
                let panel = self.settings.as_mut().expect("checked above");
                panel.query.clear();
                cx.notify();
                return true;
            }
            ("j" | "down", false) => Event::Select(panel.step(&s, 1)),
            ("k" | "up", false) => Event::Select(panel.step(&s, -1)),
            ("h" | "left", false) => Event::Change(sel, -1),
            ("l" | "right", false) => Event::Change(sel, 1),
            ("enter", false) if panel.item().is_text() => Event::Edit(sel),
            ("enter", false) => Event::Change(sel, 1),
            ("e", false) => Event::OpenFile,
            ("w", false) => Event::Setup,
            ("escape", _) | ("q", false) | (",", true) => Event::Close,
            // The panel has the keys: nothing else reaches the screen
            // behind it (T-132).
            _ => return true,
        };
        self.settings_event(ev, cx);
        true
    }

    /// `V`, `y` and `esc` of visual line mode; `true` when `action` was one.
    pub(super) fn visual_key(&mut self, action: KeyAction, cx: &mut Context<Self>) -> bool {
        match action {
            KeyAction::VisualLine => {
                self.visual = match self.visual {
                    Some(_) => None,
                    None => {
                        self.fx.visual_in = Some(Instant::now());
                        Some((self.hunk_cur, self.line_cur))
                    }
                };
            }
            KeyAction::Cancel if self.visual.is_some() => self.visual = None,
            KeyAction::Yank => {
                let hunks: Vec<&Hunk> = self
                    .step_hunks()
                    .iter()
                    .map(|&k| &self.s.hunks[k])
                    .collect();
                let cursor = (self.hunk_cur, self.line_cur);
                let text = yank::yank(&hunks, self.visual.unwrap_or(cursor), cursor);
                self.toast = Some((format!("Copied {}", yank::label(&text)), Instant::now()));
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                self.visual = None;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(TOAST).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            _ => return false,
        }
        true
    }

    pub(super) fn workspace_key(&mut self, a: KeyAction) {
        match a {
            KeyAction::NextStep => {
                let step = self.nav.step;
                let (done, total) = self.step_done(step);
                let offset = if done == total && total > 0 {
                    self.next_unreviewed_step(step)
                        .map_or(1, |next| next as isize - step as isize)
                } else {
                    1
                };
                self.go_step(offset);
            }
            KeyAction::PrevStep => self.go_step(-1),
            KeyAction::ConversationTab if self.s.pr.is_some() => {
                self.nav.set_tab(Tab::Conversation);
                self.conv_refresh = true;
            }
            KeyAction::VerdictTab if self.s.pr.is_some() => {
                self.nav.set_tab(Tab::Verdict);
                self.round_refresh = true;
            }
            // `i`: how important this PR is; the agent plans it again.
            KeyAction::Importance => {
                let next = self.s.importance().next();
                self.s.set_importance(next);
                self.replan = true;
            }
            // `s`: unified ↔ split (saved in the settings).
            KeyAction::ToggleSplit => {
                let mut s = crate::settings::get();
                s.diff_view =
                    Some(crate::settings_panel::toggle_view(s.diff_view.as_deref()).into());
                let _ = crate::settings::set(s);
            }
            // `zw`: scroll long lines sideways ↔ wrap them; `zh` / `zl`
            // scroll the code (T-124).
            KeyAction::ToggleWrap => {
                let mut s = crate::settings::get();
                s.diff_wrap = Some(s.diff_wrap != Some(true));
                let _ = crate::settings::set(s);
                self.hscroll.set(0.);
                self.frame_cards.borrow_mut().clear();
                self.toast = Some((
                    if crate::settings::wrap_lines() {
                        "Long lines wrap"
                    } else {
                        "Long lines scroll sideways (zh zl)"
                    }
                    .into(),
                    Instant::now(),
                ));
            }
            KeyAction::ScrollLeft | KeyAction::ScrollRight => {
                let step = f32::from(diffview::code_px()) * 0.6 * 8.;
                self.scroll_code_x(if a == KeyAction::ScrollRight {
                    step
                } else {
                    -step
                });
            }
            KeyAction::NextTab | KeyAction::PrevTab if self.s.pr.is_some() => {
                if let Screen::Workspace { tab, .. } = self.nav.screen {
                    self.select_tab(if tab == Tab::Conversation {
                        Tab::Changes
                    } else {
                        Tab::Conversation
                    });
                }
            }
            // `r` reloads the PR from GitHub, on any tab (T-121).
            KeyAction::Refresh => self.refresh_requested = true,
            // `d` is the sidebar's key (T-210, ⌘B is gone): it shows or
            // hides the sidebar, whose card scrolls through the AI summary
            // or the PR's description (T-212: nothing to unfold first).
            KeyAction::ReadDescription => {
                let show = !(self.sidebar_shown() || self.side_overlay);
                if self.sidebar_room() {
                    self.sidebar = show;
                } else {
                    self.side_overlay = show;
                }
            }
            KeyAction::ToggleSidebar => self.toggle_sidebar(),
            KeyAction::NextFile | KeyAction::PrevFile => self.go_file(a == KeyAction::NextFile),
            KeyAction::ExpandAbove => self.expand_current(Some(20)),
            KeyAction::ExpandGapAlt => self.expand_current(Some(100)),
            KeyAction::LoadFunction => self.expand_current(None),
            KeyAction::ExpandBelow => self.expand_below_current(20),
            KeyAction::CollapseContext => {
                if let Some(id) = self.current_hunk().map(|h| h.id.clone()) {
                    self.expand.remove(&id);
                    self.expand_below.remove(&id);
                }
            }
            KeyAction::NextChange | KeyAction::PrevChange => {
                let blocks: Vec<Vec<usize>> = self
                    .step_hunks()
                    .iter()
                    .map(|&k| diff::change_starts(&self.s.hunks[k].lines))
                    .collect();
                let forward = a == KeyAction::NextChange;
                if let Some((h, l)) = next_change(&blocks, (self.hunk_cur, self.line_cur), forward)
                {
                    self.hunk_cur = h;
                    self.line_cur = l;
                    self.ext_cur = None;
                }
            }
            KeyAction::GoTop => {
                self.hunk_cur = 0;
                self.line_cur = 0;
                self.ext_cur = None;
            }
            KeyAction::GoBottom => {
                self.hunk_cur = self.step_hunks().len().saturating_sub(1);
                self.line_cur = self.stops(self.hunk_cur).saturating_sub(1);
                self.ext_cur = None;
            }
            // `space`: a reviewed change opens and folds again; any other
            // change folds to its header row and opens again (user,
            // 2026-12-07).
            KeyAction::ToggleFold => {
                if let Some(id) = self.current_hunk().map(|h| h.id.clone()) {
                    let set = if self.approved.contains(&id) {
                        &mut self.unfolded
                    } else {
                        &mut self.folded
                    };
                    if !set.remove(&id) {
                        set.insert(id);
                    }
                }
                self.line_cur = self
                    .line_cur
                    .min(self.stops(self.hunk_cur).saturating_sub(1));
            }
            KeyAction::MoveDown => self.move_cursor(1),
            KeyAction::MoveUp => self.move_cursor(-1),
            KeyAction::OtherSide => self.switch_side(),
            KeyAction::HalfPageDown | KeyAction::HalfPageUp => {
                let half = (f32::from(self.scroll.bounds().size.height) / 2. / rows::LINE_H).max(1.)
                    as isize;
                let d = if a == KeyAction::HalfPageDown { 1 } else { -1 };
                for _ in 0..half {
                    self.move_cursor(d);
                }
            }
            KeyAction::Approve => self.mark_current_reviewed(),
            KeyAction::Comment => self.open_composer(),
            KeyAction::UndoApprove => {
                if let Some(id) = self.current_hunk().map(|h| h.id.clone()) {
                    let step = self.nav.step;
                    let before = self.step_fraction(step);
                    self.s.set_approved(&id, false);
                    if self.approved.remove(&id) {
                        let now = Instant::now();
                        self.fx.collapse.insert(id, (false, now));
                        self.fx.bar_from.insert(step, (before, now));
                    }
                }
            }
            // Handled in `dispatch` (it needs the context for the "no agent" toast).
            KeyAction::AskAgent => {}
            // esc closes the Ask panel first.
            KeyAction::Cancel if self.ask_open => {
                self.ask_open = false;
                self.fx.ask_dock = Some((false, Instant::now()));
            }
            KeyAction::Cancel | KeyAction::BackToQueue => self.nav.back(),
            _ => {}
        }
        self.follow = true;
    }

    /// esc on the queue filter: everything shows again.
    pub(super) fn drop_filter(&mut self) {
        self.queue.set_filter("");
        self.clear_filter = true;
        if self.composing == Some(Field::Filter) {
            self.composing = None;
            self.focus_field = Some(None);
        }
    }
}
