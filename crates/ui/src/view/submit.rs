use super::*;

impl AppView {
    /// "Copy as AI prompt": what to fix, as plain text for a coding agent.
    /// Line comments (`path:line — text`) join this with T-080.
    pub(super) fn agent_handoff(&self, cx: &Context<Self>) -> String {
        let what = match &self.s.pr {
            Some(d) => format!("{} — {}", d.pr.key(), d.title),
            None => format!("{} ({})", self.s.branch, self.s.target),
        };
        let verdict = self
            .verdict_text
            .as_ref()
            .map(|v| v.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let p = self.progress();
        let mut out = format!(
            "Review of {what}\n{} of {} changes reviewed.\n",
            p.approved, p.total
        );
        if !verdict.is_empty() {
            out.push_str(&format!("\n{verdict}\n"));
        }
        let comments: Vec<String> = self
            .s
            .drafts()
            .iter()
            .filter_map(|d| {
                let (i, _) = self.s.draft_pos(d)?;
                Some(format!("{}:{} — {}", self.s.hunks[i].path, d.line, d.text))
            })
            .collect();
        if !comments.is_empty() {
            out.push_str("\nLine comments:\n");
            for c in comments {
                out.push_str(&format!("- {c}\n"));
            }
        }
        out
    }

    /// What the Submit tab says was sent: the review just sent from here,
    /// else your latest one on GitHub (T-117), unless you chose to write
    /// another.
    pub(super) fn sent_view(&self) -> Option<Submitted> {
        let pr = &self.s.pr.as_ref()?.pr;
        if self.again.as_ref() == Some(pr) {
            return None;
        }
        let round = self.round.as_ref().filter(|r| r.pr == *pr);
        // You went through everything pushed since your review: the old
        // verdict card steps aside for the form, to give a new one (T-144).
        if round
            .is_some_and(|r| !r.new.is_empty() && r.new.iter().all(|id| self.approved.contains(id)))
        {
            return None;
        }
        let local = self.submitted.as_ref().filter(|x| x.pr == *pr);
        match (local, round) {
            (Some(x), r) => Some(Submitted {
                commits: r.map_or(0, |r| r.commits),
                new: r.map_or(0, |r| r.new.len()),
                ..x.clone()
            }),
            (None, Some(r)) => Some(Submitted {
                pr: pr.clone(),
                event: match r.review.state.as_str() {
                    "APPROVED" => "APPROVE",
                    "CHANGES_REQUESTED" => "REQUEST_CHANGES",
                    _ => "COMMENT",
                }
                .to_string(),
                comments: None,
                notice: None,
                at: Some(r.review.submitted_at.clone()),
                commits: r.commits,
                new: r.new.len(),
            }),
            (None, None) => None,
        }
    }

    /// Submit the verdict text and every held comment as one GitHub review
    /// (T-082). The own-PR rule turns an approval into a comment.
    pub(super) fn submit_review(&mut self, verdict: git::Verdict, cx: &mut Context<Self>) {
        let Some(d) = self.s.pr.clone() else {
            return;
        };
        if self.submitting {
            return;
        }
        if self.detail.as_ref().is_some_and(|latest| {
            latest.pr == d.pr && (latest.head_sha != d.head_sha || latest.base_sha != d.base_sha)
        }) {
            self.show_toast(
                "The PR changed. Review the latest diff before submitting.".into(),
                cx,
            );
            return;
        }
        let body = self
            .verdict_text
            .as_ref()
            .map(|v| v.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let drafts = match &self.s.store {
            Some(store) => match store.drafts(&self.s.key) {
                Ok(drafts) => drafts,
                Err(err) => {
                    self.show_toast(format!("Could not load drafts: {err}"), cx);
                    return;
                }
            },
            None => Vec::new(),
        };
        let mut comments = Vec::with_capacity(drafts.len());
        let mut sent_ids = Vec::with_capacity(drafts.len());
        for draft in drafts {
            let Some((i, _)) = self.s.draft_pos(&draft) else {
                self.nav.set_tab(Tab::Verdict);
                self.show_toast("Resolve unmatched drafts before submitting.".into(), cx);
                return;
            };
            sent_ids.extend(draft.id);
            comments.push(git::ReviewComment {
                path: self.s.hunks[i].path.clone(),
                side: if draft.side == "old" {
                    git::Side::Old
                } else {
                    git::Side::New
                },
                line: draft.line,
                body: draft.text,
            });
        }
        let store = self.s.store.clone();
        let key = self.s.key.clone();
        self.submitting = true;
        self.composing = None;
        self.focus_field = Some(None);
        let sent_pr = d.pr.clone();
        let job = cx.background_executor().spawn(async move {
            GithubRest::new(SystemRunner).submit_review(
                &d.pr,
                &d.head_sha,
                d.viewer_is_author,
                verdict,
                &body,
                &comments,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                view.submitting = false;
                let msg = match result {
                    Ok(done) => {
                        if let Some(store) = &store {
                            for id in sent_ids {
                                if let Err(err) = store.delete_draft(&key, id) {
                                    view.show_toast(
                                        format!(
                                            "Review sent, but a draft could not be cleared: {err}"
                                        ),
                                        cx,
                                    );
                                    return;
                                }
                            }
                        }
                        if view.s.key == key {
                            view.clear_verdict = true;
                        }
                        view.submitted = Some(Submitted {
                            pr: sent_pr,
                            event: done.event.clone(),
                            comments: Some(done.comment_count),
                            notice: done.notice.clone(),
                            at: None,
                            commits: 0,
                            new: 0,
                        });
                        view.again = None;
                        view.round_refresh = true;
                        // It leaves "Waiting for you" on GitHub's side.
                        view.refresh_queue(cx);
                        let mut m = format!(
                            "Review submitted: {} with {} comment{}",
                            done.event.to_lowercase().replace('_', " "),
                            done.comment_count,
                            if done.comment_count == 1 { "" } else { "s" }
                        );
                        if let Some(n) = done.notice {
                            m.push_str(&format!(" ({n})"));
                        }
                        view.load_conversation(cx);
                        m
                    }
                    Err(e) => format!("Could not submit: {e}"),
                };
                view.show_toast(msg, cx);
            });
        })
        .detach();
    }

    /// The Verdict tab (T-081, v1-15/v1-16): hunks to go, what you went
    /// through (donut + Looks good / Read / Not seen), CI checks, and the
    /// verdict text with "Copy as AI prompt".
    /// The Submit tab after the review went out (T-116): what was sent,
    /// and where to go next.
    pub(super) fn render_sent(&self, x: &Submitted) -> gpui::Div {
        let t = &self.theme;
        let author = self
            .s
            .pr
            .as_ref()
            .map_or(String::new(), |d| d.author.clone());
        let (icon, color, title) = match x.event.as_str() {
            "APPROVE" => (
                Icon::Check,
                t.colors.success,
                "You approved this pull request",
            ),
            "REQUEST_CHANGES" => (Icon::X, t.colors.deletion, "You requested changes"),
            _ => (Icon::MessageSquare, t.colors.brand, "You commented"),
        };
        let with = match x.comments {
            None | Some(0) => String::new(),
            Some(1) => " with 1 line comment".to_string(),
            Some(n) => format!(" with {n} line comments"),
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let sent_line = match &x.at {
            Some(at) => format!("Sent {}{with}.", queue::relative_time(at, now)),
            None => format!("Sent{with}. GitHub lets {author} know."),
        };
        // T-117: the author pushed after your review.
        let news = (x.commits > 0).then(|| {
            let commits = match x.commits {
                1 => "1 commit".to_string(),
                n => format!("{n} commits"),
            };
            let changes = match x.new {
                0 => "none of the changes you saw".to_string(),
                1 => "1 change".to_string(),
                n => format!("{n} changes"),
            };
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(crate::settings::rr(10.)))
                .bg(rgba(components::with_alpha(t.colors.brand, 0x1a)))
                .border_1()
                .border_color(rgba(components::with_alpha(t.colors.brand, 0x55)))
                .text_size(crate::components::fs(15.))
                .child(components::icon(Icon::RefreshCw, 16., t.colors.brand))
                .child(format!(
                    "{author} pushed {commits} since your review, touching {changes}."
                ))
        });
        self.card()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .size(px(44.))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgba(components::with_alpha(color, 0x26)))
                            .child(components::icon(icon, 22., color)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(crate::components::fs(22.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(crate::components::fs(15.))
                                    .text_color(rgb(t.colors.muted))
                                    .child(sent_line),
                            )
                            .children(x.notice.as_ref().map(|n| {
                                div()
                                    .text_size(crate::components::fs(14.))
                                    .text_color(rgb(t.colors.faint))
                                    .child(n.clone())
                            })),
                    ),
            )
            .children(news)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    // With new changes, reviewing them is the next thing.
                    .when(x.new > 0, |d| {
                        d.child(
                            components::button(
                                t,
                                "sent-new",
                                ButtonKind::Primary,
                                Some(Icon::ArrowRight),
                                "Review the new changes",
                                Some("↵"),
                            )
                            .on_click(|_, w, cx| {
                                crate::chrome::send(w, Box::new(ReviewAgainBtn), cx)
                            }),
                        )
                    })
                    .child(
                        components::button(
                            t,
                            "sent-queue",
                            if x.new > 0 {
                                ButtonKind::Secondary
                            } else {
                                ButtonKind::Primary
                            },
                            Some(Icon::Inbox),
                            "Back to the queue",
                            // `q` goes back one level (the code), not here.
                            None,
                        )
                        .on_click(chrome::back_to_queue),
                    )
                    .child(
                        components::button(
                            t,
                            "sent-github",
                            ButtonKind::Secondary,
                            Some(Icon::Github),
                            "Open on GitHub",
                            Some(&self.kl(KeyAction::OpenOnGithub)),
                        )
                        .on_click(|_, w, cx| crate::chrome::send(w, Box::new(OpenGithubBtn), cx)),
                    )
                    .when(x.new == 0, |d| {
                        d.child(
                            components::button(
                                t,
                                "sent-again",
                                ButtonKind::Ghost,
                                None,
                                "Write another review",
                                Some("↵"),
                            )
                            .on_click(|_, w, cx| {
                                crate::chrome::send(w, Box::new(ReviewAgainBtn), cx)
                            }),
                        )
                    }),
            )
    }

    pub(super) fn render_verdict(&self) -> gpui::Div {
        let t = &self.theme;
        let p = self.progress();
        let drafts = self.s.drafts();
        let held = drafts.len();
        let unmatched = drafts
            .into_iter()
            .filter(|draft| self.s.draft_pos(draft).is_none());
        let label = |text: &str| {
            div()
                .text_size(crate::components::fs(13.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(t.colors.faint))
                .child(text.to_uppercase())
        };
        let section = || self.card().p(px(20.)).flex().flex_col().gap(px(14.));
        let own = self.s.pr.as_ref().is_some_and(|d| d.viewer_is_author);
        let notes = match held {
            0 => "no line comments".to_string(),
            1 => "your 1 line comment".to_string(),
            n => format!("your {n} line comments"),
        };
        let (verdict_title, verdict_about) = if own {
            (
                "Your own pull request",
                format!(
                    "GitHub does not let you approve your own pull request. Post {notes} as a \
                     comment, or copy them as a prompt and let your coding agent fix them."
                ),
            )
        } else {
            ("Finish your review", String::new())
        };
        let submit = |id: &'static str, kind, text: &str, key: Option<&str>| {
            components::button(t, id, kind, None, text, key)
        };
        let actions = self.s.pr.as_ref().map(|_| {
            div()
                .flex()
                .justify_end()
                .gap(px(10.))
                .when(self.submitting, |d| {
                    d.child(
                        div()
                            .text_color(rgb(t.colors.muted))
                            .child(format!("{} Submitting…", components::spinner())),
                    )
                })
                .child(
                    submit(
                        "submit-comment",
                        ButtonKind::Secondary,
                        "Comment",
                        Some(if own { "⌘↵" } else { "⌥⌘↵" }),
                    )
                    .on_click(|_, w, cx| crate::chrome::send(w, Box::new(SubmitComment), cx)),
                )
                .when(!own, |d| {
                    d.child(
                        submit(
                            "submit-changes",
                            ButtonKind::Danger,
                            "Request changes",
                            Some("⇧⌘↵"),
                        )
                        .on_click(|_, w, cx| {
                            crate::chrome::send(w, Box::new(SubmitRequestChanges), cx)
                        }),
                    )
                    .child(
                        submit("submit-approve", ButtonKind::Primary, "Approve", Some("⌘↵"))
                            .on_click(|_, w, cx| {
                                crate::chrome::send(w, Box::new(SubmitApprove), cx)
                            }),
                    )
                })
        });
        let verdict_form = section()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(crate::components::fs(17.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(verdict_title),
                    )
                    .when(!verdict_about.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.muted))
                                .child(verdict_about),
                        )
                    }),
            )
            .child(label("Message (optional)"))
            .when_some(self.verdict_text.as_ref(), |d, v| d.child(Textarea::new(v)))
            .children(unmatched.map(|draft| {
                div().flex().flex_col().gap(px(6.)).child(
                    "Unmatched draft — its original line is no longer in this diff. This review cannot be submitted while the draft is unmatched.",
                ).child(draft.text)
            }))
            // T-115: one row — the way out to an agent and the writing hint
            // on the left, the verdicts on the right.
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    // Your own PR: hand what reviewers asked for to a coding
                    // agent. On someone else's PR it has no use (T-116).
                    .when(own, |d| {
                        d.child(
                            components::button(
                                t,
                                "copy-for-agent",
                                ButtonKind::Ghost,
                                Some(Icon::Bot),
                                "Copy as AI prompt",
                                Some(&self.kl(KeyAction::CopyForAgent)),
                            )
                            .on_click(|_, w, cx| crate::chrome::send(w, Box::new(CopyForAgentBtn), cx)),
                        )
                    })
                    .child(
                        div()
                            .text_size(crate::components::fs(14.))
                            .text_color(rgb(t.colors.muted))
                            .child(if self.composing == Some(Field::Verdict) {
                                self.act_btn("verdict-cancel", "esc", "cancel writing", || {
                                    Box::new(CancelAct)
                                })
                                .into_any_element()
                            } else {
                                self.act_btn("verdict-write", "↵", "write", || Box::new(ConfirmAct))
                                    .into_any_element()
                            }),
                    )
                    .child(div().flex_1())
                    .children(actions),
            );
        let sent = self.sent_view();
        let verdict = match &sent {
            Some(x) if held == 0 => self.render_sent(x),
            _ => verdict_form,
        };
        // A scroll container in a flex column needs `min_h_0`, and its cards
        // must not shrink, or nothing overflows and nothing scrolls.
        div().size_full().flex().flex_col().child(
            div()
                .id("verdict")
                .track_scroll(&self.verdict_scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(16.))
                .pb(px(24.))
                .child(
                    div()
                        .pt(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        // Only what is still open, and only when the sidebar
                        // (which carries the same counter) is not on screen;
                        // a sent or finished review needs no sentence (T-145).
                        .when(
                            sent.is_none() && !p.is_complete() && !self.sidebar_shown(),
                            |d| {
                                d.child(
                                    div()
                                        .text_size(crate::components::fs(16.))
                                        .text_color(rgb(t.colors.muted))
                                        .child(p.headline_remaining()),
                                )
                            },
                        ),
                )
                .child(verdict.flex_none()),
        )
    }
}
