//! Canonical keybindings (CONTRACT.md) + `parse_key` for the
//! screen-recording keystroke-visualizer notation.
//!
//! Visualizer shows e.g. `jkkjj`, `⇧/`, `^U`, `^J`, `⌘B`, `⌥↵`, `↵`, `esc`;
//! [`parse_key`] accepts both that notation and plain names (`space`, `enter`).

/// Every keyboard action in v1. Order follows CONTRACT.md canonical list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyAction {
    /// `j` cursor/row down.
    MoveDown,
    /// `k` cursor/row up.
    MoveUp,
    /// `^D` half-page down.
    HalfPageDown,
    /// `^U` half-page up.
    HalfPageUp,
    /// `[` expand context / read above.
    ExpandAbove,
    /// `]` expand context / gap below.
    ExpandBelow,
    /// `\` gap-alt expand.
    ExpandGapAlt,
    /// `{` load whole enclosing function.
    LoadFunction,
    /// `space` fold / unfold hunk.
    ToggleFold,
    /// `Shift+L` mark the current change as reviewed (not a PR approval).
    Approve,
    /// `u` undo the reviewed mark.
    UndoApprove,
    /// `m` comment on current line.
    Comment,
    /// `V` visual line mode.
    VisualLine,
    /// `y` yank selection / copy path:line.
    Yank,
    /// `⌘J` next step (the video uses `^J`; the user chose ⌘).
    NextStep,
    /// `⌘K` previous step.
    PrevStep,
    /// `a` Ask agent panel.
    AskAgent,
    /// `d` read the description or toggle the AI summary in place.
    ReadDescription,
    /// `c` Conversation tab.
    ConversationTab,
    /// `v` Verdict tab.
    VerdictTab,
    /// `esc` close panel / cancel / back to Changes.
    Cancel,
    /// `⌘B` toggle sidebar.
    ToggleSidebar,
    /// `Y` copy for an agent (verdict).
    CopyForAgent,
    /// `]c` next changed block.
    NextChange,
    /// `[c` previous changed block.
    PrevChange,
    /// `]f` / `[f` jump between files in review order.
    NextFile,
    PrevFile,
    /// `zc` re-collapse expanded context.
    CollapseContext,
    /// `?` cheat sheet.
    Help,
    /// `q` one level back: a tab → the code, the code → the description,
    /// the description → the queue; on the queue, quit.
    BackToQueue,
    /// `p` review first (top of WAITING FOR YOU).
    ReviewFirst,
    /// `r` refresh from GitHub (queue, conversation, CI checks).
    Refresh,
    /// `o` open the PR on github.com.
    OpenOnGithub,
    /// `⌘,` the settings panel.
    Settings,
    /// `s` unified ↔ split diff view.
    ToggleSplit,
    /// `zw` scroll long lines sideways ↔ wrap them (T-124).
    ToggleWrap,
    /// `zh` / `zl` scroll the code sideways.
    ScrollLeft,
    ScrollRight,
    /// `i` this PR's importance: normal → important → critical (T-110).
    Importance,
    /// `tab` / `⇧tab` cycle Changes → Conversation → Verdict.
    NextTab,
    PrevTab,
    /// `Enter` open / confirm / start review.
    Confirm,
    /// `gg` first row.
    GoTop,
    /// `G` last row.
    GoBottom,
    /// `]n` the next agent note (across steps).
    NextNote,
    /// `[n` the previous agent note.
    PrevNote,
    /// `x` hide the note on the cursor line, or show a hidden one.
    NoteDismiss,
    /// `⇧N` hide / show the agent notes in the diff for now (not saved).
    ToggleNotes,
    /// `e` the note on the cursor line shows all of its text, or folds again.
    ToggleNoteText,
    /// `⌘.` stop the agent's answer in the Ask panel.
    StopAsk,
    /// `⇧O` open a local repository (the queue's button).
    OpenLocal,
    /// `⌘L` open a pull request from a pasted link (the queue's button).
    OpenPrLink,
    /// `⇧H` show or hide the key bar under the diff ("Help" in the sidebar).
    ToggleKeyBar,
    /// `gd` the agent drafts your own PR's description (T-114).
    DraftDescription,
    /// `⇧R` run the agent's last failed job again: the plan, or the last question (T-136).
    RetryAgent,
    /// `←` / `→` the other side of the row in split view (T-117).
    OtherSide,
    /// `]t` / `[t` the next / previous comment thread in Comments (T-117).
    NextThread,
    PrevThread,
    /// `/` filter the queue (T-117).
    Filter,
    /// `⌥⌘←` the keys go to the diff, the Ask panel stays open.
    FocusDiff,
    /// `⌥⌘→` the keys go to the Ask panel's field (it opens if closed).
    FocusAsk,
}

impl KeyAction {
    /// Canonical keycap chip text shown in the UI: the key as typed, so lower
    /// case for a plain letter and upper case only where Shift is held
    /// (`G`, `V` visual line, `Y`, `⇧M`).
    pub fn keycap(self) -> &'static str {
        match self {
            KeyAction::MoveDown => "j",
            KeyAction::MoveUp => "k",
            KeyAction::HalfPageDown => "^D",
            KeyAction::HalfPageUp => "^U",
            KeyAction::ExpandAbove => "[",
            KeyAction::ExpandBelow => "]",
            KeyAction::ExpandGapAlt => "\\",
            KeyAction::LoadFunction => "{",
            KeyAction::ToggleFold => "space",
            KeyAction::Approve => "L",
            KeyAction::UndoApprove => "u",
            KeyAction::Comment => "m",
            KeyAction::VisualLine => "V",
            KeyAction::Yank => "y",
            KeyAction::NextStep => "⌘J",
            KeyAction::PrevStep => "⌘K",
            KeyAction::AskAgent => "⌘I",
            KeyAction::ReadDescription => "d",
            KeyAction::ConversationTab => "c",
            KeyAction::VerdictTab => "v",
            KeyAction::Cancel => "esc",
            KeyAction::ToggleSidebar => "⌘B",
            KeyAction::CopyForAgent => "Y",
            KeyAction::NextChange => "]c",
            KeyAction::PrevChange => "[c",
            KeyAction::NextFile => "]f",
            KeyAction::PrevFile => "[f",
            KeyAction::CollapseContext => "zc",
            KeyAction::Help => "?",
            KeyAction::BackToQueue => "q",
            KeyAction::ReviewFirst => "p",
            KeyAction::Refresh => "r",
            KeyAction::OpenOnGithub => "o",
            KeyAction::Settings => "⌘,",
            KeyAction::ToggleSplit => "s",
            KeyAction::ToggleWrap => "zw",
            KeyAction::ScrollLeft => "zh",
            KeyAction::ScrollRight => "zl",
            KeyAction::Importance => "i",
            KeyAction::NextTab => "⇥",
            KeyAction::PrevTab => "⇧⇥",
            KeyAction::Confirm => "↵",
            KeyAction::GoTop => "gg",
            KeyAction::GoBottom => "G",
            KeyAction::NextNote => "]n",
            KeyAction::PrevNote => "[n",
            KeyAction::NoteDismiss => "x",
            KeyAction::ToggleNotes => "N",
            KeyAction::ToggleNoteText => "e",
            KeyAction::StopAsk => "⌘.",
            KeyAction::OpenLocal => "O",
            KeyAction::OpenPrLink => "⌘L",
            KeyAction::ToggleKeyBar => "H",
            KeyAction::DraftDescription => "gd",
            KeyAction::RetryAgent => "R",
            KeyAction::OtherSide => "← →",
            KeyAction::NextThread => "]t",
            KeyAction::PrevThread => "[t",
            KeyAction::Filter => "/",
            KeyAction::FocusDiff => "⌥⌘←",
            KeyAction::FocusAsk => "⌥⌘→",
        }
    }
}

/// Parse one keystroke in visualizer/plain notation.
///
/// Accepts (case rules noted): `j k space l u m V y a d c v Y q p ? [ ] \ {`
/// (note `V`≠`v`, `Y`≠`y` are distinct), `^D ^U ^J ^K`, `esc`, `enter`/`↵`,
/// `CmdB`/`⌘B`, `]c`, `[c`, `zc`. Returns `None` for unknown input.
pub fn parse_key(raw: &str) -> Option<KeyAction> {
    if raw == " " {
        return Some(KeyAction::ToggleFold);
    }
    let s = raw.trim();
    // Multi-char tokens first (case-insensitive for word tokens only).
    let lower = s.to_ascii_lowercase();
    match lower.as_str() {
        "space" => return Some(KeyAction::ToggleFold),
        "esc" | "escape" => return Some(KeyAction::Cancel),
        "enter" | "return" | "↵" => return Some(KeyAction::Confirm),
        "cmdb" | "⌘b" => return Some(KeyAction::ToggleSidebar),
        "cmd," | "⌘," => return Some(KeyAction::Settings),
        "cmd." | "⌘." => return Some(KeyAction::StopAsk),
        "cmdl" | "⌘l" => return Some(KeyAction::OpenPrLink),
        "cmdi" | "⌘i" => return Some(KeyAction::AskAgent),
        "tab" | "⇥" => return Some(KeyAction::NextTab),
        "shift-tab" | "⇧⇥" => return Some(KeyAction::PrevTab),
        "cmdj" | "⌘j" => return Some(KeyAction::NextStep),
        "cmdk" | "⌘k" => return Some(KeyAction::PrevStep),
        "]c" => return Some(KeyAction::NextChange),
        "[c" => return Some(KeyAction::PrevChange),
        "]f" => return Some(KeyAction::NextFile),
        "[f" => return Some(KeyAction::PrevFile),
        "zc" => return Some(KeyAction::CollapseContext),
        "]n" => return Some(KeyAction::NextNote),
        "[n" => return Some(KeyAction::PrevNote),
        "^d" => return Some(KeyAction::HalfPageDown),
        "^u" => return Some(KeyAction::HalfPageUp),
        "^j" => return Some(KeyAction::NextStep),
        "^k" => return Some(KeyAction::PrevStep),
        _ => {}
    }
    // Visualizer shift glyphs.
    match s {
        "⇧/" | "?" => return Some(KeyAction::Help),
        "⌥↵" => return Some(KeyAction::AskAgent),
        "⌘↵" => return Some(KeyAction::Confirm),
        _ => {}
    }
    // Single characters: V/v and Y/y are distinct actions.
    match s {
        "j" | "J" => Some(KeyAction::MoveDown),
        "k" | "K" => Some(KeyAction::MoveUp),
        "[" => Some(KeyAction::ExpandAbove),
        "]" => Some(KeyAction::ExpandBelow),
        "\\" => Some(KeyAction::ExpandGapAlt),
        "{" => Some(KeyAction::LoadFunction),
        " " => Some(KeyAction::ToggleFold),
        "L" | "⇧L" => Some(KeyAction::Approve),
        "u" | "U" => Some(KeyAction::UndoApprove),
        "m" => Some(KeyAction::Comment),
        "x" | "X" => Some(KeyAction::NoteDismiss),
        "e" | "E" => Some(KeyAction::ToggleNoteText),
        "N" => Some(KeyAction::ToggleNotes),
        "V" => Some(KeyAction::VisualLine),
        "v" => Some(KeyAction::VerdictTab),
        "y" => Some(KeyAction::Yank),
        "Y" => Some(KeyAction::CopyForAgent),
        "a" | "A" => Some(KeyAction::AskAgent),
        "d" => Some(KeyAction::ReadDescription),
        "c" | "C" => Some(KeyAction::ConversationTab),
        "q" | "Q" => Some(KeyAction::BackToQueue),
        "p" | "P" => Some(KeyAction::ReviewFirst),
        "r" | "R" => Some(KeyAction::Refresh),
        "o" | "O" => Some(KeyAction::OpenOnGithub),
        "s" | "S" => Some(KeyAction::ToggleSplit),
        "i" | "I" => Some(KeyAction::Importance),
        "?" => Some(KeyAction::Help),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_core_motions() {
        assert_eq!(parse_key("j"), Some(KeyAction::MoveDown));
        assert_eq!(parse_key("k"), Some(KeyAction::MoveUp));
    }

    #[test]
    fn parses_fold_approve_undo() {
        assert_eq!(parse_key("space"), Some(KeyAction::ToggleFold));
        assert_eq!(parse_key(" "), Some(KeyAction::ToggleFold));
        assert_eq!(parse_key("l"), None);
        assert_eq!(parse_key("L"), Some(KeyAction::Approve));
        assert_eq!(parse_key("u"), Some(KeyAction::UndoApprove));
    }

    #[test]
    fn parses_ctrl_j_and_esc() {
        assert_eq!(parse_key("^J"), Some(KeyAction::NextStep));
        assert_eq!(parse_key("^j"), Some(KeyAction::NextStep));
        assert_eq!(parse_key("esc"), Some(KeyAction::Cancel));
        assert_eq!(parse_key("ESC"), Some(KeyAction::Cancel));
    }

    #[test]
    fn keeps_case_distinct_pairs() {
        assert_eq!(parse_key("V"), Some(KeyAction::VisualLine));
        assert_eq!(parse_key("v"), Some(KeyAction::VerdictTab));
        assert_eq!(parse_key("Y"), Some(KeyAction::CopyForAgent));
        assert_eq!(parse_key("y"), Some(KeyAction::Yank));
    }

    #[test]
    fn parses_full_canonical_set() {
        let cases = [
            ("^D", KeyAction::HalfPageDown),
            ("^U", KeyAction::HalfPageUp),
            ("[", KeyAction::ExpandAbove),
            ("]", KeyAction::ExpandBelow),
            ("\\", KeyAction::ExpandGapAlt),
            ("{", KeyAction::LoadFunction),
            ("m", KeyAction::Comment),
            ("⌘K", KeyAction::PrevStep),
            ("a", KeyAction::AskAgent),
            ("d", KeyAction::ReadDescription),
            ("c", KeyAction::ConversationTab),
            ("CmdB", KeyAction::ToggleSidebar),
            ("]c", KeyAction::NextChange),
            ("[c", KeyAction::PrevChange),
            ("]f", KeyAction::NextFile),
            ("[f", KeyAction::PrevFile),
            ("zc", KeyAction::CollapseContext),
            ("?", KeyAction::Help),
            ("q", KeyAction::BackToQueue),
            ("p", KeyAction::ReviewFirst),
            ("r", KeyAction::Refresh),
            ("o", KeyAction::OpenOnGithub),
            ("⌘,", KeyAction::Settings),
            ("Enter", KeyAction::Confirm),
        ];
        for (raw, want) in cases {
            assert_eq!(parse_key(raw), Some(want), "parse_key({raw:?})");
        }
    }

    #[test]
    fn rejects_unknown() {
        assert_eq!(parse_key("gg"), None);
        assert_eq!(parse_key(""), None);
    }
}
