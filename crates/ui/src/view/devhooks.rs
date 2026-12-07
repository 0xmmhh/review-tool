use super::*;

impl AppView {
    /// Dev hooks that act once a review has started (`REVIEW_ASK`,
    /// `REVIEW_DRAFT`, `REVIEW_HOLD`, `REVIEW_KEYS_AFTER_START`): after a PR's
    /// autostart, or at launch with `REVIEW_START=workspace`.
    pub(super) fn after_start_hooks(&mut self, cx: &mut Context<Self>) {
        // REVIEW_ASK="question" opens the Ask panel and asks it
        // about the cursor line (dev; runs the real agent).
        // REVIEW_WORST_ASK=1: a long made-up conversation in the panel (dev).
        if crate::worst::enabled() && std::env::var_os("REVIEW_WORST_ASK").is_some() {
            self.ask_open = true;
            self.ask_msgs = crate::worst::ask();
        }
        if let Ok(q) = std::env::var("REVIEW_ASK") {
            self.ask_open = true;
            self.ask_question(q, cx);
        }
        // REVIEW_DRAFT="text" holds a comment on the cursor line
        // (dev; local only, never posted).
        if let Ok(text) = std::env::var("REVIEW_DRAFT")
            && let Some(&k) = self.step_hunks().get(self.hunk_cur)
        {
            let line = self.s.hunks[k].lines[self.line_cur].clone();
            let _ = self.s.add_draft(k, &line, &text);
        }
        // REVIEW_EXPAND_NOTES=1 opens every agent note in full (dev; a note
        // opens with a click, which has no key).
        if std::env::var_os("REVIEW_EXPAND_NOTES").is_some() {
            self.expanded_notes = (0..self.s.notes.len()).collect();
        }
        // REVIEW_HOLD="j:60" presses `j` 60 times at key-repeat
        // pace (33 ms), like a held key (dev; with REVIEW_PROFILE).
        if let Ok(hold) = std::env::var("REVIEW_HOLD")
            && let Some((key, n)) = hold.split_once(':')
            && let Ok(n) = n.parse::<usize>()
        {
            let key = key.to_string();
            cx.spawn(async move |this, cx| {
                for _ in 0..n {
                    cx.background_executor()
                        .timer(Duration::from_millis(33))
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        let start = Instant::now();
                        view.replay_keys(&key, cx);
                        if std::env::var_os("REVIEW_PROFILE").is_some() {
                            eprintln!(
                                "review: hold key handled in {:.1} ms",
                                start.elapsed().as_secs_f32() * 1000.
                            );
                        }
                    });
                }
            })
            .detach();
        }
        // REVIEW_KEYS_AFTER_START="d\n" replays keys in the review
        // (dev; `\n` is Enter).
        if let Ok(keys) = std::env::var("REVIEW_KEYS_AFTER_START") {
            let keys = keys
                .replace("\\n", "\n")
                .replace("\\t", "\t")
                .replace("\\e", "\u{1b}");
            // With REVIEW_DELAY_MS, `|`-separated groups play 700 ms apart
            // after a 1 s pause, so a recording shows each motion.
            if std::env::var_os("REVIEW_DELAY_MS").is_some() {
                let groups: Vec<String> = keys.split('|').map(str::to_string).collect();
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1000))
                        .await;
                    for g in groups {
                        let _ = this.update(cx, |view, cx| {
                            view.replay_keys(&g, cx);
                            cx.notify();
                        });
                        cx.background_executor()
                            .timer(Duration::from_millis(700))
                            .await;
                    }
                })
                .detach();
                return;
            }
            self.replay_keys(&keys, cx);
            eprintln!(
                "review: after keys screen={:?} step={} cursor={:?} visual={:?}",
                self.nav.screen,
                self.nav.step,
                (self.hunk_cur, self.line_cur),
                self.visual
            );
        }
    }

    /// Feed typed characters through the keymap (dev hooks).
    pub(super) fn replay_keys(&mut self, keys: &str, cx: &mut Context<Self>) {
        let (mut ctrl, mut cmd, mut alt) = (false, false, false);
        for (i, c) in keys.chars().enumerate() {
            // `^j` is ctrl-j, `⌘j` is cmd-j, `⌥⌘←` alt-cmd-left.
            if c == '⌥' && !alt {
                alt = true;
                continue;
            }
            if c == '^' && !ctrl {
                ctrl = true;
                continue;
            }
            if c == '⌘' && !cmd {
                cmd = true;
                continue;
            }
            let ch = if ctrl || cmd {
                c.to_ascii_lowercase()
            } else {
                c
            }
            .to_string();
            let name = match c {
                '\n' => "enter",
                '\t' => "tab",
                '\u{1b}' => "escape",
                ' ' => "space",
                '←' => "left",
                '→' => "right",
                _ => ch.as_str(),
            };
            // The keys screen owns the keyboard while it is open.
            if self.help && self.help_press(name, Some(&ch), (ctrl, alt, false, cmd), cx) {
                (ctrl, cmd, alt) = (false, false, false);
                continue;
            }
            let key = Key::from_platform(name, Some(&ch), ctrl, alt, false, cmd);
            (ctrl, cmd, alt) = (false, false, false);
            if let Feed::Actions(actions) = self.keymap.feed(self.mode(), &key, i as u64) {
                for action in actions {
                    self.dispatch(action, cx);
                }
            }
        }
        if let Some(action) = self.keymap.tick(u64::MAX) {
            self.dispatch(action, cx);
        }
    }
}
