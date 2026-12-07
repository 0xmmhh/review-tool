use super::*;

impl AppView {
    /// `m`: a comment composer under the cursor line (T-080, v1-05).
    pub(super) fn open_composer(&mut self) {
        let Some(&k) = self.step_hunks().get(self.hunk_cur) else {
            return;
        };
        if self.collapsed(k) {
            return;
        }
        self.composer_at = Some((self.nav.step, self.hunk_cur, self.line_cur));
        self.fx.composer_out = None;
        self.fx.composer_in = Some(Instant::now());
        self.clear_comment = true;
        self.composing = Some(Field::Comment);
        self.focus_field = Some(Some(Field::Comment));
        self.follow = true;
    }

    /// The composer's text and the line it is about, if open.
    pub(super) fn composer_target(&self, cx: &Context<Self>) -> Option<(usize, usize, String)> {
        let (step, i, line) = self.composer_at?;
        let &k = self.s.steps.get(step)?.hunks.get(i)?;
        let text = self
            .comment_field
            .as_ref()?
            .read(cx)
            .value()
            .trim()
            .to_string();
        Some((k, line, text))
    }

    /// esc / Cancel: the composer folds away the way it opened (T-114);
    /// `tick_motion` drops it once the fold is over.
    pub(super) fn cancel_composer(&mut self) {
        if self.composer_at.is_none() {
            return;
        }
        self.composing = None;
        self.focus_field = Some(None);
        self.fx.composer_in = None;
        self.fx.composer_out = Some(Instant::now());
    }

    pub(super) fn close_composer(&mut self) {
        self.fx.composer_out = None;
        self.composer_at = None;
        self.clear_comment = true;
        self.composing = None;
        self.focus_field = Some(None);
    }

    /// "Add to review" (⌘↵): hold the comment until the verdict.
    pub(super) fn add_to_review(&mut self, cx: &mut Context<Self>) {
        let Some((k, line, text)) = self.composer_target(cx) else {
            return;
        };
        if !text.is_empty() {
            let msg = match self.s.add_draft(k, &self.s.hunks[k].lines[line], &text) {
                Ok(()) => {
                    let n = self.s.drafts().len();
                    format!(
                        "Held for your review, {n} comment{}",
                        if n == 1 { "" } else { "s" }
                    )
                }
                Err(e) => format!("Could not hold the comment: {e}"),
            };
            self.show_toast(msg, cx);
        }
        self.close_composer();
    }

    /// "Comment now": post this one comment to GitHub at once.
    pub(super) fn comment_now(&mut self, cx: &mut Context<Self>) {
        let (Some((k, line, text)), Some(d)) = (self.composer_target(cx), self.s.pr.clone()) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let l = &self.s.hunks[k].lines[line];
        let Some((side, no)) = crate::session::draft_anchor(l) else {
            return;
        };
        let comment = git::ReviewComment {
            path: self.s.hunks[k].path.clone(),
            side: if side == "old" {
                git::Side::Old
            } else {
                git::Side::New
            },
            line: no,
            body: text,
        };
        // It stays on its line at once, like a note (user, 2026-12-07: it
        // vanished from the diff); the reload after the post replaces this
        // copy with GitHub's.
        if let Some((pr, entries)) = self.conversation.as_mut()
            && *pr == d.pr
        {
            entries.push(git::Entry {
                id: None,
                bot: false,
                author: self.viewer.clone().unwrap_or_else(|| "You".into()),
                body: comment.body.clone(),
                created_at: chrono_now(),
                kind: git::EntryKind::Inline {
                    path: comment.path.clone(),
                    line: Some(no),
                    id: None,
                    reply_to: None,
                    diff_hunk: None,
                    side: Some(if side == "old" { "LEFT" } else { "RIGHT" }.into()),
                },
            });
        }
        self.close_composer();
        let job = cx.background_executor().spawn(async move {
            GithubRest::new(SystemRunner).post_inline_comment(&d.pr, &d.head_sha, &comment)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                let msg = match result {
                    Ok(()) => "Commented on GitHub".to_string(),
                    Err(e) => format!("Could not comment: {e}"),
                };
                view.show_toast(msg, cx);
                view.conv_refresh = true;
                view.load_conversation(cx);
            });
        })
        .detach();
    }
}

/// Now as GitHub writes times (`2026-12-07T10:00:00Z`), for a comment shown
/// before GitHub has sent it back.
fn chrono_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    crate::queue::format_rfc3339(secs)
}
