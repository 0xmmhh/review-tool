//! Modal keymap: one table decides what every key does in every mode.
//!
//! Feed raw GPUI keystrokes in through [`Keymap::feed`] and get [`KeyAction`]s
//! out. Two-key sequences (`gg`, `]c`, `[c`, `zc`) are resolved here, including
//! [`SEQUENCE_TIMEOUT_MS`] so a lone prefix still fires its single-key action.
//! Keycap chips and the `?` cheat sheet come from the same table.

use crate::keys::KeyAction;

/// Which surface owns the keyboard right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Normal,
    VisualLine,
    Insert,
    Overlay,
}

/// A keystroke as GPUI reports it: `key` is the base key, lowercase, without modifiers
/// ("j", "g", "/", "[", "\\", "enter", "escape", "space", "tab", "up", "down").
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub key: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
}

impl Key {
    /// Parse "ctrl-d", "shift-g", "cmd-b", "shift-/", "enter", "]": modifiers (ctrl, alt, shift, cmd)
    /// joined by '-', base key last. A "-" base key is not supported.
    /// Returns None on empty input or an unknown modifier.
    pub fn parse(s: &str) -> Option<Key> {
        let mut parts = s.trim().split('-');
        let base = parts.next_back()?;
        if base.is_empty() {
            return None;
        }
        let mut key = Key {
            key: base.to_ascii_lowercase(),
            ctrl: false,
            alt: false,
            shift: false,
            cmd: false,
        };
        for modifier in parts {
            match modifier {
                "ctrl" => key.ctrl = true,
                "alt" => key.alt = true,
                "shift" => key.shift = true,
                "cmd" => key.cmd = true,
                _ => return None,
            }
        }
        Some(key)
    }
}

impl Key {
    /// The binding notation [`Key::parse`] reads back: `ctrl-d`, `shift-g`, `cmd-b`.
    pub fn notation(&self) -> String {
        let mut out = String::new();
        for (on, name) in [
            (self.ctrl, "ctrl-"),
            (self.alt, "alt-"),
            (self.shift, "shift-"),
            (self.cmd, "cmd-"),
        ] {
            if on {
                out.push_str(name);
            }
        }
        out.push_str(&self.key);
        out
    }

    /// The keycap chip text for this key: `j`, `G` (Shift), `?`, `^D`, `⌘B`, `↵`.
    pub fn label(&self) -> String {
        let named = match self.key.as_str() {
            "enter" => Some("↵"),
            "escape" => Some("esc"),
            "tab" => Some("⇥"),
            "space" => Some("space"),
            "up" => Some("↑"),
            "down" => Some("↓"),
            "left" => Some("←"),
            "right" => Some("→"),
            _ => None,
        };
        let mut chars = self.key.chars();
        let single = match (chars.next(), chars.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        };
        let plain = !(self.ctrl || self.alt || self.cmd);
        // Modifiers in the order macOS menus print them: ⌃ ⌥ ⌘ (`⌥⌘←`).
        let mut out = String::new();
        if self.ctrl {
            out.push('^');
        }
        if self.alt {
            out.push('⌥');
        }
        if self.cmd {
            out.push('⌘');
        }
        let base = match (named, single) {
            (Some(n), _) => n.to_string(),
            (None, Some(c)) if self.shift && plain => match shift_symbol(c) {
                Some(sym) => sym.to_string(),
                None => c.to_ascii_uppercase().to_string(),
            },
            (None, Some(c)) if !plain && c.is_ascii_alphabetic() => {
                c.to_ascii_uppercase().to_string()
            }
            (None, _) => self.key.clone(),
        };
        if self.shift && !(plain && single.is_some() && named.is_none()) {
            out.push('⇧');
        }
        out.push_str(&base);
        out
    }

    /// Build a key from what the platform reports, normalizing shifted symbols
    /// to the binding notation: `?` → `shift-/`, `{` → `shift-[`, `G` → `shift-g`.
    /// `key` is the platform's base key, `key_char` the character it typed (if any).
    /// macOS reports `?` either as key "/" + shift or as key "?"; both map the same.
    pub fn from_platform(
        key: &str,
        key_char: Option<&str>,
        ctrl: bool,
        alt: bool,
        shift: bool,
        cmd: bool,
    ) -> Key {
        let named = key.chars().count() > 1;
        let base = if named { key } else { key_char.unwrap_or(key) };
        let mut out = Key {
            key: base.to_string(),
            ctrl,
            alt,
            shift,
            cmd,
        };
        if named {
            out.key = key.to_ascii_lowercase();
            return out;
        }
        let mut chars = base.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            if let Some(unshifted) = unshift_symbol(c) {
                out.key = unshifted.to_string();
                out.shift = true;
            } else if c.is_ascii_uppercase() {
                out.key = c.to_ascii_lowercase().to_string();
                out.shift = true;
            } else if c.is_ascii_alphabetic() {
                // With ctrl/cmd held, key_char may be a control char or the
                // lowercase letter; trust the base key then.
                out.key = c.to_string();
            }
        }
        if ctrl || cmd || alt {
            // Modified keys bind by their base key (`ctrl-d`, `cmd-b`).
            out.key = key.to_ascii_lowercase();
        }
        out
    }
}

/// The symbol a shifted `c` types on a US layout (`/` → `?`).
fn shift_symbol(c: char) -> Option<char> {
    UNSHIFT_PAIRS.iter().find(|(_, u)| *u == c).map(|&(s, _)| s)
}

/// US-layout shifted symbol → its unshifted key.
fn unshift_symbol(c: char) -> Option<char> {
    UNSHIFT_PAIRS.iter().find(|(s, _)| *s == c).map(|&(_, u)| u)
}

const UNSHIFT_PAIRS: &[(char, char)] = &[
    ('?', '/'),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    ('~', '`'),
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
    ('_', '-'),
    ('+', '='),
    (':', ';'),
    ('"', '\''),
    ('<', ','),
    ('>', '.'),
];

/// Result of feeding one keystroke.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Feed {
    /// Zero or more actions resolved by this key. Two actions happen when a pending prefix
    /// (e.g. "[") is resolved by a key that does not continue it, and that key is itself bound.
    Actions(Vec<KeyAction>),
    /// Key accepted as a prefix; wait for the next key or `tick`.
    Pending,
    /// Key not bound in this mode (and no pending prefix was resolved).
    Unbound,
}

/// How long a prefix may wait for its second key before it resolves to its own action.
pub const SEQUENCE_TIMEOUT_MS: u64 = 600;

/// `(mode, keys, action)`. Sequence notation: space-separated keys, so
/// `&["g", "g"]` is the two-key `gg` sequence.
const BINDINGS: &[(Mode, &[&str], KeyAction)] = &[
    // Normal mode.
    (Mode::Normal, &["j"], KeyAction::MoveDown),
    (Mode::Normal, &["down"], KeyAction::MoveDown),
    (Mode::Normal, &["k"], KeyAction::MoveUp),
    (Mode::Normal, &["up"], KeyAction::MoveUp),
    (Mode::Normal, &["ctrl-d"], KeyAction::HalfPageDown),
    (Mode::Normal, &["ctrl-u"], KeyAction::HalfPageUp),
    // Vim aliases: ^N/^P move, ^F/^B page, gt/gT switch tabs, za folds.
    (Mode::Normal, &["ctrl-n"], KeyAction::MoveDown),
    (Mode::Normal, &["ctrl-p"], KeyAction::MoveUp),
    (Mode::Normal, &["ctrl-f"], KeyAction::HalfPageDown),
    (Mode::Normal, &["ctrl-b"], KeyAction::HalfPageUp),
    (Mode::Normal, &["g", "t"], KeyAction::NextTab),
    (Mode::Normal, &["g", "shift-t"], KeyAction::PrevTab),
    (Mode::Normal, &["z", "a"], KeyAction::ToggleFold),
    (Mode::Normal, &["]", "n"], KeyAction::NextNote),
    (Mode::Normal, &["[", "n"], KeyAction::PrevNote),
    (Mode::Normal, &["x"], KeyAction::NoteDismiss),
    (Mode::Normal, &["shift-n"], KeyAction::ToggleNotes),
    (Mode::Normal, &["e"], KeyAction::ToggleNoteText),
    (Mode::Normal, &["cmd-."], KeyAction::StopAsk),
    (Mode::Normal, &["alt-cmd-left"], KeyAction::FocusDiff),
    (Mode::Normal, &["alt-cmd-right"], KeyAction::FocusAsk),
    (Mode::Normal, &["shift-o"], KeyAction::OpenLocal),
    (Mode::Normal, &["cmd-l"], KeyAction::OpenPrLink),
    (Mode::Normal, &["shift-h"], KeyAction::ToggleKeyBar),
    (Mode::Normal, &["g", "g"], KeyAction::GoTop),
    (Mode::Normal, &["g", "d"], KeyAction::DraftDescription),
    (Mode::Normal, &["shift-r"], KeyAction::RetryAgent),
    (Mode::Normal, &["left"], KeyAction::OtherSide),
    (Mode::Normal, &["/"], KeyAction::Filter),
    (Mode::Normal, &["]", "t"], KeyAction::NextThread),
    (Mode::Normal, &["[", "t"], KeyAction::PrevThread),
    (Mode::Normal, &["right"], KeyAction::OtherSide),
    (Mode::Normal, &["shift-g"], KeyAction::GoBottom),
    (Mode::Normal, &["]", "c"], KeyAction::NextChange),
    (Mode::Normal, &["[", "c"], KeyAction::PrevChange),
    (Mode::Normal, &["]", "f"], KeyAction::NextFile),
    (Mode::Normal, &["[", "f"], KeyAction::PrevFile),
    (Mode::Normal, &["cmd-j"], KeyAction::NextStep),
    (Mode::Normal, &["cmd-k"], KeyAction::PrevStep),
    (Mode::Normal, &["["], KeyAction::ExpandAbove),
    (Mode::Normal, &["]"], KeyAction::ExpandBelow),
    (Mode::Normal, &["\\"], KeyAction::ExpandGapAlt),
    (Mode::Normal, &["shift-["], KeyAction::LoadFunction),
    (Mode::Normal, &["z", "c"], KeyAction::CollapseContext),
    (Mode::Normal, &["space"], KeyAction::ToggleFold),
    (Mode::Normal, &["shift-l"], KeyAction::Approve),
    (Mode::Normal, &["u"], KeyAction::UndoApprove),
    (Mode::Normal, &["m"], KeyAction::Comment),
    (Mode::Normal, &["shift-v"], KeyAction::VisualLine),
    (Mode::Normal, &["y"], KeyAction::Yank),
    (Mode::Normal, &["shift-y"], KeyAction::CopyForAgent),
    (Mode::Normal, &["cmd-i"], KeyAction::AskAgent),
    (Mode::Normal, &["d"], KeyAction::ReadDescription),
    (Mode::Normal, &["c"], KeyAction::ConversationTab),
    (Mode::Normal, &["v"], KeyAction::VerdictTab),
    (Mode::Normal, &["escape"], KeyAction::Cancel),
    (Mode::Normal, &["shift-/"], KeyAction::Help),
    (Mode::Normal, &["q"], KeyAction::BackToQueue),
    (Mode::Normal, &["p"], KeyAction::ReviewFirst),
    (Mode::Normal, &["r"], KeyAction::Refresh),
    (Mode::Normal, &["o"], KeyAction::OpenOnGithub),
    (Mode::Normal, &["cmd-,"], KeyAction::Settings),
    (Mode::Normal, &["tab"], KeyAction::NextTab),
    (Mode::Normal, &["s"], KeyAction::ToggleSplit),
    (Mode::Normal, &["z", "w"], KeyAction::ToggleWrap),
    (Mode::Normal, &["z", "h"], KeyAction::ScrollLeft),
    (Mode::Normal, &["z", "l"], KeyAction::ScrollRight),
    (Mode::Normal, &["i"], KeyAction::Importance),
    (Mode::Normal, &["shift-tab"], KeyAction::PrevTab),
    (Mode::Normal, &["enter"], KeyAction::Confirm),
    // Visual line mode.
    (Mode::VisualLine, &["j"], KeyAction::MoveDown),
    (Mode::VisualLine, &["down"], KeyAction::MoveDown),
    (Mode::VisualLine, &["k"], KeyAction::MoveUp),
    (Mode::VisualLine, &["up"], KeyAction::MoveUp),
    (Mode::VisualLine, &["ctrl-d"], KeyAction::HalfPageDown),
    (Mode::VisualLine, &["ctrl-u"], KeyAction::HalfPageUp),
    (Mode::VisualLine, &["y"], KeyAction::Yank),
    (Mode::VisualLine, &["escape"], KeyAction::Cancel),
    (Mode::VisualLine, &["cmd-i"], KeyAction::AskAgent),
    (Mode::VisualLine, &["alt-cmd-right"], KeyAction::FocusAsk),
    // Insert mode: the focused text field owns everything except escape.
    (Mode::Insert, &["escape"], KeyAction::Cancel),
    // The Ask field has the focus while an answer runs: Stop works there too.
    (Mode::Insert, &["cmd-."], KeyAction::StopAsk),
    // ⌘I closes Ask from inside its field too (and opens it from any field).
    (Mode::Insert, &["cmd-i"], KeyAction::AskAgent),
    // ⌥⌘← / ⌥⌘→ move the keys between the diff and the Ask field, also
    // while typing (plain ⌘ / ⌥ arrows move the text cursor there).
    (Mode::Insert, &["alt-cmd-left"], KeyAction::FocusDiff),
    (Mode::Insert, &["alt-cmd-right"], KeyAction::FocusAsk),
    // Overlay mode.
    (Mode::Overlay, &["j"], KeyAction::MoveDown),
    (Mode::Overlay, &["down"], KeyAction::MoveDown),
    (Mode::Overlay, &["k"], KeyAction::MoveUp),
    (Mode::Overlay, &["ctrl-n"], KeyAction::MoveDown),
    (Mode::Overlay, &["ctrl-p"], KeyAction::MoveUp),
    (Mode::Overlay, &["up"], KeyAction::MoveUp),
    (Mode::Overlay, &["enter"], KeyAction::Confirm),
    (Mode::Overlay, &["escape"], KeyAction::Cancel),
    (Mode::Overlay, &["shift-/"], KeyAction::Help),
];

/// `?` overlay rows, in display order: group name + `(action, label)`.
const CHEAT_SHEET: &[(&str, &[(KeyAction, &str)])] = &[
    (
        "Move",
        &[
            (KeyAction::MoveDown, "Line down"),
            (KeyAction::MoveUp, "Line up"),
            (KeyAction::HalfPageDown, "Half page down"),
            (KeyAction::HalfPageUp, "Half page up"),
            (KeyAction::GoTop, "First line"),
            (KeyAction::GoBottom, "Last line"),
            (KeyAction::NextChange, "Next change"),
            (KeyAction::PrevChange, "Previous change"),
            (KeyAction::NextFile, "Next file"),
            (KeyAction::PrevFile, "Previous file"),
            (KeyAction::NextStep, "Next step"),
            (KeyAction::PrevStep, "Previous step"),
            (KeyAction::OtherSide, "Switch side (side-by-side view)"),
            (KeyAction::NextThread, "Next comment thread"),
            (KeyAction::PrevThread, "Previous comment thread"),
            (KeyAction::NextNote, "Next agent note"),
            (KeyAction::PrevNote, "Previous agent note"),
        ],
    ),
    (
        "Context",
        &[
            (KeyAction::ExpandAbove, "Show 20 lines above"),
            (KeyAction::ExpandBelow, "Show more lines below"),
            (KeyAction::ExpandGapAlt, "Show the hidden lines here"),
            (KeyAction::LoadFunction, "Show the whole function"),
            (KeyAction::CollapseContext, "Collapse context"),
            (KeyAction::ToggleFold, "Collapse / expand change"),
        ],
    ),
    (
        "Review",
        &[
            (KeyAction::Approve, "Mark change as reviewed"),
            (KeyAction::UndoApprove, "Undo reviewed mark"),
            (KeyAction::Comment, "Comment on line"),
            (KeyAction::NoteDismiss, "Hide / show the note"),
            (KeyAction::ToggleNoteText, "Show more / less of the note"),
            (KeyAction::ToggleNotes, "Hide / show AI notes"),
            (KeyAction::VisualLine, "Select lines"),
            (KeyAction::Yank, "Copy selection"),
            (KeyAction::CopyForAgent, "Copy review as an AI prompt"),
        ],
    ),
    (
        "Panels",
        &[
            (KeyAction::AskAgent, "Open or close Ask"),
            (KeyAction::FocusDiff, "Keys to the diff (Ask stays open)"),
            (KeyAction::FocusAsk, "Keys to the Ask field"),
            (KeyAction::StopAsk, "Stop the agent's answer"),
            (KeyAction::ReadDescription, "Sidebar with the description"),
            (KeyAction::DraftDescription, "Draft your PR's description"),
            (KeyAction::ToggleSplit, "Unified / split view"),
            (KeyAction::ToggleWrap, "Wrap long lines / scroll sideways"),
            (KeyAction::ScrollLeft, "Scroll the code left"),
            (KeyAction::ScrollRight, "Scroll the code right"),
            (KeyAction::Importance, "Mark the PR important / critical"),
            (
                KeyAction::RetryAgent,
                "Retry the agent (plan or last question)",
            ),
            (KeyAction::NextTab, "Next tab"),
            (KeyAction::PrevTab, "Previous tab"),
            (KeyAction::ConversationTab, "Conversation"),
            (KeyAction::VerdictTab, "Finish review"),
        ],
    ),
    (
        "App",
        &[
            (KeyAction::Cancel, "Close / back"),
            (KeyAction::Help, "All keys"),
            (KeyAction::ToggleKeyBar, "Show or hide the key bar"),
            (KeyAction::BackToQueue, "Back one level / quit"),
            (
                KeyAction::ReviewFirst,
                "Start with the first PR waiting for you",
            ),
            (KeyAction::Refresh, "Refresh from GitHub"),
            (KeyAction::Filter, "Filter the queue"),
            (KeyAction::OpenLocal, "Open a local repository"),
            (KeyAction::OpenPrLink, "Open a pull request from a link"),
            (KeyAction::OpenOnGithub, "Open on GitHub"),
            (KeyAction::Settings, "Settings"),
            (KeyAction::Confirm, "Open / confirm"),
        ],
    ),
];

/// Parsed key table plus the one in-flight prefix.
pub struct Keymap {
    bindings: Vec<(Mode, Vec<Key>, KeyAction)>,
    pending: Option<(Vec<Key>, Mode, u64 /*started_ms*/)>,
    /// The user's own keys (T-133): each replaces its action's first binding.
    overrides: Vec<(KeyAction, Vec<Key>)>,
}

/// The name an action is saved under in the settings file.
pub fn action_name(action: KeyAction) -> String {
    format!("{action:?}")
}

/// Every action the keys screen lists, in its order.
pub fn sheet_actions() -> Vec<KeyAction> {
    CHEAT_SHEET
        .iter()
        .flat_map(|(_, rows)| rows.iter().map(|(a, _)| *a))
        .collect()
}

/// `Esc` and `Enter` stay where they are: they leave and confirm everywhere,
/// and a lost way out is not recoverable from the keyboard.
pub fn rebindable(action: KeyAction) -> bool {
    !matches!(action, KeyAction::Cancel | KeyAction::Confirm)
}

impl Keymap {
    pub fn default_bindings() -> Self {
        let bindings = BINDINGS
            .iter()
            .map(|(mode, keys, action)| {
                let keys = keys
                    .iter()
                    .map(|raw| Key::parse(raw).expect("binding key parses"))
                    .collect();
                (*mode, keys, *action)
            })
            .collect();
        Self {
            bindings,
            pending: None,
            overrides: Vec::new(),
        }
    }

    /// The default keys with the user's `(action name, binding)` pairs on top.
    /// A binding is [`Key::parse`] notation, several keys separated by spaces
    /// for a sequence (`g g`). Unknown names and bindings that do not parse are
    /// ignored, so an old or hand-edited file never breaks the keyboard.
    pub fn with_overrides(saved: &[(String, String)]) -> Self {
        let mut km = Self::default_bindings();
        for (name, binding) in saved {
            let Some(action) = sheet_actions()
                .into_iter()
                .find(|a| rebindable(*a) && action_name(*a) == *name)
            else {
                continue;
            };
            let keys: Option<Vec<Key>> = binding.split_whitespace().map(Key::parse).collect();
            if let Some(keys) = keys.filter(|k| !k.is_empty()) {
                km.overrides.push((action, keys));
            }
        }
        km.rebuild();
        km
    }

    /// Rebuild the table from the defaults and the overrides.
    fn rebuild(&mut self) {
        let overrides = std::mem::take(&mut self.overrides);
        let pending = self.pending.take();
        *self = Self::default_bindings();
        self.pending = pending;
        for (action, keys) in &overrides {
            // The action's first binding in each mode becomes the user's key;
            // its alternates (arrows, ^N) stay.
            let mut seen: Vec<Mode> = Vec::new();
            for (mode, bound, a) in self.bindings.iter_mut() {
                if a == action && !seen.contains(mode) {
                    seen.push(*mode);
                    *bound = keys.clone();
                }
            }
        }
        self.overrides = overrides;
    }

    /// Give `action` the key sequence `keys` (replacing an earlier choice).
    pub fn set_override(&mut self, action: KeyAction, keys: Vec<Key>) {
        self.overrides.retain(|(a, _)| *a != action);
        self.overrides.push((action, keys));
        self.rebuild();
    }

    /// Back to the default key of `action`.
    pub fn clear_override(&mut self, action: KeyAction) {
        self.overrides.retain(|(a, _)| *a != action);
        self.rebuild();
    }

    pub fn is_custom(&self, action: KeyAction) -> bool {
        self.overrides.iter().any(|(a, _)| *a == action)
    }

    /// What goes into the settings file: `(action name, binding)`.
    pub fn saved_overrides(&self) -> Vec<(String, String)> {
        self.overrides
            .iter()
            .map(|(a, keys)| {
                let notation: Vec<String> = keys.iter().map(Key::notation).collect();
                (action_name(*a), notation.join(" "))
            })
            .collect()
    }

    /// The keycap text of `action` now: the user's key, else the default.
    pub fn label(&self, action: KeyAction) -> String {
        match self.overrides.iter().find(|(a, _)| *a == action) {
            Some((_, keys)) => keys.iter().map(Key::label).collect::<Vec<_>>().join(""),
            None => action.keycap().to_string(),
        }
    }

    /// Whether any binding, in any mode and any place of a sequence, is `key`.
    pub fn binds(&self, key: &Key) -> bool {
        self.bindings
            .iter()
            .any(|(_, keys, _)| keys.iter().any(|k| same_key(k, key)))
    }

    /// Windows and Linux have no ⌘, so Ctrl plays its part (T-176): a Ctrl key
    /// counts as ⌘ when a ⌘ binding uses it (`^B` toggles the sidebar, as in
    /// VS Code) or no Ctrl binding does (`^↵` sends). Only Ctrl keys bound on
    /// their own and never with ⌘ stay Ctrl: the vim keys `^D ^U ^N ^P ^F`.
    pub fn ctrl_means_cmd(&self, key: &Key) -> bool {
        if !key.ctrl || key.cmd {
            return false;
        }
        let as_cmd = Key {
            ctrl: false,
            cmd: true,
            ..key.clone()
        };
        self.binds(&as_cmd) || !self.binds(key)
    }

    /// Another action in Normal mode that `keys` would shadow or be shadowed
    /// by: the same keys, or one a prefix of the other.
    pub fn conflict(&self, keys: &[Key], action: KeyAction) -> Option<KeyAction> {
        self.bindings.iter().find_map(|(mode, bound, other)| {
            if *mode != Mode::Normal || *other == action {
                return None;
            }
            let n = keys.len().min(bound.len());
            let same = keys[..n]
                .iter()
                .zip(&bound[..n])
                .all(|(a, b)| same_key(a, b));
            same.then_some(*other)
        })
    }

    /// Rows of the keys screen: group, then `(action, description, keycap text,
    /// changed by the user)`.
    #[allow(clippy::type_complexity)]
    pub fn sheet_rows(&self) -> Vec<(&'static str, Vec<(KeyAction, &'static str, String, bool)>)> {
        CHEAT_SHEET
            .iter()
            .map(|(group, rows)| {
                let rows = rows
                    .iter()
                    .map(|(action, label)| {
                        (
                            *action,
                            *label,
                            self.label(*action),
                            self.is_custom(*action),
                        )
                    })
                    .collect();
                (*group, rows)
            })
            .collect()
    }

    pub fn feed(&mut self, mode: Mode, key: &Key, now_ms: u64) -> Feed {
        // Rule 3: escape always drops a pending prefix without resolving it.
        if key.key.eq_ignore_ascii_case("escape") {
            self.pending = None;
            return match self.single(mode, key) {
                Some(action) => Feed::Actions(vec![action]),
                None => Feed::Unbound,
            };
        }
        let Some((seq, seq_mode, started)) = self.pending.take() else {
            return self.feed_fresh(mode, key, now_ms);
        };
        // Rule 4: a mode change discards the prefix silently.
        if seq_mode != mode {
            return self.feed_fresh(mode, key, now_ms);
        }
        let timed_out = now_ms.saturating_sub(started) >= SEQUENCE_TIMEOUT_MS;
        // Rule 2: only a key that arrives in time may complete the sequence.
        if !timed_out {
            let mut full = seq.clone();
            full.push(key.clone());
            if let Some(action) = self.sequence(mode, &full) {
                return Feed::Actions(vec![action]);
            }
        }
        let prefix = self.prefix_action(mode, &seq);
        let next = self.feed_fresh(mode, key, now_ms);
        Self::combine(prefix, next)
    }

    /// Call periodically (UI timer). If a prefix has been pending >= SEQUENCE_TIMEOUT_MS,
    /// resolve it to its single-key action (if any) and clear it.
    pub fn tick(&mut self, now_ms: u64) -> Option<KeyAction> {
        let (seq, mode, started) = self.pending.take()?;
        if now_ms.saturating_sub(started) >= SEQUENCE_TIMEOUT_MS {
            self.prefix_action(mode, &seq)
        } else {
            self.pending = Some((seq, mode, started));
            None
        }
    }

    pub fn reset(&mut self) {
        self.pending = None;
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Display keycap for the action's primary binding in Normal mode (e.g. "J", "^D", "]c", "⌘B", "?").
    pub fn keycap(&self, action: KeyAction) -> &'static str {
        action.keycap()
    }

    /// Groups for the `?` overlay, in this order: "Move", "Context", "Review", "Panels", "App".
    pub fn cheat_sheet(&self) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
        CHEAT_SHEET
            .iter()
            .map(|(group, rows)| {
                let rows = rows
                    .iter()
                    .map(|(action, label)| (self.keycap(*action), *label))
                    .collect();
                (*group, rows)
            })
            .collect()
    }

    /// Rule 1: a fresh key starts a sequence if one starts with it, else it is a
    /// single-key binding, else it is unbound.
    fn feed_fresh(&mut self, mode: Mode, key: &Key, now_ms: u64) -> Feed {
        if self.starts_sequence(mode, key) {
            self.pending = Some((vec![key.clone()], mode, now_ms));
            return Feed::Pending;
        }
        match self.single(mode, key) {
            Some(action) => Feed::Actions(vec![action]),
            None => Feed::Unbound,
        }
    }

    /// The single-key action of the first key of `seq` (the key that went pending).
    fn prefix_action(&self, mode: Mode, seq: &[Key]) -> Option<KeyAction> {
        match seq {
            [first] => self.single(mode, first),
            _ => None,
        }
    }

    /// Merge a resolved prefix action with the result of processing the new key.
    fn combine(prefix: Option<KeyAction>, next: Feed) -> Feed {
        match next {
            Feed::Actions(mut actions) => {
                if let Some(action) = prefix {
                    actions.insert(0, action);
                }
                Feed::Actions(actions)
            }
            Feed::Pending => match prefix {
                Some(action) => Feed::Actions(vec![action]),
                None => Feed::Pending,
            },
            Feed::Unbound => match prefix {
                Some(action) => Feed::Actions(vec![action]),
                None => Feed::Unbound,
            },
        }
    }

    fn single(&self, mode: Mode, key: &Key) -> Option<KeyAction> {
        self.bindings
            .iter()
            .find_map(|(binding_mode, keys, action)| {
                (keys.len() == 1 && *binding_mode == mode && same_key(&keys[0], key))
                    .then_some(*action)
            })
    }

    fn starts_sequence(&self, mode: Mode, key: &Key) -> bool {
        self.bindings.iter().any(|(binding_mode, keys, _)| {
            keys.len() > 1 && *binding_mode == mode && same_key(&keys[0], key)
        })
    }

    fn sequence(&self, mode: Mode, seq: &[Key]) -> Option<KeyAction> {
        self.bindings
            .iter()
            .find_map(|(binding_mode, keys, action)| {
                (*binding_mode == mode
                    && keys.len() == seq.len()
                    && keys.iter().zip(seq).all(|(a, b)| same_key(a, b)))
                .then_some(*action)
            })
    }
}

/// Rule 6: every flag must match; the base key compares case-insensitively.
fn same_key(a: &Key, b: &Key) -> bool {
    a.key.eq_ignore_ascii_case(&b.key)
        && a.ctrl == b.ctrl
        && a.alt == b.alt
        && a.shift == b.shift
        && a.cmd == b.cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(s: &str) -> Key {
        Key::parse(s).expect("test key parses")
    }

    fn press(km: &mut Keymap, mode: Mode, s: &str, now_ms: u64) -> Feed {
        km.feed(mode, &key(s), now_ms)
    }

    fn acts(actions: &[KeyAction]) -> Feed {
        Feed::Actions(actions.to_vec())
    }

    #[test]
    fn key_labels_show_what_is_typed() {
        let l = |s: &str| key(s).label();
        assert_eq!(l("j"), "j");
        assert_eq!(l("shift-g"), "G");
        assert_eq!(l("shift-/"), "?");
        assert_eq!(l("shift-["), "{");
        assert_eq!(l("ctrl-d"), "^D");
        assert_eq!(l("cmd-b"), "⌘B");
        let km = Keymap::default_bindings();
        // ^B is vim's page up again: ⌘B is no longer bound (T-210).
        assert!(!km.ctrl_means_cmd(&key("ctrl-b")));
        assert!(km.ctrl_means_cmd(&key("ctrl-j")));
        assert!(km.ctrl_means_cmd(&key("ctrl-enter")));
        assert!(!km.ctrl_means_cmd(&key("ctrl-d")), "vim ^D stays");
        assert!(!km.ctrl_means_cmd(&key("j")));
        assert_eq!(l("cmd-shift-j"), "⌘⇧J");
        assert_eq!(l("enter"), "↵");
        assert_eq!(l("space"), "space");
        // And the notation reads back.
        for s in ["j", "shift-g", "ctrl-d", "cmd-b", "shift-/", "enter"] {
            assert_eq!(
                key(s).notation().parse::<String>().unwrap(),
                key(&key(s).notation()).notation()
            );
            assert_eq!(key(&key(s).notation()), key(s));
        }
    }

    #[test]
    fn a_user_key_replaces_the_first_binding_only() {
        let mut km = Keymap::default_bindings();
        assert_eq!(
            press(&mut km, Mode::Normal, "shift-l", 0),
            acts(&[KeyAction::Approve])
        );
        km.set_override(KeyAction::Approve, vec![key("n")]);
        assert_eq!(
            press(&mut km, Mode::Normal, "n", 0),
            acts(&[KeyAction::Approve])
        );
        assert_eq!(press(&mut km, Mode::Normal, "shift-l", 0), Feed::Unbound);
        assert!(km.is_custom(KeyAction::Approve));
        assert_eq!(km.label(KeyAction::Approve), "n");
        // An action with alternates keeps them: j moves, so does the arrow.
        km.set_override(KeyAction::MoveDown, vec![key("n")]);
        assert_eq!(
            press(&mut km, Mode::Normal, "down", 0),
            acts(&[KeyAction::MoveDown])
        );
        // Back to the default.
        km.clear_override(KeyAction::Approve);
        assert_eq!(
            press(&mut km, Mode::Normal, "shift-l", 0),
            acts(&[KeyAction::Approve])
        );
        assert!(!km.is_custom(KeyAction::Approve));
        assert_eq!(km.label(KeyAction::Approve), "L");
    }

    #[test]
    fn overrides_round_trip_through_the_settings_file() {
        let mut km = Keymap::default_bindings();
        km.set_override(KeyAction::Approve, vec![key("n")]);
        km.set_override(KeyAction::GoTop, vec![key("g"), key("h")]);
        let saved = km.saved_overrides();
        assert_eq!(
            saved,
            vec![
                ("Approve".to_string(), "n".to_string()),
                ("GoTop".to_string(), "g h".to_string())
            ]
        );
        let mut again = Keymap::with_overrides(&saved);
        assert_eq!(
            press(&mut again, Mode::Normal, "n", 0),
            acts(&[KeyAction::Approve])
        );
        assert_eq!(press(&mut again, Mode::Normal, "g", 0), Feed::Pending);
        assert_eq!(
            press(&mut again, Mode::Normal, "h", 10),
            acts(&[KeyAction::GoTop])
        );
        // Junk is ignored: unknown action, unparsable key, a fixed key.
        let junk = vec![
            ("Nope".to_string(), "x".to_string()),
            ("Approve".to_string(), "bogus-mod-x".to_string()),
            ("Cancel".to_string(), "x".to_string()),
        ];
        let mut km = Keymap::with_overrides(&junk);
        assert_eq!(
            press(&mut km, Mode::Normal, "shift-l", 0),
            acts(&[KeyAction::Approve])
        );
        assert_eq!(
            press(&mut km, Mode::Normal, "escape", 0),
            acts(&[KeyAction::Cancel])
        );
    }

    #[test]
    fn a_key_in_use_is_a_conflict() {
        let km = Keymap::default_bindings();
        assert_eq!(
            km.conflict(&[key("j")], KeyAction::Approve),
            Some(KeyAction::MoveDown)
        );
        assert_eq!(km.conflict(&[key("j")], KeyAction::MoveDown), None);
        // `g` starts gg / gd / gs: taking it alone would shadow them.
        assert!(km.conflict(&[key("g")], KeyAction::Approve).is_some());
        assert_eq!(km.conflict(&[key("n")], KeyAction::Approve), None);
        // The fixed keys cannot be changed.
        assert!(!rebindable(KeyAction::Cancel) && !rebindable(KeyAction::Confirm));
        assert!(rebindable(KeyAction::Approve));
    }

    #[test]
    fn platform_keys_normalize_to_binding_notation() {
        let p = |k: &str, c: Option<&str>, shift: bool| {
            Key::from_platform(k, c, false, false, shift, false)
        };
        // `?` arrives either as "/" + shift or as "?" itself.
        assert_eq!(p("/", Some("?"), true), key("shift-/"));
        assert_eq!(p("?", Some("?"), true), key("shift-/"));
        assert_eq!(p("?", None, false), key("shift-/"));
        assert_eq!(p("[", Some("{"), true), key("shift-["));
        assert_eq!(p("{", Some("{"), false), key("shift-["));
        assert_eq!(p("g", Some("G"), true), key("shift-g"));
        assert_eq!(p("j", Some("j"), false), key("j"));
        assert_eq!(p("]", Some("]"), false), key("]"));
        assert_eq!(p("escape", None, false), key("escape"));
        assert_eq!(p("enter", Some("\n"), false), key("enter"));
        assert_eq!(p("space", Some(" "), false), key("space"));
        assert_eq!(
            Key::from_platform("d", Some("\u{4}"), true, false, false, false),
            key("ctrl-d")
        );
        assert_eq!(
            Key::from_platform("b", Some("b"), false, false, false, true),
            key("cmd-b")
        );
        let mut km = Keymap::default_bindings();
        assert_eq!(
            km.feed(Mode::Normal, &p("?", Some("?"), true), 0),
            acts(&[KeyAction::Help])
        );
        assert_eq!(
            km.feed(Mode::Normal, &p("{", Some("{"), true), 0),
            acts(&[KeyAction::LoadFunction])
        );
    }

    #[test]
    fn parses_modifiers_and_rejects_unknown() {
        assert_eq!(Key::parse("j"), Some(key("j")));
        assert_eq!(
            Key::parse("ctrl-shift-x"),
            Some(Key {
                ctrl: true,
                shift: true,
                alt: false,
                cmd: false,
                ..key("x")
            })
        );
        assert_eq!(
            Key::parse("shift-g"),
            Some(Key {
                shift: true,
                ..key("g")
            })
        );
        assert_eq!(
            Key::parse("cmd-b"),
            Some(Key {
                cmd: true,
                ..key("b")
            })
        );
        assert_eq!(
            Key::parse("shift-/"),
            Some(Key {
                shift: true,
                ..key("/")
            })
        );
        assert_eq!(Key::parse("]"), Some(key("]")));
        assert_eq!(Key::parse("enter"), Some(key("enter")));
        assert_eq!(Key::parse("escape"), Some(key("escape")));
        assert_eq!(Key::parse("space"), Some(key("space")));
        // The base key is normalized to lowercase.
        assert_eq!(Key::parse("J"), Some(key("j")));
        assert_eq!(Key::parse(""), None);
        assert_eq!(Key::parse("hyper-x"), None);
        assert_eq!(Key::parse("-"), None);
        assert_eq!(Key::parse("ctrl-"), None);
    }

    #[test]
    fn normal_single_keys_resolve() {
        let mut km = Keymap::default_bindings();
        assert_eq!(
            press(&mut km, Mode::Normal, "j", 0),
            acts(&[KeyAction::MoveDown])
        );
        assert!(!km.is_pending());
        assert_eq!(
            press(&mut km, Mode::Normal, "ctrl-d", 0),
            acts(&[KeyAction::HalfPageDown])
        );
        assert_eq!(
            press(&mut km, Mode::Normal, "shift-g", 0),
            acts(&[KeyAction::GoBottom])
        );
        assert_eq!(
            press(&mut km, Mode::Normal, "shift-/", 0),
            acts(&[KeyAction::Help])
        );
        // The sidebar is `d` now (T-210).
        assert_eq!(press(&mut km, Mode::Normal, "cmd-b", 0), Feed::Unbound);
        // macOS sends tab as key "tab" with the char "\t".
        let tab = Key::from_platform("tab", Some("\t"), false, false, false, false);
        assert_eq!(km.feed(Mode::Normal, &tab, 0), acts(&[KeyAction::NextTab]));
        let back = Key::from_platform("tab", Some("\t"), false, false, true, false);
        assert_eq!(km.feed(Mode::Normal, &back, 0), acts(&[KeyAction::PrevTab]));
        assert_eq!(
            press(&mut km, Mode::Normal, "down", 0),
            acts(&[KeyAction::MoveDown])
        );
        assert_eq!(
            press(&mut km, Mode::Normal, "up", 0),
            acts(&[KeyAction::MoveUp])
        );
    }

    #[test]
    fn g_then_g_goes_top() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "g", 0), Feed::Pending);
        assert!(km.is_pending());
        assert_eq!(
            press(&mut km, Mode::Normal, "g", 100),
            acts(&[KeyAction::GoTop])
        );
        assert!(!km.is_pending());
    }

    #[test]
    fn bracket_c_sequences() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "]", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Normal, "c", 100),
            acts(&[KeyAction::NextChange])
        );
        assert!(!km.is_pending());

        assert_eq!(press(&mut km, Mode::Normal, "[", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Normal, "c", 100),
            acts(&[KeyAction::PrevChange])
        );
        assert!(!km.is_pending());

        assert_eq!(press(&mut km, Mode::Normal, "z", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Normal, "c", 100),
            acts(&[KeyAction::CollapseContext])
        );
    }

    #[test]
    fn prefix_then_other_bound_key_yields_two_actions() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "]", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Normal, "j", 100),
            acts(&[KeyAction::ExpandBelow, KeyAction::MoveDown])
        );
        assert!(!km.is_pending());
    }

    #[test]
    fn tick_resolves_prefix_after_timeout() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "[", 0), Feed::Pending);
        assert_eq!(km.tick(SEQUENCE_TIMEOUT_MS - 1), None);
        assert!(km.is_pending());
        assert_eq!(km.tick(SEQUENCE_TIMEOUT_MS), Some(KeyAction::ExpandAbove));
        assert!(!km.is_pending());
        assert_eq!(km.tick(SEQUENCE_TIMEOUT_MS + 100), None);

        assert_eq!(press(&mut km, Mode::Normal, "]", 0), Feed::Pending);
        assert_eq!(km.tick(SEQUENCE_TIMEOUT_MS), Some(KeyAction::ExpandBelow));

        // g and z have no single-key action to resolve to.
        assert_eq!(press(&mut km, Mode::Normal, "g", 0), Feed::Pending);
        assert_eq!(km.tick(SEQUENCE_TIMEOUT_MS), None);
        assert!(!km.is_pending());
    }

    #[test]
    fn repeated_bracket_prefix_resolves_and_stays_pending() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "[", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Normal, "[", 100),
            acts(&[KeyAction::ExpandAbove])
        );
        assert!(km.is_pending());
        assert_eq!(
            km.tick(100 + SEQUENCE_TIMEOUT_MS),
            Some(KeyAction::ExpandAbove)
        );
        assert!(!km.is_pending());
    }

    #[test]
    fn unbound_after_prefix_clears_it() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "g", 0), Feed::Pending);
        assert_eq!(press(&mut km, Mode::Normal, "w", 100), Feed::Unbound);
        assert!(!km.is_pending());
    }

    #[test]
    fn escape_clears_pending_without_resolving() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "z", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Normal, "escape", 100),
            acts(&[KeyAction::Cancel])
        );
        assert!(!km.is_pending());

        assert_eq!(press(&mut km, Mode::Normal, "[", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Normal, "escape", 100),
            acts(&[KeyAction::Cancel])
        );
    }

    #[test]
    fn timeout_resolves_prefix_then_processes_new_key() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "[", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Normal, "j", SEQUENCE_TIMEOUT_MS),
            acts(&[KeyAction::ExpandAbove, KeyAction::MoveDown])
        );
        assert!(!km.is_pending());

        // g has no single action, so the new g just goes pending.
        assert_eq!(press(&mut km, Mode::Normal, "g", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Normal, "g", SEQUENCE_TIMEOUT_MS),
            Feed::Pending
        );
        assert!(km.is_pending());
    }

    #[test]
    fn mode_change_discards_pending() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "g", 0), Feed::Pending);
        assert_eq!(
            press(&mut km, Mode::Overlay, "j", 100),
            acts(&[KeyAction::MoveDown])
        );
        assert!(!km.is_pending());
    }

    #[test]
    fn insert_mode_only_escape_is_bound() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Insert, "j", 0), Feed::Unbound);
        assert_eq!(press(&mut km, Mode::Insert, "ctrl-d", 0), Feed::Unbound);
        assert_eq!(
            press(&mut km, Mode::Insert, "escape", 0),
            acts(&[KeyAction::Cancel])
        );
        assert!(!km.is_pending());
    }

    #[test]
    fn visual_line_mode_bindings() {
        let mut km = Keymap::default_bindings();
        assert_eq!(
            press(&mut km, Mode::VisualLine, "y", 0),
            acts(&[KeyAction::Yank])
        );
        assert_eq!(press(&mut km, Mode::VisualLine, "l", 0), Feed::Unbound);
        assert_eq!(
            press(&mut km, Mode::VisualLine, "ctrl-u", 0),
            acts(&[KeyAction::HalfPageUp])
        );
        assert_eq!(
            press(&mut km, Mode::VisualLine, "down", 0),
            acts(&[KeyAction::MoveDown])
        );
        assert_eq!(
            press(&mut km, Mode::VisualLine, "cmd-i", 0),
            acts(&[KeyAction::AskAgent])
        );
        assert_eq!(
            press(&mut km, Mode::VisualLine, "escape", 0),
            acts(&[KeyAction::Cancel])
        );
        // No sequences in this mode, so g is simply unbound.
        assert_eq!(press(&mut km, Mode::VisualLine, "g", 0), Feed::Unbound);
    }

    #[test]
    fn overlay_mode_bindings() {
        let mut km = Keymap::default_bindings();
        assert_eq!(
            press(&mut km, Mode::Overlay, "j", 0),
            acts(&[KeyAction::MoveDown])
        );
        assert_eq!(
            press(&mut km, Mode::Overlay, "k", 0),
            acts(&[KeyAction::MoveUp])
        );
        assert_eq!(
            press(&mut km, Mode::Overlay, "enter", 0),
            acts(&[KeyAction::Confirm])
        );
        assert_eq!(
            press(&mut km, Mode::Overlay, "escape", 0),
            acts(&[KeyAction::Cancel])
        );
        assert_eq!(
            press(&mut km, Mode::Overlay, "shift-/", 0),
            acts(&[KeyAction::Help])
        );
        assert_eq!(press(&mut km, Mode::Overlay, "q", 0), Feed::Unbound);
    }

    #[test]
    fn reset_clears_pending() {
        let mut km = Keymap::default_bindings();
        assert_eq!(press(&mut km, Mode::Normal, "g", 0), Feed::Pending);
        km.reset();
        assert!(!km.is_pending());
        assert_eq!(km.tick(SEQUENCE_TIMEOUT_MS), None);
    }

    #[test]
    fn keycaps_follow_the_table() {
        let km = Keymap::default_bindings();
        assert_eq!(km.keycap(KeyAction::LoadFunction), "{");
        assert_eq!(km.keycap(KeyAction::NextChange), "]c");
        assert_eq!(km.keycap(KeyAction::GoTop), "gg");
        assert_eq!(km.keycap(KeyAction::GoBottom), "G");
        assert_eq!(km.keycap(KeyAction::ToggleSidebar), "⌘B");
        assert_eq!(km.keycap(KeyAction::Help), "?");
        for (mode, _, action) in &km.bindings {
            if *mode == Mode::Normal {
                assert_eq!(km.keycap(*action), action.keycap());
            }
        }
    }

    #[test]
    fn cheat_sheet_matches_spec() {
        let km = Keymap::default_bindings();
        let expected: &[(&str, &[(&str, &str)])] = &[
            (
                "Move",
                &[
                    ("j", "Line down"),
                    ("k", "Line up"),
                    ("^D", "Half page down"),
                    ("^U", "Half page up"),
                    ("gg", "First line"),
                    ("G", "Last line"),
                    ("]c", "Next change"),
                    ("[c", "Previous change"),
                    ("]f", "Next file"),
                    ("[f", "Previous file"),
                    ("⌘J", "Next step"),
                    ("⌘K", "Previous step"),
                    ("← →", "Switch side (side-by-side view)"),
                    ("]t", "Next comment thread"),
                    ("[t", "Previous comment thread"),
                    ("]n", "Next agent note"),
                    ("[n", "Previous agent note"),
                ],
            ),
            (
                "Context",
                &[
                    ("[", "Show 20 lines above"),
                    ("]", "Show more lines below"),
                    ("\\", "Show the hidden lines here"),
                    ("{", "Show the whole function"),
                    ("zc", "Collapse context"),
                    ("space", "Collapse / expand change"),
                ],
            ),
            (
                "Review",
                &[
                    ("L", "Mark change as reviewed"),
                    ("u", "Undo reviewed mark"),
                    ("m", "Comment on line"),
                    ("x", "Hide / show the note"),
                    ("e", "Show more / less of the note"),
                    ("N", "Hide / show AI notes"),
                    ("V", "Select lines"),
                    ("y", "Copy selection"),
                    ("Y", "Copy review as an AI prompt"),
                ],
            ),
            (
                "Panels",
                &[
                    ("⌘I", "Open or close Ask"),
                    ("⌥⌘←", "Keys to the diff (Ask stays open)"),
                    ("⌥⌘→", "Keys to the Ask field"),
                    ("⌘.", "Stop the agent's answer"),
                    ("d", "Sidebar with the description"),
                    ("gd", "Draft your PR's description"),
                    ("s", "Unified / split view"),
                    ("zw", "Wrap long lines / scroll sideways"),
                    ("zh", "Scroll the code left"),
                    ("zl", "Scroll the code right"),
                    ("i", "Mark the PR important / critical"),
                    ("R", "Retry the agent (plan or last question)"),
                    ("⇥", "Next tab"),
                    ("⇧⇥", "Previous tab"),
                    ("c", "Conversation"),
                    ("v", "Finish review"),
                ],
            ),
            (
                "App",
                &[
                    ("esc", "Close / back"),
                    ("?", "All keys"),
                    ("H", "Show or hide the key bar"),
                    ("q", "Back one level / quit"),
                    ("p", "Start with the first PR waiting for you"),
                    ("r", "Refresh from GitHub"),
                    ("/", "Filter the queue"),
                    ("O", "Open a local repository"),
                    ("⌘L", "Open a pull request from a link"),
                    ("o", "Open on GitHub"),
                    ("⌘,", "Settings"),
                    ("↵", "Open / confirm"),
                ],
            ),
        ];
        let sheet = km.cheat_sheet();
        assert_eq!(sheet.len(), expected.len());
        for ((group, rows), (want_group, want_rows)) in sheet.iter().zip(expected) {
            assert_eq!(group, want_group);
            assert_eq!(rows.as_slice(), *want_rows, "rows for {group}");
        }
    }

    #[test]
    fn cheat_sheet_covers_every_normal_action_once() {
        let km = Keymap::default_bindings();
        let sheet = km.cheat_sheet();

        let mut sheet_caps: Vec<&str> = sheet
            .iter()
            .flat_map(|(_, rows)| rows.iter().map(|(cap, _)| *cap))
            .collect();
        let mut binding_caps: Vec<&str> = {
            let mut actions: Vec<KeyAction> = Vec::new();
            for (mode, _, action) in &km.bindings {
                if *mode == Mode::Normal && !actions.contains(action) {
                    actions.push(*action);
                }
            }
            actions.iter().map(|action| action.keycap()).collect()
        };
        sheet_caps.sort_unstable();
        binding_caps.sort_unstable();
        assert_eq!(sheet_caps, binding_caps);
    }

    #[test]
    fn bindings_are_unique_per_mode() {
        let km = Keymap::default_bindings();
        for (i, (mode, keys, action)) in km.bindings.iter().enumerate() {
            assert!(!keys.is_empty(), "empty binding for {action:?}");
            for (other_mode, other_keys, other_action) in km.bindings.iter().skip(i + 1) {
                let duplicate = mode == other_mode
                    && keys.len() == other_keys.len()
                    && keys.iter().zip(other_keys).all(|(a, b)| same_key(a, b));
                assert!(
                    !duplicate,
                    "duplicate binding {mode:?} {keys:?} ({action:?} / {other_action:?})"
                );
            }
        }
    }

    #[test]
    fn sequences_only_exist_in_normal_mode() {
        let km = Keymap::default_bindings();
        for (mode, keys, _) in &km.bindings {
            if *mode != Mode::Normal {
                assert_eq!(keys.len(), 1, "{mode:?} has a sequence: {keys:?}");
            }
        }
    }
}
