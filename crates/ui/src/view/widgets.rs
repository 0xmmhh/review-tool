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
            .on_click(move |_, w, cx| w.dispatch_action(act(), cx))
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

    /// A glass card as in the videos: dark navy, slightly translucent, hairline border.
    pub(super) fn card(&self) -> gpui::Div {
        div()
            .rounded(px(card_radius()))
            .bg(rgba(self.theme.colors.card))
            .border_1()
            .border_color(rgba(self.theme.colors.hairline_strong))
    }
}
