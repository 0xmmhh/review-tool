//! `y` in the diff (T-032, PROMPT C.3): the selected lines as text for the
//! clipboard, one `path:L1-L2` block per hunk the selection touches.

use diff::{Hunk, LineKind};

/// A cursor position: step-local hunk and line within `hunk.lines`.
pub type Pos = (usize, usize);

/// `a..=b` in step order, whichever end comes first.
pub fn ordered(a: Pos, b: Pos) -> (Pos, Pos) {
    if a <= b { (a, b) } else { (b, a) }
}

/// Whether `p` lies in the selection between `a` and `b` (inclusive).
pub fn contains(a: Pos, b: Pos, p: Pos) -> bool {
    let (lo, hi) = ordered(a, b);
    lo <= p && p <= hi
}

/// Clipboard text for the lines between `a` and `b` of the step's `hunks`.
/// Each hunk's slice becomes `path:L1-L2` and a fenced block: plain code when
/// it has no deleted lines (it is the new file's text), else a `diff` block
/// with `+`/`-` markers. Numbers are new-side, or old-side if nothing is new.
pub fn yank(hunks: &[&Hunk], a: Pos, b: Pos) -> String {
    let (lo, hi) = ordered(a, b);
    let mut out = Vec::new();
    for (i, h) in hunks.iter().enumerate().take(hi.0 + 1).skip(lo.0) {
        if h.lines.is_empty() {
            continue;
        }
        let first = if i == lo.0 { lo.1 } else { 0 };
        let last = if i == hi.0 { hi.1 } else { h.lines.len() - 1 };
        let lines = &h.lines[first.min(h.lines.len() - 1)..=last.min(h.lines.len() - 1)];
        let mut nums: Vec<u32> = lines.iter().filter_map(|l| l.new_no).collect();
        if nums.is_empty() {
            nums = lines.iter().filter_map(|l| l.old_no).collect();
        }
        let range = match (nums.first(), nums.last()) {
            (Some(x), Some(y)) if x == y => format!(":{x}"),
            (Some(x), Some(y)) => format!(":{x}-{y}"),
            _ => String::new(),
        };
        let diff = lines.iter().any(|l| l.kind == LineKind::Del);
        let body: Vec<String> = lines
            .iter()
            .map(|l| {
                if !diff {
                    return l.text.clone();
                }
                let mark = match l.kind {
                    LineKind::Del => '-',
                    LineKind::Add => '+',
                    LineKind::Context => ' ',
                };
                format!("{mark}{}", l.text)
            })
            .collect();
        out.push(format!(
            "{}{range}\n```{}\n{}\n```",
            h.path,
            if diff { "diff" } else { "" },
            body.join("\n")
        ));
    }
    out.join("\n\n") + "\n"
}

/// The `path:L1-L2` label of a yank (its first line), for the toast.
pub fn label(text: &str) -> &str {
    text.lines().next().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use diff::{FileStatus, HunkId, Line};

    fn line(kind: LineKind, old: Option<u32>, new: Option<u32>, text: &str) -> Line {
        Line {
            kind,
            old_no: old,
            new_no: new,
            text: text.into(),
            dim: false,
        }
    }

    fn hunk(path: &str, lines: Vec<Line>) -> Hunk {
        Hunk {
            id: HunkId(path.into()),
            path: path.into(),
            status: FileStatus::Modified,
            old: 1..2,
            new: 1..2,
            lines,
        }
    }

    #[test]
    fn plain_selection_is_the_new_text() {
        let h = hunk(
            "src/a.rs",
            vec![
                line(LineKind::Context, Some(9), Some(10), "fn a() {"),
                line(LineKind::Add, None, Some(11), "    b();"),
                line(LineKind::Context, Some(10), Some(12), "}"),
            ],
        );
        assert_eq!(
            yank(&[&h], (0, 2), (0, 0)),
            "src/a.rs:10-12\n```\nfn a() {\n    b();\n}\n```\n"
        );
        assert_eq!(label(&yank(&[&h], (0, 1), (0, 1))), "src/a.rs:11");
    }

    #[test]
    fn deletions_make_a_diff_block_and_hunks_split() {
        let a = hunk(
            "a.rs",
            vec![
                line(LineKind::Del, Some(4), None, "old"),
                line(LineKind::Add, None, Some(4), "new"),
            ],
        );
        let b = hunk("b.rs", vec![line(LineKind::Del, Some(7), None, "gone")]);
        assert_eq!(
            yank(&[&a, &b], (0, 0), (1, 0)),
            "a.rs:4\n```diff\n-old\n+new\n```\n\nb.rs:7\n```diff\n-gone\n```\n"
        );
    }

    #[test]
    fn selection_bounds_are_inclusive_in_either_direction() {
        assert!(contains((2, 5), (1, 3), (1, 9)));
        assert!(contains((2, 5), (1, 3), (2, 5)));
        assert!(!contains((2, 5), (1, 3), (2, 6)));
        assert!(!contains((2, 5), (1, 3), (1, 2)));
    }
}
