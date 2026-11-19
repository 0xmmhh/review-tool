//! Live smoke test against the real GitHub API through the user's `gh` login.
//! Ignored by default (needs network + auth). Run with:
//! `cargo test -p git --test live_github -- --ignored --nocapture`

use git::{GithubRest, SystemRunner};

#[test]
#[ignore = "needs network and a gh login"]
fn queue_and_detail_against_real_github() {
    let gh = GithubRest::new(SystemRunner);
    let viewer = gh.viewer_login().expect("gh api user");
    assert!(!viewer.is_empty());

    let queue = gh.queue().expect("queue");
    println!("viewer={viewer} queue={}", queue.len());
    for item in queue.iter().take(5) {
        println!("{:?} {} {}", item.section, item.pr.key(), item.title);
    }

    if let Some(first) = queue.first() {
        let detail = gh.pr_detail(&first.pr).expect("pr_detail");
        assert_eq!(detail.pr, first.pr);
        assert_eq!(detail.head_sha.len(), 40);
        assert_eq!(detail.base_sha.len(), 40);
        println!(
            "detail ok: {} head={}",
            detail.pr.key(),
            &detail.head_sha[..8]
        );
    }
}

/// Regression: SystemRunner must capture stdout/stderr instead of inheriting them.
#[test]
fn system_runner_captures_output() {
    use git::Runner;
    let out = SystemRunner
        .run("sh", &["-c", "printf hello"], None, None)
        .expect("run sh");
    assert_eq!(out, "hello");
    let err = SystemRunner
        .run("sh", &["-c", "printf boom >&2; exit 3"], None, None)
        .expect_err("non-zero exit");
    assert!(err.to_string().contains("boom"), "{err}");
}
