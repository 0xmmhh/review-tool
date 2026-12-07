use super::*;

impl AppView {
    /// `⌘I`: dock the Ask panel and put the cursor in its field.
    pub(super) fn open_ask(&mut self, cx: &mut Context<Self>) {
        if !self.agent_available() {
            let keys = shell::platform::key_text(&self.keymap.label(KeyAction::Settings));
            self.show_toast(format!("No agent set up. {keys} opens Settings."), cx);
            return;
        }
        if !self.ask_open {
            self.fx.ask_dock = Some((true, Instant::now()));
        }
        self.ask_open = true;
        self.composing = Some(Field::Ask);
        self.focus_field = Some(Some(Field::Ask));
    }

    /// What a question is about now: the chip label and the code. The
    /// visual selection if there is one, else the cursor line with a few
    /// lines around it.
    pub(super) fn ask_context(&self) -> Option<(String, String)> {
        let &k = self.step_hunks().get(self.hunk_cur)?;
        let h = &self.s.hunks[k];
        if self.cursor_reveal().is_some() {
            return None;
        }
        let line_no = |l: &diff::Line| l.new_no.or(l.old_no);
        if let Some(a) = self.visual {
            let hunks: Vec<&Hunk> = self
                .step_hunks()
                .iter()
                .map(|&k| &self.s.hunks[k])
                .collect();
            let text = yank::yank(&hunks, a, (self.hunk_cur, self.line_cur));
            let label = yank::label(&text).to_string();
            let name = label.rsplit('/').next().unwrap_or(&label).to_string();
            return Some((name, text));
        }
        let l = h.lines.get(self.line_cur)?;
        let lo = self.line_cur.saturating_sub(3);
        let hi = (self.line_cur + 4).min(h.lines.len());
        let code = h.lines[lo..hi]
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        // The chip shows the file and line only (user, 2026-12-06); the
        // code around it still goes to the agent with the question.
        Some((ask::anchor_label(&h.path, line_no(l), ""), code))
    }

    /// Whether an answer is streaming.
    pub(super) fn ask_running(&self) -> bool {
        matches!(
            self.ask_msgs.last(),
            Some(ask::Msg::Agent { running: true, .. })
        )
    }

    /// `↵` in the Ask field: send the question with its anchor; the answer
    /// streams in while the reviewer keeps working (non-blocking).
    pub(super) fn submit_ask(&mut self, cx: &mut Context<Self>) {
        let Some(field) = &self.ask_field else {
            return;
        };
        let question = field.read(cx).value().trim().to_string();
        self.ask_question(question, cx);
        self.clear_ask = true;
    }

    /// Ask the agent `question` about the current context.
    pub(super) fn ask_question(&mut self, question: String, cx: &mut Context<Self>) {
        if question.is_empty() || self.ask_running() {
            return;
        }
        let (label, code) = self
            .ask_context()
            .unwrap_or_else(|| (self.s.repo_name.clone(), String::new()));
        let rules = self.s.review_style().answer_rules();
        let full_anchor = match self.step_hunks().get(self.hunk_cur) {
            Some(&k) => format!("{} ({label})", self.s.hunks[k].path),
            None => label.clone(),
        };
        self.last_question = Some(question.clone());
        self.ask_msgs.push(ask::Msg::User {
            anchor: label,
            text: question.clone(),
        });
        self.ask_msgs.push(ask::Msg::answer());
        self.ask_scroll.scroll_to_bottom();
        let pr = match &self.s.pr {
            Some(d) => format!("{} \"{}\"", d.pr.key(), d.title),
            None => format!("on branch {}", self.s.branch),
        };
        let (key, cwd) = (self.s.key.clone(), self.s.repo.clone());
        let (agent_slot, cancel) = (self.ask_agent.clone(), self.ask_cancel.clone());
        let updates: Arc<Mutex<Vec<agent::acp::Update>>> = Arc::default();
        let done: Arc<Mutex<Option<Result<String, String>>>> = Arc::default();
        let (up, fin) = (updates.clone(), done.clone());
        std::thread::spawn(move || {
            let run = || -> Result<String, String> {
                let (client, session, first) = {
                    let mut slot = agent_slot.lock().map_err(|_| "agent lock".to_string())?;
                    match slot.as_ref() {
                        Some((k, c, s)) if *k == key => (c.clone(), s.clone(), false),
                        _ => {
                            let c = Arc::new(
                                agent::acp::AcpClient::spawn(
                                    &crate::settings::agent_cmd(),
                                    &cwd,
                                    login_path(),
                                )
                                .map_err(|e| e.0)?,
                            );
                            let s = c.new_session(&cwd).map_err(|e| e.0)?;
                            *slot = Some((key.clone(), c.clone(), s.clone()));
                            (c, s, true)
                        }
                    }
                };
                if let Ok(mut c) = cancel.lock() {
                    *c = Some(client.canceller(&session));
                }
                let prompt =
                    ask::question_prompt(first, &pr, &rules, &full_anchor, &code, &question);
                client
                    .prompt(&session, &prompt, |u| {
                        if let Ok(mut v) = up.lock() {
                            v.push(u);
                        }
                    })
                    .map_err(|e| e.0)
            };
            let result = run();
            if let Ok(mut d) = fin.lock() {
                *d = Some(result);
            }
        });
        // Fold the streamed updates into the answer, 20 times a second.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let finished = this.update(cx, |view, cx| {
                    let fresh: Vec<_> = updates
                        .lock()
                        .map(|mut v| v.drain(..).collect())
                        .unwrap_or_default();
                    let result = done.lock().ok().and_then(|mut d| d.take());
                    let Some(msg) = view.ask_msgs.last_mut() else {
                        return true;
                    };
                    let grew = !fresh.is_empty();
                    for u in fresh {
                        ask::apply(msg, u);
                    }
                    let finished = result.is_some();
                    if let (Some(r), ask::Msg::Agent { running, error, .. }) = (result, msg) {
                        *running = false;
                        match r {
                            Ok(stop) if stop == "cancelled" => *error = Some("Stopped".into()),
                            Ok(_) => {}
                            Err(e) => *error = Some(e),
                        }
                    }
                    if grew || finished {
                        view.ask_scroll.scroll_to_bottom();
                        cx.notify();
                    }
                    finished
                });
                if finished.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// "✕ Stop": cancel the running answer.
    pub(super) fn stop_ask(&mut self) {
        if let Some(c) = self.ask_cancel.lock().ok().and_then(|c| c.clone()) {
            c.cancel();
        }
    }

    /// Where the Ask panel starts: level with the box under the folder tabs,
    /// so the panel and the diff begin on one line (user, 2026-12-06).
    pub(super) fn ask_top(&self) -> f32 {
        let tabs = self
            .tabs_spot
            .get()
            .map_or(36., |b| f32::from(b.size.height));
        self.workspace_top_inset() + tabs
    }

    /// The Ask panel lies over the diff: even beside the rail the diff
    /// would be too narrow to read.
    pub(super) fn ask_overlays(&self) -> bool {
        self.win_w - RAIL_W - ASK_W < MAIN_OVERLAY_W
    }

    /// M8 progress, 0 = the pill, 1 = the docked panel; `None` when still.
    pub(super) fn ask_morph(&self, now: Instant) -> Option<f32> {
        let (opening, start) = self.fx.ask_dock?;
        let p = eased(start, motion::dur::LAYOUT, now);
        if p >= 1. {
            return None;
        }
        Some(if opening { p } else { 1. - p })
    }

    /// M8: the glass box between the pill and the panel, and the panel's
    /// contents fading in over the last 40 %.
    pub(super) fn render_ask_morph(&self, now: Instant) -> Option<gpui::Div> {
        let p = self.ask_morph(now)?;
        let ws = self.ws_spot.get()?;
        let t = &self.theme;
        let pill = self.pill_spot.get().unwrap_or(gpui::Bounds {
            origin: gpui::point(ws.right() - px(166.), ws.bottom() - px(60.)),
            size: gpui::size(px(150.), px(44.)),
        });
        let top = px(self.ask_top());
        let card = gpui::Bounds {
            origin: gpui::point(ws.right() - px(ASK_W), ws.top() + top),
            size: gpui::size(px(ASK_W - 12.), ws.size.height - top - px(12.)),
        };
        let b = crate::transitions::lerp_bounds(pill, card, p);
        let content = ((p - 0.6) / 0.4).clamp(0., 1.);
        Some(
            div()
                .absolute()
                .left(b.origin.x - ws.origin.x)
                .top(b.origin.y - ws.origin.y)
                .w(b.size.width)
                .h(b.size.height)
                .overflow_hidden()
                .rounded(px(motion::lerp(crate::settings::pill(), card_radius(), p)))
                .border_1()
                .border_color(rgba(t.colors.glass_border))
                .bg(rgba(t.colors.glass_strong))
                .shadow_lg()
                .child(
                    // The resting pill's own contents, fading out as the box
                    // opens (and back in at the end of a close), so the last
                    // frame equals the real pill.
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(pill.size.width)
                        .h(pill.size.height)
                        .flex()
                        .items_center()
                        .gap(px(scale::spacing(3.)))
                        .px(px(scale::spacing(3.)))
                        .text_size(crate::components::fs(15.))
                        .opacity(1. - (p / 0.4).clamp(0., 1.))
                        .child(components::agent_icon(t, &agent_name(), 18.))
                        .child(format!("Ask {}", agent_name()))
                        .child(components::keycap(
                            t,
                            self.keymap.label(KeyAction::AskAgent),
                        )),
                )
                .child(
                    // The panel as it will be, pinned to the box's top right.
                    div()
                        .absolute()
                        .top(-top)
                        .right(px(-12.))
                        .h(ws.size.height)
                        .opacity(content)
                        .child(self.render_ask()),
                ),
        )
    }

    /// The Ask panel (T-073, v1-10…13).
    pub(super) fn render_ask(&self) -> gpui::Div {
        let t = &self.theme;
        let now = Instant::now();
        let name = agent_name();
        let running = self.ask_running();
        let writing = self.composing == Some(Field::Ask);
        let msgs: Vec<gpui::Div> = self
            .ask_msgs
            .iter()
            .map(|m| match m {
                ask::Msg::User { anchor, text } => div().flex().justify_end().child(
                    div()
                        .max_w(px(360.))
                        .rounded(px(crate::settings::rr(12.)))
                        .bg(rgba(components::with_alpha(t.colors.brand, 0x24)))
                        .px(px(12.))
                        .py(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .font_family(diffview::mono())
                                .text_size(crate::components::fs(13.))
                                .text_color(rgb(t.colors.brand))
                                .child(anchor.clone()),
                        )
                        .child(
                            div()
                                .text_size(crate::components::fs(15.))
                                .child(text.clone()),
                        ),
                ),
                ask::Msg::Agent { parts, error, .. } => div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(parts.iter().map(|p| {
                        match p {
                            ask::Part::Text(text) => self
                                .render_markdown(&markdown::parse(text))
                                .text_size(crate::components::fs(15.)),
                            ask::Part::Tool(tool) => {
                                let (icon, color) = match tool.done {
                                    Some(true) => ("✓", t.colors.success),
                                    Some(false) => ("✕", t.colors.deletion),
                                    None => ("…", t.colors.muted),
                                };
                                // M9: a new tool line fades in and rises.
                                let appeared = *self
                                    .fx
                                    .tool_in
                                    .borrow_mut()
                                    .entry(tool.id.clone())
                                    .or_insert(now);
                                let p = eased(appeared, motion::dur::MICRO, now);
                                div().child(
                                    div()
                                        .id(gpui::ElementId::Name(
                                            format!("tool-{}", tool.id).into(),
                                        ))
                                        .when(can_be_cut(&tool.title), |d| {
                                            d.tooltip(components::tooltip(t, &tool.title, None))
                                        })
                                        .relative()
                                        .top(px(4. * (1. - p)))
                                        .opacity(p)
                                        .flex()
                                        .gap(px(8.))
                                        .px(px(10.))
                                        .py(px(4.))
                                        .rounded(px(crate::settings::rr(8.)))
                                        .bg(rgba(t.colors.glass_subtle))
                                        .font_family(diffview::mono())
                                        .text_size(crate::components::fs(13.))
                                        .child(div().text_color(rgb(color)).child(icon))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .text_color(rgb(t.colors.muted))
                                                .child(tool.title.clone()),
                                        ),
                                )
                            }
                        }
                    }))
                    .when_some(ask::status(m), |d, s| {
                        d.child(self.ai_activity(s).text_size(crate::components::fs(14.)))
                    })
                    .when_some(error.clone(), |d, e| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(crate::components::fs(14.))
                                        .text_color(rgb(t.colors.deletion))
                                        .child(ask::tidy_error(&e)),
                                )
                                // A way out: ask the same question again (T-136).
                                .child(
                                    div()
                                        .id("ask-retry")
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .cursor_pointer()
                                        .text_size(crate::components::fs(13.))
                                        .text_color(rgb(t.colors.muted))
                                        .hover(|d| d.text_color(rgb(t.colors.ink)))
                                        .on_click(|_, w, cx| {
                                            crate::chrome::send(w, Box::new(RetryAct), cx)
                                        })
                                        .child(if self.agent_available() {
                                            "Try again"
                                        } else {
                                            "Set up agent"
                                        })
                                        .child(
                                            self.keycap(&self.keymap.label(KeyAction::RetryAgent)),
                                        ),
                                ),
                        )
                    }),
            })
            .collect();
        let context = self.ask_context();
        div()
            .w(px(ASK_W))
            .flex_none()
            .h_full()
            .pt(px(self.ask_top()))
            .pr(px(12.))
            .pb(px(12.))
            .child(
                self.card()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(16.))
                            .py(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(components::agent_icon(t, &name, 22.))
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(name.clone()),
                            )
                            .child(if writing {
                                self.act_btn("ask-back", "esc", "Close", || Box::new(AskBackAct))
                                    .into_any_element()
                            } else {
                                self.act_btn("ask-focus", &self.kl(KeyAction::AskAgent), "Ask", || {
                                    Box::new(OpenAsk)
                                })
                                .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .id("ask-messages")
                            .track_scroll(&self.ask_scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(16.))
                            .py(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .when(self.ask_msgs.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(crate::components::fs(15.))
                                        .text_color(rgb(t.colors.muted))
                                        .child(
                                            "Ask what a line does, why it changed, who calls it, or anything else about this pull request.",
                                        ),
                                )
                            })
                            .children(msgs.into_iter().map(|m| m.flex_none())),
                    )
                    .child(
                        div()
                            .px(px(12.))
                            .pb(px(12.))
                            .pt(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .when_some(context, |d, (label, _)| {
                                d.child(
                                    div()
                                        .px(px(10.))
                                        .py(px(5.))
                                        .rounded(px(crate::settings::rr(8.)))
                                        .bg(rgba(t.colors.glass_subtle))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .font_family(diffview::mono())
                                        .text_size(crate::components::fs(13.))
                                        .text_color(rgb(t.colors.brand))
                                        .child(label),
                                )
                            })
                            .when_some(self.ask_field.as_ref(), |d, f| d.child(Textarea::new(f)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(crate::components::fs(13.))
                                    .text_color(rgb(t.colors.faint))
                                    .child("⇧↵ for a new line")
                                    .child(if running {
                                        components::button(
                                            t,
                                            "ask-stop",
                                            ButtonKind::Secondary,
                                            Some(Icon::X),
                                            "Stop",
                                            Some(&self.kl(KeyAction::StopAsk)),
                                        )
                                        .on_click(|_, w, cx| crate::chrome::send(w, Box::new(StopAsk), cx))
                                    } else {
                                        components::button(
                                            t,
                                            "ask-send",
                                            ButtonKind::Secondary,
                                            None,
                                            "Ask",
                                            Some("↵"),
                                        )
                                        .on_click(|_, w, cx| crate::chrome::send(w, Box::new(SubmitAsk), cx))
                                    }),
                            ),
                    ),
            )
    }
}
