//! M-shell: chrome, navigation, keycaps, `?` overlay, toasts.
//!
//! Pure logic + types only (no GPUI yet). Owns [`Screen`]/[`Tab`] navigation,
//! [`Progress`] counters, [`Coverage`] passthrough for the Verdict donut,
//! [`fmt_relative`] timestamps, and key parsing (see [`keys`]).

pub mod keymap;
pub mod keys;
pub mod platform;
pub mod ported;
pub mod theme;
pub mod themes;

pub use keymap::{Feed, Key, Keymap, Mode};
pub use keys::{KeyAction, parse_key};
pub use theme::{Appearance, SyntaxRole, Theme};

/// Workspace tab. `c` / `v` select Conversation / Verdict; `esc` returns to Changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Changes,
    Conversation,
    Verdict,
}

impl Tab {
    /// Mnemonic keycap shown inline before the label (`C`, `V`, none for Changes).
    pub fn keycap(self) -> Option<char> {
        match self {
            Tab::Changes => None,
            Tab::Conversation => Some('C'),
            Tab::Verdict => Some('V'),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            // T-112: the user's names (the videos say Changes /
            // Conversation / Verdict).
            Tab::Changes => "Code",
            Tab::Conversation => "Conversation",
            Tab::Verdict => "Submit",
        }
    }
}

/// Top-level navigation: Queue -> Description -> Workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Queue,
    Description { pr: u64 },
    Workspace { pr: u64, tab: Tab },
}

impl Screen {
    pub fn tab(&self) -> Option<Tab> {
        match self {
            Screen::Workspace { tab, .. } => Some(*tab),
            _ => None,
        }
    }
}

/// Minimal app navigation state owned by M-shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Navigator {
    pub screen: Screen,
    /// 0-based index of the current review step (meaningful on Workspace).
    pub step: usize,
    pub total_steps: usize,
    pub queue_count: usize,
}

impl Navigator {
    pub fn new(queue_count: usize) -> Self {
        Self {
            screen: Screen::Queue,
            step: 0,
            total_steps: 0,
            queue_count,
        }
    }

    /// Open a PR: Queue -> Description (planning starts in background).
    pub fn open_pr(&mut self, n: u64) {
        self.screen = Screen::Description { pr: n };
        self.step = 0;
        self.total_steps = 0;
    }

    /// Enter the workspace once planning finished (or from cache).
    pub fn start_review(&mut self, total_steps: usize) {
        let pr = match self.screen {
            Screen::Description { pr } => pr,
            Screen::Workspace { pr, .. } => pr,
            Screen::Queue => return,
        };
        self.total_steps = total_steps;
        self.step = 0;
        self.screen = Screen::Workspace {
            pr,
            tab: Tab::Changes,
        };
    }

    /// Move `delta` steps, clamped to `[0, total_steps)`. No-op off-workspace.
    pub fn go_step(&mut self, delta: isize) {
        if self.total_steps == 0 {
            return;
        }
        if !matches!(self.screen, Screen::Workspace { .. }) {
            return;
        }
        let next = (self.step as isize + delta).clamp(0, self.total_steps as isize - 1);
        self.step = next as usize;
    }

    /// `d` in the workspace: show the description, keeping the step.
    pub fn read_description(&mut self) {
        if let Screen::Workspace { pr, .. } = self.screen {
            self.screen = Screen::Description { pr };
        }
    }

    /// `Enter` on the description of the PR under review: back to the
    /// workspace at the same step (Changes tab).
    pub fn resume_review(&mut self) {
        if let Screen::Description { pr } = self.screen
            && self.total_steps > 0
        {
            self.screen = Screen::Workspace {
                pr,
                tab: Tab::Changes,
            };
        }
    }

    pub fn set_tab(&mut self, tab: Tab) {
        if let Screen::Workspace { pr, .. } = self.screen {
            self.screen = Screen::Workspace { pr, tab };
        }
    }

    /// `q` / `esc` go back one level (user, 2026-12-07): another tab →
    /// the code, the code → the PR's description (the review keeps its
    /// step, ↵ resumes it), the description → the queue.
    pub fn back(&mut self) {
        match self.screen {
            Screen::Workspace { pr, tab } if tab != Tab::Changes => {
                self.screen = Screen::Workspace {
                    pr,
                    tab: Tab::Changes,
                };
            }
            Screen::Workspace { pr, .. } => self.screen = Screen::Description { pr },
            Screen::Description { .. } => self.screen = Screen::Queue,
            Screen::Queue => {}
        }
    }

    pub fn back_label(&self) -> String {
        format!("‹ Queue · {}", self.queue_count)
    }
}

/// Approved/total hunk counter (`0 of 62 hunks`, `Verdict 3/62`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub approved: u64,
    pub total: u64,
}

impl Progress {
    pub fn new(approved: u64, total: u64) -> Self {
        Self { approved, total }
    }

    pub fn remaining(&self) -> u64 {
        self.total.saturating_sub(self.approved)
    }

    pub fn fraction(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            (self.approved as f64 / self.total as f64).clamp(0.0, 1.0)
        }
    }

    pub fn is_complete(&self) -> bool {
        self.total > 0 && self.approved >= self.total
    }

    /// Sidebar form: `5 of 62 hunks`.
    pub fn counter(&self) -> String {
        format!("{} of {} changes reviewed", self.approved, self.total)
    }

    /// Tab/step short form: `3/62`.
    pub fn short(&self) -> String {
        format!("{}/{}", self.approved, self.total)
    }

    /// Verdict headline: `57 of 62 hunks to go`.
    pub fn headline_remaining(&self) -> String {
        format!("{} of {} changes to go", self.remaining(), self.total)
    }
}

/// Coverage passthrough for the Verdict donut (owned canonically by M-store;
/// mirrored here so shell can render without depending on store).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Coverage {
    pub good_lines: u64,
    pub read_lines: u64,
    pub unseen_lines: u64,
}

impl Coverage {
    pub fn total(&self) -> u64 {
        self.good_lines + self.read_lines + self.unseen_lines
    }

    /// Fraction of changed lines covered (good + read). Backs the donut %.
    pub fn seen_fraction(&self) -> f64 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            ((self.good_lines + self.read_lines) as f64 / total as f64).clamp(0.0, 1.0)
        }
    }

    /// Whole-percent display for the donut (`9%`).
    pub fn seen_percent(&self) -> u64 {
        (self.seen_fraction() * 100.0).round() as u64
    }
}

/// Relative time for queue rows: `2h ago`, `3d ago`, `2w ago`.
pub fn fmt_relative(secs_ago: u64) -> String {
    const MIN: u64 = 60;
    const HOUR: u64 = 3600;
    const DAY: u64 = 86_400;
    const WEEK: u64 = 7 * DAY;
    const MONTH: u64 = 30 * DAY;
    if secs_ago < MIN {
        format!("{secs_ago}s ago")
    } else if secs_ago < HOUR {
        format!("{}m ago", secs_ago / MIN)
    } else if secs_ago < DAY {
        format!("{}h ago", secs_ago / HOUR)
    } else if secs_ago < WEEK {
        format!("{}d ago", secs_ago / DAY)
    } else if secs_ago < MONTH {
        format!("{}w ago", secs_ago / WEEK)
    } else {
        format!("{}mo ago", secs_ago / MONTH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn description_round_trip_keeps_the_step() {
        let mut n = Navigator::new(3);
        n.open_pr(72);
        n.resume_review(); // not started yet: stays on the description
        assert_eq!(n.screen, Screen::Description { pr: 72 });
        n.start_review(9);
        n.go_step(4);
        n.set_tab(Tab::Verdict);
        n.read_description();
        assert_eq!(n.screen, Screen::Description { pr: 72 });
        n.resume_review();
        assert_eq!(
            n.screen,
            Screen::Workspace {
                pr: 72,
                tab: Tab::Changes
            }
        );
        assert_eq!(n.step, 4);
    }

    #[test]
    fn relative_hours() {
        assert_eq!(fmt_relative(7200), "2h ago");
    }

    #[test]
    fn relative_units() {
        assert_eq!(fmt_relative(5), "5s ago");
        assert_eq!(fmt_relative(300), "5m ago");
        assert_eq!(fmt_relative(3 * 86_400), "3d ago");
        assert_eq!(fmt_relative(14 * 86_400), "2w ago");
    }

    #[test]
    fn progress_counters() {
        let p = Progress::new(5, 62);
        assert_eq!(p.counter(), "5 of 62 changes reviewed");
        assert_eq!(p.short(), "5/62");
        assert_eq!(p.headline_remaining(), "57 of 62 changes to go");
        assert!(!p.is_complete());
        assert!((p.fraction() - 5.0 / 62.0).abs() < 1e-9);
    }

    #[test]
    fn coverage_donut_math() {
        let c = Coverage {
            good_lines: 46,
            read_lines: 0,
            unseen_lines: 488,
        };
        assert_eq!(c.total(), 534);
        assert_eq!(c.seen_percent(), 9);
    }

    #[test]
    fn navigator_flow() {
        let mut n = Navigator::new(58);
        n.open_pr(1013);
        assert_eq!(n.screen, Screen::Description { pr: 1013 });
        n.start_review(12);
        assert_eq!(
            n.screen,
            Screen::Workspace {
                pr: 1013,
                tab: Tab::Changes
            }
        );
        n.go_step(1);
        assert_eq!(n.step, 1);
        n.set_tab(Tab::Verdict);
        assert_eq!(n.screen.tab(), Some(Tab::Verdict));
        n.back();
        assert_eq!(n.screen.tab(), Some(Tab::Changes));
        // One level at a time: the code → the description, keeping the step.
        n.back();
        assert_eq!(n.screen, Screen::Description { pr: 1013 });
        assert_eq!(n.step, 1);
        n.resume_review();
        assert_eq!(n.screen.tab(), Some(Tab::Changes));
        assert_eq!(n.step, 1);
        n.back();
        n.back();
        assert_eq!(n.screen, Screen::Queue);
    }
}
