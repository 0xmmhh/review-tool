use super::*;

impl AppView {
    /// `⌘,` or the gear: open the settings panel (T-090).
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            let fonts = cx.text_system().all_font_names();
            let agents = crate::settings::installed_agents();
            self.settings = Some(crate::settings_panel::Panel::new(&fonts, agents));
        }
    }

    pub(super) fn close_settings(&mut self) {
        self.settings = None;
        if self.composing == Some(Field::Agent) {
            self.composing = None;
            self.focus_field = Some(None);
        }
    }

    pub(super) fn settings_event(
        &mut self,
        ev: crate::settings_panel::Event,
        cx: &mut Context<Self>,
    ) {
        use crate::settings_panel::Event;
        let Some(panel) = self.settings.as_mut() else {
            return;
        };
        match ev {
            Event::Select(i) => {
                panel.sel = i.min(crate::settings_panel::ITEMS.len() - 1);
                let pos = panel
                    .visible(&crate::settings::get())
                    .iter()
                    .position(|&v| v == panel.sel)
                    .unwrap_or(0);
                self.settings_scroll.scroll_to_item(pos);
            }
            Event::Change(i, d) => {
                panel.sel = i;
                let item = panel.item();
                let mut s = crate::settings::get();
                if panel.change(&mut s, item, d) {
                    panel.error = crate::settings::set(s).err().map(|e| e.to_string());
                }
            }
            Event::Edit(i) => {
                panel.sel = i;
                let item = panel.item();
                panel.editing = Some(item);
                self.fill_agent = Some(item.text(&crate::settings::get()));
                self.composing = Some(Field::Agent);
                self.focus_field = Some(Some(Field::Agent));
            }
            Event::OpenFile => {
                if let Some(p) = crate::settings::path() {
                    cx.open_url(&format!("file://{}", p.display()));
                }
            }
            Event::Setup => {
                self.close_settings();
                self.open_setup(cx);
            }
            Event::Search => {
                if let Some(panel) = self.settings.as_mut() {
                    panel.searching = true;
                }
            }
            Event::Close => self.close_settings(),
        }
        cx.notify();
    }

    /// The first-run checklist (T-111): open it and run the checks.
    pub(super) fn open_setup(&mut self, cx: &mut Context<Self>) {
        self.setup = Some(crate::setup::State::default());
        self.recheck_setup(cx, false);
    }

    /// Run the setup checks in the background. `auto`: only show the
    /// checklist if something is missing (the launch check).
    /// Look in the background whether the agent is installed; without one the
    /// Ask pill and its hints are hidden (T-167).
    pub(super) fn refresh_agent_ok(&mut self, cx: &mut Context<Self>) {
        let job = cx
            .background_executor()
            .spawn(async move { crate::setup::agent_installed() });
        cx.spawn(async move |this, cx| {
            let ok = job.await;
            let _ = this.update(cx, |view, cx| {
                view.agent_ok = Some(ok);
                cx.notify();
            });
        })
        .detach();
    }

    /// False only once we know the agent is missing.
    pub(super) fn agent_available(&self) -> bool {
        self.agent_ok != Some(false)
    }

    /// Repaint every 90 ms while the Setup screen waits on a background job,
    /// so its spinners turn.
    fn tick_setup(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(90))
                    .await;
                let more = this
                    .update(cx, |view, cx| {
                        let busy = view.setup.as_ref().is_some_and(|s| s.busy());
                        if busy {
                            cx.notify();
                        }
                        busy
                    })
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        })
        .detach();
    }

    /// Start the agent from the Setup screen and say whether it answered.
    fn test_agent(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.setup.as_mut() else {
            return;
        };
        if st.test == crate::setup::Test::Running {
            return;
        }
        let was_busy = st.busy();
        st.test = crate::setup::Test::Running;
        st.testing_since = Some(Instant::now());
        if !was_busy {
            self.tick_setup(cx);
        }
        let job = cx
            .background_executor()
            .spawn(async move { crate::setup::test_agent() });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(st) = view.setup.as_mut() {
                    st.testing_since = None;
                    st.test = match res {
                        Ok(name) => {
                            crate::setup::mark_agent_tested();
                            crate::setup::Test::Ok(name)
                        }
                        Err(e) => crate::setup::Test::Failed(e),
                    };
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The launch check's quiet connection test: nothing on screen while it
    /// runs or when it passes; when it fails, Setup opens with the error.
    fn launch_agent_test(&mut self, check: crate::setup::Check, cx: &mut Context<Self>) {
        let job = cx
            .background_executor()
            .spawn(async move { crate::setup::test_agent() });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |view, cx| match res {
                Ok(_) => crate::setup::mark_agent_tested(),
                Err(e) => {
                    eprintln!("review: the agent did not start: {e}");
                    let st = view.setup.get_or_insert_with(Default::default);
                    st.check = Some(check);
                    st.test = crate::setup::Test::Failed(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn recheck_setup(&mut self, cx: &mut Context<Self>, auto: bool) {
        if let Some(st) = self.setup.as_mut() {
            // The old result stays on screen; a spinner shows the new check.
            let was_busy = st.busy();
            st.checking_since = Some(Instant::now());
            st.test = crate::setup::Test::Idle;
            if !was_busy {
                self.tick_setup(cx);
            }
        }
        let job = cx
            .background_executor()
            .spawn(async move { crate::setup::run_checks() });
        cx.spawn(async move |this, cx| {
            let check = job.await;
            let _ = this.update(cx, |view, cx| {
                view.agent_ok = Some(check.agent_ok);
                if auto && !check.all_good() {
                    view.setup = Some(crate::setup::State::default());
                }
                // Everything is installed: on the first launch with this
                // agent, also check that it starts (T-189). A dev override
                // (`REVIEW_AGENT_CMD`, e.g. `false` in shot.sh) skips it.
                if auto
                    && check.all_good()
                    && std::env::var_os("REVIEW_AGENT_CMD").is_none()
                    && !crate::setup::agent_tested()
                {
                    view.launch_agent_test(check.clone(), cx);
                }
                if let Some(st) = view.setup.as_mut() {
                    st.check = Some(check);
                    st.checking_since = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn setup_event(&mut self, ev: crate::setup::Event, cx: &mut Context<Self>) {
        use crate::setup::{Event, Login, LoginMsg};
        match ev {
            Event::SignIn => {
                if let Some(st) = self.setup.as_mut() {
                    st.login = Login::Starting;
                }
                let rx = crate::setup::start_login();
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(200))
                            .await;
                        let msg = match rx.try_recv() {
                            Ok(m) => m,
                            Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                            Err(_) => break,
                        };
                        let done = matches!(msg, LoginMsg::Done(_));
                        let _ = this.update(cx, |view, cx| {
                            match msg {
                                LoginMsg::Code(code) => {
                                    if let Some(st) = view.setup.as_mut() {
                                        st.login = Login::Code(code);
                                    }
                                    cx.open_url(crate::setup::DEVICE_URL);
                                }
                                LoginMsg::Done(Ok(())) => {
                                    if let Some(st) = view.setup.as_mut() {
                                        st.login = Login::Idle;
                                    }
                                    view.recheck_setup(cx, false);
                                    view.refresh_queue(cx);
                                }
                                LoginMsg::Done(Err(e)) => {
                                    if let Some(st) = view.setup.as_mut() {
                                        st.login = Login::Failed(e);
                                    }
                                }
                            }
                            cx.notify();
                        });
                        if done {
                            break;
                        }
                    }
                })
                .detach();
            }
            Event::OpenDevicePage => cx.open_url(crate::setup::DEVICE_URL),
            Event::Copy(text) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                self.show_toast("Copied".into(), cx);
            }
            Event::UseAgent(cmd) => {
                let mut s = crate::settings::get();
                s.agent_cmd = Some(cmd.to_string());
                let _ = crate::settings::set(s);
                self.recheck_setup(cx, false);
            }
            Event::TestAgent => self.test_agent(cx),
            // Setup only checks itself: nothing reloads behind it (user,
            // 2026-12-06). The queue catches up when Setup closes.
            Event::Recheck => self.recheck_setup(cx, false),
            Event::Close => {
                self.setup = None;
                // Signed in (or back online) while Setup was open: the queue
                // that failed behind it loads now.
                if self.github && matches!(self.queue.status, QueueStatus::Failed(_)) {
                    self.refresh_queue(cx);
                }
            }
        }
        cx.notify();
    }

    /// ↵ in a settings text field: keep what was typed in its row.
    pub(super) fn save_agent_cmd(&mut self, cx: &mut Context<Self>) {
        let text = self
            .agent_field
            .as_ref()
            .map(|f| f.read(cx).value().to_string())
            .unwrap_or_default();
        if let Some(p) = self.settings.as_mut()
            && let Some(item) = p.editing.take()
        {
            let mut s = crate::settings::get();
            item.set_text(&mut s, &text);
            p.error = crate::settings::set(s).err().map(|e| e.to_string());
        }
        self.composing = None;
        self.focus_field = Some(None);
        self.refresh_agent_ok(cx);
    }

    pub(super) fn field(&self, f: Field) -> Option<&gpui::Entity<TextareaState>> {
        match f {
            Field::Reply => self.reply.as_ref(),
            Field::Verdict => self.verdict_text.as_ref(),
            Field::Comment => self.comment_field.as_ref(),
            Field::Ask => self.ask_field.as_ref(),
            Field::Agent => self.agent_field.as_ref(),
            Field::Description => self.desc_field.as_ref(),
            Field::Filter => self.filter_field.as_ref(),
        }
    }

    #[allow(clippy::type_complexity)]
    pub(super) fn help_groups(
        &self,
    ) -> Vec<(&'static str, Vec<(KeyAction, &'static str, String, bool)>)> {
        let mut groups = self.keymap.sheet_rows();
        let query = self.help_query.trim().to_lowercase();
        if !query.is_empty() {
            groups.retain_mut(|(group, rows)| {
                let group = group.to_lowercase();
                rows.retain(|(_, description, key, _)| {
                    let description = description.to_lowercase();
                    let key = shell::platform::key_text(key).to_lowercase();
                    query.split_whitespace().all(|word| {
                        group.contains(word) || description.contains(word) || key.contains(word)
                    })
                });
                !rows.is_empty()
            });
        }
        groups
    }

    /// A key hint in the key sheet that a click presses (T-216).
    fn help_btn(
        &self,
        id: &'static str,
        cap: &str,
        label: &'static str,
        key: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = &self.theme;
        div()
            .id(id)
            .cursor_pointer()
            .rounded(px(crate::settings::rr(6.)))
            .hover(|d| d.bg(rgba(t.colors.glass_hover)))
            .child(components::hint(t, cap, label))
            .on_click(cx.listener(move |this, _, _, cx| {
                let ch = (key.chars().count() == 1).then_some(key);
                this.help_press(key, ch, (false, false, false, false), cx);
                cx.notify();
            }))
    }

    /// `?`: every key by group, what it does, and how to change it (T-133).
    pub(super) fn render_help(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let groups = self.help_groups();
        let mut idx = 0usize;
        let mut children: Vec<gpui::AnyElement> = Vec::new();
        for (group, rows) in groups {
            children.push(
                div()
                    .pt(px(12.))
                    .pb(px(4.))
                    .px(px(10.))
                    .child(components::section_label(t, group))
                    .into_any_element(),
            );
            for (action, label, cap, custom) in rows {
                let sel = idx == self.help_sel;
                let capturing = sel && self.help_capture;
                let i = idx;
                idx += 1;
                children.push(
                    div()
                        .id(("key-row", i))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(10.))
                        .h(px(34.))
                        .rounded(px(crate::settings::rr(8.)))
                        .cursor_pointer()
                        .when(sel, |d| {
                            d.bg(rgba(t.colors.glass_hover))
                                .border_1()
                                .border_color(rgba(t.colors.hairline_strong))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.help_searching = false;
                            this.help_sel = i;
                            this.help_msg = None;
                            this.start_capture(action);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(crate::components::fs(15.))
                                .text_color(rgb(if sel { t.colors.ink } else { t.colors.muted }))
                                .child(label),
                        )
                        .when(custom && !capturing, |d| {
                            d.child(
                                div()
                                    .text_size(crate::components::fs(12.))
                                    .text_color(rgb(t.colors.faint))
                                    .child("changed"),
                            )
                        })
                        .child(if capturing {
                            div()
                                .px(px(8.))
                                .h(px(24.))
                                .flex()
                                .items_center()
                                .rounded(px(crate::settings::rr(6.)))
                                .border_1()
                                .border_color(rgb(t.colors.brand))
                                .text_size(crate::components::fs(13.))
                                .text_color(rgb(t.colors.brand))
                                .child("press a key…")
                        } else {
                            div()
                                .min_w(px(40.))
                                .flex()
                                .justify_end()
                                .child(self.keycap(&cap))
                        })
                        .into_any_element(),
                );
            }
        }
        div()
            // Without an inset the overlay sits at its static position, below
            // the chrome and out of the window.
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(components::with_alpha(t.colors.sunken, 0xb3)))
            // Clicks do not reach the screen behind the panel.
            .occlude()
            .child(
                div()
                    .w(gpui::relative(0.94))
                    .max_w(px(900.))
                    .max_h(gpui::relative(0.84))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(20.))
                    .rounded(px(crate::settings::rr(14.)))
                    .border_1()
                    .border_color(rgba(t.colors.hairline_strong))
                    .bg(rgb(t.colors.surface))
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(crate::components::fs(22.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child("Keyboard"),
                            )
                            .child(self.help_btn("help-close", "esc", "close", "escape", cx)),
                    )
                    .child(
                        div()
                            .id("help-search")
                            .cursor_pointer()
                            .rounded(px(crate::settings::rr(8.)))
                            .border_1()
                            .border_color(if self.help_searching {
                                rgb(t.colors.brand)
                            } else {
                                rgba(t.colors.hairline_strong)
                            })
                            .px(px(10.))
                            .py(px(8.))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.help_capture = false;
                                this.help_searching = true;
                                this.help_msg = None;
                                cx.notify();
                            }))
                            .child(if self.help_query.is_empty() {
                                "Search category, description, or key (/)".to_string()
                            } else {
                                self.help_query.clone()
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .px(px(10.))
                            .child(components::section_label(t, "Action"))
                            .child(components::section_label(t, "Shortcut")),
                    )
                    .child(
                        div()
                            .id("help-rows")
                            .track_scroll(&self.help_scroll)
                            .flex_initial()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .when(children.is_empty(), |d| d.child("No matching shortcuts"))
                            .children(children),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .text_size(crate::components::fs(13.))
                            .text_color(rgb(t.colors.faint))
                            .child(match &self.help_msg {
                                Some(m) => {
                                    div().text_color(rgb(t.colors.deletion)).child(m.clone())
                                }
                                None if self.help_capture => {
                                    div().child("Press the new key, esc cancels")
                                }
                                None => div().child("Click a row, or ↵, to change its key"),
                            })
                            .child(
                                div()
                                    .flex()
                                    .gap(px(14.))
                                    .child(self.hint("j k", "pick"))
                                    .child(self.help_btn("help-change", "↵", "change", "enter", cx))
                                    .child(self.help_btn("help-reset", "r", "reset", "r", cx)),
                            ),
                    ),
            )
    }
}
