//! Real-git test for the PR diff and file-at-commit paths. No network: it
//! builds a throwaway repository in a temp dir and drives [`SystemRunner`].

use std::path::Path;

use git::{LocalGit, Runner, SystemRunner};

fn git(args: &[&str], cwd: &Path) -> String {
    SystemRunner
        .run("git", args, Some(cwd), None)
        .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"))
}

/// Commits always pass identity and disable signing so the test does not
/// depend on the user's global git config.
fn commit(message: &str, cwd: &Path) {
    git(
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            message,
        ],
        cwd,
    );
}

#[test]
fn pr_diff_and_file_at_against_a_real_repository() {
    let tmp = tempfile::TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&["init"], &repo);

    std::fs::write(repo.join("a.txt"), "one\ntwo\n").unwrap();
    git(&["add", "-A"], &repo);
    commit("base", &repo);
    let base = git(&["rev-parse", "HEAD"], &repo);

    std::fs::write(repo.join("a.txt"), "one\nTWO\n").unwrap();
    std::fs::write(repo.join("b.txt"), "new\n").unwrap();
    git(&["add", "-A"], &repo);
    commit("head", &repo);
    let head = git(&["rev-parse", "HEAD"], &repo);

    let local = LocalGit::new(SystemRunner);
    let patch = local.pr_diff(&repo, &base, &head).unwrap();
    assert!(patch.contains("-two"), "{patch}");
    assert!(patch.contains("+TWO"), "{patch}");

    let b_at_head = local.file_at(&repo, &head, "b.txt").unwrap();
    assert_eq!(
        b_at_head,
        Some(vec!["new".to_string()]),
        "b.txt exists at head"
    );
    assert_eq!(
        local.file_at(&repo, &base, "b.txt").unwrap(),
        None,
        "b.txt does not exist at base"
    );
    assert_eq!(
        local.file_at(&repo, &base, "a.txt").unwrap(),
        Some(vec!["one".to_string(), "two".to_string()])
    );
    assert_eq!(
        local.file_at(&repo, &head, "a.txt").unwrap(),
        Some(vec!["one".to_string(), "TWO".to_string()])
    );
}
