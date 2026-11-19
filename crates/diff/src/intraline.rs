//! Intra-line change spans: similarity-based line pairing plus syntax-aware
//! tokens, so the UI can draw a stronger highlight on exactly the changed
//! tokens of a paired Del/Add line.

use shell::SyntaxRole;

use crate::hunk::tokenize;
use crate::lang::ParsedFile;
use crate::{Hunk, LineKind, Span};

/// Minimum similarity for two lines to be paired and get token highlights.
pub const PAIR_THRESHOLD: f32 = 0.4;

/// Blocks wider than this many lines on either side skip the quadratic DP and
/// pair by position instead.
const MAX_DP_LINES: usize = 60;

/// One token: text, byte start, byte end (all offsets line-relative).
type Toks<'a> = Vec<(&'a str, usize, usize)>;

/// Per line of `hunk.lines` (same length, same order): changed byte spans within that line's text.
/// Context lines and unpaired Add/Del lines get an empty Vec.
/// `old_file` / `new_file`: the parsed base/head version of the hunk's file, if available.
/// Line numbers come from `Line::old_no` (Del) and `Line::new_no` (Add) and are 1-based.
pub fn intra_line_spans(
    hunk: &Hunk,
    old_file: Option<&ParsedFile>,
    new_file: Option<&ParsedFile>,
) -> Vec<Vec<Span>> {
    let mut out = vec![Vec::new(); hunk.lines.len()];
    let mut i = 0;
    while i < hunk.lines.len() {
        // A block starts at a run of deleted lines; context (or an Add run with
        // no deletions) ends it.
        if hunk.lines[i].kind != LineKind::Del {
            i += 1;
            continue;
        }
        let del_start = i;
        while i < hunk.lines.len() && hunk.lines[i].kind == LineKind::Del {
            i += 1;
        }
        let del_end = i;
        let add_start = i;
        while i < hunk.lines.len() && hunk.lines[i].kind == LineKind::Add {
            i += 1;
        }
        let add_end = i;
        if add_start == add_end {
            continue;
        }

        let dels: Vec<Toks<'_>> = (del_start..del_end)
            .map(|k| {
                let line = &hunk.lines[k];
                tokens(&line.text, old_file, line.old_no)
            })
            .collect();
        let adds: Vec<Toks<'_>> = (add_start..add_end)
            .map(|k| {
                let line = &hunk.lines[k];
                tokens(&line.text, new_file, line.new_no)
            })
            .collect();
        let del_texts: Vec<Vec<&str>> = dels.iter().map(|t| token_texts(t)).collect();
        let add_texts: Vec<Vec<&str>> = adds.iter().map(|t| token_texts(t)).collect();

        for (d, a) in pair_lines(&del_texts, &add_texts) {
            let old_text = &hunk.lines[del_start + d].text;
            let new_text = &hunk.lines[add_start + a].text;
            let (old_spans, new_spans) = pair_spans(&dels[d], &adds[a], old_text, new_text);
            out[del_start + d] = old_spans;
            out[add_start + a] = new_spans;
        }
    }
    out
}

/// Similarity of two token sequences: 2 * LCS / (a + b), in 0.0..=1.0. Two empty sequences → 1.0.
pub fn similarity(a: &[&str], b: &[&str]) -> f32 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let lcs = lcs_len(a, b);
    (2 * lcs) as f32 / (a.len() + b.len()) as f32
}

/// Order-preserving pairing of `dels` with `adds` that maximizes total similarity,
/// using only pairs with similarity >= PAIR_THRESHOLD. Returns (del_index, add_index) pairs, ascending.
pub fn pair_lines(dels: &[Vec<&str>], adds: &[Vec<&str>]) -> Vec<(usize, usize)> {
    let n = dels.len();
    let m = adds.len();
    if n == 0 || m == 0 {
        return Vec::new();
    }
    if n > MAX_DP_LINES || m > MAX_DP_LINES {
        return (0..n.min(m))
            .filter(|&k| similarity(&dels[k], &adds[k]) >= PAIR_THRESHOLD)
            .map(|k| (k, k))
            .collect();
    }

    let sim: Vec<Vec<f32>> = dels
        .iter()
        .map(|d| adds.iter().map(|a| similarity(d, a)).collect())
        .collect();
    let mut best = vec![vec![0f32; m + 1]; n + 1];
    let mut choice = vec![vec![Move::Up; m + 1]; n + 1];
    for i in 1..=n {
        for j in 1..=m {
            let up = best[i - 1][j];
            let left = best[i][j - 1];
            let s = sim[i - 1][j - 1];
            // Ties prefer the diagonal (pairing), then skipping a deletion.
            if s >= PAIR_THRESHOLD && best[i - 1][j - 1] + s >= up && best[i - 1][j - 1] + s >= left
            {
                best[i][j] = best[i - 1][j - 1] + s;
                choice[i][j] = Move::Diag;
            } else if up >= left {
                best[i][j] = up;
                choice[i][j] = Move::Up;
            } else {
                best[i][j] = left;
                choice[i][j] = Move::Left;
            }
        }
    }

    let mut pairs = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        match choice[i][j] {
            Move::Diag => {
                pairs.push((i - 1, j - 1));
                i -= 1;
                j -= 1;
            }
            Move::Left => j -= 1,
            Move::Up => i -= 1,
        }
    }
    pairs.reverse();
    pairs
}

/// One step of the pairing DP backtrack.
#[derive(Debug, Clone, Copy)]
enum Move {
    Up,
    Left,
    Diag,
}

/// Tokens of one line: syntax tokens when the file was parsed and its line
/// matches, otherwise the plain tokenizer. Strings and comments are split into
/// words so that only the changed part of their text is highlighted.
fn tokens<'a>(line_text: &'a str, file: Option<&ParsedFile>, line_no: Option<u32>) -> Toks<'a> {
    let (Some(file), Some(line_no)) = (file, line_no) else {
        return tokenize(line_text);
    };
    let Some(index) = usize::try_from(line_no).ok().and_then(|n| n.checked_sub(1)) else {
        return tokenize(line_text);
    };
    if line_text.is_empty() || index >= file.line_count() || file.line(index) != line_text {
        return tokenize(line_text);
    }

    let highlights = &file.highlights()[index];
    let mut out = Vec::new();
    for range in file.line_tokens(index) {
        let start = range.start.min(line_text.len());
        let end = range.end.min(line_text.len());
        if start >= end {
            continue;
        }
        let text = &line_text[start..end];
        if text.trim().is_empty() {
            continue;
        }
        let in_string_or_comment = highlights.iter().any(|h| {
            matches!(h.role, SyntaxRole::String | SyntaxRole::Comment)
                && h.start < end
                && start < h.end
        });
        if in_string_or_comment {
            for (tok, tok_start, tok_end) in tokenize(text) {
                out.push((tok, start + tok_start, start + tok_end));
            }
        } else {
            out.push((text, start, end));
        }
    }
    out
}

fn token_texts<'a>(toks: &[(&'a str, usize, usize)]) -> Vec<&'a str> {
    toks.iter().map(|tok| tok.0).collect()
}

/// Changed spans of one paired Del/Add line pair: LCS over the two token lists,
/// unmatched tokens become changed runs.
fn pair_spans(
    old_toks: &[(&str, usize, usize)],
    new_toks: &[(&str, usize, usize)],
    old_text: &str,
    new_text: &str,
) -> (Vec<Span>, Vec<Span>) {
    let old = token_texts(old_toks);
    let new = token_texts(new_toks);
    let table = lcs_table(&old, &new);
    let (mut oi, mut ni) = (old.len(), new.len());
    let mut old_changed = vec![true; old.len()];
    let mut new_changed = vec![true; new.len()];
    while oi > 0 && ni > 0 {
        if old[oi - 1] == new[ni - 1] {
            old_changed[oi - 1] = false;
            new_changed[ni - 1] = false;
            oi -= 1;
            ni -= 1;
        } else if table[oi - 1][ni] >= table[oi][ni - 1] {
            oi -= 1;
        } else {
            ni -= 1;
        }
    }

    // Nothing meaningful in common (every word token changed): the row tint is
    // enough, so highlight nothing rather than most of both lines.
    if words_all_changed(old_toks, &old_changed) && words_all_changed(new_toks, &new_changed) {
        return (Vec::new(), Vec::new());
    }
    (
        runs_to_spans(old_toks, &old_changed, old_text),
        runs_to_spans(new_toks, &new_changed, new_text),
    )
}

/// True when every word token is changed. A word token is any token holding an
/// alphanumeric char or `_`, so identifier/number changes are what counts;
/// punctuation-only agreement does not keep a pair out of the "all changed"
/// guard.
fn words_all_changed(toks: &[(&str, usize, usize)], changed: &[bool]) -> bool {
    toks.iter()
        .zip(changed)
        .filter(|(tok, _)| is_word(tok.0))
        .all(|(_, &c)| c)
}

fn is_word(text: &str) -> bool {
    text.chars().any(|c| c.is_alphanumeric() || c == '_')
}

/// One span per run of changed tokens; whitespace between changed tokens is
/// absorbed, but a span never starts or ends on whitespace.
fn runs_to_spans(toks: &[(&str, usize, usize)], changed: &[bool], text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if !changed[i] {
            i += 1;
            continue;
        }
        let mut start = toks[i].1;
        let mut end = toks[i].2;
        i += 1;
        while i < toks.len() && changed[i] {
            end = toks[i].2;
            i += 1;
        }
        while start < end && starts_with_whitespace(&text[start..end]) {
            start += first_char_len(&text[start..end]);
        }
        while end > start && ends_with_whitespace(&text[start..end]) {
            end -= last_char_len(&text[start..end]);
        }
        if start < end {
            spans.push(Span { start, end });
        }
    }
    spans
}

fn starts_with_whitespace(s: &str) -> bool {
    s.chars().next().is_some_and(char::is_whitespace)
}

fn ends_with_whitespace(s: &str) -> bool {
    s.chars().next_back().is_some_and(char::is_whitespace)
}

fn first_char_len(s: &str) -> usize {
    s.chars().next().map_or(0, char::len_utf8)
}

fn last_char_len(s: &str) -> usize {
    s.chars().next_back().map_or(0, char::len_utf8)
}

/// LCS table over token texts.
fn lcs_table(a: &[&str], b: &[&str]) -> Vec<Vec<usize>> {
    let mut t = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            t[i][j] = if a[i - 1] == b[j - 1] {
                t[i - 1][j - 1] + 1
            } else {
                t[i - 1][j].max(t[i][j - 1])
            };
        }
    }
    t
}

/// Length of the LCS of two token texts, with `O(b)` memory.
fn lcs_len(a: &[&str], b: &[&str]) -> usize {
    let mut prev = vec![0usize; b.len() + 1];
    let mut cur = vec![0usize; b.len() + 1];
    for x in a {
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = if x == y {
                prev[j] + 1
            } else {
                prev[j + 1].max(cur[j])
            };
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;
    use crate::parse_unified_diff;

    /// One hunk with `dels` deleted lines followed by `adds` added lines, all
    /// starting at line 1 on both sides.
    fn hunk(dels: &[&str], adds: &[&str]) -> Hunk {
        let mut diff = String::from("--- a/f\n+++ b/f\n");
        diff.push_str(&format!("@@ -1,{} +1,{} @@\n", dels.len(), adds.len()));
        for d in dels {
            diff.push_str(&format!("-{d}\n"));
        }
        for a in adds {
            diff.push_str(&format!("+{a}\n"));
        }
        parse_unified_diff(&diff).pop().expect("one hunk")
    }

    fn span_texts<'a>(line: &'a str, spans: &[Span]) -> Vec<&'a str> {
        spans.iter().map(|s| &line[s.start..s.end]).collect()
    }

    #[test]
    fn lazy_to_lazylock_highlights_only_the_name() {
        let old = "static PATH_SHORTEN_CACHE: Lazy<RwLock<PathCache>> =";
        let new = "static PATH_SHORTEN_CACHE: LazyLock<RwLock<PathCache>> =";
        let h = hunk(&[old], &[new]);
        let old_file = ParsedFile::parse(Lang::Rust, &format!("{old}\n")).expect("parse old");
        let new_file = ParsedFile::parse(Lang::Rust, &format!("{new}\n")).expect("parse new");

        let spans = intra_line_spans(&h, Some(&old_file), Some(&new_file));
        assert_eq!(spans.len(), 2);
        assert_eq!(span_texts(old, &spans[0]), ["Lazy"]);
        assert_eq!(span_texts(new, &spans[1]), ["LazyLock"]);
    }

    #[test]
    fn syntax_tokens_keep_operators_whole() {
        let old = "let x = a >= b;";
        let new = "let x = a > b;";
        let h = hunk(&[old], &[new]);
        let old_file = ParsedFile::parse(Lang::Rust, &format!("{old}\n")).expect("parse old");
        let new_file = ParsedFile::parse(Lang::Rust, &format!("{new}\n")).expect("parse new");

        // The plain tokenizer would split `>=` into `>` and `=` and highlight
        // only the `=`; the tree-sitter leaf is the whole operator.
        let spans = intra_line_spans(&h, Some(&old_file), Some(&new_file));
        assert_eq!(span_texts(old, &spans[0]), [">="]);
        assert_eq!(span_texts(new, &spans[1]), [">"]);
    }

    #[test]
    fn method_call_refactor_highlights_the_moved_argument() {
        let old = "    let end = ceil_char_boundary(trimmed, max_len);";
        let new = "    let end = trimmed.ceil_char_boundary(max_len);";
        let h = hunk(&[old], &[new]);

        let spans = intra_line_spans(&h, None, None);
        assert!(!spans[0].is_empty(), "old spans: {:?}", spans[0]);
        assert!(!spans[1].is_empty(), "new spans: {:?}", spans[1]);
        for (text, line_spans) in [(old, &spans[0]), (new, &spans[1])] {
            for span in line_spans {
                let covered = &text[span.start..span.end];
                for unchanged in ["let", "end", "=", "max_len"] {
                    assert!(
                        !covered.contains(unchanged),
                        "{covered:?} must not cover {unchanged:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn pairs_lines_by_similarity() {
        let dels = ["let a = compute(x);", "drop(cache);"];
        let adds = ["log::info!(\"start\");", "let a = compute(y);"];
        let h = hunk(&dels, &adds);

        let spans = intra_line_spans(&h, None, None);
        assert_eq!(spans.len(), 4);
        // Del 0 pairs with add 1 by similarity, not by position.
        assert_eq!(span_texts(dels[0], &spans[0]), ["x"]);
        assert_eq!(span_texts(adds[1], &spans[3]), ["y"]);
        // Del 1 and add 0 stay unpaired.
        assert!(spans[1].is_empty(), "{:?}", spans[1]);
        assert!(spans[2].is_empty(), "{:?}", spans[2]);
    }

    #[test]
    fn too_different_lines_get_no_spans() {
        let h = hunk(&["foo();"], &["completely_other_thing(1, 2, 3);"]);
        let spans = intra_line_spans(&h, None, None);
        assert_eq!(spans.len(), 2);
        assert!(spans[0].is_empty(), "{:?}", spans[0]);
        assert!(spans[1].is_empty(), "{:?}", spans[1]);
    }

    #[test]
    fn string_content_is_split_into_words() {
        let old = "const msg = \"Agent is indexing $HOME, this can lead to high CPU\";";
        let new = "const msg = `Agent is indexing $HOME (${n} files), this can lead to high CPU`;";
        let h = hunk(&[old], &[new]);
        let old_file = ParsedFile::parse(Lang::TypeScript, &format!("{old}\n")).expect("parse old");
        let new_file = ParsedFile::parse(Lang::TypeScript, &format!("{new}\n")).expect("parse new");

        let spans = intra_line_spans(&h, Some(&old_file), Some(&new_file));
        for (text, line_spans) in [(old, &spans[0]), (new, &spans[1])] {
            for span in line_spans {
                let covered = &text[span.start..span.end];
                for unchanged in ["Agent", "indexing", "CPU"] {
                    assert!(
                        !covered.contains(unchanged),
                        "{covered:?} must not cover {unchanged:?}"
                    );
                }
            }
        }
        // The changed middle of the string is highlighted.
        assert!(
            spans[1]
                .iter()
                .any(|s| new[s.start..s.end].contains("files")),
            "{:?}",
            span_texts(new, &spans[1])
        );
    }

    #[test]
    fn similarity_edges() {
        assert_eq!(similarity(&[], &[]), 1.0);
        assert_eq!(similarity(&["a"], &[]), 0.0);
        assert_eq!(similarity(&["a", "b"], &["a", "b"]), 1.0);
        // 2 * 1 / (2 + 1)
        assert!((similarity(&["a", "b"], &["a"]) - 2.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn huge_blocks_pair_by_position() {
        let dels: Vec<Vec<&str>> = (0..61).map(|_| vec!["same"]).collect();
        let mut adds: Vec<Vec<&str>> = (0..61).map(|_| vec!["same"]).collect();
        adds[3] = vec!["other", "words", "here"];
        let pairs = pair_lines(&dels, &adds);
        assert_eq!(pairs.len(), 60);
        assert!(pairs.contains(&(0, 0)));
        assert!(pairs.contains(&(60, 60)));
        assert!(!pairs.iter().any(|&(d, _)| d == 3));
    }

    #[test]
    fn output_len_matches_context_only_hunk() {
        let diff = "--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n a\n b\n";
        let h = &parse_unified_diff(diff)[0];
        let spans = intra_line_spans(h, None, None);
        assert_eq!(spans.len(), h.lines.len());
        assert!(spans.iter().all(Vec::is_empty));

        // Also for a hunk that has a change block.
        let h = self::hunk(&["old();"], &["new();"]);
        assert_eq!(intra_line_spans(&h, None, None).len(), h.lines.len());
    }

    #[test]
    fn large_block_is_fast() {
        let mut diff = String::from("--- a/big.txt\n+++ b/big.txt\n@@ -1,60 +1,60 @@\n");
        for i in 0..60 {
            diff.push_str(&format!("-{i} a b c d e f g h i\n"));
        }
        for i in 0..60 {
            diff.push_str(&format!("+{i} a b c d e f g h j\n"));
        }
        let h = &parse_unified_diff(&diff)[0];
        assert_eq!(h.lines.len(), 120);

        let started = std::time::Instant::now();
        let spans = intra_line_spans(h, None, None);
        let elapsed = started.elapsed();
        assert_eq!(spans.len(), 120);
        assert!(
            elapsed < std::time::Duration::from_millis(100),
            "intra_line_spans took {elapsed:?}"
        );
    }
}
