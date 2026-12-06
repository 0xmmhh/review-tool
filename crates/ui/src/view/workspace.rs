use super::*;

impl AppView {
    /// Title-bar tabs for the current navigation state.
    /// A click on a key of a diff row: put the cursor on that change and do
    /// what the key does (T-156).
    pub(super) fn row_action(&mut self, a: diffview::RowAction, cx: &mut Context<Self>) {
        use diffview::RowAction as R;
        let (h, key) = match a {
            R::Approve(h) => (h, KeyAction::Approve),
            R::Undo(h) => (h, KeyAction::UndoApprove),
            R::Comment(h) => (h, KeyAction::Comment),
            R::Toggle(h) => (h, KeyAction::ToggleFold),
            R::GapAbove(h) => (h, KeyAction::ExpandAbove),
            R::GapBelow(h) => (h, KeyAction::ExpandBelow),
        };
        if h != self.hunk_cur {
            self.hunk_cur = h;
            self.line_cur = 0;
            self.ext_cur = None;
        }
        self.dispatch(key, cx);
        cx.notify();
    }

    /// A click on a workspace tab: what its key does.
    pub(super) fn select_tab(&mut self, tab: Tab) {
        match tab {
            Tab::Changes => self.nav.set_tab(Tab::Changes),
            Tab::Conversation => self.workspace_key(KeyAction::ConversationTab),
            Tab::Verdict => self.workspace_key(KeyAction::VerdictTab),
        }
    }

    /// Shared top edge for the workspace and the Ask card, below Windows chrome.
    pub(super) fn workspace_top_inset(&self) -> f32 {
        if chrome::pc_chrome() {
            chrome::CAPTION_H + 4.
        } else {
            12.
        }
    }

    fn render_folder_tabs(&self, tab: Tab, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        div()
            .flex_none()
            .flex()
            .items_end()
            .children(
                [Tab::Changes, Tab::Conversation]
                    .into_iter()
                    .enumerate()
                    .map(|(index, x)| {
                        let active = x == tab || (x == Tab::Changes && tab == Tab::Verdict);
                        let enabled = x != Tab::Conversation || self.s.pr.is_some();
                        div()
                            .id(("folder-tab", index))
                            .flex_none()
                            .px(px(14.))
                            .py(px(7.))
                            .rounded_t(px(crate::settings::rr(9.)))
                            .border_1()
                            .border_color(rgba(t.colors.hairline_strong))
                            // The open tab has no bottom edge: it runs into the
                            // box below. The others keep it and stay behind.
                            .when(active, |d| d.border_b_0().pb(px(8.)))
                            .bg(rgb(if active {
                                t.colors.surface
                            } else {
                                t.colors.sunken2
                            }))
                            .text_color(rgb(if active {
                                t.colors.ink
                            } else if enabled {
                                t.colors.muted
                            } else {
                                t.colors.faint
                            }))
                            .child(x.label())
                            .when(enabled, |d| {
                                d.cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_tab(x);
                                        cx.notify();
                                    }))
                            })
                            .when(!enabled, |d| {
                                d.tooltip(components::tooltip(
                                    t,
                                    "Conversation is only available for GitHub pull requests",
                                    None,
                                ))
                            })
                    }),
            )
            // The box's top edge, right of the tabs.
            .child(
                div()
                    .flex_1()
                    .border_b_1()
                    .border_color(rgba(t.colors.hairline_strong)),
            )
    }

    pub(super) fn render_workspace(&self, tab: Tab, cx: &mut Context<Self>) -> gpui::Div {
        let step = self.nav.step;
        let main = match tab {
            Tab::Changes => self.render_changes(step, cx),
            Tab::Conversation => self.render_conversation(),
            Tab::Verdict => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div().flex_none().child(
                        components::button(
                            &self.theme,
                            "back-to-code",
                            ButtonKind::Secondary,
                            None,
                            "Back to code",
                            Some(&self.kl(KeyAction::Cancel)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.select_tab(Tab::Changes);
                            cx.notify();
                        })),
                    ),
                )
                .child(div().flex_1().min_h_0().child(self.render_verdict())),
        };
        // M12: the new tab's column fades in.
        // It starts at 40 % and 8 px low, not from nothing: Tab is pressed
        // often, and a blank column between two tabs read as a blink (T-127).
        let main = match self.fx.tab_change {
            Some(start) => {
                let p = eased(start, motion::dur::CONTENT, Instant::now());
                div()
                    .relative()
                    .top(px(8. * (1. - p)))
                    .opacity(0.4 + 0.6 * p)
                    .size_full()
                    .child(main)
            }
            None => main,
        };
        let tabs = self.render_folder_tabs(tab, cx);
        div()
            .relative()
            .flex()
            .size_full()
            .map(|d| {
                let shown = self.sidebar_shown();
                match self.fx.side_slide {
                    // Width and the two faces change together: the sidebar
                    // fades out as the rail fades in, or the other way round.
                    Some(start) => {
                        let p = eased(start, side_slide_dur(shown), Instant::now());
                        let (from, to) = if shown {
                            (RAIL_W, self.sidebar_w())
                        } else {
                            (self.sidebar_w(), RAIL_W)
                        };
                        let side_alpha = if shown { p } else { 1. - p };
                        d.child(
                            div()
                                .relative()
                                .flex_none()
                                .h_full()
                                .w(px(from + (to - from) * p))
                                .overflow_hidden()
                                .child(
                                    self.render_sidebar(step, cx)
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .opacity(side_alpha),
                                )
                                .child(
                                    self.render_rail(step, cx)
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .opacity(1. - side_alpha),
                                ),
                        )
                    }
                    None if shown => d.child(self.render_sidebar(step, cx)),
                    None => d.child(self.render_rail(step, cx)),
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px(px(12.))
                    .pt(px(self.workspace_top_inset()))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .child(tabs)
                            .child(crate::transitions::probe(&self.tabs_spot)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .rounded_b(px(card_radius()))
                            .border_1()
                            // The top edge is drawn by the tabs (no line
                            // under the open one).
                            .border_t_0()
                            .border_color(rgba(self.theme.colors.hairline_strong))
                            .bg(rgb(self.theme.colors.surface))
                            .p(px(8.))
                            .child(main),
                    ),
            )
            // No room beside the diff: the sidebar opens over it; a click
            // outside, esc or picking a step closes it (T-134). It covers the
            // rail too: beside it, the steps and buttons showed twice (T-208).
            .when(self.side_overlay && !self.sidebar_shown(), |d| {
                d.child(
                    div()
                        .id("side-backdrop")
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h_full()
                        .bg(rgba(components::with_alpha(self.theme.colors.sunken, 0x66)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.side_overlay = false;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h_full()
                        .bg(rgb(self.theme.colors.surface))
                        .border_r_1()
                        .border_color(rgba(self.theme.colors.hairline_strong))
                        .shadow_lg()
                        .child(self.render_sidebar(step, cx)),
                )
            })
            // The Ask panel docks on the right; the diff narrows (D). With
            // no room for both, it lies over the diff instead (T-116).
            .map(|d| {
                let over = self.ask_overlays();
                match self.ask_morph(Instant::now()) {
                    // M8: the column makes room while the pill grows into
                    // the panel above it.
                    Some(p) if !over => d.child(div().flex_none().w(px(ASK_W * p))),
                    Some(_) => d,
                    None if over => d.when(self.ask_open, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .h_full()
                                .w(px(ASK_W))
                                // The panel is glass; over the diff it needs a
                                // solid layer or the text underneath shows
                                // through (T-126).
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(self.ask_top()))
                                        .bottom(px(12.))
                                        .left_0()
                                        .right(px(12.))
                                        .rounded(px(card_radius()))
                                        .bg(rgb(self.theme.colors.surface)),
                                )
                                .child(self.render_ask()),
                        )
                    }),
                    None => d.when(self.ask_open, |d| d.child(self.render_ask())),
                }
            })
            .relative()
            .child(crate::transitions::probe(&self.ws_spot))
            .children(self.render_ask_morph(Instant::now()))
    }

    /// Per frame: start a cursor-follow scroll if asked, then advance it.
    pub(super) fn tick_motion(&mut self, window: &mut Window) {
        let now = std::time::Instant::now();
        self.history.observe(&self.nav.screen, &self.open);
        if self.desc_draft.as_ref().is_some_and(|d| {
            d.born
                .iter()
                .any(|b| now.duration_since(*b) < motion::dur::CONTENT)
        }) {
            window.request_animation_frame();
        }
        if self
            .fx
            .composer_out
            .is_some_and(|s| now.duration_since(s) >= motion::dur::CONTENT)
        {
            self.close_composer();
        }
        // A jump to a note: aim at the middle each frame until the layout
        // has caught up with the step change or unfold.
        if self.center_note > 0 {
            self.center_note -= 1;
            self.follow = false;
            if let Some(target) = self.note_center_offset() {
                self.smooth.to(&self.scroll, -target, now);
            }
            window.request_animation_frame();
        }
        if self.follow {
            self.follow = false;
            if let Some(line_top) = self.cursor_line_top() {
                // Keep an open composer under the line in view too (T-118).
                let composer =
                    self.composer_at == Some((self.nav.step, self.hunk_cur, self.line_cur));
                let target = motion::follow_offset(
                    self.smooth.heading(&self.scroll),
                    line_top,
                    rows::LINE_H + if composer { rows::COMPOSER_H } else { 0. },
                    f32::from(self.scroll.bounds().size.height),
                    f32::from(self.scroll.max_offset().y),
                    0.25,
                );
                self.smooth.to(&self.scroll, target, now);
            }
        }
        // A toast fades in and out: keep frames coming for both ends (T-127).
        if let Some((_, at)) = self.toast.as_ref() {
            let up = if self.toast_error { TOAST_ERROR } else { TOAST };
            let since = now.saturating_duration_since(*at);
            if since < motion::dur::MICRO + Duration::from_millis(30)
                || (since < up && up - since < Duration::from_millis(200))
            {
                window.request_animation_frame();
            }
        }
        let scrolling = self.smooth.tick(&self.scroll, now);
        // M9: the "Thinking…" pulse keeps frames coming while the agent works.
        let moving = scrolling || self.fx.active(now) || (self.ask_open && self.ask_running());
        let seen_pending = self.track_seen();
        if std::env::var_os("REVIEW_PROFILE").is_some()
            && let Some(line_top) = self.cursor_line_top()
        {
            let offset = f32::from(self.scroll.offset().y);
            let cards = self.card_models(self.nav.step);
            let viewport = self.scroll.bounds();
            let layout: Vec<String> = (0..cards.len())
                .filter_map(|c| {
                    let b = self.scroll.bounds_for_item(c)?;
                    Some(format!(
                        "{}:{:.0}+{:.0}/{:.0}",
                        c,
                        f32::from(b.top() - viewport.top()),
                        f32::from(b.size.height),
                        cards[c].header_h() + cards[c].body_height()
                    ))
                })
                .collect();
            eprintln!("review: cards {}", layout.join(" "));
            eprintln!(
                "review: follow line={} cursor_y={:.0} offset={:.0} heading={:.0} view_h={:.0} max={:.0}",
                self.line_cur,
                line_top + offset,
                offset,
                self.smooth.heading(&self.scroll),
                f32::from(self.scroll.bounds().size.height),
                f32::from(self.scroll.max_offset().y)
            );
        }
        if moving || seen_pending {
            window.request_animation_frame();
        }
    }
}
