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
        let body = self
            .verdict_text
            .as_ref()
            .map(|v| v.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let comments: Vec<git::ReviewComment> = self
            .s
            .drafts()
            .iter()
            .filter_map(|dr| {
                let (i, _) = self.s.draft_pos(dr)?;
                Some(git::ReviewComment {
                    path: self.s.hunks[i].path.clone(),
                    side: if dr.side == "old" {
                        git::Side::Old
                    } else {
                        git::Side::New
                    },
                    line: dr.line,
                    body: dr.text.clone(),
                })
            })
            .collect();
        self.submitting = true;
        self.composing = None;
        self.focus_field = Some(None);
        let sent_pr = d.pr.clone();
        let job = cx.background_executor().spawn(async move {
            GithubRest::new(SystemRunner).submit_review(
                &d.pr,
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
                        view.s.clear_drafts();
                        view.clear_verdict = true;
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
                            .on_click(|_, w, cx| w.dispatch_action(Box::new(ReviewAgainBtn), cx)),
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
                            Some(&self.kl(KeyAction::BackToQueue)),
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
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(OpenGithubBtn), cx)),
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
                            .on_click(|_, w, cx| w.dispatch_action(Box::new(ReviewAgainBtn), cx)),
                        )
                    }),
            )
    }

    pub(super) fn render_verdict(&self) -> gpui::Div {
        let t = &self.theme;
        let p = self.progress();
        let held = self.s.drafts().len();
        let label = |text: &str| {
            div()
                .text_size(crate::components::fs(13.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(t.colors.faint))
                .child(text.to_uppercase())
        };
        let section = || self.card().p(px(20.)).flex().flex_col().gap(px(14.));
        let (number, heading) = match &self.s.pr {
            Some(d) => (
                Some(format!("#{}", d.pr.number)),
                queue::plain_title(&d.title),
            ),
            None => (None, self.s.branch.clone()),
        };
        // No card while loading or when the repo has no CI at all (T-144).
        let checks = self.s.pr.as_ref().and_then(|d| {
            let body = match self.checks.as_ref().filter(|(p, _)| *p == d.pr) {
                None => return None,
                Some((_, Err(err))) => div()
                    .text_color(rgb(t.colors.deletion))
                    .child(format!("Could not load the checks: {err}")),
                Some((_, Ok(runs))) if runs.is_empty() => return None,
                Some((_, Ok(runs))) => self.render_checks(runs),
            };
            Some(section().child(body))
        });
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
        } else if self.s.pr.is_none() {
            (
                "Local review",
                "There is no pull request here, so nothing is sent to GitHub.".to_string(),
            )
        } else {
            (
                "Finish your review",
                format!("Pick a verdict. It goes to GitHub together with {notes}."),
            )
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
                    d.child(div().text_color(rgb(t.colors.muted)).child("Submitting…"))
                })
                .child(
                    submit(
                        "submit-comment",
                        ButtonKind::Secondary,
                        "Comment",
                        Some(if own { "⌘↵" } else { "⌥⌘↵" }),
                    )
                    .on_click(|_, w, cx| w.dispatch_action(Box::new(SubmitComment), cx)),
                )
                .when(!own, |d| {
                    d.child(
                        submit(
                            "submit-changes",
                            ButtonKind::Danger,
                            "Request changes",
                            Some("⇧⌘↵"),
                        )
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(SubmitRequestChanges), cx)),
                    )
                    .child(
                        submit("submit-approve", ButtonKind::Primary, "Approve", Some("⌘↵"))
                            .on_click(|_, w, cx| w.dispatch_action(Box::new(SubmitApprove), cx)),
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
                    .child(
                        div()
                            .text_size(crate::components::fs(14.))
                            .text_color(rgb(t.colors.muted))
                            .child(verdict_about),
                    ),
            )
            .child(label("Message (optional)"))
            .when_some(self.verdict_text.as_ref(), |d, v| d.child(Textarea::new(v)))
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
                                Some("Y"),
                            )
                            .on_click(|_, w, cx| w.dispatch_action(Box::new(CopyForAgentBtn), cx)),
                        )
                    })
                    .child(
                        div()
                            .text_size(crate::components::fs(14.))
                            .text_color(rgb(t.colors.muted))
                            .child(if self.composing == Some(Field::Verdict) {
                                self.hint("esc", "stop writing").into_any_element()
                            } else {
                                self.hint("↵", "write").into_any_element()
                            }),
                    )
                    .child(div().flex_1())
                    .children(actions),
            );
        let sent = self.sent_view();
        let verdict = match &sent {
            Some(x) => self.render_sent(x),
            None => verdict_form,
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
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(12.))
                                .children(number.map(|n| {
                                    div()
                                        .flex_none()
                                        .mt(px(5.))
                                        .px(px(8.))
                                        .rounded(px(crate::settings::rr(6.)))
                                        .border_1()
                                        .border_color(rgba(t.colors.hairline))
                                        .bg(rgba(t.colors.glass_subtle))
                                        .font_family(diffview::mono())
                                        .text_size(crate::components::fs(15.))
                                        .text_color(rgb(t.colors.muted))
                                        .child(n)
                                }))
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_size(crate::components::fs(26.))
                                        .line_height(crate::components::fs(33.))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(heading),
                                ),
                        )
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
                .children(checks.map(|c| c.flex_none()))
                .child(verdict.flex_none()),
        )
    }

    /// The CI card's content (v1-16): summary, bar, then each run with
    /// failures first.
    pub(super) fn render_checks(&self, runs: &[git::CheckRun]) -> gpui::Div {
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
