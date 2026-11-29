use super::*;

/// Rows listed on the finished-step card before "and N more".
const DONE_ROWS: usize = 8;

/// "line 12" or "lines 12\u{2013}20": where a change sits when no function names it.
fn lines_label(r: &std::ops::Range<u32>) -> String {
    let last = r.end.saturating_sub(1).max(r.start);
    if last <= r.start {
        format!("line {}", r.start)
    } else {
        format!("lines {}\u{2013}{last}", r.start)
    }
}

impl AppView {
    /// What a step shows under its folded rows once every change in it is
    /// reviewed: which changes, where, how big, and the way on (T-171).
    /// `None` while something in the step is still open.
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
        let hunks = &self.s.steps.get(step)?.hunks;
        let last = step + 1 >= self.nav.total_steps;
        let rows = hunks.iter().take(DONE_ROWS).map(|&k| {
            let h = &self.s.hunks[k];
            let added = h
                .lines
                .iter()
                .filter(|l| l.kind == diff::LineKind::Add)
                .count();
            let removed = h
                .lines
                .iter()
                .filter(|l| l.kind == diff::LineKind::Del)
                .count();
            let name = h.path.rsplit('/').next().unwrap_or(&h.path).to_string();
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .text_size(crate::components::fs(14.))
                .child(
                    div()
                        .flex_none()
                        .max_w(px(260.))
                        .truncate()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(t.colors.muted))
                        .child(self.s.scope_label(k).unwrap_or_else(|| lines_label(&h.new))),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .gap(px(8.))
                        .when(added > 0, |d| {
                            d.child(
                                div()
                                    .text_color(rgb(t.colors.success))
                                    .child(format!("+{added}")),
                            )
                        })
                        .when(removed > 0, |d| {
                            d.child(
                                div()
                                    .text_color(rgb(t.colors.deletion))
                                    .child(format!("\u{2212}{removed}")),
                            )
                        }),
                )
        });
        let more = hunks.len().saturating_sub(DONE_ROWS);
        let go = if last {
            components::button(
                t,
                "step-done-submit",
                ButtonKind::Primary,
                Some(Icon::ArrowRight),
                "Go to Submit",
                Some(&self.kl(KeyAction::VerdictTab)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.dispatch(KeyAction::VerdictTab, cx);
                cx.notify();
            }))
        } else {
            components::button(
                t,
                "step-done-next",
                ButtonKind::Primary,
                Some(Icon::ArrowRight),
                "Next step",
                Some(&self.kl(KeyAction::NextStep)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.go_step(1);
                cx.notify();
            }))
        };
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
                                .child(format!("Step {} done", step + 1)),
                        )
                        .child(
                            div()
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.muted))
                                .child(format!(
                                    "{total} change{} reviewed",
                                    if total == 1 { "" } else { "s" }
                                )),
                        ),
                )
                .child(div().flex().flex_col().gap(px(6.)).children(rows))
                .when(more > 0, |d| {
                    d.child(
                        div()
                            .text_size(crate::components::fs(13.))
                            .text_color(rgb(t.colors.faint))
                            .child(format!("and {more} more")),
                    )
                })
                .child(div().flex().pt(px(4.)).child(go)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::lines_label;

    #[test]
    fn a_change_without_a_function_is_named_by_its_lines() {
        assert_eq!(lines_label(&(12..13)), "line 12");
        assert_eq!(lines_label(&(12..21)), "lines 12\u{2013}20");
        assert_eq!(lines_label(&(5..5)), "line 5");
    }
}
