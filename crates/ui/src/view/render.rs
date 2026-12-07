use super::*;

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = self.render_frame(window, cx).into_any_element();
        // A waiting spinner was drawn: keep the frames coming so it turns.
        if components::take_spinner_seen() {
            window.request_animation_frame();
        }
        frame
    }
}

impl AppView {
    fn render_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_start = Instant::now();
        diffview::load_fonts();
        // text_xs / text_sm follow the interface size too (T-156).
        window.set_rem_size(px(16. * crate::settings::ui_scale()));
        // A palette picked in Settings applies at once (T-131).
        let wanted = crate::settings::palette_id();
        if wanted != self.palette {
            self.palette = wanted;
            self.theme = crate::settings::theme();
            chrome::apply_appearance(self.theme.appearance, cx);
        }
        // State only changes between frames: the cards are rebuilt once per frame.
        self.frame_cards.get_mut().clear();
        self.tick_motion(window);
        if std::mem::take(&mut self.round_refresh) {
            self.load_round(cx);
        }
        // T-115: a narrow window shows the step rail instead of the sidebar.
        let viewport = window.viewport_size();
        self.win_w = f32::from(viewport.width);
        self.win_h = f32::from(viewport.height);
        self.narrow = self.win_w < NARROW_W;
        if self.sidebar_room() || !matches!(self.nav.screen, Screen::Workspace { .. }) {
            self.side_overlay = false;
        }
        if self.refreshing.is_some() || (self.planning.is_some() && !motion::reduced_motion()) {
            window.request_animation_frame();
        }
        self.sync_reply(window, cx);
        let t = &self.theme;
        let now = Instant::now();
        // M12: a tab switch, however it happened (keys, clicks, esc).
        let shown = match self.nav.screen {
            Screen::Workspace { tab, .. } => Some(tab),
            _ => None,
        };
        if shown != self.last_tab {
            if let (Some(_), Some(tab)) = (self.last_tab, shown) {
                // The slide is off unless "Animate tab changes" is on.
                if crate::settings::tab_motion() {
                    self.fx.tab_change = Some(now);
                }
                // Noticed after this frame's tick: ask for the next frames.
                window.request_animation_frame();
                if tab == Tab::Verdict {
                    self.fx.verdict_in = Some(now);
                }
            }
            self.last_tab = shown;
        }
        // T-127: an overlay opening fades and rises in; closing stays instant
        // (a close should get out of the way).
        let overlay = self.help || self.setup.is_some() || self.settings.is_some();
        if overlay && !self.last_overlay {
            self.fx.overlay_in = Some(now);
            window.request_animation_frame();
        }
        self.last_overlay = overlay;
        // The sidebar shows and hides at once (user, 2026-12-06: the slide
        // of T-124 is gone, `d` just switches it).
        self.last_side =
            matches!(self.nav.screen, Screen::Workspace { .. }).then(|| self.sidebar_shown());
        // M3: the hero takes off once its landing spot has been laid out.
        // With no sidebar to land in (collapsed), or no spot after a moment,
        // there is no flight.
        let waited_long = self
            .fx
            .ws_enter
            .is_none_or(|s| now.saturating_duration_since(s) > Duration::from_millis(400));
        if let Some(h) = self.fx.hero.as_mut()
            && h.start.is_none()
        {
            if !(self.sidebar && !self.narrow)
                || (waited_long && self.side_title_spot.get().is_none())
            {
                self.fx.hero = None;
            } else if self.side_title_spot.get().is_some() {
                h.start = Some(now);
            }
        }
        let body = match self.nav.screen.clone() {
            Screen::Queue => self.render_queue(cx),
            Screen::Description { .. } => match self.fx.sheet {
                // M2: the queue fades out under the sheet dropping in.
                Some(start) => {
                    use crate::transitions as tr;
                    let queue_out = eased_after(start, Duration::ZERO, tr::QUEUE_OUT, now);
                    let drop = eased_after(start, Duration::ZERO, tr::SHEET_IN, now);
                    let fade = if motion::reduced_motion() {
                        1.
                    } else {
                        (tr::progress(start, Duration::ZERO, tr::SHEET_IN, now) * 2.).min(1.)
                    };
                    div()
                        .size_full()
                        .relative()
                        .when(queue_out < 1., |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full()
                                    .opacity(1. - queue_out)
                                    .child(self.render_queue(cx)),
                            )
                        })
                        .child(
                            self.render_description(cx)
                                .top(px(-tr::SHEET_DROP * (1. - drop)))
                                .opacity(fade),
                        )
                }
                None => self.render_description(cx),
            },
            Screen::Workspace { tab, .. } => self.render_workspace(tab, cx),
        };
        let hero = self.render_hero(now);
        // ... and dropped after it, so code between frames never sees stale ones.
        self.frame_cards.get_mut().clear();
        self.fetch_avatars(cx);
        // REVIEW_PROFILE=1 logs slow frames (building the element tree).
        if std::env::var_os("REVIEW_PROFILE").is_some() {
            let ms = frame_start.elapsed().as_secs_f32() * 1000.;
            let gap = self
                .last_frame
                .replace(frame_start)
                .map_or(0., |l| (frame_start - l).as_secs_f32() * 1000.);
            eprintln!("review: frame built in {ms:.1} ms, {gap:.1} ms since the last");
        }
        div()
            .id("root")
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &NextTabKey, _w, cx| {
                if this.composing.is_none() && !this.overlay_open() {
                    this.dispatch(KeyAction::NextTab, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PrevTabKey, _w, cx| {
                if this.composing.is_none() && !this.overlay_open() {
                    this.dispatch(KeyAction::PrevTab, cx);
                }
            }))
            .when_some(crate::settings::ui_font(), |d, f| d.font_family(f))
            .track_focus(&self.focus)
            // The composer's text field handles keys itself, so ⌘↵ and esc
            // are taken in the capture phase, before it sees them.
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // Typing goes to the field whenever it has focus, also after
                // a mouse click into it (keymap `Insert` mode then).
                this.composing = [
                    Field::Reply,
                    Field::Verdict,
                    Field::Comment,
                    Field::Ask,
                    Field::Description,
                    Field::Filter,
                ]
                .into_iter()
                .find(|&f| {
                    this.field(f)
                        .is_some_and(|r| r.focus_handle(cx).is_focused(window))
                });
                let ev = &*this.pc_keys(ev);
                if this.composing.is_some() && this.composer_key(ev, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|this, ev, _w, cx| this.on_key(ev, cx)))
            .on_action(cx.listener(|this, _: &chrome::BackToQueue, _w, cx| this.go_to_queue(cx)))
            .on_action(
                cx.listener(|this, _: &diffview::AddToReview, _w, cx| this.add_to_review(cx)),
            )
            .on_action(cx.listener(|this, _: &diffview::CommentNow, _w, cx| this.comment_now(cx)))
            .on_action(cx.listener(|this, _: &diffview::CancelComment, _w, cx| {
                this.cancel_composer();
                cx.notify();
            }))
            .on_action(cx.listener(|this, a: &CopyText, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(a.0.clone()));
                this.toast_error = false;
                this.toast = Some(("Copied the error".into(), Instant::now()));
                cx.notify();
            }))
            .on_action(cx.listener(|this, a: &AskDeleteComment, _, cx| {
                this.confirm_delete = Some(a.0);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CancelDeleteComment, _, cx| {
                this.confirm_delete = None;
                cx.notify();
            }))
            .on_action(cx.listener(|this, a: &DeleteComment, _, cx| {
                this.delete_comment(a.0, a.1, cx);
            }))
            .on_action(cx.listener(|this, action: &OpenAiNote, _, cx| {
                this.open_ai_note(action.0, cx);
            }))
            // Buttons that do what ↵, esc and ]t do (T-216: whatever has a
            // key can be clicked).
            .on_action(cx.listener(|this, _: &ConfirmAct, _w, cx| {
                this.dispatch(KeyAction::Confirm, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CancelAct, _w, cx| {
                this.dispatch(KeyAction::Cancel, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextThreadAct, _w, cx| {
                this.dispatch(KeyAction::NextThread, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &RetryAct, _w, cx| {
                this.retry_agent(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &AskBackAct, _w, cx| {
                this.dispatch(KeyAction::Cancel, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &VisualYankAct, _w, cx| {
                this.dispatch(KeyAction::Yank, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &VisualEscAct, _w, cx| {
                this.dispatch(KeyAction::Cancel, cx);
                cx.notify();
            }))
            // The sidebar card's link goes to the description page; the
            // card itself already scrolls through the text (T-212).
            .on_action(cx.listener(|this, _: &ReadDescriptionAct, _w, cx| {
                this.nav.read_description();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenAsk, _w, cx| {
                this.open_ask(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SubmitAsk, _w, cx| this.submit_ask(cx)))
            .on_action(cx.listener(|this, _: &SendReply, _w, cx| this.post_reply(cx)))
            .on_action(cx.listener(|this, _: &StopAsk, _w, _cx| this.stop_ask()))
            .on_action(cx.listener(|this, _: &DraftDesc, _w, cx| {
                this.draft_description(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SaveDesc, _w, cx| {
                this.save_description(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DescWrite, _w, cx| {
                this.desc_to_write();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DescPreview, _w, cx| {
                this.desc_to_preview(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DiscardDesc, _w, cx| {
                this.discard_description();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SubmitApprove, _w, cx| {
                this.submit_review(git::Verdict::Approve, cx)
            }))
            .on_action(cx.listener(|this, _: &SubmitRequestChanges, _w, cx| {
                this.submit_review(git::Verdict::RequestChanges, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenGithubBtn, _w, cx| {
                this.dispatch(KeyAction::OpenOnGithub, cx);
            }))
            .on_action(cx.listener(|this, _: &ReviewAgainBtn, _w, cx| {
                if this.sent_view().is_some_and(|x| x.new > 0) {
                    this.go_first_new();
                } else {
                    this.review_again();
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CopyForAgentBtn, _w, cx| {
                this.dispatch(KeyAction::CopyForAgent, cx);
            }))
            .on_action(cx.listener(|this, _: &SubmitComment, _w, cx| {
                this.submit_review(git::Verdict::Comment, cx)
            }))
            .size_full()
            .relative()
            .text_color(rgb(t.colors.ink))
            .child(chrome::chrome(t, body.into_any_element()))
            .child(crate::transitions::probe(&self.root_spot))
            .children(hero)
            .children(self.render_background_ai())
            .when(self.help, |d| {
                d.child(self.overlay_in(self.render_help(cx)))
            })
            .when_some(self.setup.as_ref(), |d, st| {
                d.child(self.overlay_in(crate::setup::render(
                    t,
                    st,
                    self.setup_handler.as_ref().expect("set in new"),
                )))
            })
            .when_some(self.settings.as_ref(), |d, panel| {
                let field = self
                    .agent_field
                    .as_ref()
                    .filter(|_| self.composing == Some(Field::Agent))
                    .map(|f| Textarea::new(f).into_any_element());
                d.child(self.overlay_in(crate::settings_panel::render(
                    t,
                    panel,
                    &crate::settings::get(),
                    field,
                    &self.settings_scroll,
                    self.settings_handler.as_ref().expect("set in new"),
                )))
            })
    }
}
