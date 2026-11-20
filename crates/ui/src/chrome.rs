//! Window shell from the reference videos (MOTION.md §1): the whole window
//! is a violet aurora over the blurred desktop, with the screens' glass
//! cards floating on it. No title-bar tabs and no icon rail; the traffic
//! lights sit over the content's top-left corner.

use gpui::{
    AnyElement, App, Div, InteractiveElement, MouseButton, Window, div, linear_color_stop,
    linear_gradient, prelude::*, px, rgba,
};
use shell::theme::Theme;

use crate::components::with_alpha;

gpui::actions!(chrome, [BackToQueue]);

/// Dispatch the action `AppView` handles for "back to the queue".
pub fn back_to_queue(_: &gpui::ClickEvent, window: &mut Window, cx: &mut App) {
    window.dispatch_action(Box::new(BackToQueue), cx);
}

/// Height of the strip under the traffic lights that drags the window.
pub const TITLEBAR_HEIGHT: f32 = 38.;

/// Paint the aurora backdrop and lay `content` over the whole window.
pub fn chrome(theme: &Theme, content: AnyElement) -> Div {
    let [violet, blue, green] = theme.colors.aurora;
    let alpha = (shell::theme::scale::FRAME_OPACITY * 255.) as u8;
    div()
        .size_full()
        .relative()
        // Violet top-left into blue.
        .bg(linear_gradient(
            160.,
            linear_color_stop(rgba(with_alpha(violet, alpha)), 0.),
            linear_color_stop(rgba(with_alpha(blue, alpha)), 1.),
        ))
        // The teal-green streak on the right edge of the video frames.
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(rgba(with_alpha(green, 0x00)), 0.62),
                    linear_color_stop(rgba(with_alpha(green, 0xd0)), 1.),
                )),
        )
        .child(
            div()
                .id("chrome-content")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                // Mouse-down in the top band, on nothing that handles it,
                // drags the window; double-click zooms. Controls in the band
                // call `stop_propagation` on mouse-down (see `no_drag`).
                .on_mouse_down(MouseButton::Left, |ev, window, _| {
                    if ev.position.y < px(TITLEBAR_HEIGHT) {
                        if ev.click_count > 1 {
                            window.titlebar_double_click();
                        } else {
                            window.start_window_move();
                        }
                    }
                })
                .child(content),
        )
}

/// Keep a clickable control in the top band from dragging the window.
pub fn no_drag<E: InteractiveElement>(el: E) -> E {
    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}
