//! tree-sitter token classification for diff lines (Rust only for now).
//!
//! A hunk mixes old and new lines, so parsing it gives error nodes around
//! unbalanced braces; leaf tokens (keywords, strings, comments, types) still
//! classify correctly, which is all the highlighter needs.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    Keyword,
    String,
    Number,
    Comment,
    Type,
}

/// Byte-ranged tokens for every line of `lines` (same indexing as input).
///
/// Each line is parsed on its own inside `fn _() { .. }`: a hunk interleaves old
/// and new lines, so parsing it whole yields garbage (`let` read as an identifier).
/// Statement- and item-level lines both parse fine in a function body.
pub fn highlight_lines(lines: &[&str]) -> Vec<Vec<(Range<usize>, Tok)>> {
    const PRE: &str = "fn _() {\n";
    let mut parser = tree_sitter::Parser::new();
    if parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .is_err()
    {
        return vec![Vec::new(); lines.len()];
    }
    lines
        .iter()
        .map(|line| {
            let src = format!("{PRE}{line}\n}}");
            let Some(tree) = parser.parse(&src, None) else {
                return Vec::new();
            };
            let mut toks = Vec::new();
            let mut cursor = tree.walk();
            let mut stack = vec![tree.root_node()];
            while let Some(n) = stack.pop() {
                if let Some(tok) = classify(&n) {
                    let (a, b) = (n.start_byte(), n.end_byte());
                    if a >= PRE.len() && b <= PRE.len() + line.len() {
                        toks.push((a - PRE.len()..b - PRE.len(), tok));
                    }
                    continue;
                }
                stack.extend(n.children(&mut cursor));
            }
            toks.sort_by_key(|(r, _)| r.start);
            toks
        })
        .collect()
}

fn classify(n: &tree_sitter::Node) -> Option<Tok> {
    match n.kind() {
        "string_literal" | "raw_string_literal" | "char_literal" => Some(Tok::String),
        "integer_literal" | "float_literal" | "boolean_literal" => Some(Tok::Number),
        "line_comment" | "block_comment" => Some(Tok::Comment),
        "type_identifier" | "primitive_type" => Some(Tok::Type),
        k if !n.is_named() && k.chars().all(|c| c.is_ascii_alphabetic()) && !k.is_empty() => {
            Some(Tok::Keyword)
        }
        _ => None,
    }
}

/// Style for one resulting segment: syntax colour plus optional word-diff background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seg {
    pub tok: Option<Tok>,
    pub changed: bool,
}

/// Merge syntax tokens and word-diff spans into non-overlapping segments covering
/// only the parts that need styling (so GPUI gets sorted, disjoint runs).
pub fn merge(
    len: usize,
    toks: &[(Range<usize>, Tok)],
    words: &[Range<usize>],
) -> Vec<(Range<usize>, Seg)> {
    let mut cuts = vec![0, len];
    for (r, _) in toks {
        cuts.extend([r.start.min(len), r.end.min(len)]);
    }
    for r in words {
        cuts.extend([r.start.min(len), r.end.min(len)]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let tok = toks
            .iter()
            .find(|(r, _)| r.start <= a && b <= r.end)
            .map(|(_, t)| *t);
        let changed = words.iter().any(|r| r.start <= a && b <= r.end);
        if tok.is_some() || changed {
            out.push((a..b, Seg { tok, changed }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_keywords_strings_types() {
        let l = highlight_lines(&["let x: usize = 5; // hi", "let s = \"a\";"]);
        let kinds: Vec<_> = l[0].iter().map(|(_, t)| *t).collect();
        assert!(kinds.contains(&Tok::Keyword));
        assert!(kinds.contains(&Tok::Type));
        assert!(kinds.contains(&Tok::Number));
        assert!(kinds.contains(&Tok::Comment));
        assert!(l[1].iter().any(|(_, t)| *t == Tok::String));
    }

    #[test]
    fn survives_unbalanced_hunk_text() {
        // Old+new lines of a hunk are not valid Rust; must not panic and still tokenise.
        let l = highlight_lines(&["    -> Self {", "        let a = 1;"]);
        assert!(l[1].iter().any(|(_, t)| *t == Tok::Keyword));
    }

    #[test]
    fn merge_is_sorted_and_disjoint() {
        let toks = vec![(0..3, Tok::Keyword), (4..9, Tok::Type)];
        let changed = 2..6;
        let words = [changed];
        let m = merge(10, &toks, &words);
        for w in m.windows(2) {
            assert!(w[0].0.end <= w[1].0.start);
        }
        assert!(
            m.iter()
                .any(|(r, s)| r == &(2..3) && s.changed && s.tok == Some(Tok::Keyword))
        );
        assert!(m.iter().all(|(r, _)| r.end <= 10));
    }
}
