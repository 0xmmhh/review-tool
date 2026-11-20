//! Hunk model, stable ids, unified-diff parsing, token highlight spans.

use std::ops::Range;

/// Stable hunk identifier: lowercase hex SHA-1 of
/// `"{path}|{old_start},{old_count}|{new_start},{new_count}|{norm_lines}"`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HunkId(pub String);

/// File status badge: M/A/D/R.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Modified,
    Added,
    Deleted,
    Renamed,
}

/// Diff side for line anchoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Old,
    New,
}

/// Kind of a diff line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Add,
    Del,
}

/// One unified-diff line with dual line numbers.
/// `dim` marks lines revealed by gap expansion (rendered dimmer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: String,
    pub dim: bool,
}

/// Canonical hunk type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub id: HunkId,
    pub path: String,
    pub status: FileStatus,
    pub old: Range<u32>,
    pub new: Range<u32>,
    pub lines: Vec<Line>,
}

/// Approval / collapse state of a hunk card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HunkCollapse {
    /// `l` approval: collapses to a single "Looks good" row.
    LooksGood,
    /// Agent-classified trivial hunk (e.g. "Plumbing"), collapsed by default.
    Category(String),
}

/// Compute the stable [`HunkId`] for a hunk.
pub fn hunk_id(
    path: &str,
    old_start: u32,
    old_count: u32,
    new_start: u32,
    new_count: u32,
    lines: &[String],
) -> HunkId {
    let mut norm = String::new();
    norm.push_str(path);
    norm.push('|');
    norm.push_str(&format!("{old_start},{old_count}"));
    norm.push('|');
    norm.push_str(&format!("{new_start},{new_count}"));
    norm.push('|');
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            norm.push('\n');
        }
        norm.push_str(l.trim_end());
    }
    HunkId(sha1_hex(norm.as_bytes()))
}

/// Parse a unified diff (`git diff` output) into [`Hunk`]s.
///
/// Handles multiple files, `new file` / `deleted file` / rename headers,
/// and multiple `@@` blocks per file. Never shows raw `@@` headers to
/// callers — ranges land in [`Hunk::old`] / [`Hunk::new`].
pub fn parse_unified_diff(diff: &str) -> Vec<Hunk> {
    let mut hunks = Vec::new();
    let mut path = String::new();
    let mut status = FileStatus::Modified;

    // Pending hunk being built.
    let mut lines: Vec<Line> = Vec::new();
    let mut raw_lines: Vec<String> = Vec::new();
    let mut old_start = 0u32;
    let mut old_count = 0u32;
    let mut new_start = 0u32;
    let mut new_count = 0u32;
    let mut old_no = 0u32;
    let mut new_no = 0u32;
    let mut in_hunk = false;
    let mut cur_status = FileStatus::Modified;
    let mut cur_path = String::new();
    // Path from the `--- a/..` header; used when `+++ /dev/null` (deleted file).
    let mut old_path = String::new();

    let flush = |hunks: &mut Vec<Hunk>,
                 lines: &mut Vec<Line>,
                 raw_lines: &mut Vec<String>,
                 in_hunk: &mut bool,
                 cur_path: &str,
                 cur_status: FileStatus,
                 old_start: u32,
                 old_count: u32,
                 new_start: u32,
                 new_count: u32| {
        if *in_hunk {
            let id = hunk_id(
                cur_path, old_start, old_count, new_start, new_count, raw_lines,
            );
            hunks.push(Hunk {
                id,
                path: cur_path.to_string(),
                status: cur_status,
                old: old_start..old_start + old_count,
                new: new_start..new_start + new_count,
                lines: std::mem::take(lines),
            });
            raw_lines.clear();
            *in_hunk = false;
        }
    };

    for line in diff.lines() {
        if line.starts_with("diff --git") {
            flush(
                &mut hunks,
                &mut lines,
                &mut raw_lines,
                &mut in_hunk,
                &cur_path,
                cur_status,
                old_start,
                old_count,
                new_start,
                new_count,
            );
            status = FileStatus::Modified;
            path.clear();
            old_path.clear();
        } else if line.starts_with("new file mode") {
            status = FileStatus::Added;
        } else if line.starts_with("deleted file mode") {
            status = FileStatus::Deleted;
        } else if line.starts_with("rename from") || line.starts_with("rename to") {
            status = FileStatus::Renamed;
        } else if let (false, Some(p)) = (in_hunk, line.strip_prefix("--- ")) {
            old_path = strip_git_prefix(p.trim());
        } else if let Some(p) = line.strip_prefix("+++ ") {
            path = strip_git_prefix(p.trim());
            if path.is_empty() {
                path = old_path.clone();
            }
            // A +++ line finalizes status/path for upcoming hunks.
            cur_path = path.clone();
            cur_status = status;
        } else if line.starts_with("@@ ") {
            flush(
                &mut hunks,
                &mut lines,
                &mut raw_lines,
                &mut in_hunk,
                &cur_path,
                cur_status,
                old_start,
                old_count,
                new_start,
                new_count,
            );
            if let Some((os, oc, ns, nc)) = parse_hunk_header(line) {
                old_start = os;
                old_count = oc;
                new_start = ns;
                new_count = nc;
                old_no = os;
                new_no = ns;
                in_hunk = true;
            }
        } else if in_hunk {
            let (kind, text) = match line.as_bytes().first() {
                Some(b' ') => (LineKind::Context, &line[1..]),
                Some(b'+') => (LineKind::Add, &line[1..]),
                Some(b'-') => (LineKind::Del, &line[1..]),
                _ => continue, // e.g. "\ No newline at end of file"
            };
            // "\\ No newline..." guard for odd inputs.
            if text.starts_with("\\ No newline") {
                continue;
            }
            let (o, n) = match kind {
                LineKind::Context => {
                    let v = (Some(old_no), Some(new_no));
                    old_no += 1;
                    new_no += 1;
                    v
                }
                LineKind::Add => {
                    let v = (None, Some(new_no));
                    new_no += 1;
                    v
                }
                LineKind::Del => {
                    let v = (Some(old_no), None);
                    old_no += 1;
                    v
                }
            };
            raw_lines.push(format!(
                "{}{}",
                match kind {
                    LineKind::Context => " ",
                    LineKind::Add => "+",
                    LineKind::Del => "-",
                },
                text
            ));
            lines.push(Line {
                kind,
                old_no: o,
                new_no: n,
                text: text.to_string(),
                dim: false,
            });
        }
    }
    flush(
        &mut hunks,
        &mut lines,
        &mut raw_lines,
        &mut in_hunk,
        &cur_path,
        cur_status,
        old_start,
        old_count,
        new_start,
        new_count,
    );
    hunks
}

fn strip_git_prefix(p: &str) -> String {
    // Handles "b/path", "a/path", quoted paths, /dev/null.
    let p = p.trim_matches('"');
    if p == "/dev/null" {
        return String::new();
    }
    if let Some(rest) = p.strip_prefix("b/").or_else(|| p.strip_prefix("a/")) {
        rest.to_string()
    } else {
        p.to_string()
    }
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32, u32, u32)> {
    // "@@ -old[,count] +new[,count] @@ ..."
    let mut parts = line.split_whitespace();
    parts.next()?;
    let mut old = (0u32, 0u32);
    let mut new = (0u32, 0u32);
    for part in parts {
        if part == "@@" {
            break;
        }
        if let Some(r) = part.strip_prefix('-') {
            old = parse_range(r)?;
        } else if let Some(r) = part.strip_prefix('+') {
            new = parse_range(r)?;
        }
    }
    Some((old.0, old.1, new.0, new.1))
}

fn parse_range(r: &str) -> Option<(u32, u32)> {
    match r.split_once(',') {
        Some((s, c)) => Some((s.parse().ok()?, c.parse().ok()?)),
        None => {
            // "-12" means start 12, count 1 (or 0 when start is 0).
            let s: u32 = r.parse().ok()?;
            let c = if s == 0 { 0 } else { 1 };
            Some((s, c))
        }
    }
}

/// Byte-offset span of a changed token run inside a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// Structural-ish word/token highlight: LCS over tokens, changed runs
/// become highlight spans. Falls back to the whole line when the diff is
/// not token-explainable (parse failure, empty side, no common tokens).
///
/// Returns `(old_spans, new_spans)` as byte offsets into each input.
pub fn diff_spans(old: &str, new: &str) -> (Vec<Span>, Vec<Span>) {
    let old_toks = tokenize(old);
    let new_toks = tokenize(new);
    if old_toks.is_empty() || new_toks.is_empty() {
        return (vec![whole(old)], vec![whole(new)]);
    }
    let lcs = lcs_table(&old_toks, &new_toks);
    // Backtrack to aligned pairs.
    let mut oi = old_toks.len();
    let mut ni = new_toks.len();
    let mut old_changed = vec![true; old_toks.len()];
    let mut new_changed = vec![true; new_toks.len()];
    while oi > 0 && ni > 0 {
        if old_toks[oi - 1].0 == new_toks[ni - 1].0 {
            old_changed[oi - 1] = false;
            new_changed[ni - 1] = false;
            oi -= 1;
            ni -= 1;
        } else if lcs[oi - 1][ni] >= lcs[oi][ni - 1] {
            oi -= 1;
        } else {
            ni -= 1;
        }
    }
    // No common tokens at all -> whole-line fallback.
    if old_changed.iter().all(|&c| c) && new_changed.iter().all(|&c| c) {
        return (vec![whole(old)], vec![whole(new)]);
    }
    (
        runs_to_spans(&old_toks, &old_changed),
        runs_to_spans(&new_toks, &new_changed),
    )
}

fn whole(s: &str) -> Span {
    Span {
        start: 0,
        end: s.len(),
    }
}

/// Split into (token, byte_start, byte_end); tokens alternate between
/// alphanumeric/underscore runs and single non-alphanumeric chars, so
/// `Lazy` -> `LazyLock` aligns on the common `Lazy` token.
pub(crate) fn tokenize(s: &str) -> Vec<(&str, usize, usize)> {
    let mut toks = Vec::new();
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < s.len() {
        let c = s[i..].chars().next().unwrap();
        let clen = c.len_utf8();
        if c.is_alphanumeric() || c == '_' {
            let mut j = i + clen;
            while j < s.len() {
                let d = s[j..].chars().next().unwrap();
                if !(d.is_alphanumeric() || d == '_') {
                    break;
                }
                j += d.len_utf8();
            }
            toks.push((&s[i..j], i, j));
            i = j;
        } else if c.is_whitespace() {
            // Skip whitespace runs (not highlight-worthy), keep offsets.
            let mut j = i + clen;
            while j < s.len() {
                let d = s[j..].chars().next().unwrap();
                if !d.is_whitespace() {
                    break;
                }
                j += d.len_utf8();
            }
            i = j;
            let _ = bytes; // silence unused in this branch
        } else {
            // Single punctuation char per token.
            toks.push((&s[i..i + clen], i, i + clen));
            i += clen;
        }
    }
    toks
}

fn lcs_table(a: &[(&str, usize, usize)], b: &[(&str, usize, usize)]) -> Vec<Vec<usize>> {
    let mut t = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            t[i][j] = if a[i - 1].0 == b[j - 1].0 {
                t[i - 1][j - 1] + 1
            } else {
                t[i - 1][j].max(t[i][j - 1])
            };
        }
    }
    t
}

fn runs_to_spans(toks: &[(&str, usize, usize)], changed: &[bool]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if !changed[i] {
            i += 1;
            continue;
        }
        let start = toks[i].1;
        let mut end = toks[i].2;
        i += 1;
        while i < toks.len() && changed[i] {
            end = toks[i].2;
            i += 1;
        }
        spans.push(Span { start, end });
    }
    spans
}

/// Minimal self-contained SHA-1 (FIPS 180-4) to keep this crate dependency-free.
pub(crate) fn sha1_hex(input: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = String::with_capacity(40);
    for v in h {
        out.push_str(&format!("{v:08x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn deleted_file_keeps_its_path() {
        let d = "diff --git a/src/legacy.rs b/src/legacy.rs\ndeleted file mode 100644\n--- a/src/legacy.rs\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-fn old() {}\n-// x\n";
        let h = super::parse_unified_diff(d);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].path, "src/legacy.rs");
        assert_eq!(h[0].status, super::FileStatus::Deleted);
    }

    use super::*;

    const DIFF: &str = "\
diff --git a/crates/x/src/path_shortening.rs b/crates/x/src/path_shortening.rs
--- a/crates/x/src/path_shortening.rs
+++ b/crates/x/src/path_shortening.rs
@@ -84,3 +78,4 @@ impl PathCache {
 ctx line
-static PATH_SHORTEN_CACHE: Lazy<Cache> = Lazy::new();
+static PATH_SHORTEN_CACHE: LazyLock<Cache> = LazyLock::new();
 keep
";

    #[test]
    fn parses_headers_and_line_numbers() {
        let hunks = parse_unified_diff(DIFF);
        assert_eq!(hunks.len(), 1);
        let h = &hunks[0];
        assert_eq!(h.path, "crates/x/src/path_shortening.rs");
        assert_eq!(h.status, FileStatus::Modified);
        assert_eq!(h.old, 84..87);
        assert_eq!(h.new, 78..82);
        assert_eq!(h.lines.len(), 4);
        assert_eq!(h.lines[0].old_no, Some(84));
        assert_eq!(h.lines[0].new_no, Some(78));
        // Deleted line has only an old number.
        assert_eq!(h.lines[1].kind, LineKind::Del);
        assert_eq!(h.lines[1].old_no, Some(85));
        assert_eq!(h.lines[1].new_no, None);
        // Added line has only a new number.
        assert_eq!(h.lines[2].kind, LineKind::Add);
        assert_eq!(h.lines[2].old_no, None);
        assert_eq!(h.lines[2].new_no, Some(79));
    }

    #[test]
    fn id_stable_when_trailing_whitespace_changes() {
        let a = parse_unified_diff(DIFF);
        let b = parse_unified_diff(&DIFF.replace("ctx line\n", "ctx line   \n"));
        assert_eq!(a.len(), 1);
        assert_eq!(b.len(), 1);
        assert_eq!(a[0].id, b[0].id);
    }

    #[test]
    fn id_changes_when_content_changes() {
        let a = parse_unified_diff(DIFF);
        let other = DIFF.replace("LazyLock", "OnceLock");
        let b = parse_unified_diff(&other);
        assert_ne!(a[0].id, b[0].id);
    }

    #[test]
    fn word_spans_highlight_changed_token() {
        let old = "static PATH_SHORTEN_CACHE: Lazy<Cache> = Lazy::new();";
        let new = "static PATH_SHORTEN_CACHE: LazyLock<Cache> = LazyLock::new();";
        let (o, n) = diff_spans(old, new);
        assert!(!o.is_empty() && !n.is_empty());
        assert!(o.iter().any(|s| &old[s.start..s.end] == "Lazy"));
        assert!(n.iter().any(|s| &new[s.start..s.end] == "LazyLock"));
        // Unchanged tail is not highlighted.
        assert!(n.iter().all(|s| &new[s.start..s.end] != "static"));
    }

    #[test]
    fn word_spans_fallback_is_whole_line() {
        let (o, n) = diff_spans("", "const generation = lifecycleId;");
        assert_eq!(o, vec![Span { start: 0, end: 0 }]);
        assert_eq!(n, vec![Span { start: 0, end: 31 }]);
        // Totally unrelated lines also fall back to whole lines.
        let (o, n) = diff_spans("(((((", "zzzzz");
        assert_eq!(o, vec![Span { start: 0, end: 5 }]);
        assert_eq!(n, vec![Span { start: 0, end: 5 }]);
    }
}
