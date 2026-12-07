use super::*;

/// Space under the description card for the floating start bar.
const DESC_BAR_ROOM: f32 = 72.;

impl AppView {
    /// The band under the description card for the floating start bar: its
    /// measured height (two rows when the plan failed and the window is
    /// narrow) plus a gap, at least one row (T-217: the pill sat on the card).
    fn desc_bar_room(&self) -> f32 {
        let bar = self
            .desc_bar_spot
            .get()
            .map_or(0., |b| f32::from(b.size.height));
        DESC_BAR_ROOM.max(bar + 28.)
    }
}

impl AppView {
    /// `gd`: the agent drafts the description of your own PR (T-114). The
    /// draft streams into an editor on the description page; ⌘↵ saves it.
    pub(super) fn draft_description(&mut self, cx: &mut Context<Self>) {
        let pr = match &self.open {
            Some(Target::Pr(p)) => p.clone(),
            _ => {
                return self.show_toast(
                    "Only a GitHub pull request has a description to write".into(),
                    cx,
                );
            }
        };
        let Some(d) = self.detail.as_ref().filter(|d| d.pr == pr) else {
            return self.show_toast("Wait for the pull request to load".into(), cx);
        };
        if !d.viewer_is_author {
            let msg = format!(
                "Only the author can rewrite the description (this PR is by {})",
                d.author
            );
            return self.show_toast(msg, cx);
        }
        if self.desc_draft.as_ref().is_some_and(|d| d.writing) {
            return;
        }
        let session = if self.s.pr.as_ref().is_some_and(|x| x.pr == pr) {
            Some(&self.s)
        } else {
            match &self.prepare {
                Prepare::Ready(p, s) if *p == pr => Some(&**s),
                _ => None,
            }
        };
        let Some(session) = session else {
            return self.show_toast("Wait for the checkout to finish".into(), cx);
        };
        let (style, rules) = crate::settings::desc_style();
        let prompt =
            agent::describe::description_prompt(&session.plan_request(), &d.body, style, &rules);
        let cwd = session.repo.clone();
        if matches!(self.nav.screen, Screen::Workspace { .. }) {
            self.nav.read_description();
        }
        self.desc_draft = Some(DescDraft {
            pr: pr.clone(),
            writing: true,
            saving: false,
            error: None,
            write: false,
            text: String::new(),
            born: Vec::new(),
        });
        self.fill_desc = Some(String::new());
        self.desc_scroll.set_offset(gpui::point(px(0.), px(0.)));
        let text: Arc<Mutex<String>> = Arc::default();
        let done: Arc<Mutex<Option<Result<String, String>>>> = Arc::default();
        let (tx, fin, cancel) = (text.clone(), done.clone(), self.desc_cancel.clone());
        std::thread::spawn(move || {
            let run = || -> Result<String, String> {
                let client =
                    agent::acp::AcpClient::spawn(&crate::settings::agent_cmd(), &cwd, login_path())
                        .map_err(|e| e.0)?;
                let session = client.new_session(&cwd).map_err(|e| e.0)?;
                if let Ok(mut c) = cancel.lock() {
                    *c = Some(client.canceller(&session));
                }
                client
                    .prompt(&session, &prompt, |u| {
                        let Ok(mut s) = tx.lock() else {
                            return;
                        };
                        match u {
                            agent::acp::Update::Text(t) => s.push_str(&t),
                            // Text before a tool call is the agent narrating
                            // ("drafting your description…"), not the draft.
                            agent::acp::Update::Tool { .. } => s.clear(),
                            _ => {}
                        }
                    })
                    .map_err(|e| e.0)
            };
            let result = run();
            if let Ok(mut d) = fin.lock() {
                *d = Some(result);
            }
        });
        // Show the draft as it streams in, 10 times a second.
        cx.spawn(async move |this, cx| {
            let mut shown = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let stop = this.update(cx, |view, cx| {
                    // Thrown away (esc) or replaced by a newer draft.
                    let Some(draft) = view.desc_draft.as_mut().filter(|d| d.pr == pr && d.writing)
                    else {
                        return true;
                    };
                    let result = done.lock().ok().and_then(|mut d| d.take());
                    let now = text.lock().map(|t| t.clone()).unwrap_or_default();
                    // The stream renders as markdown, block by block; the
                    // page follows it down unless you scrolled up (T-115).
                    if now.len() != shown || result.is_some() {
                        shown = now.len();
                        draft.show(agent::describe::clean(&now), Instant::now());
                        if matches!(view.nav.screen, Screen::Description { .. })
                            && matches!(&view.open, Some(Target::Pr(open)) if *open == pr)
                        {
                            let s = &view.desc_scroll;
                            let left = f32::from(s.max_offset().y) + f32::from(s.offset().y);
                            if left < 200. {
                                s.scroll_to_bottom();
                            }
                        }
                    }
                    // Also keeps the "writing…" shimmer moving.
                    cx.notify();
                    let Some(result) = result else {
                        return false;
                    };
                    draft.writing = false;
                    match result {
                        Err(e) => draft.error = Some(e),
                        Ok(_) if now.trim().is_empty() => {
                            draft.error = Some(format!("{} wrote nothing", agent_name()));
                        }
                        Ok(_) => view.fill_desc = Some(draft.text.clone()),
                    }
                    cx.notify();
                    true
                });
                if stop.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The draft's Write tab: the editor, focused.
    pub(super) fn desc_to_write(&mut self) {
        if let Some(d) = self.desc_draft.as_mut() {
            d.write = true;
            self.composing = Some(Field::Description);
            self.focus_field = Some(Some(Field::Description));
        }
    }

    /// The draft's Preview tab: what you wrote, rendered.
    pub(super) fn desc_to_preview(&mut self, cx: &mut Context<Self>) {
        let text = self
            .desc_field
            .as_ref()
            .map(|f| f.read(cx).value().to_string())
            .unwrap_or_default();
        if let Some(d) = self.desc_draft.as_mut() {
            d.write = false;
            d.born.clear();
            d.show(text, Instant::now());
        }
        self.composing = None;
        self.focus_field = Some(None);
    }

    /// esc on the description page: drop the draft (and stop the agent).
    pub(super) fn discard_description(&mut self) {
        if let Some(c) = self.desc_cancel.lock().ok().and_then(|mut c| c.take()) {
            c.cancel();
        }
        self.desc_draft = None;
        if self.composing == Some(Field::Description) {
            self.composing = None;
            self.focus_field = Some(None);
        }
    }

    /// ⌘↵ in the draft: replace the PR's description on GitHub.
    pub(super) fn save_description(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.desc_draft.as_mut().filter(|d| !d.writing && !d.saving) else {
            return;
        };
        let body = self
            .desc_field
            .as_ref()
            .map(|f| f.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if body.is_empty() {
            draft.error = Some("The description is empty".into());
            return;
        }
        draft.saving = true;
        draft.error = None;
        let pr = draft.pr.clone();
        let (job_pr, job_body) = (pr.clone(), body.clone());
        let job = cx
            .background_executor()
            .spawn(async move { GithubRest::new(SystemRunner).update_pr_body(&job_pr, &job_body) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(()) => {
                        for d in [view.detail.as_mut(), view.s.pr.as_mut()]
                            .into_iter()
                            .flatten()
                        {
                            if d.pr == pr {
                                d.body = body.clone();
                            }
                        }
                        view.discard_description();
                        view.show_toast("Saved the description on GitHub".into(), cx);
                    }
                    Err(e) => {
                        if let Some(d) = view.desc_draft.as_mut() {
                            d.saving = false;
                            d.error = Some(format!("Could not save: {e}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// PR description (v1-02): one tall glass sheet in the middle, with the
    /// floating "planned N steps / Start the review" bar at the bottom.
    pub(super) fn render_description(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        if let Some(Target::Pr(pr)) = &self.open {
            return self.render_pr_description(pr, cx);
        }
        let s = &self.s;
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(42.))
            .pb(px(self.desc_bar_room()))
            .child(
                self.card()
                    .w_full()
                    .max_w(px(840.))
                    .flex_initial()
                    .min_h_0()
                    .id("local-description")
                    .track_scroll(&self.desc_scroll)
                    .overflow_y_scroll()
                    .px(px(28.))
                    .py(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .text_size(crate::components::fs(15.))
                    .line_height(crate::components::fs(22.))
                    .child(
                        div()
                            .relative()
                            .text_size(crate::components::fs(30.))
                            .line_height(crate::components::fs(38.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(s.branch.clone())
                            .child(crate::transitions::probe(&self.desc_title_spot)),
                    )
                    .child(div().text_color(rgb(t.colors.muted)).child(format!(
                        "{}, {}",
                        s.repo.display(),
                        s.target
                    )))
                    .children(self.render_note_overview(s))
                    .child(self.render_step_overview(s)),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(16. - self.bar_in(Instant::now()).1))
                    .opacity(self.bar_in(Instant::now()).0)
                    .left_0()
                    .w_full()
                    // Measured: the card above keeps clear of it (T-217).
                    .child(crate::transitions::probe(&self.desc_bar_spot))
                    .flex()
                    .justify_center()
                    // T-122: no pill inside a pill (see the PR description).
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                components::glass_bar(t)
                                    .h(px(40.))
                                    .py_0()
                                    .px(px(16.))
                                    .gap(px(8.))
                                    .text_size(crate::components::fs(15.))
                                    .text_color(rgb(t.colors.muted))
                                    .child(self.plan_indicator(s)),
                            )
                            .child(
                                components::button(
                                    t,
                                    "start-review",
                                    ButtonKind::Primary,
                                    Some(Icon::ArrowRight),
                                    // `q` from the code lands here: ↵ goes back
                                    // to the same step.
                                    if self.can_resume() {
                                        "Back to the review"
                                    } else {
                                        "Start the review"
                                    },
                                    Some("↵"),
                                )
                                .h(px(40.))
                                .px(px(18.))
                                .rounded(px(crate::settings::pill()))
                                .text_size(crate::components::fs(16.))
                                .shadow_lg()
                                // A click does what ↵ does, straight to the
                                // view: an action sent through the window
                                // goes to the focused element first and could
                                // miss it (user, 2026-12-07: "Start the review"
                                // still did nothing).
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.dispatch(KeyAction::Confirm, cx);
                                    },
                                )),
                            ),
                    ),
            )
    }

    fn render_step_overview(&self, session: &Session) -> gpui::Div {
        let t = &self.theme;
        div()
            .flex_none()
            .pt(px(12.))
            .border_t_1()
            .border_color(rgba(t.colors.hairline_strong))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("Review steps"),
            )
            .when(session.steps.is_empty(), |d| {
                d.child("No changes to review.")
            })
            .children(session.steps.iter().enumerate().map(|(i, step)| {
                let (added, deleted) = step
                    .hunks
                    .iter()
                    .flat_map(|&index| &session.hunks[index].lines)
                    .fold((0, 0), |(added, deleted), line| match line.kind {
                        diff::LineKind::Add => (added + 1, deleted),
                        diff::LineKind::Del => (added, deleted + 1),
                        diff::LineKind::Context => (added, deleted),
                    });
                div()
                    .flex()
                    .gap_3()
                    .child(
                        div()
                            .w(px(28.))
                            .flex_none()
                            .text_color(rgb(t.colors.brand))
                            .child(format!("{}.", i + 1)),
                    )
                    .child(div().flex_1().min_w_0().child(step_title(&step.title)))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_color(rgb(t.diff.add_rail))
                                    .child(format!("+{}", queue::count(added))),
                            )
                            .child(
                                div()
                                    .text_color(rgb(t.diff.del_rail))
                                    .child(format!("−{}", queue::count(deleted))),
                            ),
                    )
            }))
    }

    /// PR description (v1-02) for a GitHub PR: meta, title, the rendered
    /// markdown body in one tall glass sheet, and the floating start bar.
    /// The agent's intro to the PR, from its plan (T-114).
    pub(super) fn summary_of(&self, pr: &PrRef) -> Option<&str> {
        let session = match &self.prepare {
            Prepare::Ready(p, s) if p == pr => s.as_ref(),
            _ if self.s.pr.as_ref().is_some_and(|d| d.pr == *pr) => &self.s,
            _ => return None,
        };
        Some(session.summary.as_str()).filter(|s| !s.is_empty())
    }

    /// "Summary by omp" over the author's description; for your own PR,
    /// the way to have the agent draft one (`gd`).
    fn render_summary(&self, pr: &PrRef, session: Option<&Session>) -> Option<gpui::Div> {
        let t = &self.theme;
        let own = self
            .detail
            .as_ref()
            .is_some_and(|d| d.pr == *pr && d.viewer_is_author);
        let summary = self.summary_of(pr);
        if summary.is_none() && !own {
            return None;
        }
        let agent = agent_name();
        // Its own box, apart from the description it would replace. With a
        // draft open it stays, saying so, so the page below does not jump.
        let drafting = self.desc_draft.as_ref().is_some_and(|d| d.pr == *pr);
        let draft_hint = own.then(|| {
            div()
                .id("draft-desc")
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .h(px(44.))
                .px(px(14.))
                .rounded(px(crate::settings::rr(10.)))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_subtle))
                .text_size(crate::components::fs(15.))
                .when(!drafting, |d| {
                    d.cursor_pointer()
                        .text_color(rgb(t.colors.brand))
                        .child(format!("Draft the description with {agent}"))
                        .child(self.keycap(&self.kl(KeyAction::DraftDescription)))
                        .on_click(|_, w, cx| crate::chrome::send(w, Box::new(DraftDesc), cx))
                })
                .when(drafting, |d| {
                    d.text_color(rgb(t.colors.muted))
                        .child(format!("{agent} drafted a description for your PR"))
                })
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .when_some(summary, |d, text| {
                    d.child(
                        div()
                            .rounded(px(crate::settings::rr(10.)))
                            .bg(rgba(t.colors.glass_subtle))
                            .border_1()
                            .border_color(rgba(t.colors.hairline))
                            .px(px(14.))
                            .py(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(crate::components::fs(13.))
                                    .text_color(rgb(t.colors.faint))
                                    .child(components::agent_icon(t, &agent, 14.))
                                    .child("AI summary"),
                            )
                            .child(
                                div()
                                    .text_size(crate::components::fs(16.))
                                    .line_height(crate::components::fs(23.))
                                    .child(self.render_markdown(&markdown::parse(text))),
                            )
                            .children(session.and_then(|s| self.render_note_overview(s))),
                    )
                })
                .children(draft_hint),
        )
    }

    /// The draft of your description: Write (the editor) and Preview (the
    /// rendered markdown, streaming in while the agent writes).
    pub(super) fn render_draft(&self, pr: &PrRef) -> Option<gpui::Div> {
        let t = &self.theme;
        let draft = self.desc_draft.as_ref().filter(|d| d.pr == *pr)?;
        let agent = agent_name();
        let now = Instant::now();
        let status = if draft.writing {
            self.ai_activity(format!("{agent} is writing…"))
        } else if draft.saving {
            div().child("Saving on GitHub…")
        } else if let Some(e) = &draft.error {
            div().text_color(rgb(t.colors.deletion)).child(e.clone())
        } else {
            div().child("Nothing is sent before you save.")
        };
        let tab = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .px(px(12.))
                .py(px(4.))
                .rounded(px(crate::settings::rr(7.)))
                .cursor_pointer()
                .text_size(crate::components::fs(14.))
                .when(on, |d| {
                    d.bg(rgba(t.colors.glass_hover))
                        .text_color(rgb(t.colors.ink))
                })
                .when(!on, |d| d.text_color(rgb(t.colors.muted)))
                .child(label)
        };
        let tabs = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(crate::settings::rr(9.)))
            .bg(rgba(t.colors.glass_subtle))
            .child(
                tab("desc-write", "Write", draft.write)
                    .on_click(|_, w, cx| crate::chrome::send(w, Box::new(DescWrite), cx)),
            )
            .child(
                tab("desc-preview", "Preview", !draft.write)
                    .on_click(|_, w, cx| crate::chrome::send(w, Box::new(DescPreview), cx)),
            )
            .child(
                div()
                    .pl(px(6.))
                    .child(self.keycap(if draft.write { "esc" } else { "⇥" })),
            );
        let body = if draft.write {
            div().children(
                self.desc_field
                    .as_ref()
                    .map(|f| Textarea::new(f).text_size(crate::components::fs(15.))),
            )
        } else if draft.text.trim().is_empty() {
            // Three soft bars while the first words are on their way.
            div().flex().flex_col().gap(px(10.)).py(px(6.)).children(
                [0.9, 0.75, 0.5].into_iter().map(|w| {
                    div()
                        .h(px(12.))
                        .w(gpui::relative(w))
                        .rounded(px(crate::settings::rr(6.)))
                        .bg(rgba(t.colors.glass_hover))
                        .opacity(0.4 + 0.6 * shimmer(now))
                }),
            )
        } else {
            let born = &draft.born;
            self.render_markdown_with(&markdown::parse(&draft.text), t.colors.muted, |i| {
                born.get(i)
                    .map_or(1., |b| eased(*b, motion::dur::CONTENT, now))
            })
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(34.))
                        .child(components::agent_icon(t, &agent, 16.))
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Draft of your description"),
                        )
                        .child(div().flex_1())
                        .child(
                            status
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.muted)),
                        )
                        .when(!draft.writing, |d| d.child(tabs)),
                )
                .child(
                    div()
                        .rounded(px(crate::settings::rr(10.)))
                        .border_1()
                        .border_color(rgba(t.colors.hairline))
                        .when(!draft.write, |d| d.px(px(16.)).py(px(14.)))
                        .min_h(px(120.))
                        .child(body),
                )
                .when(!draft.writing, |d| {
                    d.child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(10.))
                            .child(
                                components::button(
                                    t,
                                    "discard-desc",
                                    ButtonKind::Ghost,
                                    None,
                                    "Discard",
                                    (!draft.write).then_some("esc"),
                                )
                                .on_click(|_, w, cx| {
                                    crate::chrome::send(w, Box::new(DiscardDesc), cx)
                                }),
                            )
                            .child(
                                components::button(
                                    t,
                                    "save-desc",
                                    ButtonKind::Primary,
                                    None,
                                    "Save to GitHub",
                                    Some("⌘↵"),
                                )
                                .on_click(|_, w, cx| {
                                    crate::chrome::send(w, Box::new(SaveDesc), cx)
                                }),
                            ),
                    )
                }),
        )
    }

    pub(super) fn render_pr_description(&self, pr: &PrRef, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let item = self.queue.item(pr);
        let detail = self.detail.as_ref().filter(|d| &d.pr == pr);
        let title = queue::plain_title(
            &detail
                .map(|d| d.title.clone())
                .or_else(|| item.map(|it| it.title.clone()))
                .unwrap_or_else(|| pr.key()),
        );
        let author = detail
            .map(|d| d.author.clone())
            .or_else(|| item.map(|it| it.author.clone()))
            .unwrap_or_default();
        let (state, state_color) = pr_state(t, detail);
        let body: gpui::Div = match (detail, &self.detail_error) {
            (Some(d), _) if d.body.trim().is_empty() => div()
                .text_color(rgb(t.colors.faint))
                .child("No description provided."),
            (Some(d), _) => self.render_markdown(&markdown::parse(&d.body)),
            (None, Some(err)) => div()
                .text_color(rgb(t.colors.deletion))
                .child(format!("Could not load the PR: {err}")),
            (None, None) => div().text_color(rgb(t.colors.faint)).child(format!(
                "{} Loading the description…",
                components::spinner()
            )),
        };
        let steps = match &self.prepare {
            Prepare::Ready(p, session) if p == pr => Some(session.as_ref()),
            _ if self.s.pr.as_ref().is_some_and(|d| &d.pr == pr) => Some(&self.s),
            _ => None,
        };
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(42.))
            // The bar with Start the review floats in this band under the card (T-173).
            .pb(px(self.desc_bar_room()))
            .child(
                self.card()
                    .id("pr-description")
                    .track_scroll(&self.desc_scroll)
                    .w_full()
                    .max_w(px(840.))
                    // As tall as its text, up to the window: a short or empty
                    // description is not stretched over an empty page.
                    .flex_initial()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(28.))
                    .py(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .text_size(crate::components::fs(15.))
                    .line_height(crate::components::fs(22.))
                    // Repo and number, with the way out to GitHub.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .text_size(crate::components::fs(15.))
                                    .text_color(rgb(t.colors.muted))
                                    // The repository gives way, never the number.
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .underline()
                                            .text_color(rgb(t.colors.ink))
                                            .child(pr.repo.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .px(px(7.))
                                            .rounded(px(crate::settings::rr(6.)))
                                            .bg(rgba(t.colors.glass_subtle))
                                            .border_1()
                                            .border_color(rgba(t.colors.hairline))
                                            .text_size(crate::components::fs(13.))
                                            .text_color(rgb(t.colors.muted))
                                            .child(format!("#{}", pr.number)),
                                    ),
                            )
                            .child(chrome::no_drag(
                                components::button(
                                    t,
                                    "open-on-github",
                                    ButtonKind::Secondary,
                                    Some(Icon::Github),
                                    "Open on GitHub",
                                    Some(&self.kl(KeyAction::OpenOnGithub)),
                                )
                                .on_click({
                                    let url = pr_url(pr);
                                    move |_, _, cx| cx.open_url(&url)
                                }),
                            )),
                    )
                    .child(
                        div()
                            .relative()
                            .text_size(crate::components::fs(26.))
                            .line_height(crate::components::fs(33.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(title)
                            .child(crate::transitions::probe(&self.desc_title_spot)),
                    )
                    // State, author, when it was opened, branches, size.
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x(px(12.))
                            .gap_y(px(6.))
                            .text_size(crate::components::fs(15.))
                            .text_color(rgb(t.colors.muted))
                            .child(pill(t, state, state_color))
                            .child(self.user_avatar(&author, 20.))
                            .child(
                                div()
                                    .max_w(px(260.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_color(rgb(t.colors.ink))
                                    .child(author.clone()),
                            )
                            // No "·" separators: one always ended up hanging at
                            // a wrap; groups keep apart by the gap (T-122).
                            .when_some(detail, |row, d| {
                                row.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .min_w_0()
                                        .max_w_full()
                                        .child(branch_chip(t, &d.head_ref))
                                        .child(components::icon(
                                            Icon::ArrowRight,
                                            14.,
                                            t.colors.faint,
                                        ))
                                        .child(branch_chip(t, &d.base_ref)),
                                )
                            })
                            .when_some(detail.filter(|d| d.changed_files > 0), |row, d| {
                                row.child(
                                    // One piece, so a wrap never splits it.
                                    div()
                                        .flex()
                                        .gap(px(6.))
                                        .whitespace_nowrap()
                                        .child(div().text_color(rgb(t.colors.success)).child(
                                            format!("+{}", queue::count(d.additions.into())),
                                        ))
                                        .child(div().text_color(rgb(t.colors.deletion)).child(
                                            format!("−{}", queue::count(d.deletions.into())),
                                        ))
                                        .child(format!(
                                            "in {} file{}",
                                            queue::count(d.changed_files.into()),
                                            if d.changed_files == 1 { "" } else { "s" }
                                        )),
                                )
                            }),
                    )
                    .child(div().h(px(1.)).bg(rgba(t.colors.hairline_strong)))
                    .children(self.render_checks_card(pr))
                    .children(self.render_summary(pr, steps))
                    .child(match self.render_draft(pr) {
                        Some(draft) => draft,
                        None => body,
                    })
                    .children(
                        steps
                            .filter(|session| session.planned_by_agent)
                            .map(|session| self.render_step_overview(session)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(16. - self.bar_in(Instant::now()).1))
                    .opacity(self.bar_in(Instant::now()).0)
                    .left_0()
                    .w_full()
                    // Measured: the card above keeps clear of it (T-217).
                    .child(crate::transitions::probe(&self.desc_bar_spot))
                    .flex()
                    .justify_center()
                    // T-122: the main action floats on its own (no pill
                    // inside a pill); what is going on sits beside it as a
                    // quiet caption.
                    .child({
                        let caption = |color: u32| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .h(px(40.))
                                .px(px(16.))
                                .flex_none()
                                .max_w_full()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .rounded(px(crate::settings::pill()))
                                // Opaque: the description scrolls under it and
                                // showed through the glass (user, 2026-12-06).
                                .bg(rgb(t.colors.surface))
                                .border_1()
                                .border_color(rgba(t.colors.hairline_strong))
                                .shadow_lg()
                                .text_size(crate::components::fs(15.))
                                .text_color(rgb(color))
                        };
                        let confirm = std::rc::Rc::new(cx.listener(|this, _, _, cx| {
                            this.dispatch(KeyAction::Confirm, cx);
                        }));
                        let main = |id: &'static str, label: &str| {
                            let confirm = confirm.clone();
                            components::button(
                                t,
                                id,
                                ButtonKind::Primary,
                                Some(Icon::ArrowRight),
                                label,
                                Some("↵"),
                            )
                            .h(px(40.))
                            .px(px(18.))
                            .rounded(px(crate::settings::pill()))
                            .text_size(crate::components::fs(16.))
                            .shadow_lg()
                            // A click does what ↵ does, straight to the view
                            // (see `render_description`).
                            .on_click(move |e, w, cx| confirm(e, w, cx))
                        };
                        // Wraps instead of overlapping when the window is narrow,
                        // and never gets wider than the window (T-217).
                        let bar = div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .items_center()
                            .gap(px(10.))
                            .px(px(16.));
                        match &self.prepare {
                            // Only a plan on its way, or one that failed, is
                            // worth a word here (T-115, T-119).
                            Prepare::Ready(p, session) if p == pr => bar
                                .when(self.planning_since(session).is_some(), |bar| {
                                    bar.child(
                                        caption(t.colors.muted).child(self.plan_indicator(session)),
                                    )
                                })
                                .when(
                                    self.plan_error.is_some() && !session.planned_by_agent,
                                    |bar| {
                                        // The message and its Retry in one pill.
                                        bar.child(
                                            caption(t.colors.deletion)
                                                .pr(px(6.))
                                                .child(components::icon(
                                                    Icon::X,
                                                    16.,
                                                    t.colors.deletion,
                                                ))
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .max_w(px(520.))
                                                        .overflow_hidden()
                                                        .text_ellipsis()
                                                        .child(self.plan_status(session)),
                                                )
                                                .child(
                                                    components::button(
                                                        t,
                                                        "retry-plan",
                                                        ButtonKind::Card,
                                                        None,
                                                        if self.agent_available() {
                                                            "Retry"
                                                        } else {
                                                            "Set up agent"
                                                        },
                                                        Some(&self.kl(KeyAction::RetryAgent)),
                                                    )
                                                    .flex_none()
                                                    .h(px(30.))
                                                    .on_click(|_, w, cx| {
                                                        crate::chrome::send(
                                                            w,
                                                            Box::new(RetryAct),
                                                            cx,
                                                        )
                                                    }),
                                                ),
                                        )
                                    },
                                )
                                .child(main("start-review", "Start the review")),
                            _ if self.can_resume() => bar
                                .child(caption(t.colors.muted).child(format!(
                                    "Reviewing, step {} of {}",
                                    self.nav.step + 1,
                                    self.nav.total_steps
                                )))
                                .child(main("resume-review", "Back to the review")),
                            // The whole error, not its first line cut to
                            // the pill (user, 2026-12-07).
                            Prepare::Failed(p, err) if p == pr => bar.child(
                                components::glass_bar(t)
                                    .max_w(px(720.))
                                    .py(px(10.))
                                    .flex_col()
                                    .items_start()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_color(rgb(t.colors.deletion))
                                            .child("Could not check out the pull request"),
                                    )
                                    .child(self.error_details("checkout-error", err)),
                            ),
                            _ => bar.child(
                                caption(t.colors.muted).child(
                                    div()
                                        .max_w(px(560.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(format!(
                                            "{} Checking out {}…",
                                            components::spinner(),
                                            pr.key()
                                        )),
                                ),
                            ),
                        }
                    }),
            )
    }

    /// Markdown blocks in the description's style.
    /// M3: the PR title on its way from the description into the sidebar.
    pub(super) fn render_hero(&self, now: Instant) -> Option<gpui::Div> {
        use crate::transitions as tr;
        let h = self.fx.hero.as_ref()?;
        let to = self.side_title_spot.get().map(|b| gpui::Bounds {
            // The sidebar title's text sits inside 6 px of padding.
            origin: gpui::point(b.origin.x + px(6.), b.origin.y),
            size: gpui::size(b.size.width - px(12.), b.size.height),
        });
        let p = h
            .start
            .map_or(0., |s| eased_after(s, Duration::ZERO, tr::HERO, now));
        let b = to.map_or(h.from, |to| tr::lerp_bounds(h.from, to, p));
        let root = self
            .root_spot
            .get()
            .map_or(gpui::point(px(0.), px(0.)), |r| r.origin);
        Some(
            div()
                .absolute()
                .left(b.origin.x - root.x)
                .top(b.origin.y - root.y)
                .w(b.size.width)
                // A long title is clipped to the box it flies into (T-124).
                .h(b.size.height)
                .overflow_hidden()
                .text_size(px(tr::lerp(tr::FROM_TEXT.0, tr::TO_TEXT.0, p)))
                .line_height(px(tr::lerp(tr::FROM_TEXT.1, tr::TO_TEXT.1, p)))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(self.theme.colors.ink))
                .child(h.text.clone()),
        )
    }

    fn render_checks_card(&self, pr: &PrRef) -> Option<gpui::Div> {
        let (_, result) = self.checks.as_ref().filter(|(loaded, _)| loaded == pr)?;
        let body = match result {
            Err(err) => div()
                .text_color(rgb(self.theme.colors.deletion))
                .child(format!("Could not load the checks: {err}")),
            Ok(runs) if runs.is_empty() => return None,
            Ok(runs) => self.render_checks(runs),
        };
        Some(self.card().p(px(20.)).gap(px(14.)).flex_none().child(body))
    }

    /// The CI card's content (v1-16): summary, bar, then each run with
    /// failures first.
    fn render_checks(&self, runs: &[git::CheckRun]) -> gpui::Div {
        let t = &self.theme;
        let sum = git::ChecksSummary::of(runs);
        let (icon, color, headline) = if sum.failed > 0 {
            (
                Icon::X,
                t.colors.deletion,
                format!("{} failing", sum.failed),
            )
        } else if sum.pending > 0 {
            (
                Icon::RefreshCw,
                t.colors.note_fg,
                format!("{} running", sum.pending),
            )
        } else {
            (
                Icon::Check,
                t.colors.success,
                "All checks passed".to_string(),
            )
        };
        let count = |n: u64, what: &str, c: u32| {
            (n > 0).then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(div().size(px(7.)).rounded_full().bg(rgb(c)))
                    .child(format!("{n} {what}"))
            })
        };
        let n = runs.len().max(1) as f32;
        let segment =
            |k: u64, c: u32| (k > 0).then(|| div().h_full().w(relative(k as f32 / n)).bg(rgb(c)));
        let mut ordered: Vec<&git::CheckRun> = runs.iter().collect();
        ordered.sort_by_key(|r| match r.status {
            git::CheckStatus::Failed => 0,
            git::CheckStatus::Pending => 1,
            git::CheckStatus::Passed => 2,
            git::CheckStatus::Skipped => 3,
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(34.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgba(components::with_alpha(color, 0x2e)))
                            .child(components::icon(icon, 18., color)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_size(crate::components::fs(17.)).child(headline))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(12.))
                                    .text_size(crate::components::fs(14.))
                                    .text_color(rgb(t.colors.muted))
                                    .children(count(sum.failed, "failed", t.colors.deletion))
                                    .children(count(sum.pending, "running", t.colors.note_fg))
                                    .children(count(sum.passed, "passed", t.colors.success))
                                    .children(count(sum.skipped, "skipped", t.colors.faint)),
                            ),
                    ),
            )
            .child(
                div()
                    .h(px(6.))
                    .rounded(px(crate::settings::pill()))
                    .overflow_hidden()
                    .flex()
                    .gap(px(3.))
                    .children(segment(sum.failed, t.colors.deletion))
                    .children(segment(sum.pending, t.colors.note_fg))
                    .children(segment(sum.passed, t.colors.success))
                    .children(segment(sum.skipped, t.colors.faint)),
            )
            .children(ordered.into_iter().map(|r| {
                let (icon, c) = match r.status {
                    git::CheckStatus::Failed => (Icon::X, t.colors.deletion),
                    git::CheckStatus::Pending => (Icon::RefreshCw, t.colors.note_fg),
                    git::CheckStatus::Passed => (Icon::Check, t.colors.success),
                    git::CheckStatus::Skipped => (Icon::ChevronRight, t.colors.faint),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(crate::components::fs(15.))
                    .child(components::icon(icon, 15., c))
                    .child(div().child(r.name.clone()))
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(t.colors.faint))
                            .child(r.source.clone()),
                    )
            }))
    }
}
