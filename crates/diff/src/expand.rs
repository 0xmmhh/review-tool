//! Gap model (collapsed lines between hunks) + function context.

use crate::hunk::{Line, LineKind};

/// Collapsed line range between two hunks of the same file (or file edge).
///
/// `collapsed` counts hidden lines; expansion reveals them in place as
/// dimmed [`Line`]s (see [`Gap::take_lines`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    /// First hidden new-side line number.
    pub start: u32,
    /// One past the last hidden new-side line number.
    pub end: u32,
    /// How many lines are still hidden.
    pub collapsed: u32,
}

impl Gap {
    pub fn new(start: u32, end: u32) -> Self {
        let collapsed = end.saturating_sub(start);
        Self {
            start,
            end,
            collapsed,
        }
    }

    /// Reveal `n` more lines of file context; returns lines still collapsed.
    pub fn expand(&mut self, n: u32) -> u32 {
        self.collapsed = self.collapsed.saturating_sub(n);
        self.collapsed
    }

    /// Materialize up to `n` expanded (dimmed) context lines from `file`
    /// (0-indexed full-file lines), advancing the hidden window.
    pub fn take_lines(&mut self, file: &[String], n: u32) -> Vec<Line> {
        // `start` is a 1-based line number; convert to a 0-based file index.
        let revealed = (self.end - self.collapsed).saturating_sub(1) as usize;
        let take = (n.min(self.collapsed)) as usize;
        let mut out = Vec::with_capacity(take);
        for (k, text) in file.iter().skip(revealed).take(take).enumerate() {
            let no = (revealed + k + 1) as u32;
            out.push(Line {
                kind: crate::LineKind::Context,
                old_no: None,
                new_no: Some(no),
                text: text.clone(),
                dim: true,
            });
        }
        self.expand(take as u32);
        out
    }
}

/// Expand a gap by `n` lines; returns remaining collapsed count.
/// Convenience wrapper so callers do not need the method form.
pub fn expand_gap(gap: &mut Gap, n: u32) -> u32 {
    gap.expand(n)
}

/// Indices of the first line of every changed block (a run of Add/Del
/// lines) in `lines`. Drives `]c` / `[c`.
pub fn change_starts(lines: &[Line]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut in_block = false;
    for (i, line) in lines.iter().enumerate() {
        let changed = line.kind != LineKind::Context;
        if changed && !in_block {
            out.push(i);
        }
        in_block = changed;
    }
    out
}

/// Signature row shown when the enclosing function starts far above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeRow {
    /// Real signature line, e.g. `export default function fffExtension(pi: ExtensionAPI) {`.
    pub signature: String,
    /// New-side line number of the signature.
    pub func_start: u32,
    /// Function length in lines (the `{` "all N lines" chip).
    pub func_len: u32,
}

impl ScopeRow {
    /// Lines the `[` "read 20 lines" chip requests.
    pub fn read20(&self) -> u32 {
        20
    }
    /// Lines the `{` "all N lines" chip requests.
    pub fn all(&self) -> u32 {
        self.func_len
    }
}

/// Hunk header context: either extended inline to the signature (near
/// function) or a sticky [`ScopeRow`] (far function start).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HunkContext {
    /// Extend the hunk upward to `new_start`.
    Inline { new_start: u32 },
    /// Keep hunk as-is; show a scope row instead.
    Scope(ScopeRow),
}

/// Distance (in lines) under which a hunk is extended to the function
/// signature instead of showing a scope row.
pub const NEAR_CONTEXT_LINES: u32 = 20;

/// Decide function context for a hunk at `hunk_start` inside the function
/// starting at `func_start` with signature `signature` and length `func_len`.
pub fn function_context(
    func_start: u32,
    signature: impl Into<String>,
    func_len: u32,
    hunk_start: u32,
) -> HunkContext {
    let distance = hunk_start.saturating_sub(func_start);
    if distance <= NEAR_CONTEXT_LINES {
        HunkContext::Inline {
            new_start: func_start,
        }
    } else {
        HunkContext::Scope(ScopeRow {
            signature: signature.into(),
            func_start,
            func_len,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_starts_finds_each_block() {
        let line = |kind| Line {
            kind,
            old_no: None,
            new_no: None,
            text: String::new(),
            dim: false,
        };
        use LineKind::*;
        let lines: Vec<Line> = [Context, Del, Add, Context, Context, Add, Context, Del]
            .into_iter()
            .map(line)
            .collect();
        assert_eq!(change_starts(&lines), vec![1, 5, 7]);
        assert!(change_starts(&[line(Context)]).is_empty());
    }

    #[test]
    fn expand_172_by_100_leaves_72() {
        let mut gap = Gap::new(100, 272);
        assert_eq!(gap.collapsed, 172);
        assert_eq!(expand_gap(&mut gap, 100), 72);
        assert_eq!(expand_gap(&mut gap, 72), 0);
        // Over-expansion saturates, never underflows.
        assert_eq!(expand_gap(&mut gap, 10), 0);
    }

    #[test]
    fn expanded_lines_are_dimmed() {
        let file: Vec<String> = (1..=300).map(|i| format!("line {i}")).collect();
        let mut gap = Gap::new(100, 272);
        let lines = gap.take_lines(&file, 100);
        assert_eq!(lines.len(), 100);
        assert!(lines.iter().all(|l| l.dim));
        assert_eq!(lines[0].new_no, Some(100));
        assert_eq!(gap.collapsed, 72);
    }

    #[test]
    fn near_function_extends_to_signature() {
        // Change on line 331, function starts on 323 (~8 above).
        let ctx = function_context(
            323,
            "export default function fffExtension(pi: ExtensionAPI) {",
            60,
            331,
        );
        assert_eq!(ctx, HunkContext::Inline { new_start: 323 });
    }

    #[test]
    fn far_function_shows_scope_row() {
        // Hunk at ~851 inside a 528-line function.
        let ctx = function_context(
            323,
            "export default function fffExtension(pi: ExtensionAPI) {",
            528,
            851,
        );
        match ctx {
            HunkContext::Scope(row) => {
                assert_eq!(row.func_start, 323);
                assert_eq!(row.read20(), 20);
                assert_eq!(row.all(), 528);
                assert!(row.signature.contains("fffExtension"));
            }
            other => panic!("expected Scope, got {other:?}"),
        }
    }
}
