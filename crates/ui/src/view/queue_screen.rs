use super::*;

impl AppView {
    /// Scroll the queue so the selected row is on screen (T-124), from the
    /// rows' last painted places.
    pub(super) fn queue_follow_selection(&self) {
        let Some(i) = self.queue.selected_row_index() else {
            return;
        };
        let Some(mut row) = self.queue_rows.borrow().get(i).copied() else {
            return;
        };
        row.origin.y += self.queue_scroll.offset().y;
        keep_in_view(&self.queue_scroll, row);
    }

    /// `Queue · N` in the sidebar: open PRs plus the local review.
    pub(super) fn sync_queue_count(&mut self) {
        self.nav.queue_count = self.queue.count() + usize::from(self.queue.has_local);
    }

    /// Fetch the queue from GitHub on the background executor, then save it
    /// to the cache and show it. Failures keep whatever is on screen.
    pub(super) fn refresh_queue(&mut self, cx: &mut Context<Self>) {
        if !self.github || self.refreshing.is_some() {
            return;
        }
        let started = Instant::now();
        self.refreshing = Some(started);
        cx.notify();
        if let QueueStatus::Failed(_) = self.queue.status {
            self.queue.status = QueueStatus::Loading;
        }
        let fetch = cx.background_executor().spawn(async move {
            GithubRest::new(SystemRunner).queue().map(|items| {
                if crate::worst::enabled() {
                    crate::worst::queue(items)
                } else {
                    items
                }
            })
        });
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            // The rows and the toast show at once; only the "Refreshing"
            // spinner stays long enough to be seen when GitHub is quick.
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(items) => {
                        if !crate::worst::enabled() {
                            let _ =
                                JsonCache::new(JsonCache::default_dir()).save(QUEUE_KEY, &items);
                        }
                        let n = items.len();
                        view.queue.set_items(items);
                        view.queue.status = QueueStatus::Fresh;
                        if matches!(view.nav.screen, Screen::Queue)
                            && !std::mem::take(&mut view.quiet_refresh)
                        {
                            let msg = match n {
                                1 => "Up to date, 1 pull request".to_string(),
                                n => format!("Up to date, {n} pull requests"),
                            };
                            view.show_toast(msg, cx);
                        }
                    }
                    Err(err) => view.queue.status = QueueStatus::Failed(err.to_string()),
                }
                view.sync_queue_count();
                cx.notify();
            });
            let shown = started.elapsed();
            if shown < Duration::from_millis(600) {
                cx.background_executor()
                    .timer(Duration::from_millis(600) - shown)
                    .await;
            }
            let _ = this.update(cx, |view, cx| {
                view.refreshing = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// "Open PR from link…": the filter field, empty, ready for a paste (it
    /// opens a GitHub PR link as soon as one is in it).
    pub(super) fn open_pr_link(&mut self, cx: &mut Context<Self>) {
        self.drop_filter();
        self.dispatch(KeyAction::Filter, cx);
    }

    /// The queue is empty because GitHub is not set up here (no `gh` or not
    /// signed in): the empty queue offers Setup instead of a retry.
    pub(super) fn queue_needs_setup(&self) -> bool {
        self.github
            && self.queue.count() == 0
            && matches!(&self.queue.status, QueueStatus::Failed(e) if queue::needs_setup(e))
    }

    /// Whether the queue has any row to move to or open.
    fn queue_has_rows(&self) -> bool {
        self.queue.count() > 0 || self.queue.has_local
    }

    /// What the queue body says when it has no rows (T-091): loading,
    /// the error with what to do, or that nothing is waiting.
    pub(super) fn queue_placeholder(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if self.queue.count() > 0 || (!self.github && self.queue.has_local) {
            return None;
        }
        let t = &self.theme;
        let (title, detail) = match &self.queue.status {
            // --offline with nothing changed: say so instead of a blank body.
            _ if !self.github => (
                "No local changes".to_string(),
                format!(
                    "This window does not ask GitHub. Press {} to open a repository.",
                    self.kl(KeyAction::OpenLocal)
                ),
            ),
            QueueStatus::Loading => (
                format!("{} Loading pull requests…", components::spinner()),
                "Asking GitHub for your PRs and the ones waiting for your review.".to_string(),
            ),
            QueueStatus::Failed(_) if self.queue_needs_setup() => (
                "Sign in to GitHub".to_string(),
                "Review lists your pull requests and posts your reviews through GitHub."
                    .to_string(),
            ),
            QueueStatus::Failed(e) => (
                "Could not load the queue".to_string(),
                format!(
                    "{}. Press {} to try again.",
                    queue::friendly_error(e).trim_end_matches('.'),
                    self.kl(KeyAction::Refresh)
                ),
            ),
            _ => (
                "Nothing waiting for you".to_string(),
                "No open pull requests are yours or ask for your review.".to_string(),
            ),
        };
        Some(
            div()
                .pt(px(40.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(crate::components::fs(20.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().text_color(rgb(t.colors.muted)).child(detail))
                // The full error under the short one, when the short one
                // leaves something out (user, 2026-12-07).
                .when_some(
                    match &self.queue.status {
                        QueueStatus::Failed(e)
                            if !self.queue_needs_setup()
                                && queue::friendly_error(e).trim() != e.trim() =>
                        {
                            Some(e.clone())
                        }
                        _ => None,
                    },
                    |d, e| {
                        d.child(
                            div()
                                .pt(px(8.))
                                .w_full()
                                .max_w(px(640.))
                                .child(self.error_details("queue-error", &e)),
                        )
                    },
                )
                .when(self.queue_needs_setup(), |d| {
                    d.child(
                        div().pt(px(10.)).child(
                            components::button(
                                t,
                                "queue-sign-in",
                                ButtonKind::Primary,
                                None,
                                "Sign in with GitHub",
                                Some(&self.kl(KeyAction::Confirm)),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.open_setup(cx))),
                        ),
                    )
                }),
        )
    }

    /// Review queue (v1-01): a centered column under a glass header card,
    /// sections with counts, PR rows, and the key-hint bar bottom-left.
    pub(super) fn render_queue(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let (status, status_color) = match &self.queue.status {
            QueueStatus::Loading => (
                format!("{} Loading pull requests…", components::spinner()),
                t.colors.muted,
            ),
            // The spinner on the right already says it (T-121).
            QueueStatus::Cached(_) if self.refreshing.is_some() && !self.quiet_refresh => {
                (String::new(), t.colors.faint)
            }
            QueueStatus::Cached(_) => (
                format!("{} Refreshing…", components::spinner()),
                t.colors.faint,
            ),
            QueueStatus::Fresh | QueueStatus::Offline => (String::new(), t.colors.faint),
            QueueStatus::Failed(e) => (queue::friendly_error(e), t.colors.deletion),
        };
        // With no rows yet the body says what is going on (loading, the
        // error and its fix); the header would only repeat it, or claim
        // "0 open pull requests" before GitHub has answered.
        let body_explains = self.github && self.queue.count() == 0;
        let (status, subtitle) = match self.queue.status {
            QueueStatus::Loading | QueueStatus::Failed(_) if body_explains => {
                (String::new(), String::new())
            }
            QueueStatus::Offline => (status, "local review".to_string()),
            _ => (status, format!("{} open pull requests", self.queue.count())),
        };
        let waiting = self
            .queue
            .items
            .iter()
            .filter(|it| it.section == QueueSection::WaitingForYou)
            .count();
        // Translucent like the rest of the queue (it looked solid at 88%).
        let header = self
            .card()
            .bg(rgba(t.colors.glass_surface))
            .shadow_lg()
            .px(px(20.))
            .py(px(12.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(crate::components::fs(30.))
                            .line_height(crate::components::fs(36.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Review queue"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .text_size(crate::components::fs(15.))
                            .child(div().text_color(rgb(t.colors.muted)).child(
                                if self.queue.filter.trim().is_empty() {
                                    subtitle
                                } else {
                                    let n = self
                                        .queue
                                        .rows()
                                        .iter()
                                        .filter(|r| matches!(r, QueueRow::Item(_)))
                                        .count();
                                    format!("{n} matching \"{}\"", self.queue.filter.trim())
                                },
                            ))
                            .when(!status.is_empty(), |d| {
                                d.child(div().text_color(rgb(status_color)).child(status))
                            }),
                    ),
            )
            // The right side balances the title: the spinner while GitHub
            // answers (T-116), then what is waiting for you, or the filter key.
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    // The first load has its own message in the body.
                    .when(
                        self.refreshing.is_some()
                            && !self.quiet_refresh
                            && !matches!(self.queue.status, QueueStatus::Loading),
                        |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(crate::components::fs(14.))
                                    .text_color(rgb(t.colors.muted))
                                    .child(components::spinner())
                                    .child("Refreshing…"),
                            )
                        },
                    )
                    .when(waiting > 0, |d| {
                        d.child(
                            div()
                                .px(px(12.))
                                .py(px(5.))
                                .rounded(px(crate::settings::pill()))
                                .bg(rgba(components::with_alpha(t.colors.brand, 0x2e)))
                                .text_color(rgb(t.colors.brand))
                                .text_size(crate::components::fs(14.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(format!("{waiting} waiting for you")),
                        )
                    })
                    .when(waiting == 0 && self.queue_has_rows(), |d| {
                        d.child(self.key_btn(
                            "queue-filter-top",
                            &self.kl(KeyAction::Filter),
                            "filter",
                            KeyAction::Filter,
                            cx,
                        ))
                    }),
            );
        let pick_local = cx.listener(|this, _, _, cx| this.pick_local_repository(cx));
        let open_pr_link = cx.listener(|this, _, _, cx| this.open_pr_link(cx));
        let placeholder = self.queue_placeholder(cx);
        let rows = self.queue.rows().into_iter().map(|row| match &row {
            QueueRow::Section { section, count } => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .pt(px(20.))
                .pb(px(8.))
                .child(components::section_label(t, queue::section_title(*section)))
                // A small pill with the count: one size, centred, readable
                // (a bare coloured digit sat on its own baseline, T-132).
                .child(
                    div()
                        .min_w(px(20.))
                        .h(px(18.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(crate::settings::pill()))
                        // "Waiting for you" is the one that asks for action: its
                        // count carries the accent (T-135).
                        .when(*section == Some(QueueSection::WaitingForYou), |d| {
                            d.bg(rgba(components::with_alpha(t.colors.brand, 0x2e)))
                                .text_color(rgb(t.colors.brand))
                        })
                        .when(*section != Some(QueueSection::WaitingForYou), |d| {
                            d.bg(rgba(t.colors.glass_hover))
                                .text_color(rgb(t.colors.ink))
                        })
                        .text_size(crate::components::fs(12.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(count.to_string()),
                ),
            QueueRow::Local => {
                let l = self.local_session();
                self.queue_row(
                    row.clone(),
                    "queue-local",
                    self.queue.is_selected(&row),
                    components::avatar(t, &l.repo_name, 30., t.colors.brand),
                    l.branch.clone(),
                    (
                        if l.hunks.is_empty() {
                            "no changes to review".to_string()
                        } else {
                            format!(
                                "{}, {} changes in {} files",
                                l.repo_name,
                                l.hunks.len(),
                                l.steps.len()
                            )
                        },
                        String::new(),
                    ),
                    l.target.clone(),
                    false,
                    cx,
                )
            }
            QueueRow::Item(i) => {
                let it = &self.queue.items[*i];
                let comments = match it.comments {
                    0 => String::new(),
                    1 => ", 1 comment".to_string(),
                    n => format!(", {} comments", queue::count(n.into())),
                };
                self.queue_row(
                    row.clone(),
                    gpui::ElementId::Name(format!("queue-{}", it.pr.key()).into()),
                    self.queue.is_selected(&row),
                    // The author's GitHub picture.
                    self.user_avatar(&it.author, 30.),
                    queue::plain_title(&it.title),
                    (
                        format!("{}/{}", it.pr.owner, it.pr.repo),
                        format!(" #{}, {}{}", it.pr.number, it.author, comments),
                    ),
                    queue::relative_time(&it.updated_at, now),
                    it.is_draft,
                    cx,
                )
            }
            QueueRow::ShowOlder { section, hidden } => {
                let section = *section;
                div().child(
                    div()
                        .id(gpui::ElementId::Name(format!("older-{section:?}").into()))
                        .px(px(26.))
                        .py(px(8.))
                        .text_size(crate::components::fs(16.))
                        .text_color(rgb(t.colors.muted))
                        .cursor_pointer()
                        .hover(|d| d.text_color(rgb(t.colors.ink)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.queue.expand(section);
                            cx.notify();
                        }))
                        .child(format!("Show {hidden} older")),
                )
            }
        });
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            // Same top margin as the description sheet, so the column
            // clears the window buttons and floats evenly (T-146).
            .pt(px(42.))
            .child(
                div()
                    .id("queue-scroll")
                    .track_scroll(&self.queue_scroll)
                    .w_full()
                    .max_w(px(806.))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .pb(px(96.))
                    .child(header)
                    .child(
                        div()
                            .mt(px(12.))
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(
                                components::button(
                                    t,
                                    "open-local-repository",
                                    ButtonKind::Secondary,
                                    None,
                                    "Open local repository…",
                                    Some(&self.kl(KeyAction::OpenLocal)),
                                )
                                .on_click(pick_local),
                            )
                            .when(self.github, |d| {
                                d.child(
                                    components::button(
                                        t,
                                        "open-pr-link",
                                        ButtonKind::Secondary,
                                        None,
                                        "Open PR from link…",
                                        Some(&self.kl(KeyAction::OpenPrLink)),
                                    )
                                    .on_click(open_pr_link),
                                )
                            }),
                    )
                    .when(
                        self.composing == Some(Field::Filter) || !self.queue.filter.is_empty(),
                        |d| {
                            d.child(
                                div()
                                    .mt(px(12.))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(components::icon(Icon::Search, 16., t.colors.muted))
                                    .child(
                                        div().flex_1().children(
                                            self.filter_field.as_ref().map(Textarea::new),
                                        ),
                                    )
                                    .child(self.act_btn("filter-clear", "esc", "clear", || {
                                        Box::new(CancelAct)
                                    })),
                            )
                        },
                    )
                    .when_some(placeholder, |d, p| d.child(p))
                    // T-119: the rows sit on the same dark glass as the
                    // header, so they read on any wallpaper.
                    // The local review has its row even when GitHub has no PRs.
                    .when(self.queue.count() > 0 || self.queue.has_local, |d| {
                        d.child(
                            div()
                                .mt(px(12.))
                                .px(px(8.))
                                .pb(px(8.))
                                .rounded(px(card_radius()))
                                .bg(rgba(t.colors.glass_surface))
                                .border_1()
                                .border_color(rgba(t.colors.hairline_strong))
                                .on_children_prepainted({
                                    let rows_at = self.queue_rows.clone();
                                    let scroll = self.queue_scroll.clone();
                                    // Kept in content coordinates, so they stay
                                    // right while the list scrolls.
                                    move |bounds, _, _| {
                                        let dy = scroll.offset().y;
                                        *rows_at.borrow_mut() = bounds
                                            .into_iter()
                                            .map(|mut b| {
                                                b.origin.y -= dy;
                                                b
                                            })
                                            .collect();
                                    }
                                })
                                .children(rows),
                        )
                    }),
            )
            .child(
                // Never wider than the window: in a narrow one the hints
                // wrap onto a second line instead of running off the edge.
                div()
                    .absolute()
                    .left(px(10.))
                    .right(px(10.))
                    .bottom(px(10.))
                    .flex()
                    .child(
                        components::glass_bar(t)
                            .flex_wrap()
                            .gap_y(px(6.))
                            .gap(px(16.))
                            // Moving, opening and filtering need rows (T-189).
                            .when(self.queue_has_rows(), |d| {
                                d.child(self.hint(
                                    &self.kl2(KeyAction::MoveDown, KeyAction::MoveUp),
                                    "move",
                                ))
                                .child(self.key_btn(
                                    "queue-open",
                                    &self.kl(KeyAction::Confirm),
                                    "review",
                                    KeyAction::Confirm,
                                    cx,
                                ))
                                .child(self.key_btn(
                                    "queue-filter",
                                    &self.kl(KeyAction::Filter),
                                    "filter",
                                    KeyAction::Filter,
                                    cx,
                                ))
                            })
                            .when(self.github, |d| {
                                d.child(
                                    div()
                                        .id("queue-refresh")
                                        .cursor_pointer()
                                        .child(self.hint(&self.kl(KeyAction::Refresh), "refresh"))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.refresh_queue(cx)),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("queue-settings")
                                    .cursor_pointer()
                                    .child(self.hint(&self.kl(KeyAction::Settings), "settings"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_settings(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(self.key_btn(
                                "queue-keys",
                                &self.kl(KeyAction::Help),
                                "all keys",
                                KeyAction::Help,
                                cx,
                            ))
                            .child(self.key_btn(
                                "queue-quit",
                                &self.kl(KeyAction::BackToQueue),
                                "quit",
                                KeyAction::BackToQueue,
                                cx,
                            )),
                    ),
            )
    }

    /// One queue row: avatar, title (+ badges), meta line, time on the right.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn queue_row(
        &self,
        row: QueueRow,
        id: impl Into<gpui::ElementId>,
        selected: bool,
        avatar: gpui::Div,
        title: String,
        meta: (String, String),
        right: String,
        draft: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = &self.theme;
        let whole = format!("{title}\n{}{}", meta.0, meta.1);
        let id: gpui::ElementId = id.into();
        let key = format!("{id:?}");
        let fill = match &self.fx.row_hover {
            Some((k, start)) if *k == key && !selected => {
                let p = eased(*start, motion::dur::MICRO, Instant::now());
                let c = t.colors.glass_subtle;
                (c & !0xff) | (((c & 0xff) as f32 * p) as u32)
            }
            _ => 0,
        };
        div().child(
            components::list_row_with(t, id, false, false)
                .bg(rgba(fill))
                .cursor_pointer()
                // A click opens the PR, as ↵ on the selected row does (the
                // rows had no click at all, user 2026-12-07).
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.queue.select(&row) {
                        this.dispatch(KeyAction::Confirm, cx);
                    }
                }))
                .on_hover(cx.listener(move |this, hov: &bool, _, cx| {
                    if *hov {
                        this.fx.row_hover = Some((key.clone(), Instant::now()));
                    } else if this.fx.row_hover.as_ref().is_some_and(|(k, _)| *k == key) {
                        this.fx.row_hover = None;
                    }
                    cx.notify();
                }))
                .when(can_be_cut(&whole), |d| {
                    d.tooltip(components::tooltip(t, &whole, None))
                })
                .rounded(px(crate::settings::rr(12.)))
                .px(px(12.))
                .py(px(10.))
                .gap(px(14.))
                .border_1()
                .border_color(rgba(0))
                .when(selected, |d| {
                    d.bg(rgba(t.colors.glass_hover))
                        .border_color(rgba(t.colors.hairline_strong))
                })
                .child(avatar)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(crate::components::fs(16.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(title),
                                )
                                .when(draft, |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .px(px(7.))
                                            .rounded(px(crate::settings::rr(6.)))
                                            .bg(rgba(t.colors.glass_hover))
                                            .text_size(crate::components::fs(12.))
                                            .text_color(rgb(t.colors.muted))
                                            .child("Draft"),
                                    )
                                }),
                        )
                        // The repository gives way; the number, author and
                        // comment count stay (T-123).
                        .child(
                            div()
                                .flex()
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.muted))
                                .whitespace_nowrap()
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(meta.0),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .max_w(relative(0.75))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(meta.1),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(crate::components::fs(13.))
                        .text_color(rgb(t.colors.muted))
                        .opacity(0.75)
                        .child(right),
                ),
        )
    }
}
