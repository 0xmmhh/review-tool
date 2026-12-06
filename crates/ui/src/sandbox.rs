//! Disposable practice repo: `ui --sandbox` opens it, `ui --sandbox --reset` rebuilds it.
//!
//! `main` holds a small Rust crate; branch `feature` changes it in ways that exercise
//! the UI (far-apart hunks for gap expansion, an import-only "Plumbing" hunk, an added
//! file, a deleted file, a word-level edit). Everything lives in one directory and is
//! only ever deleted if it carries the marker file, so `--reset` can't eat a real repo.

use std::path::{Path, PathBuf};

const MARKER: &str = ".review-sandbox";

/// `$REVIEW_SANDBOX_DIR`, else `~/.review-sandbox`.
pub fn default_dir() -> PathBuf {
    if let Ok(d) = std::env::var("REVIEW_SANDBOX_DIR") {
        return PathBuf::from(d);
    }
    shell::platform::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".review-sandbox")
}

/// Make sure the sandbox exists (rebuilding it when `reset`), returning its path.
pub fn ensure(dir: &Path, reset: bool) -> Result<PathBuf, String> {
    let exists = dir.join(MARKER).exists();
    if dir.exists() && !exists && dir.read_dir().is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!(
            "{} exists and is not a review sandbox; refusing to touch it",
            dir.display()
        ));
    }
    if reset && exists {
        // Its progress lives in the app database, keyed by this folder.
        crate::session::forget_local(dir);
        std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    }
    if !dir.join(MARKER).exists() {
        build(dir)?;
    }
    Ok(dir.to_path_buf())
}

fn git(dir: &Path, args: &[&str]) -> Result<(), String> {
    let out = shell::platform::command("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Sandbox",
            "-c",
            "user.email=sandbox@localhost",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

fn write(dir: &Path, rel: &str, body: &str) -> Result<(), String> {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(p, body).map_err(|e| e.to_string())
}

/// ~60 lines of filler helpers so edits at the top and bottom are far apart.
fn filler(prefix: &str, n: usize) -> String {
    (0..n)
        .map(|i| format!("\nfn {prefix}_{i}(x: u32) -> u32 {{\n    x + {i}\n}}\n"))
        .collect()
}

fn build(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    git(dir, &["init", "-q", "-b", "main"])?;

    write(
        dir,
        "src/cache.rs",
        &format!(
            "use std::collections::HashMap;
use std::sync::Once;

pub struct PathCache {{
    cache: Lazy<HashMap<String, String>>,
}}

impl PathCache {{
    pub fn new() -> Self {{
        let cache = Lazy::new(HashMap::new);
        Self {{ cache }}
    }}

    pub fn evict(&mut self, limit: usize) {{
        while self.cache.len() > limit {{
            self.cache.pop();
        }}
    }}
}}
{}
pub fn truncate_line(line: &str, max_len: usize) -> &str {{
    let trimmed = line.trim_end();
    let end = ceil_char_boundary(trimmed, max_len);
    &trimmed[..end]
}}
",
            filler("helper", 12)
        ),
    )?;
    write(
        dir,
        "src/output.rs",
        "pub fn clip(s: &str, n: usize) -> &str {\n    &s[..floor_boundary(s, n)]\n}\n",
    )?;
    write(
        dir,
        "src/prelude.rs",
        "use std::fmt;\nuse std::io;\n\npub fn name() -> &'static str {\n    \"sandbox\"\n}\n",
    )?;
    write(
        dir,
        "src/legacy.rs",
        "// Superseded by cache.rs\npub fn old() -> u32 {\n    0\n}\n",
    )?;
    write(
        dir,
        "README.md",
        "# sandbox\n\nPractice repo for the review tool.\n",
    )?;
    write(dir, MARKER, "delete me with `ui --sandbox --reset`\n")?;
    git(dir, &["add", "."])?;
    git(dir, &["commit", "-qm", "initial"])?;

    git(dir, &["checkout", "-qb", "feature"])?;
    // cache.rs: word-level edits near the top, a second edit ~50 lines lower.
    let cache = std::fs::read_to_string(dir.join("src/cache.rs"))
        .map_err(|e| e.to_string())?
        .replace("Lazy<HashMap", "LazyLock<HashMap")
        .replace("Lazy::new(HashMap::new)", "LazyLock::new(HashMap::new)")
        .replace(
            "        while self.cache.len() > limit {\n            self.cache.pop();\n        }\n",
            "        self.cache.truncate(limit);\n",
        )
        .replace(
            "ceil_char_boundary(trimmed, max_len)",
            "trimmed.ceil_char_boundary(max_len)",
        );
    write(dir, "src/cache.rs", &cache)?;
    write(
        dir,
        "src/output.rs",
        "pub fn clip(s: &str, n: usize) -> &str {\n    let n = s.floor_char_boundary(n);\n    &s[..n]\n}\n",
    )?;
    write(
        dir,
        "src/prelude.rs",
        "use std::fmt;\nuse std::io;\nuse std::path::Path;\n\npub fn name() -> &'static str {\n    \"sandbox\"\n}\n",
    )?;
    write(
        dir,
        "src/metrics.rs",
        "pub struct Counter(u64);\n\nimpl Counter {\n    pub fn bump(&mut self) {\n        self.0 += 1;\n    }\n}\n",
    )?;
    std::fs::remove_file(dir.join("src/legacy.rs")).map_err(|e| e.to_string())?;
    git(dir, &["add", "-A"])?;
    git(
        dir,
        &["commit", "-qm", "modernise cache, add metrics, drop legacy"],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;

    #[test]
    fn builds_a_reviewable_feature_branch() {
        let t = tempfile::tempdir().unwrap();
        let dir = ensure(&t.path().join("sb"), false).unwrap();
        let s = Session::load(&dir, None).unwrap();
        assert_eq!(s.branch, "feature");
        assert_eq!(s.target, "main → working tree");
        let paths: Vec<_> = s.hunks.iter().map(|h| h.path.as_str()).collect();
        for p in [
            "src/cache.rs",
            "src/output.rs",
            "src/prelude.rs",
            "src/metrics.rs",
            "src/legacy.rs",
        ] {
            assert!(paths.contains(&p), "missing {p} in {paths:?}");
        }
        // cache.rs has hunks far enough apart to be separate.
        assert!(paths.iter().filter(|p| **p == "src/cache.rs").count() >= 2);
        // The import-only edit is classified as Plumbing.
        let i = s
            .hunks
            .iter()
            .position(|h| h.path == "src/prelude.rs")
            .unwrap();
        assert_eq!(s.category(i), Some("Low risk"));
    }

    #[test]
    fn reset_wipes_progress_and_rebuilds() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("sb");
        ensure(&d, false).unwrap();
        let s = Session::load(&d, None).unwrap();
        s.set_approved(&s.hunks[0].id.clone(), true);
        assert!(!Session::load(&d, None).unwrap().approvals().is_empty());
        ensure(&d, false).unwrap(); // no reset: progress kept
        assert!(!Session::load(&d, None).unwrap().approvals().is_empty());
        drop(s); // Windows cannot delete a folder whose database is still open
        ensure(&d, true).unwrap(); // reset: clean slate
        assert!(Session::load(&d, None).unwrap().approvals().is_empty());
    }

    #[test]
    fn refuses_to_touch_a_foreign_directory() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("precious.txt"), "x").unwrap();
        assert!(ensure(t.path(), true).is_err());
        assert!(t.path().join("precious.txt").exists());
    }
}
