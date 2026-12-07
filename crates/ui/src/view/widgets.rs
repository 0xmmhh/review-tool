use super::*;

impl AppView {
    pub(super) fn keycap(&self, s: &str) -> impl IntoElement {
        components::keycap(&self.theme, s.to_string())
    }

    /// The key of `a` as the user has it now (T-138).
    pub(super) fn kl(&self, a: KeyAction) -> String {
        self.keymap.label(a)
    }

    /// Two keys of a pair, as `j k`.
    pub(super) fn kl2(&self, a: KeyAction, b: KeyAction) -> String {
        format!("{} {}", self.kl(a), self.kl(b))
    }

    pub(super) fn hint(&self, cap: &str, label: &str) -> impl IntoElement {
        components::hint(&self.theme, cap, label)
    }

    /// The whole text of an error, wrapped and scrolling past a few lines,
    /// with "Copy error" (user, 2026-12-07: a long `gh` error was cut off
    /// by the fixed size of the box it was in).
    pub(super) fn error_details(&self, id: &str, text: &str) -> gpui::Div {
        let t = &self.theme;
        let copy = text.to_string();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .min_w_0()
            .child(
                div()
                    .id(gpui::ElementId::Name(format!("{id}-text").into()))
                    .max_h(px(150.))
                    .overflow_y_scroll()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(crate::settings::rr(8.)))
                    .bg(rgba(t.colors.glass_subtle))
                    .font_family(crate::diffview::mono())
                    .text_size(crate::components::fs(12.))
                    .text_color(rgb(t.colors.muted))
                    .child(text.trim().to_string()),
            )
            .child(
                div().flex().child(
                    components::button(
                        t,
                        gpui::ElementId::Name(format!("{id}-copy").into()),
                        components::ButtonKind::Ghost,
                        None,
                        "Copy error",
                        None,
                    )
                    .h(px(26.))
                    .on_click(move |_, w, cx| {
                        crate::chrome::send(w, Box::new(CopyText(copy.clone())), cx)
                    }),
                ),
            )
    }

    /// Like [`Self::key_btn`] for code that has no `cx`: the click sends an
    /// action the view handles.
    pub(super) fn act_btn(
        &self,
        id: &'static str,
        cap: &str,
        label: &'static str,
        act: fn() -> Box<dyn gpui::Action>,
    ) -> impl IntoElement {
        let t = &self.theme;
        div()
            .id(id)
            .cursor_pointer()
            .rounded(px(crate::settings::rr(6.)))
            .hover(|d| d.bg(rgba(t.colors.glass_hover)))
            .child(components::hint(t, cap, label))
            .on_click(move |_, w, cx| crate::chrome::send(w, act(), cx))
    }

    /// A key hint that is also a button: a click does what the key does
    /// (T-156: whatever shows a key can be clicked).
    pub(super) fn key_btn(
        &self,
        id: &'static str,
        cap: &str,
        label: &'static str,
        action: KeyAction,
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
                this.dispatch(action, cx);
                cx.notify();
            }))
    }

    /// Activity, not estimated completion: the agent has no percentage to report.
    pub(super) fn ai_activity(&self, label: impl Into<gpui::SharedString>) -> gpui::Div {
        let colors = &self.theme.colors;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(rgb(colors.muted))
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(colors.brand))
                    .child(components::spinner()),
            )
            .child(label.into())
    }

    pub(super) fn render_background_ai(&self) -> Option<gpui::Div> {
        let description = matches!(self.nav.screen, Screen::Description { .. });
        let planning = self.planning.as_ref().filter(|(key, _)| {
            !description
                || match &self.open {
                    Some(Target::Pr(pr)) => key != &pr.key(),
                    Some(Target::Local) => *key != self.s.key,
                    None => true,
                }
        });
        let drafting = self.desc_draft.as_ref().filter(|draft| {
            draft.writing
                && !(description && matches!(&self.open, Some(Target::Pr(pr)) if *pr == draft.pr))
        });
        if planning.is_none() && drafting.is_none() {
            return None;
        }
        Some(
            self.card()
                .absolute()
                .top(px(40.))
                .right(px(16.))
                .px(px(12.))
                .py(px(6.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .text_size(crate::components::fs(13.))
                .when_some(planning, |d, _| {
                    d.child(self.ai_activity("Planning review steps in the background…"))
                })
                .when_some(drafting, |d, draft| {
                    d.child(
                        self.ai_activity(format!("Drafting description for {}…", draft.pr.key())),
                    )
                }),
        )
    }

    /// A glass card as in the videos: dark navy, slightly translucent, hairline border.
    pub(super) fn card(&self) -> gpui::Div {
        div()
            .rounded(px(card_radius()))
            .bg(rgba(self.theme.colors.card))
            .border_1()
            .border_color(rgba(self.theme.colors.hairline_strong))
    }
}
