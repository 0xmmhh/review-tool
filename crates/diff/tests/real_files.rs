//! Parses this repository's own Rust sources: no panics, one highlight row per line,
//! token and highlight ranges inside line bounds.

use diff::{Lang, ParsedFile};
use std::time::Instant;

fn rust_sources() -> Vec<std::path::PathBuf> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut out = Vec::new();
    for krate in std::fs::read_dir(root).unwrap() {
        let src = krate.unwrap().path().join("src");
        if let Ok(entries) = std::fs::read_dir(&src) {
            for e in entries {
                let p = e.unwrap().path();
                if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
    }
    out
}

#[test]
fn parses_repository_sources() {
    let files = rust_sources();
    assert!(files.len() > 10, "found {} files", files.len());
    let start = Instant::now();
    let mut lines = 0;
    for path in &files {
        let src = std::fs::read_to_string(path).unwrap();
        let lang = Lang::from_path(path.to_str().unwrap()).unwrap();
        let file = ParsedFile::parse(lang, &src).expect("parse");
        assert_eq!(
            file.highlights().len(),
            file.line_count(),
            "{}",
            path.display()
        );
        for i in 0..file.line_count() {
            let len = file.line(i).len();
            for r in file.line_tokens(i) {
                assert!(
                    r.start < r.end && r.end <= len,
                    "{}:{} {:?}",
                    path.display(),
                    i + 1,
                    r
                );
            }
            for s in &file.highlights()[i] {
                assert!(
                    s.start < s.end && s.end <= len,
                    "{}:{}",
                    path.display(),
                    i + 1
                );
            }
        }
        lines += file.line_count();
    }
    let ms = start.elapsed().as_millis();
    println!("{} files, {lines} lines, {ms} ms", files.len());
    assert!(lines > 3000);
}

/// Regression: tokens for every line of a file must not re-walk the whole tree per line.
#[test]
fn line_tokens_scale_linearly() {
    let src: String = (0..4000)
        .map(|i| format!("fn f{i}(a: u32) -> u32 {{ a + {i} }}\n"))
        .collect();
    let file = ParsedFile::parse(Lang::Rust, &src).unwrap();
    let start = Instant::now();
    for i in 0..file.line_count() {
        assert!(!file.line_tokens(i).is_empty());
    }
    let ms = start.elapsed().as_millis();
    // Quadratic walking took seconds here; pruned walking takes a few ms even in debug.
    assert!(ms < 1500, "line_tokens over 4000 lines took {ms} ms");
}

#[test]
fn scopes_on_repository_sources_are_consistent() {
    use diff::enclosing_scope;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut checked = 0;
    for crate_name in ["diff", "git", "shell", "store", "agent", "ui"] {
        let dir = root.join(crate_name).join("src");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            let file = ParsedFile::parse(Lang::Rust, &source).unwrap();
            for line in 1..=file.line_count() as u32 {
                if let Some(scope) = enclosing_scope(&file, line) {
                    assert!(
                        scope.start_line <= line && line <= scope.end_line,
                        "{}:{line}: {scope:?}",
                        path.display()
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 1000, "only {checked} lines had a scope");
}
