//! Screen transitions (T-103, MOTION.md M2/M3): queue → description, where
//! the description sheet drops in from above, and description → workspace,
//! where the PR title flies into the sidebar (a shared-element "hero") while
//! the sidebar builds in top to bottom and the cards rise.
//!
//! Elements report where they were laid out through [`probe`]; the view
//! keeps those rectangles in [`Spot`]s and draws the flying title in an
//! overlay between them.

use gpui::{Bounds, Pixels, canvas, prelude::*};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// M2: the queue fades out.
pub const QUEUE_OUT: Duration = Duration::from_millis(150);
/// M2: the description sheet drops in from this far above.
pub const SHEET_DROP: f32 = 300.;
pub const SHEET_IN: Duration = Duration::from_millis(280);
/// M2: the start bar waits for the sheet to land, then rises this much.
pub const BAR_DELAY: Duration = Duration::from_millis(150);
pub const BAR_RISE: f32 = 8.;
/// M3: the title's flight.
pub const HERO: Duration = Duration::from_millis(250);
/// M3: sidebar blocks fade in one after another.
pub const STAGGER: Duration = Duration::from_millis(20);
pub const BLOCK_IN: Duration = Duration::from_millis(200);
/// M3: the main column follows the sidebar.
pub const MAIN_DELAY: Duration = Duration::from_millis(120);

/// Where an element was last laid out (window coordinates).
pub type Spot = Rc<Cell<Option<Bounds<Pixels>>>>;

/// An invisible layer over its (relative) parent that records the parent's
/// bounds into `spot` on every layout.
pub fn probe(spot: &Spot) -> impl IntoElement {
    let spot = spot.clone();
    canvas(move |bounds, _, _| spot.set(Some(bounds)), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// The title in flight: its text, where it took off and how big it was.
#[derive(Debug, Clone)]
pub struct Hero {
    pub text: String,
    pub from: Bounds<Pixels>,
    /// When it took off: set on the first frame its landing spot is known.
    pub start: Option<Instant>,
}

/// Text size and line height of the title before and after the flight.
pub const FROM_TEXT: (f32, f32) = (30., 38.);
pub const TO_TEXT: (f32, f32) = (20., 25.);

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The rectangle `t` of the way from `a` to `b` (origin and size).
pub fn lerp_bounds(a: Bounds<Pixels>, b: Bounds<Pixels>, t: f32) -> Bounds<Pixels> {
    let f = |x: Pixels, y: Pixels| gpui::px(lerp(f32::from(x), f32::from(y), t));
    Bounds {
        origin: gpui::point(f(a.origin.x, b.origin.x), f(a.origin.y, b.origin.y)),
        size: gpui::size(
            f(a.size.width, b.size.width),
            f(a.size.height, b.size.height),
        ),
    }
}

/// Linear 0…1 progress of something that starts `delay` after `start` and
/// lasts `dur` (ease it at the call site).
pub fn progress(start: Instant, delay: Duration, dur: Duration, now: Instant) -> f32 {
    let t = now.saturating_duration_since(start + delay).as_secs_f32();
    (t / dur.as_secs_f32()).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    #[test]
    fn bounds_interpolate_origin_and_size() {
        let a = Bounds {
            origin: point(px(100.), px(200.)),
            size: size(px(800.), px(76.)),
        };
        let b = Bounds {
            origin: point(px(6.), px(80.)),
            size: size(px(340.), px(50.)),
        };
        assert_eq!(lerp_bounds(a, b, 0.), a);
        assert_eq!(lerp_bounds(a, b, 1.), b);
        let mid = lerp_bounds(a, b, 0.5);
        assert_eq!(mid.origin, point(px(53.), px(140.)));
        assert_eq!(mid.size, size(px(570.), px(63.)));
    }

    #[test]
    fn progress_waits_for_its_delay() {
        let s = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(progress(s, ms(100), ms(200), s + ms(50)), 0.);
        assert_eq!(progress(s, ms(100), ms(200), s + ms(200)), 0.5);
        assert_eq!(progress(s, ms(100), ms(200), s + ms(900)), 1.);
    }
}
