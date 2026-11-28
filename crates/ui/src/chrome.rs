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

/// How the window background is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    /// Liquid glass, as in the videos: the desktop shows through the blurred
    /// window with only a light dark tint (the videos' aurora is the author's
    /// wallpaper seen through it).
    Glass,
    /// The videos' wallpaper painted as a gradient (`REVIEW_BACKDROP=aurora`),
    /// for screenshots on a plain desktop.
    Aurora,
    /// Opaque VS Code colours, no blur (`backdrop = "solid"`).
    Solid,
}

impl Backdrop {
    /// From the settings (`REVIEW_BACKDROP` or `backdrop` in the file).
    pub fn from_env() -> Self {
        if crate::settings::aurora() {
            Backdrop::Aurora
        } else if crate::settings::solid() {
            Backdrop::Solid
        } else {
            Backdrop::Glass
        }
    }
}

/// Opacity of the dark tint over the blurred desktop in glass mode
/// (`REVIEW_GLASS_TINT=00..ff` overrides it).
pub const GLASS_TINT: u8 = 0x80;

/// Make the window, its blur and gpui-component's widgets (text fields) match
/// the theme's appearance (T-131). Called at start and when the palette changes.
pub fn apply_appearance(appearance: shell::theme::Appearance, cx: &mut App) {
    use shell::theme::Appearance;
    let (mode, window) = match appearance {
        Appearance::Dark => (
            gpui_component::ThemeMode::Dark,
            gpui::WindowAppearance::VibrantDark,
        ),
        Appearance::Light => (
            gpui_component::ThemeMode::Light,
            gpui::WindowAppearance::VibrantLight,
        ),
    };
    gpui_component::Theme::change(mode, None, cx);
    // Root paints the toolkit's background under the app, hiding the blur:
    // `chrome` owns the backdrop, so clear it again after every change.
    let bg = &mut gpui_component::Theme::global_mut(cx).tokens.background;
    bg.color = gpui::transparent_black();
    bg.background = gpui::transparent_black().into();
    cx.set_window_appearance(Some(window));
}

/// Paint the backdrop and lay `content` over the whole window.
pub fn chrome(theme: &Theme, content: AnyElement) -> Div {
    let [violet, blue, green] = theme.colors.aurora;
    let root = div().size_full().relative();
    let root = match Backdrop::from_env() {
        Backdrop::Glass => {
            let tint = crate::settings::glass_tint();
            root.bg(rgba(with_alpha(theme.colors.glass_base, tint)))
        }
        Backdrop::Solid => root.bg(rgba(with_alpha(theme.colors.glass_base, 0xff))),
        Backdrop::Aurora => {
            let alpha = (shell::theme::scale::FRAME_OPACITY * 255.) as u8;
            root.bg(linear_gradient(
                160.,
                linear_color_stop(rgba(with_alpha(violet, alpha)), 0.),
                linear_color_stop(rgba(with_alpha(blue, alpha)), 1.),
            ))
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
        }
    };
    root.child(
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
