use super::*;

impl AppView {
    /// Completion status and next action below the reviewed changes.
    pub(super) fn render_step_done(
        &self,
        step: usize,
        alpha: f32,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let t = &self.theme;
        let (done, total) = self.step_done(step);
        if total == 0 || done != total {
            return None;
        }
        let complete = self.progress().is_complete();
        let go = complete.then(|| {
            if self.s.pr.is_some() {
                components::button(
                    t,
                    "step-done-finish",
                    ButtonKind::Primary,
                    Some(Icon::ArrowRight),
                    "Finish review…",
                    Some(&self.kl(KeyAction::VerdictTab)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.dispatch(KeyAction::VerdictTab, cx);
                }))
            } else {
                components::button(
                    t,
                    "step-done-queue",
                    ButtonKind::Secondary,
                    None,
                    "Back to queue",
                    // `q` goes back one level now (the description), not here.
                    None,
                )
                .on_click(cx.listener(|this, _, _, cx| this.go_to_queue(cx)))
            }
        });
        let go = go.or_else(|| {
            self.next_unreviewed_step(step)?;
            Some(
                components::button(
                    t,
                    "step-done-next",
                    ButtonKind::Primary,
                    Some(Icon::ArrowRight),
                    "Next step",
                    Some(&self.kl(KeyAction::NextStep)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.dispatch(KeyAction::NextStep, cx);
                })),
            )
        });
        Some(
            div()
                .flex_none()
                .opacity(alpha)
                .flex()
                .flex_col()
                .gap(px(12.))
                .px(px(20.))
                .py(px(18.))
                .border_t_1()
                .border_color(rgba(t.colors.hairline))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(components::icon(Icon::CircleCheck, 18., t.colors.success))
                        .child(
                            div()
                                .text_size(crate::components::fs(16.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(if complete {
                                    "All steps reviewed".to_string()
                                } else {
                                    format!("Step {} done", step + 1)
                                }),
                        ),
                )
                .when_some(go, |d, go| d.child(div().flex().pt(px(4.)).child(go))),
        )
    }
}
