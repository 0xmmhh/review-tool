//! `path:line` references in text (agent answers, comments, the PR body),
//! made clickable when they point into the diff. Pure: finding them and
//! resolving them to a hunk line; `view.rs` draws and follows them.

use diff::Hunk;
use std::ops::Range;

/// One reference: where it sits in the text, the path and the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    pub range: Range<usize>,
    pub path: String,
    pub line: u32,
}

fn path_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/')
}

/// `src/a.rs:12`, `a.rs:12-20`, `a.rs:12:5` and `a.rs#L12` in `text`. The
/// path needs a file extension, so `12:30` or `http://x` don't count.
pub fn find(text: &str) -> Vec<Ref> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let sep = match bytes[i] {
            b':' => 1,
            b'#' if bytes.get(i + 1) == Some(&b'L') => 2,
            _ => {
                i += 1;
                continue;
            }
        };
        let digits_from = i + sep;
        let digits_to = digits_from
            + bytes[digits_from..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
        // Walk back over the path.
        let start = text[..i]
            .char_indices()
            .rev()
            .take_while(|&(_, c)| path_char(c))
            .last()
            .map_or(i, |(j, _)| j);
        let path = text[start..i].trim_start_matches("./");
        let path = path.trim_end_matches('.');
        let file = path.rsplit('/').next().unwrap_or("");
        let has_ext = file.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty() && ext.chars().any(|c| c.is_ascii_alphabetic())
        });
        match text[digits_from..digits_to].parse::<u32>() {
            Ok(line) if has_ext && line > 0 => {
                // `a.rs:12-20` and `a.rs:12:5` link as a whole.
                let mut end = digits_to;
                if matches!(bytes.get(end), Some(b'-' | b':'))
                    && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)
                {
                    end += 1 + bytes[end + 1..]
                        .iter()
                        .take_while(|b| b.is_ascii_digit())
                        .count();
                }
                out.push(Ref {
                    range: start..end,
                    path: path.to_string(),
                    line,
                });
                i = end;
            }
            _ => i = digits_to.max(i + 1),
        }
    }
    out
}

/// Whether the diff's `hunk_path` is what `path` names: equal, or one ends
/// with the other at a `/` (agents write `a.rs`, `src/a.rs` or an absolute
/// path into the checkout).
pub fn same_file(hunk_path: &str, path: &str) -> bool {
    hunk_path == path
        || hunk_path.ends_with(&format!("/{path}"))
        || path.ends_with(&format!("/{hunk_path}"))
}

/// Where a reference lands in the diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// Index into the session's hunks and into that hunk's lines.
    pub hunk: usize,
    pub line: usize,
    /// The exact line is in the diff (else: the nearest change of the file).
    pub exact: bool,
}

/// The hunk line for `path:line` (new-side numbers, old side for deleted
/// lines), else the closest hunk of that file. `None`: not a diff file.
pub fn resolve(hunks: &[Hunk], path: &str, line: u32) -> Option<Target> {
    let mut nearest: Option<(u32, Target)> = None;
    for (k, h) in hunks.iter().enumerate() {
        if !same_file(&h.path, path) {
            continue;
        }
        if let Some(i) = h.lines.iter().position(|l| l.new_no == Some(line)) {
            return Some(Target {
                hunk: k,
                line: i,
                exact: true,
            });
        }
        if let Some(i) = h
            .lines
            .iter()
            .position(|l| l.new_no.is_none() && l.old_no == Some(line))
        {
            return Some(Target {
                hunk: k,
                line: i,
                exact: true,
            });
        }
        let dist = if line < h.new.start {
            h.new.start - line
        } else {
            line.saturating_sub(h.new.end.saturating_sub(1))
        };
        if nearest.is_none_or(|(d, _)| dist < d) {
            nearest = Some((
                dist,
                Target {
                    hunk: k,
                    line: 0,
                    exact: false,
                },
            ));
        }
    }
    nearest.map(|(_, t)| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(text: &str) -> Vec<(String, u32, &str)> {
        find(text)
            .into_iter()
            .map(|r| (r.path, r.line, &text[r.range]))
            .collect()
    }

    #[test]
    fn finds_path_line_forms() {
        assert_eq!(
            paths("See src/graftui/CliParser.cs:34 and a.rs:12-20, b.ts#L7."),
            vec![
                (
                    "src/graftui/CliParser.cs".into(),
                    34,
                    "src/graftui/CliParser.cs:34"
                ),
                ("a.rs".into(), 12, "a.rs:12-20"),
                ("b.ts".into(), 7, "b.ts#L7"),
            ]
        );
        assert_eq!(
            paths("(`./lib/x.py:3:5`)"),
            vec![("lib/x.py".into(), 3, "./lib/x.py:3:5")]
        );
    }

    #[test]
    fn ignores_times_urls_and_extensionless_names() {
        assert!(find("at 12:30, see https://github.com/x, Makefile:3, a.rs:0").is_empty());
        assert!(find("v1.2:3").is_empty());
    }

    #[test]
    fn non_ascii_text_around_refs() {
        assert_eq!(
            paths("zobacz → a.rs:3 ✓"),
            vec![("a.rs".into(), 3, "a.rs:3")]
        );
    }

    #[test]
    fn files_match_by_path_suffix() {
        assert!(same_file("src/a.rs", "a.rs"));
        assert!(same_file("src/a.rs", "/Users/x/repo/src/a.rs"));
        assert!(!same_file("src/ba.rs", "a.rs"));
    }

    #[test]
    fn resolves_to_the_line_or_the_nearest_change() {
        let hunks = diff::parse_unified_diff(
            "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n\
             @@ -10,3 +10,3 @@\n x\n-old\n+new\n y\n\
             @@ -40,2 +40,2 @@\n-p\n+q\n z\n",
        );
        assert_eq!(
            resolve(&hunks, "a.rs", 11),
            Some(Target {
                hunk: 0,
                line: 2,
                exact: true
            })
        );
        // The deleted line by its old number.
        assert_eq!(resolve(&hunks, "src/a.rs", 11).map(|t| t.exact), Some(true));
        assert_eq!(
            resolve(&hunks, "a.rs", 38),
            Some(Target {
                hunk: 1,
                line: 0,
                exact: false
            })
        );
        assert_eq!(resolve(&hunks, "b.rs", 11), None);
    }
}
