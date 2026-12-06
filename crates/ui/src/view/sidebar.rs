use super::*;

impl AppView {
    /// A back / forward arrow (sidebar toolbar and rail); greyed out when
    /// there is nowhere to go.
    pub(super) fn history_button(
        &self,
        id: &'static str,
        icon: Icon,
        on: bool,
        d: isize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = &self.theme;
        chrome::no_drag(
            div()
                .id(id)
                .p(px(5.))
                .rounded(px(crate::settings::rr(6.)))
                .when(on, |d| {
                    d.cursor_pointer()
                        .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.history_go(d, cx);
                }))
                .child(components::icon(
                    icon,
                    18.,
                    if on { t.colors.muted } else { t.colors.faint },
                ))
                .opacity(if on { 1. } else { 0.45 }),
        )
    }

    /// The sidebar's arrows: `-1` back, `1` forward.
    pub(super) fn history_go(&mut self, d: isize, cx: &mut Context<Self>) {
        if let Some(screen) = self.history.target(d, &self.open).cloned() {
            self.history.pos = (self.history.pos as isize + d) as usize;
            self.nav.screen = screen;
            cx.notify();
        }
    }

    pub(super) fn go_to_queue(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.nav.screen, Screen::Queue) {
            self.nav.screen = Screen::Queue;
        }
        cx.notify();
    }

    /// Room for the full sidebar beside the diff (and the Ask panel).
    pub(super) fn sidebar_room(&self) -> bool {
        let ask = self.ask_open || self.fx.ask_dock.is_some();
        !self.narrow && !(ask && self.win_w - self.sidebar_w() - ASK_W < MAIN_MIN_W)
    }

    /// The full sidebar, not the rail: wanted (⌘B) and room for it.
    pub(super) fn sidebar_shown(&self) -> bool {
        self.sidebar && self.sidebar_room()
    }

    /// ⌘B and the rail's button: show or hide the sidebar beside the diff, or,
    /// with no room for that, open it over the diff and close it again
    /// (T-134: the button used to do nothing in a narrow window).
    pub(super) fn toggle_sidebar(&mut self) {
        if self.sidebar_room() {
            self.sidebar = !self.sidebar;
        } else {
            self.side_overlay = !self.side_overlay;
        }
    }

    /// The sidebar's width for this window (T-120).
    pub(super) fn sidebar_w(&self) -> f32 {
        (self.win_w * 0.27).clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W)
    }

    /// `login`'s GitHub picture, or the letter avatar until it is downloaded.
    pub(super) fn user_avatar(&self, login: &str, size: f32) -> gpui::Div {
        match self.avatars.path(login) {
            Some(path) => div()
                .flex_none()
                .size(px(size))
                .child(gpui::img(path).size(px(size)).rounded_full()),
            None => components::avatar(&self.theme, login, size, queue::repo_color(login)),
        }
    }

    /// `login` as a rounded square: the GitHub picture, or two letters on a
    /// neutral tile until it is downloaded.
    pub(super) fn user_tile(&self, login: &str, size: f32) -> gpui::Div {
        let t = &self.theme;
        let radius = crate::settings::rr(10.);
        match self.avatars.path(login) {
            Some(path) => div()
                .flex_none()
                .size(px(size))
                .child(gpui::img(path).size(px(size)).rounded(px(radius))),
            None => div()
                .flex_none()
                .size(px(size))
                .rounded(px(radius))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_hover))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px((size * 0.38).round()))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(t.colors.muted))
                .child(login.chars().take(2).collect::<String>().to_uppercase()),
        }
    }

    /// Download the pictures asked for while rendering, then redraw.
    pub(super) fn fetch_avatars(&self, cx: &mut Context<Self>) {
        let wanted = self.avatars.take_wanted();
        if wanted.is_empty() {
            return;
        }
        let job = cx.background_executor().spawn(async move {
            wanted
                .into_iter()
                .map(|login| {
                    let path = crate::avatars::fetch(&login);
                    (login, path)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let got = job.await;
            let _ = this.update(cx, |view, cx| {
                for (login, path) in got {
                    view.avatars.loaded(&login, path);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Workspace sidebar (v1-03): back row, PR meta, title, description card,
    /// tabs, step count, the step list and the "From" footer.
    pub(super) fn render_sidebar(&self, step: usize, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let now = Instant::now();
        let prog = self.progress();
        let steps = self
            .s
            .steps
            .iter()
            .enumerate()
            .map(|(i, st)| {
                let cur = i == step;
                let (done, total) = self.step_done(i);
                let complete = done == total && total > 0;
                let file = step_files(&self.s, i);
                let marks = self.step_marks(i);
                // M7: the highlight cross-fades from the old step to the new one.
                let hl = match self.fx.step_change {
                    Some((prev, start)) => {
                        let p = eased(start, motion::dur::CONTENT, now);
                        if cur {
                            p
                        } else if i == prev {
                            1. - p
                        } else {
                            0.
                        }
                    }
                    None => f32::from(u8::from(cur)),
                };
                let fade =
                    |c: u32, a: f32| (c & 0xffff_ff00) | ((c & 0xff) as f32 * a).round() as u32;
                // M6: the bar fills from where it was.
                let frac = match self.fx.bar_from.get(&i) {
                    Some(&(from, start)) => {
                        motion::lerp(from, self.step_fraction(i), eased(start, BAR_FILL, now))
                    }
                    None => self.step_fraction(i),
                };
                div()
                    .id(("step", i))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.go_step(i as isize - this.nav.step as isize);
                        cx.notify();
                    }))
                    .flex()
                    .gap(px(12.))
                    .px(px(10.))
                    .pt(px(10.))
                    .pb(px(8.))
                    .rounded(px(crate::settings::rr(10.)))
                    .border_1()
                    .bg(rgba(fade(t.colors.glass_subtle, hl)))
                    .border_color(rgba(fade(t.colors.hairline_strong, hl)))
                    .child(
                        div()
                            .mt(px(6.))
                            .size(px(22.))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(crate::components::fs(13.))
                            .bg(rgba(components::with_alpha(
                                t.colors.accent,
                                (255. * hl).round() as u8,
                            )))
                            .text_color(rgba(diffview::mix_rgba(
                                components::with_alpha(
                                    if complete {
                                        t.colors.success
                                    } else {
                                        t.colors.muted
                                    },
                                    0xff,
                                ),
                                0xffffffff,
                                hl,
                            )))
                            .child(if complete {
                                "✓".to_string()
                            } else {
                                (i + 1).to_string()
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div().flex().items_center().gap(px(8.)).child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(crate::components::fs(16.))
                                        .child(step_title(&st.title)),
                                ),
                            )
                            // "2 of 5 reviewed" and the step's marks share a
                            // line: a dot and a count per kind, the words in
                            // the tooltip, so comments still fit beside notes.
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(crate::components::fs(13.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_color(rgb(t.colors.muted))
                                            .child(step_subtitle(&st.title, &file, done, total)),
                                    )
                                    .when(!marks.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .id(("step-marks", i))
                                                .flex_none()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .children(marks.iter().map(|m| {
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(3.))
                                                        .text_color(rgb(m.color))
                                                        .child(if m.comment {
                                                            components::icon(
                                                                Icon::MessageSquare,
                                                                12.,
                                                                m.color,
                                                            )
                                                            .into_any_element()
                                                        } else {
                                                            div()
                                                                .size(px(7.))
                                                                .rounded_full()
                                                                .bg(rgb(m.color))
                                                                .into_any_element()
                                                        })
                                                        .child(m.count.to_string())
                                                })),
                                        )
                                    }),
                            )
                            .child(div().mt(px(6.)).child(components::progress_bar(t, frac))),
                    )
            })
            .collect::<Vec<_>>();
        div()
            .w(px(self.sidebar_w()))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgba(t.colors.panel))
            .border_r_1()
            .border_color(rgba(t.colors.hairline))
            // The row beside the traffic lights: sidebar toggle (⌘B), then
            // back and forward through the screens visited.
            .child({
                let can_back = self.history.target(-1, &self.open).is_some();
                let can_fwd = self.history.target(1, &self.open).is_some();
                div()
                    .h(px(chrome::TITLEBAR_HEIGHT + 6.))
                    // Room for the traffic lights, which only a Mac has.
                    .pl(px(if cfg!(target_os = "macos") { 86. } else { 12. }))
                    .pr(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(chrome::no_drag(
                        div()
                            .id("collapse-sidebar")
                            .cursor_pointer()
                            .p(px(5.))
                            .rounded(px(crate::settings::rr(6.)))
                            .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.side_overlay {
                                    this.side_overlay = false;
                                } else {
                                    this.sidebar = false;
                                }
                                cx.notify();
                            }))
                            .child(components::icon(Icon::PanelLeft, 18., t.colors.muted)),
                    ))
                    .child(div().w(px(8.)))
                    .child(self.history_button("nav-back", Icon::ArrowLeft, can_back, -1, cx))
                    .child(self.history_button("nav-forward", Icon::ArrowRight, can_fwd, 1, cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .px(px(6.))
                    .pt(px(4.))
                    .pb(px(8.))
                    .children(self.sidebar_intro().into_iter().enumerate().map(|(i, d)| {
                        let (o, dy) = self.ws_block(i, now);
                        let d = d.relative().top(px(dy)).opacity(o);
                        // The title: the hero lands here (M3) and stands
                        // in for it until then.
                        if i == 1 {
                            d.when(self.fx.hero.is_some(), |d| d.opacity(0.))
                                .child(crate::transitions::probe(&self.side_title_spot))
                        } else {
                            d
                        }
                    }))
                    .child(
                        div()
                            .relative()
                            .top(px(self.ws_block(4, now).1))
                            .opacity(self.ws_block(4, now).0)
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(crate::components::fs(14.))
                                    .text_color(rgb(t.colors.muted))
                                    .child(prog.counter()),
                            )
                            // Shows or hides the key bar under the diff, at
                            // once (user, 2026-12-06; was "Keys ?", the sheet).
                            .child(
                                div()
                                    .id("keys-help")
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .cursor_pointer()
                                    .text_size(crate::components::fs(13.))
                                    .text_color(rgb(t.colors.faint))
                                    .hover(|d| d.text_color(rgb(t.colors.muted)))
                                    .child("Help")
                                    .child(self.keycap(&self.kl(KeyAction::ToggleKeyBar)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dispatch(KeyAction::ToggleKeyBar, cx);
                                    })),
                            ),
                    )
                    // Overall progress under the steps header (C.1 item 6).
                    .child(
                        div()
                            .px(px(6.))
                            .mt(px(-6.))
                            .child(components::progress_bar(t, prog.fraction() as f32)),
                    )
                    .child(
                        div()
                            .id("steps")
                            .relative()
                            .top(px(self.ws_block(5, now).1))
                            .opacity(self.ws_block(5, now).0)
                            .track_scroll(&self.steps_scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .children(steps),
                    ),
            )
            // Who you are, under a line: a small picture and the name. The name
            // will become a button (account, sign out) later.
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(rgba(t.colors.hairline))
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when_some(self.viewer.clone(), |d, me| {
                        d.child(self.user_tile(&me, 26.)).child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.ink))
                                .child(me),
                        )
                    })
                    .when(self.viewer.is_none() && self.s.pr.is_none(), |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(crate::components::fs(13.))
                                .text_color(rgb(t.colors.faint))
                                .child(format!("From {}", home_relative(&self.s.repo))),
                        )
                    }),
            )
    }

    /// The collapsed sidebar (T-112): back to the queue, one dot per step
    /// (number, ✓ when done, mint when current; click to go there) and the
    /// button that opens the sidebar again.
    pub(super) fn render_rail(&self, step: usize, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let steps = self.s.steps.iter().enumerate().map(|(i, _)| {
            let (done, total) = self.step_done(i);
            let complete = done == total && total > 0;
            let cur = i == step;
            div()
                .id(("rail-step", i))
                .cursor_pointer()
                .size(px(28.))
                .flex_none()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(crate::components::fs(13.))
                .when(cur, |d| {
                    d.bg(rgb(t.colors.accent))
                        .text_color(rgb(t.colors.brand_fg))
                })
                .when(!cur, |d| {
                    d.text_color(rgb(if complete {
                        t.colors.success
                    } else {
                        t.colors.muted
                    }))
                    .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.go_step(i as isize - this.nav.step as isize);
                    cx.notify();
                }))
                .child(if complete && !cur {
                    "✓".to_string()
                } else {
                    (i + 1).to_string()
                })
        });
        let steps: Vec<_> = steps.collect();
        let icon_button = |id: &'static str, icon: Icon, tip: &'static str, key: Option<String>| {
            div()
                .id(id)
                .tooltip(components::tooltip(t, tip, key.as_deref()))
                .cursor_pointer()
                .p(px(6.))
                .rounded(px(crate::settings::rr(8.)))
                .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                .child(components::icon(icon, 16., t.colors.muted))
        };
        div()
            .w(px(RAIL_W))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .pt(px(chrome::TITLEBAR_HEIGHT + 10.))
            .pb(px(12.))
            .bg(rgba(t.colors.panel))
            .border_r_1()
            .border_color(rgba(t.colors.hairline))
            .child(chrome::no_drag(
                icon_button(
                    "rail-open",
                    Icon::PanelLeft,
                    "Show the sidebar",
                    Some(self.keymap.label(KeyAction::ReadDescription)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.sidebar_room() {
                        this.sidebar = true;
                    } else {
                        this.side_overlay = true;
                    }
                    cx.notify();
                })),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(self.history_button(
                        "rail-back",
                        Icon::ArrowLeft,
                        self.history.target(-1, &self.open).is_some(),
                        -1,
                        cx,
                    ))
                    .child(self.history_button(
                        "rail-forward",
                        Icon::ArrowRight,
                        self.history.target(1, &self.open).is_some(),
                        1,
                        cx,
                    )),
            )
            .child(
                div()
                    .w(px(24.))
                    .h(px(1.))
                    .bg(rgba(t.colors.hairline_strong)),
            )
            .child(
                div()
                    .id("rail-steps")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .children(steps),
            )
    }

    /// The agent's intro in the sidebar card, when it wrote one (T-114).
    pub(super) fn sidebar_summary(&self) -> Option<gpui::Div> {
        let t = &self.theme;
        if self.s.summary.is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(crate::components::fs(12.))
                        .text_color(rgb(t.colors.faint))
                        .child(components::agent_icon(t, &agent_name(), 12.))
                        .child("AI summary"),
                )
                .child(self.sidebar_text(&self.s.summary, self.summary_open, true)),
        )
    }

    /// Markdown in the sidebar card that `d` opens in place (T-114) and
    /// folds again: the AI summary, or the PR's own description when the
    /// agent wrote none (T-207). Open, it scrolls with a slim thumb.
    fn sidebar_text(&self, md: &str, open: bool, notes: bool) -> gpui::Div {
        let t = &self.theme;
        // The thumb sits over the body's right edge; the body keeps a
        // little room so text never runs under it.
        div()
            .relative()
            .child(
                div()
                    .id("sidebar-summary-body")
                    .line_height(crate::components::fs(21.))
                    .max_h(px(if open {
                        (self.win_h * 0.22).min(176.)
                    } else {
                        (self.win_h * 0.12).min(84.)
                    }))
                    .when(open, |d| {
                        d.track_scroll(&self.summary_scroll)
                            .overflow_y_scroll()
                            .pr(px(8.))
                    })
                    .when(!open, |d| d.overflow_hidden())
                    .child(self.render_markdown(&markdown::parse(md)))
                    .when(open && notes, |d| {
                        d.children(self.render_note_overview(&self.s))
                    }),
            )
            .when(open, |d| {
                d.children(components::scroll_thumb(t, &self.summary_scroll))
            })
    }

    /// Whether `d` opens text in the sidebar card rather than going back to
    /// the description page: there is an AI summary or a PR description.
    pub(super) fn sidebar_has_text(&self) -> bool {
        !self.s.summary.is_empty()
            || self
                .s
                .pr
                .as_ref()
                .is_some_and(|d| !markdown::excerpt(&d.body).is_empty())
    }

    /// Top of the sidebar (v1-03): PR meta, title and description excerpt;
    /// for a local review the repo, branch and diff target.
    pub(super) fn sidebar_intro(&self) -> [gpui::Div; 3] {
        let t = &self.theme;
        let title = |text: String| {
            div()
                .px(px(6.))
                .text_size(crate::components::fs(20.))
                .line_height(crate::components::fs(25.))
                .font_weight(gpui::FontWeight::BOLD)
                // A 256-character title would push the step list off the
                // sidebar (T-123); the description page shows it whole.
                .line_clamp(4)
                .text_ellipsis()
                .child(text)
        };
        // `read` adds "Read the description": not under the AI summary,
        // which stands on its own (`d` still opens the description).
        let card = |summary: gpui::Div, read: bool| {
            div().child(
                div()
                    .rounded(px(crate::settings::rr(10.)))
                    .bg(rgba(t.colors.glass_subtle))
                    .border_1()
                    .border_color(rgba(t.colors.hairline))
                    .px(px(12.))
                    .py(px(9.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(crate::components::fs(15.))
                    .child(summary.text_color(rgb(t.colors.muted)))
                    .when(read, |d| {
                        d.child(
                            div()
                                .id("read-description")
                                .cursor_pointer()
                                .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                                .on_click(|_, w, cx| {
                                    w.dispatch_action(Box::new(ReadDescriptionAct), cx)
                                })
                                .flex()
                                .justify_between()
                                .items_center()
                                .child(div().text_color(rgb(t.colors.brand)).child(
                                    if self.desc_open && self.s.summary.is_empty() {
                                        "Show less"
                                    } else {
                                        "Read the description"
                                    },
                                ))
                                // A key that reads as a button: brand outline and tint,
                                // visible on every theme's card colour. Shown only
                                // where `d` does the same as the link (T-210).
                                .when(self.sidebar_has_text() && !self.desc_open, |d| {
                                    d.child(
                                        components::keycap(
                                            &self.theme,
                                            self.kl(KeyAction::ReadDescription),
                                        )
                                        .border_color(rgba(components::with_alpha(
                                            t.colors.brand,
                                            0xb0,
                                        )))
                                        .bg(rgba(components::with_alpha(t.colors.brand, 0x26)))
                                        .text_color(rgb(t.colors.brand)),
                                    )
                                }),
                        )
                    }),
            )
        };
        let meta = div()
            .px(px(6.))
            .flex()
            .gap_2()
            .items_center()
            .text_size(crate::components::fs(15.));
        match &self.s.pr {
            Some(d) => {
                let excerpt = markdown::excerpt(&d.body);
                [
                    // The number, state and author are on the description
                    // page; only the importance mark stays (T-144).
                    meta.map(|d| match self.s.importance() {
                        agent::style::Importance::Normal => d.hidden(),
                        agent::style::Importance::Important => {
                            d.child(pill(t, "Important", t.colors.note_fg))
                        }
                        agent::style::Importance::Critical => {
                            d.child(pill(t, "Critical", t.colors.deletion))
                        }
                    }),
                    title(queue::plain_title(&d.title)),
                    match self.sidebar_summary() {
                        Some(summary) => card(summary, false),
                        None if excerpt.is_empty() => card(
                            div()
                                .text_color(rgb(t.colors.faint))
                                .child("No description provided."),
                            true,
                        ),
                        // `d` opens the PR's own description here (T-207).
                        None if self.desc_open => {
                            card(self.sidebar_text(&d.body, true, false), true)
                        }
                        None => card(
                            div()
                                .line_height(crate::components::fs(21.))
                                .line_clamp(2)
                                .text_ellipsis()
                                .child(excerpt),
                            true,
                        ),
                    },
                ]
            }
            None => [
                meta.child(
                    div()
                        .text_color(rgb(t.colors.faint))
                        .child(self.s.repo_name.clone()),
                )
                .child(pill(t, "Local", t.colors.success)),
                title(self.s.branch.clone()),
                match self.sidebar_summary() {
                    Some(summary) => card(summary, false),
                    None => card(
                        div().child(format!(
                            "{}, {}",
                            home_relative(&self.s.repo),
                            self.s.target
                        )),
                        true,
                    ),
                },
            ],
        }
    }
}
