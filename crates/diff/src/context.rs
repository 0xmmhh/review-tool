//! Function context for real files (C.3a): extend a hunk up to the enclosing
//! function's signature when it is near, otherwise show a scope row.
//! Supersedes calling [`crate::function_context`] with hand-made numbers.

use crate::expand::{HunkContext, function_context};
use crate::hunk::{Hunk, LineKind};
use crate::lang::ParsedFile;
use crate::scope::{ScopeKind, enclosing_scope};

/// Function context for `hunk`, from the parsed head (`new_file`) or, when
/// that is unavailable, the parsed base (`old_file`, shifted to new-side
/// numbers by the hunk's offset). `None` when the change is at top level, in
/// a module-level scope, or the signature is already inside the hunk.
pub fn hunk_context(
    hunk: &Hunk,
    new_file: Option<&ParsedFile>,
    old_file: Option<&ParsedFile>,
) -> Option<HunkContext> {
    let (start, signature, len) =
        new_side_scope(hunk, new_file).or_else(|| old_side_scope(hunk, old_file))?;
    if start >= hunk.new.start {
        // The signature is already one of the hunk's own lines.
        return None;
    }
    Some(function_context(start, signature, len, hunk.new.start))
}

/// `(start line on the new side, signature, length)` from the head file.
fn new_side_scope(hunk: &Hunk, file: Option<&ParsedFile>) -> Option<(u32, String, u32)> {
    let file = file?;
    let first = hunk
        .lines
        .iter()
        .position(|l| l.kind != LineKind::Context)?;
    // A deletion has no new-side number: anchor it at the next new-side line.
    let anchor = hunk.lines[first..]
        .iter()
        .find_map(|l| l.new_no)
        .unwrap_or(hunk.new.end.max(1));
    let scope = useful(enclosing_scope(file, anchor)?)?;
    Some((scope.start_line, scope.signature.clone(), scope.len()))
}

/// Same, from the base file, mapped to new-side numbers.
fn old_side_scope(hunk: &Hunk, file: Option<&ParsedFile>) -> Option<(u32, String, u32)> {
    let file = file?;
    let first = hunk
        .lines
        .iter()
        .position(|l| l.kind != LineKind::Context)?;
    let anchor = hunk.lines[first..]
        .iter()
        .find_map(|l| l.old_no)
        .unwrap_or(hunk.old.end.max(1));
    let scope = useful(enclosing_scope(file, anchor)?)?;
    let shift = i64::from(hunk.new.start) - i64::from(hunk.old.start);
    let start = (i64::from(scope.start_line) + shift).max(1) as u32;
    Some((start, scope.signature.clone(), scope.len()))
}

/// Modules span whole files; they say nothing about where the change is.
fn useful(scope: crate::scope::Scope) -> Option<crate::scope::Scope> {
    (scope.kind != ScopeKind::Module).then_some(scope)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expand::NEAR_CONTEXT_LINES;
    use crate::lang::Lang;
    use crate::parse_unified_diff;

    /// The product's example: `fffExtension` starts on line 1 of the sample;
    /// a body line `n` is `  step{n}();`.
    fn ts_source(len: u32) -> String {
        let mut s = String::from("export default function fffExtension(pi: ExtensionAPI) {\n");
        for n in 2..len {
            s.push_str(&format!("  step{n}();\n"));
        }
        s.push_str("}\n");
        s
    }

    /// A one-line change at new line `at` with 3 lines of context.
    fn hunk_at(path: &str, src: &str, at: u32) -> Hunk {
        let lines: Vec<&str> = src.lines().collect();
        let start = at - 3;
        let mut d = format!(
            "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -{start},7 +{start},7 @@\n"
        );
        for n in start..start + 7 {
            let text = lines[n as usize - 1];
            if n == at {
                d.push_str(&format!("-{text} // old\n+{text}\n"));
            } else {
                d.push_str(&format!(" {text}\n"));
            }
        }
        parse_unified_diff(&d).remove(0)
    }

    #[test]
    fn near_signature_extends_the_hunk() {
        // Change 8 lines below the signature (the video's 323 → 331).
        let src = ts_source(60);
        let file = ParsedFile::parse(Lang::TypeScript, &src).unwrap();
        let hunk = hunk_at("index.ts", &src, 9);
        assert_eq!(
            hunk_context(&hunk, Some(&file), None),
            Some(HunkContext::Inline { new_start: 1 })
        );
    }

    #[test]
    fn far_signature_gives_a_scope_row_with_the_function_length() {
        let src = ts_source(528);
        let file = ParsedFile::parse(Lang::TypeScript, &src).unwrap();
        let hunk = hunk_at("index.ts", &src, 400);
        match hunk_context(&hunk, Some(&file), None) {
            Some(HunkContext::Scope(row)) => {
                assert_eq!(row.func_start, 1);
                assert_eq!(row.func_len, 528);
                assert_eq!(
                    row.signature,
                    "export default function fffExtension(pi: ExtensionAPI) {"
                );
            }
            other => panic!("expected a scope row, got {other:?}"),
        }
    }

    #[test]
    fn the_boundary_is_near_context_lines() {
        let src = ts_source(200);
        let file = ParsedFile::parse(Lang::TypeScript, &src).unwrap();
        // Hunk starts NEAR_CONTEXT_LINES below the signature: still inline.
        let near = hunk_at("index.ts", &src, 1 + NEAR_CONTEXT_LINES + 3);
        assert!(matches!(
            hunk_context(&near, Some(&file), None),
            Some(HunkContext::Inline { .. })
        ));
        let far = hunk_at("index.ts", &src, 1 + NEAR_CONTEXT_LINES + 4);
        assert!(matches!(
            hunk_context(&far, Some(&file), None),
            Some(HunkContext::Scope(_))
        ));
    }

    #[test]
    fn no_context_when_the_signature_is_inside_the_hunk_or_at_top_level() {
        let src = ts_source(60);
        let file = ParsedFile::parse(Lang::TypeScript, &src).unwrap();
        // Hunk starts on line 1: the signature is already visible.
        assert_eq!(
            hunk_context(&hunk_at("index.ts", &src, 4), Some(&file), None),
            None
        );

        let top = "const a = 1;\nconst b = 2;\nconst c = 3;\nconst d = 4;\nconst e = 5;\nconst f = 6;\nconst g = 7;\nconst h = 8;\n";
        let file = ParsedFile::parse(Lang::TypeScript, top).unwrap();
        assert_eq!(
            hunk_context(&hunk_at("a.ts", top, 5), Some(&file), None),
            None
        );
        // No parsed file at all.
        assert_eq!(hunk_context(&hunk_at("a.ts", top, 5), None, None), None);
    }

    #[test]
    fn rust_method_in_an_impl() {
        let mut src = String::from("struct S;\nimpl S {\n    fn run(&self) {\n");
        for n in 0..10 {
            src.push_str(&format!("        call{n}();\n"));
        }
        src.push_str("    }\n}\n");
        let file = ParsedFile::parse(Lang::Rust, &src).unwrap();
        let hunk = hunk_at("s.rs", &src, 10);
        assert_eq!(
            hunk_context(&hunk, Some(&file), None),
            Some(HunkContext::Inline { new_start: 3 })
        );
    }

    #[test]
    fn falls_back_to_the_base_file() {
        let src = ts_source(528);
        let old = ParsedFile::parse(Lang::TypeScript, &src).unwrap();
        let hunk = hunk_at("index.ts", &src, 400);
        assert!(matches!(
            hunk_context(&hunk, None, Some(&old)),
            Some(HunkContext::Scope(row)) if row.func_start == 1 && row.func_len == 528
        ));
    }
}
