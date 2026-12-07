use super::*;

impl AppView {
    pub(super) fn start_review(&mut self) {
        if matches!(self.nav.screen, Screen::Queue) {
            self.nav.open_pr(0);
        }
        self.nav.start_review(self.s.steps.len());
        self.reviewing = self.open.clone();
        self.nav.step = self
            .s
            .saved_step()
            .min(self.s.steps.len().saturating_sub(1));
        self.steps_scroll.scroll_to_item(self.nav.step);
        self.reset_cursor();
    }

    /// "Write another review": the sent card steps aside for the form.
    pub(super) fn review_again(&mut self) {
        self.again = self.s.pr.as_ref().map(|d| d.pr.clone());
        self.submitted = None;
    }

    /// Whether hunk `id` changed after your last review of this PR.
    pub(super) fn is_new_since(&self, id: &HunkId) -> bool {
        self.round
            .as_ref()
            .is_some_and(|r| self.s.pr.as_ref().is_some_and(|d| d.pr == r.pr) && r.new.contains(id))
    }

    /// Your latest review of the open PR on GitHub (made here or on
    /// github.com) and the lines changed since its commit (T-117).
    pub(super) fn load_round(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.s.pr.clone() else {
            return;
        };
        let Some(root) = crate::settings::workspace() else {
            return;
        };
        let job_detail = d.clone();
        let job = cx.background_executor().spawn(async move {
            let d = job_detail;
            let Some(review) = GithubRest::new(SystemRunner)
                .my_review(&d.pr)
                .map_err(|e| e.to_string())?
            else {
                return Ok::<_, String>(None);
            };
            if review.commit == d.head_sha {
                return Ok(Some((review, git::Changed::new(), 0)));
            }
            let lg = git::LocalGit::new(SystemRunner);
            let repo = lg.repo_dir(&root, &d.pr);
            let (changed, commits) = lg
                .changed_since(&repo, &review.commit, &d.head_sha)
                .map_err(|e| e.to_string())?;
            Ok(Some((review, changed, commits)))
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if view.s.pr.as_ref().is_none_or(|x| x.pr != d.pr) {
                    return;
                }
                match result {
                    Ok(Some((review, changed, commits))) => {
                        let new = view
                            .s
                            .hunks
                            .iter()
                            .filter(|h| {
                                changed.get(&h.path).is_some_and(|rs| {
                                    rs.iter().any(|r| {
                                        r.start < h.new.end.max(h.new.start + 1)
                                            && h.new.start < r.end
                                    })
                                })
                            })
                            .map(|h| h.id.clone())
                            .collect();
                        view.round = Some(Round {
                            pr: d.pr.clone(),
                            review,
                            commits,
                            new,
                        });
                    }
                    Ok(None) => view.round = None,
                    Err(e) => eprintln!("review: could not load your last review: {e}"),
                }
                view.frame_cards.borrow_mut().clear();
                cx.notify();
            });
        })
        .detach();
    }

    /// `↵` on "Review the new changes": the first hunk changed since your review.
    pub(super) fn go_first_new(&mut self) {
        let Some(r) = &self.round else {
            return;
        };
        let first = self.s.steps.iter().enumerate().find_map(|(si, st)| {
            st.hunks
                .iter()
                .position(|&k| r.new.contains(&self.s.hunks[k].id))
                .map(|h| (si, h))
        });
        let Some((step, h)) = first else {
            return;
        };
        self.nav.set_tab(Tab::Changes);
        if step != self.nav.step {
            self.go_step(step as isize - self.nav.step as isize);
        }
        self.hunk_cur = h;
        self.line_cur = 0;
        self.ext_cur = None;
        let k = self.s.steps[step].hunks[h];
        let id = self.s.hunks[k].id.clone();
        if self.collapsed(k) {
            self.unfold(id);
        }
        self.follow = true;
    }

    /// CI check runs for the selected PR, in the background.
    fn load_pr_checks(&mut self, pr: PrRef, cx: &mut Context<Self>) {
        let job_pr = pr.clone();
        let job = cx
            .background_executor()
            .spawn(async move { GithubRest::new(SystemRunner).checks(&job_pr) });
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |view, cx| {
                if matches!(&view.open, Some(Target::Pr(open)) if *open == pr) {
                    view.checks = Some((pr, result));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Back to the queue from any screen: what the queue tab, the Home button
    /// and the rail's Queue icon do (`q`'s destination).
    /// Open what the queue row points at: the local review or a GitHub PR.
    pub(super) fn open_target(&mut self, target: Target, cx: &mut Context<Self>) {
        // M2: from the queue, the description sheet drops in.
        if self.nav.screen == Screen::Queue {
            self.fx.sheet = Some(Instant::now());
        }
        let number = match &target {
            Target::Local => 0,
            Target::Pr(pr) => pr.number,
        };
        if self.open.as_ref() != Some(&target) {
            self.checks = None;
        }
        match &target {
            Target::Pr(pr) => {
                self.load_detail(pr.clone(), cx);
                self.load_pr_checks(pr.clone(), cx);
            }
            Target::Local => {
                self.activate_local();
                let busy = self
                    .planning
                    .as_ref()
                    .is_some_and(|(k, _)| *k == self.s.key);
                if !busy && let Some(job) = plan_job(&mut self.s) {
                    self.spawn_planning(job, cx);
                }
            }
        }
        self.open = Some(target);
        self.nav.open_pr(number);
    }

    pub(super) fn pick_local_repository(&mut self, cx: &mut Context<Self>) {
        let selected = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open local repository".into()),
        });
        cx.spawn(async move |this, cx| {
            let selected = selected.await;
            let _ = this.update(cx, |view, cx| {
                let path = match selected {
                    Ok(Ok(Some(paths))) => paths.into_iter().next(),
                    Ok(Ok(None)) => None,
                    Ok(Err(err)) => {
                        view.show_toast(format!("Could not open folder picker: {err}"), cx);
                        None
                    }
                    Err(_) => None,
                };
                let Some(path) = path else { return };
                match Session::load(&path, None) {
                    Ok(session) if session.hunks.is_empty() => {
                        view.show_toast("No changes to review in this repository.".into(), cx);
                    }
                    Ok(session) => {
                        view.s = session;
                        view.local_stash = None;
                        view.reviewing = None;
                        view.queue.has_local = true;
                        view.sync_queue_count();
                        view.reset_review_state();
                        view.open_target(Target::Local, cx);
                        cx.notify();
                    }
                    Err(err) => view.show_toast(format!("Could not open repository: {err}"), cx),
                }
            });
        })
        .detach();
    }

    /// Ask the agent for a plan in the background (T-071).
    pub(super) fn spawn_planning(&mut self, job: PlanJob, cx: &mut Context<Self>) {
        let PlanJob { key, cwd, req } = job;
        // Only the program's name: the command line may carry an API key.
        eprintln!("review: planning {key} with {}", super::agent_name());
        self.planning = Some((key.clone(), Instant::now()));
        let task = cx.background_executor().spawn(async move {
            agent::planning::run(&crate::settings::agent_cmd(), &cwd, login_path(), &req)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| view.plan_done(&key, result, cx));
        })
        .detach();
    }

    /// The agent's plan arrived: cache it and use it wherever its session is.
    pub(super) fn plan_done(
        &mut self,
        key: &str,
        result: Result<agent::Plan, String>,
        cx: &mut Context<Self>,
    ) {
        let took = self
            .planning
            .take_if(|(k, _)| k == key)
            .map_or(0., |(_, t)| t.elapsed().as_secs_f32());
        let plan = match result {
            Ok(plan) => plan,
            Err(err) => {
                eprintln!("review: planning {key} failed after {took:.0}s: {err}");
                self.plan_error = Some(err.clone());
                self.show_toast(format!("{} could not plan: {err}", agent_name()), cx);
                return;
            }
        };
        eprintln!(
            "review: planned {key} in {took:.0}s: {} steps, {} notes",
            plan.steps.len(),
            plan.notes.len()
        );
        self.plan_error = None;
        let msg = format!(
            "{} planned {} steps, {} notes",
            agent_name(),
            plan.steps.len(),
            plan.notes.len()
        );
        if self.s.key == key {
            self.s.cache_plan(&plan);
            self.s.apply_plan(&plan, true);
            // Mid-review: the steps changed under the cursor.
            if self.nav.total_steps > 0 {
                self.nav.total_steps = self.s.steps.len();
                self.nav.step = self.nav.step.min(self.s.steps.len().saturating_sub(1));
                self.fx = Fx::default();
                self.reset_cursor();
            }
            self.show_toast(msg, cx);
        } else if let Prepare::Ready(_, session) = &mut self.prepare
            && session.key == key
        {
            session.cache_plan(&plan);
            session.apply_plan(&plan, true);
        } else if let Some(local) = self.local_stash.as_mut().filter(|l| l.key == key) {
            local.cache_plan(&plan);
            local.apply_plan(&plan, true);
        }
        cx.notify();
    }

    /// `⇧R` or the Retry button: run the agent's failed job again, the last
    /// question first, else the plan (T-136).
    pub(super) fn retry_agent(&mut self, cx: &mut Context<Self>) {
        // Running it again cannot help when the agent is not installed:
        // open Setup, where it can be fixed and tested.
        if !self.agent_available() {
            self.open_setup(cx);
            return;
        }
        let failed_answer = matches!(
            self.ask_msgs.last(),
            Some(ask::Msg::Agent {
                error: Some(_),
                running: false,
                ..
            })
        );
        if failed_answer && let Some(q) = self.last_question.clone() {
            let n = self.ask_msgs.len();
            self.ask_msgs.truncate(n.saturating_sub(2));
            self.ask_question(q, cx);
            return;
        }
        if self.plan_error.is_some() && self.planning.is_none() {
            self.s.planned_by_agent = false;
            if let Some(job) = plan_job(&mut self.s) {
                self.show_toast("Planning again…".to_string(), cx);
                self.spawn_planning(job, cx);
            }
        } else {
            self.show_toast("Nothing to retry".to_string(), cx);
        }
    }

    pub(super) fn planning_since(&self, session: &Session) -> Option<Instant> {
        self.planning
            .as_ref()
            .filter(|(key, _)| *key == session.key)
            .map(|(_, since)| *since)
    }

    pub(super) fn plan_indicator(&self, session: &Session) -> gpui::Div {
        match self.planning_since(session) {
            Some(since) => self.ai_activity(format!(
                "{} is planning the steps… {}s",
                agent_name(),
                since.elapsed().as_secs()
            )),
            None => div().child(self.plan_status(session)),
        }
    }

    /// What the start bar says about the plan of `s`.
    pub(super) fn plan_status(&self, s: &Session) -> String {
        if self.planning.as_ref().is_some_and(|(k, _)| *k == s.key) {
            return format!("{} is planning the review…", agent_name());
        }
        if s.planned_by_agent {
            let notes = s.notes.len();
            return format!(
                "{} planned {} steps, {} note{}",
                agent_name(),
                s.steps.len(),
                notes,
                if notes == 1 { "" } else { "s" }
            );
        }
        // What went wrong, in a few words; the steps then follow the files
        // (user, 2026-12-06: "using 4 steps, one per file" told nothing).
        if self.plan_error.is_some() && !self.agent_available() {
            return format!("{} is not installed", agent_name());
        }
        match &self.plan_error {
            Some(e) => format!("No plan: {} {}", agent_name(), plan_failure(e)),
            None => format!("{} steps, one per file", s.steps.len()),
        }
    }

    /// Check the PR out and diff it in the background; once done, the start
    /// bar offers "Start the review".
    pub(super) fn start_prepare(&mut self, detail: PrDetail, cx: &mut Context<Self>) {
        let pr = detail.pr.clone();
        match &self.prepare {
            Prepare::Running(p) | Prepare::Ready(p, _) if *p == pr => return,
            _ => {}
        }
        self.prepare = Prepare::Running(pr.clone());
        let job_detail = detail.clone();
        let job = cx
            .background_executor()
            .spawn(async move { prepare_pr(&job_detail) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if !matches!(&view.prepare, Prepare::Running(p) if *p == pr) {
                    return;
                }
                if let Ok((worktree, hunks)) = &result {
                    eprintln!(
                        "review: prepared {} at {} ({} hunks)",
                        pr.key(),
                        worktree.display(),
                        hunks.len()
                    );
                }
                let mut job = None;
                view.prepare = match result {
                    Ok((worktree, hunks)) => {
                        let mut session = Session::from_pr(worktree, &detail, hunks);
                        job = plan_job(&mut session);
                        Prepare::Ready(pr.clone(), Box::new(session))
                    }
                    Err(err) => Prepare::Failed(pr.clone(), err),
                };
                if let Some(job) = job {
                    view.spawn_planning(job, cx);
                }
                // T-117: the review on screen is of an older head (the cached
                // detail opened it): switch to the new one, same tab.
                if let Screen::Workspace { tab, .. } = view.nav.screen
                    && view.s.pr.as_ref().is_some_and(|d| {
                        d.pr == pr
                            && (d.head_sha != detail.head_sha || d.base_sha != detail.base_sha)
                    })
                    && matches!(view.prepare, Prepare::Ready(..))
                {
                    view.start_pr_review();
                    view.nav.set_tab(tab);
                    view.show_toast(
                        format!("{} pushed new commits, showing the latest", detail.author),
                        cx,
                    );
                }
                if std::env::var("REVIEW_AUTOSTART").as_deref() == Ok("1")
                    && matches!(view.nav.screen, Screen::Description { .. })
                {
                    // With REVIEW_DELAY_MS the description stays up a moment,
                    // so a recording shows both transitions (T-103).
                    let pause = std::env::var_os("REVIEW_DELAY_MS")
                        .map_or(Duration::ZERO, |_| Duration::from_millis(1500));
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(pause).await;
                        let _ = this.update(cx, |view, cx| {
                            if !matches!(view.nav.screen, Screen::Description { .. }) {
                                return;
                            }
                            view.confirm_description();
                            if std::mem::take(&mut view.conv_refresh) {
                                view.load_conversation(cx);
                            }
                            view.after_start_hooks(cx);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `Enter` on the description: a freshly prepared PR starts its review,
    /// the one already under review resumes at its step (T-060).
    pub(super) fn confirm_description(&mut self) {
        let title = self.description_title();
        let from = self.desc_title_spot.get();
        match (&self.prepare, &self.open) {
            (Prepare::Ready(p, _), Some(Target::Pr(open))) if p == open => self.start_pr_review(),
            _ if self.can_resume() => self.nav.resume_review(),
            (_, Some(Target::Local)) => self.start_review(),
            _ => {}
        }
        // M3: the title flies into the sidebar while the workspace builds in.
        if matches!(self.nav.screen, Screen::Workspace { .. }) {
            let now = Instant::now();
            self.side_title_spot.set(None);
            // Off unless "Animate the title" is on (user, 2026-12-06).
            let from = from.filter(|_| crate::settings::title_motion());
            self.fx.hero = from.map(|from| crate::transitions::Hero {
                text: title,
                from,
                start: None,
            });
            self.fx.ws_enter = Some(now);
            self.fx.step_enter = Some(now + crate::transitions::MAIN_DELAY);
            self.fx.step_exit = None;
        }
    }

    /// The big title of the description screen.
    pub(super) fn description_title(&self) -> String {
        match &self.open {
            Some(Target::Pr(pr)) => self
                .detail
                .as_ref()
                .filter(|d| &d.pr == pr)
                .map(|d| d.title.clone())
                .or_else(|| self.queue.item(pr).map(|it| it.title.clone()))
                .unwrap_or_else(|| pr.key()),
            _ => self.s.branch.clone(),
        }
    }

    /// M3: sidebar block `i` fading and rising in, one after another.
    pub(super) fn ws_block(&self, i: usize, now: Instant) -> (f32, f32) {
        let Some(start) = self.fx.ws_enter else {
            return (1., 0.);
        };
        let p = eased_after(
            start,
            crate::transitions::STAGGER * i as u32,
            crate::transitions::BLOCK_IN,
            now,
        );
        (p, 6. * (1. - p))
    }

    /// M2: the start bar, after the sheet landed: (opacity, rise left).
    pub(super) fn bar_in(&self, now: Instant) -> (f32, f32) {
        let Some(start) = self.fx.sheet else {
            return (1., 0.);
        };
        let p = eased_after(
            start,
            crate::transitions::BAR_DELAY,
            motion::dur::CONTENT,
            now,
        );
        (p, crate::transitions::BAR_RISE * (1. - p))
    }

    /// Whether the open description belongs to the review in the workspace.
    pub(super) fn can_resume(&self) -> bool {
        self.open.is_some() && self.reviewing == self.open && self.nav.total_steps > 0
    }

    /// Make the prepared PR session the active one and enter the workspace.
    pub(super) fn start_pr_review(&mut self) {
        let Prepare::Ready(_, session) = std::mem::replace(&mut self.prepare, Prepare::Idle) else {
            return;
        };
        let previous = std::mem::replace(&mut self.s, *session);
        // Your last review of it and what changed since (T-117).
        self.round = None;
        self.round_refresh = true;
        if self.local_stash.is_none() {
            // Only the local review is worth keeping; an old PR session is dropped.
            if !previous.key.starts_with("local/") || previous.hunks.is_empty() {
                drop(previous);
            } else {
                self.local_stash = Some(previous);
            }
        }
        self.reset_review_state();
        self.start_review();
        self.conv_refresh = true;
        eprintln!(
            "review: reviewing {} — {} steps, {} hunks, {} approved",
            self.s.key,
            self.s.steps.len(),
            self.s.hunks.len(),
            self.approved.len()
        );
    }

    /// Back to the local review's session if a PR's is active.
    pub(super) fn activate_local(&mut self) {
        if let Some(local) = self.local_stash.take() {
            self.s = local;
            self.reviewing = None;
            self.reset_review_state();
        }
    }

    /// Per-session view state that must not leak between reviews.
    pub(super) fn reset_review_state(&mut self) {
        self.seen_sig = None;
        self.thread_sel = None;
        self.ask_msgs.clear();
        self.approved = self.s.approvals();
        self.expand.clear();
        self.expand_below.clear();
        self.unfolded.clear();
        self.folded.clear();
        self.fx = Fx::default();
    }

    /// An overlay as it opens (T-127): fades in over 250 ms while rising
    /// 8 px (`--duration-fast`, `--distance-base`). Nothing once it is open.
    pub(super) fn overlay_in(&self, overlay: gpui::Div) -> gpui::Div {
        match self.fx.overlay_in {
            Some(start) => {
                let p = eased(start, motion::dur::CONTENT, Instant::now());
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .opacity(p)
                    .child(
                        div()
                            .relative()
                            .top(px(8. * (1. - p)))
                            .size_full()
                            .child(overlay),
                    )
            }
            None => overlay,
        }
    }

    /// The local working-tree review, wherever it currently is.
    pub(super) fn local_session(&self) -> &Session {
        self.local_stash.as_ref().unwrap_or(&self.s)
    }

    /// PR detail: from the cache at once, then from GitHub in the background.
    pub(super) fn load_detail(&mut self, pr: PrRef, cx: &mut Context<Self>) {
        let cache = JsonCache::new(JsonCache::default_dir());
        self.detail = cache
            .load::<PrDetail>(&detail_key(&pr))
            .map(|c| c.value)
            .filter(|d| d.pr == pr);
        self.detail_error = None;
        if let Some(d) = self.detail.clone() {
            self.start_prepare(d, cx);
        }
        let fetch_pr = pr.clone();
        let fetch = cx.background_executor().spawn(async move {
            GithubRest::new(SystemRunner).pr_detail(&fetch_pr).map(|d| {
                if crate::worst::enabled() {
                    crate::worst::detail(d)
                } else {
                    d
                }
            })
        });
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            let _ = this.update(cx, |view, cx| {
                // The user may have opened another PR meanwhile.
                if view.open != Some(Target::Pr(pr.clone())) {
                    return;
                }
                match result {
                    Ok(detail) => {
                        if !crate::worst::enabled() {
                            let _ = JsonCache::new(JsonCache::default_dir())
                                .save(&detail_key(&pr), &detail);
                        }
                        // A newer head than the cached detail: prepare again.
                        let stale = view.detail.as_ref().is_none_or(|d| {
                            d.head_sha != detail.head_sha || d.base_sha != detail.base_sha
                        });
                        view.detail = Some(detail.clone());
                        // Fresh title, body and comment count for the sidebar.
                        if view.s.pr.as_ref().is_some_and(|d| {
                            d.pr == pr
                                && d.head_sha == detail.head_sha
                                && d.base_sha == detail.base_sha
                        }) {
                            view.s.pr = Some(detail.clone());
                        }
                        if stale {
                            view.prepare = Prepare::Idle;
                            view.start_prepare(detail, cx);
                        }
                    }
                    Err(err) => view.detail_error = Some(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The open PR, fresh from GitHub (T-121): comments and reviews (new
    /// ones from others get a toast), the head (new commits switch the review
    /// to them, T-117), your last review and CI. `loud` is `R`; the quiet one
    /// runs every minute while a PR is open.
    pub(super) fn refresh_open_pr(&mut self, loud: bool, cx: &mut Context<Self>) {
        let Some(Target::Pr(pr)) = self.open.clone() else {
            return;
        };
        eprintln!(
            "review: refreshing {} ({})",
            pr.key(),
            if loud { "R" } else { "timer" }
        );
        if loud {
            self.show_toast("Checking GitHub for updates…".to_string(), cx);
        }
        if self.s.pr.as_ref().is_some_and(|d| d.pr == pr) {
            self.fetch_conversation(true, cx);
            self.round_refresh = true;
        }
        self.load_pr_checks(pr.clone(), cx);
        self.load_detail(pr, cx);
    }
}

/// Why the plan failed, in a few words after the agent's name (T-218: the
/// whole error ran off the bar). The full text stays in the log.
fn plan_failure(err: &str) -> String {
    let e = err.to_ascii_lowercase();
    let known = [
        ("did not start", "did not start"),
        ("timed out", "took too long"),
        ("timeout", "took too long"),
        ("429", "hit a rate limit"),
        ("rate limit", "hit a rate limit"),
        ("529", "is overloaded"),
        ("overloaded", "is overloaded"),
        ("401", "is not signed in"),
        ("unauthorized", "is not signed in"),
        ("api key", "is not signed in"),
        ("no json", "sent no plan"),
        ("not valid json", "sent no plan"),
        ("too long to be a plan", "sent no plan"),
        ("exited", "stopped"),
    ];
    if let Some((_, what)) = known.iter().find(|(k, _)| e.contains(k)) {
        return (*what).to_string();
    }
    // Unknown: its first clause, short.
    let first = err.lines().next().unwrap_or("failed");
    let clause = first.split([':', '(', ';']).next().unwrap_or(first).trim();
    let mut short: String = clause.chars().take(40).collect();
    if short.len() < clause.len() {
        short.push('…');
    }
    if short.is_empty() {
        "failed".into()
    } else {
        format!("failed: {short}")
    }
}

#[cfg(test)]
mod plan_failure_tests {
    use super::plan_failure;

    #[test]
    fn failures_read_in_a_few_words() {
        let start = "`false` did not start as an ACP agent (the agent exited). Is it installed?";
        assert_eq!(plan_failure(start), "did not start");
        assert_eq!(
            plan_failure("acp failed: provider returned 529 overloaded_error"),
            "is overloaded"
        );
        assert_eq!(plan_failure("`session/prompt` timed out"), "took too long");
        assert_eq!(
            plan_failure("the plan is not valid JSON: expected value"),
            "sent no plan"
        );
        assert_eq!(
            plan_failure("weird thing happened: details"),
            "failed: weird thing happened"
        );
    }
}
