//! Motion primitives (MOTION.md §0): ease-out tweens, durations, the
//! reduced-motion switch and a smoothly animated, user-interruptible scroll.
//!
//! Everything here is time-driven and pure, so it is unit-testable; the view
//! asks for animation frames while anything is still moving.

use std::time::{Duration, Instant};

use gpui::{ScrollHandle, point, px};

/// Durations from the frame analysis (MOTION.md §0.3), all under 300 ms.
pub mod dur {
    use std::time::Duration;
    /// Chips, colors, dots.
    pub const MICRO: Duration = Duration::from_millis(140);
    /// Content fades and slides; cursor-follow scrolling.
    pub const CONTENT: Duration = Duration::from_millis(250);
    /// Layout changes: page changes, panel dock, card collapse.
    pub const LAYOUT: Duration = Duration::from_millis(280);
}

/// Fast start, soft landing, no overshoot: the curve every motion uses.
pub fn ease_out_quint(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    1. - (1. - t).powi(5)
}

/// Linear interpolation.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

thread_local! {
    /// Set while a key press is handled (T-154): what it starts jumps
    /// instead of animating, unless the user turned key motion on.
    static KEY_INSTANT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` (a key handler) with motion off when key motion is disabled.
pub fn for_key<R>(f: impl FnOnce() -> R) -> R {
    let instant = !crate::settings::key_motion();
    let prev = KEY_INSTANT.with(|k| k.replace(instant));
    let r = f();
    KEY_INSTANT.with(|k| k.set(prev));
    r
}

/// `true` when motion should be replaced by short cross-fades: the
/// setting (or `REVIEW_REDUCED_MOTION`) if set, else the macOS "Reduce
/// motion" setting (read once).
pub fn reduced_motion() -> bool {
    if KEY_INSTANT.with(std::cell::Cell::get) {
        return true;
    }
    // Settings → Animations off (the default since T-215): everything
    // changes at once. Tests keep the motion they were written for.
    if !cfg!(test) && !crate::settings::animations() {
        return true;
    }
    prefers_reduced_motion()
}

/// The reduce-motion choice alone (the setting, else macOS), whatever the
/// Animations switch says: the loading spinner follows only this.
pub fn prefers_reduced_motion() -> bool {
    use std::sync::OnceLock;
    static SYSTEM: OnceLock<bool> = OnceLock::new();
    if let Some(v) = crate::settings::reduced_motion() {
        return v;
    }
    *SYSTEM.get_or_init(|| {
        // Tests must not depend on the machine's accessibility setting
        // (the CI runner has "Reduce motion" on).
        !cfg!(test)
            && cfg!(target_os = "macos")
            && shell::platform::command("defaults")
                .args(["read", "com.apple.universalaccess", "reduceMotion"])
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "1")
    })
}

/// One value moving from `from` to `to` with [`ease_out_quint`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub start: Instant,
    pub dur: Duration,
}

impl Tween {
    pub fn new(from: f32, to: f32, dur: Duration, now: Instant) -> Self {
        Self {
            from,
            to,
            start: now,
            dur,
        }
    }

    /// Progress 0..=1 at `now`.
    pub fn progress(&self, now: Instant) -> f32 {
        if self.dur.is_zero() {
            return 1.;
        }
        (now.saturating_duration_since(self.start).as_secs_f32() / self.dur.as_secs_f32())
            .clamp(0., 1.)
    }

    pub fn value(&self, now: Instant) -> f32 {
        lerp(self.from, self.to, ease_out_quint(self.progress(now)))
    }

    pub fn done(&self, now: Instant) -> bool {
        self.progress(now) >= 1.
    }
}

/// A scalar that animates toward every new target, starting from wherever it
/// currently is (so retargeting mid-flight never jumps).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Smooth {
    value: f32,
    tween: Option<Tween>,
}

impl Smooth {
    pub fn new(value: f32) -> Self {
        Self { value, tween: None }
    }

    /// Current value at `now`.
    pub fn get(&self, now: Instant) -> f32 {
        self.tween.map_or(self.value, |t| t.value(now))
    }

    /// Final value (where it is heading).
    pub fn target(&self) -> f32 {
        self.tween.map_or(self.value, |t| t.to)
    }

    /// Animate to `to` over `dur` (instantly under reduced motion).
    pub fn set(&mut self, to: f32, dur: Duration, now: Instant) {
        if (to - self.target()).abs() < f32::EPSILON {
            return;
        }
        let from = self.get(now);
        if reduced_motion() || dur.is_zero() {
            self.jump(to);
        } else {
            self.tween = Some(Tween::new(from, to, dur, now));
            self.value = to;
        }
    }

    /// Set without animation.
    pub fn jump(&mut self, to: f32) {
        self.value = to;
        self.tween = None;
    }

    /// Shift both the current position and the target by `delta`, keeping
    /// any animation in flight (used for scroll anchoring).
    pub fn shift(&mut self, delta: f32) {
        self.value += delta;
        if let Some(t) = &mut self.tween {
            t.from += delta;
            t.to += delta;
        }
    }

    /// Whether it is still moving at `now`; clears a finished tween.
    pub fn animating(&mut self, now: Instant) -> bool {
        match self.tween {
            Some(t) if !t.done(now) => true,
            Some(_) => {
                self.tween = None;
                false
            }
            None => false,
        }
    }
}

/// Where the cursor line should sit: inside the middle band of the viewport.
/// Returns the scroll offset (GPUI convention: 0 at the top, negative as
/// content moves up) that brings `line_top..line_top+line_h` (content
/// coordinates) inside the band, or `current` if it already is.
pub fn follow_offset(
    current: f32,
    line_top: f32,
    line_h: f32,
    viewport_h: f32,
    content_max: f32,
    band: f32,
) -> f32 {
    let margin = viewport_h * band;
    let screen_top = line_top + current;
    let target = if screen_top < margin {
        margin - line_top
    } else if screen_top + line_h > viewport_h - margin {
        viewport_h - margin - line_h - line_top
    } else {
        current
    };
    target.clamp(-content_max.max(0.), 0.)
}

/// A vertical scroll that eases to targets and yields to the user: any
/// trackpad/wheel scroll in between cancels the animation.
#[derive(Debug)]
pub struct SmoothScroll {
    y: Smooth,
    /// The offset we last wrote to the handle.
    written: Option<f32>,
}

impl Default for SmoothScroll {
    fn default() -> Self {
        Self {
            y: Smooth::new(0.),
            written: None,
        }
    }
}

impl SmoothScroll {
    /// Ease to `offset` from the handle's current offset.
    pub fn to(&mut self, handle: &ScrollHandle, offset: f32, now: Instant) {
        let cur = f32::from(handle.offset().y);
        if self.written.is_none_or(|w| (w - cur).abs() > 0.5) {
            // The user moved it (or first use): start from where it really is.
            self.y.jump(cur);
        }
        if (offset - self.y.target()).abs() < 0.5 {
            return;
        }
        // Keyboard-driven, so brief, also when retargeting mid-scroll (a
        // held `j`): the view keeps up with key repeat instead of trailing.
        let d = dur::MICRO;
        self.y.set(offset, d, now);
        // Reduced motion (or a zero duration) jumps instead of tweening, and
        // `tick` only writes while a tween runs: write the jump here, or the
        // view never follows the cursor.
        if !self.y.animating(now) {
            let v = self.y.get(now);
            handle.set_offset(point(handle.offset().x, px(v)));
            self.written = Some(v);
        }
    }

    /// Keep the content under the cursor still while `delta` px were
    /// inserted above it (positive = content grew above).
    pub fn anchor(&mut self, handle: &ScrollHandle, delta: f32) {
        let cur = f32::from(handle.offset().y);
        if self.written.is_none_or(|w| (w - cur).abs() > 0.5) {
            self.y.jump(cur);
        }
        self.y.shift(-delta);
        let now = self.y.get(Instant::now());
        handle.set_offset(point(handle.offset().x, px(now)));
        self.written = Some(now);
    }

    /// Where the scroll is heading: the animation's target, or the handle's
    /// offset when idle or when the user scrolled since our last write.
    /// Cursor-follow measures from here, so a key pressed mid-animation
    /// doesn't stop the scroll halfway.
    pub fn heading(&self, handle: &ScrollHandle) -> f32 {
        let cur = f32::from(handle.offset().y);
        match self.written {
            Some(w) if (w - cur).abs() <= 0.5 => self.y.target(),
            _ => cur,
        }
    }

    /// Write this frame's offset. Returns `true` while still animating
    /// (the caller then requests another animation frame).
    pub fn tick(&mut self, handle: &ScrollHandle, now: Instant) -> bool {
        let cur = f32::from(handle.offset().y);
        if let Some(w) = self.written
            && (w - cur).abs() > 0.5
            && self.y.animating(now)
        {
            // User scrolled mid-animation: yield.
            self.y.jump(cur);
            self.written = Some(cur);
            return false;
        }
        if !self.y.animating(now) {
            return false;
        }
        let v = self.y.get(now);
        handle.set_offset(point(handle.offset().x, px(v)));
        self.written = Some(v);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_handlers_jump_unless_key_motion_is_on() {
        // Tests run with default settings: key motion is off.
        let now = Instant::now();
        let mut v = Smooth::new(0.);
        crate::motion::for_key(|| {
            assert!(reduced_motion());
            v.set(10., Duration::from_millis(200), now);
        });
        assert_eq!(v.get(now), 10., "a key press jumps");
        let mut w = Smooth::new(0.);
        w.set(10., Duration::from_millis(200), now);
        assert_eq!(w.get(now), 0., "the mouse still animates");
    }

    #[test]
    fn ease_out_is_monotonic_fast_start_soft_end() {
        assert_eq!(ease_out_quint(0.), 0.);
        assert_eq!(ease_out_quint(1.), 1.);
        // Most of the distance is covered early (the video's feel).
        assert!(ease_out_quint(0.25) > 0.75);
        let mut prev = 0.;
        for i in 1..=100 {
            let v = ease_out_quint(i as f32 / 100.);
            assert!(v >= prev);
            assert!(v <= 1.);
            prev = v;
        }
    }

    #[test]
    fn tween_runs_from_start_to_end() {
        let t0 = Instant::now();
        let tw = Tween::new(10., 20., Duration::from_millis(100), t0);
        assert_eq!(tw.value(t0), 10.);
        assert_eq!(tw.value(t0 + Duration::from_millis(100)), 20.);
        assert!(tw.done(t0 + Duration::from_millis(150)));
        let mid = tw.value(t0 + Duration::from_millis(50));
        assert!(mid > 15. && mid < 20.);
    }

    #[test]
    fn retargeting_mid_flight_starts_from_the_current_value() {
        let t0 = Instant::now();
        let mut s = Smooth::new(0.);
        s.set(100., Duration::from_millis(100), t0);
        let t1 = t0 + Duration::from_millis(30);
        let here = s.get(t1);
        s.set(-50., Duration::from_millis(100), t1);
        assert!((s.get(t1) - here).abs() < 0.01, "no jump on retarget");
        assert_eq!(s.target(), -50.);
        assert!(!s.animating(t1 + Duration::from_millis(200)));
        assert_eq!(s.get(t1 + Duration::from_millis(200)), -50.);
    }

    #[test]
    fn shift_moves_the_whole_animation() {
        let t0 = Instant::now();
        let mut s = Smooth::new(0.);
        s.set(-100., Duration::from_millis(100), t0);
        let before = s.get(t0 + Duration::from_millis(40));
        s.shift(-20.);
        assert!((s.get(t0 + Duration::from_millis(40)) - (before - 20.)).abs() < 0.01);
        assert_eq!(s.target(), -120.);
    }

    #[test]
    fn follow_keeps_the_cursor_in_the_band() {
        // Viewport 800, band 25% => cursor must sit within 200..600.
        // Already inside: no change.
        assert_eq!(follow_offset(0., 300., 20., 800., 5000., 0.25), 0.);
        // Below the band: scroll so its bottom lands at 600.
        assert_eq!(follow_offset(0., 900., 20., 800., 5000., 0.25), -320.);
        // Above the band while scrolled: bring its top to 200.
        assert_eq!(follow_offset(-1000., 1100., 20., 800., 5000., 0.25), -900.);
        // Never past the top or the end.
        assert_eq!(follow_offset(-100., 10., 20., 800., 5000., 0.25), 0.);
        assert_eq!(follow_offset(0., 5700., 20., 800., 5000., 0.25), -5000.);
    }
}
