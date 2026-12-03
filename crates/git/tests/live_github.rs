//! Live smoke test against the real GitHub API through the user's `gh` login.
//! Ignored by default (needs network + auth). Run with:
//! `cargo test -p git --test live_github -- --ignored --nocapture`

use diff::{FileStatus, parse_unified_diff};
use git::{FileCache, GithubRest, LocalGit, SystemRunner};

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

/// Full open-PR path against the real GitHub API: queue -> detail -> clone,
/// fetch, worktree -> diff -> every touched file loadable at head.
#[test]
#[ignore = "needs network and a gh login"]
fn open_first_pr_checks_out_and_loads_every_file() {
    let gh = GithubRest::new(SystemRunner);
    let queue = gh.queue().expect("queue");
    println!("queue={}", queue.len());
    let Some(first) = queue.first() else {
        println!("queue is empty, nothing to open");
        return;
    };
    let detail = gh.pr_detail(&first.pr).expect("pr_detail");
    println!(
        "pr={} head={} base={}",
        detail.pr.key(),
        &detail.head_sha[..8],
        &detail.base_sha[..8]
    );

    let tmp = tempfile::TempDir::new().unwrap();
    let local = LocalGit::new(SystemRunner);
    let worktree = local.ensure_pr(tmp.path(), &detail).expect("ensure_pr");
    println!("worktree={}", worktree.display());
    assert!(worktree.join(".git").exists(), "worktree has a .git file");

    let repo = local.repo_dir(tmp.path(), &detail.pr);
    let patch = local
        .pr_diff(&repo, &detail.base_sha, &detail.head_sha)
        .expect("pr_diff");
    assert!(
        !patch.trim().is_empty(),
        "empty diff for {}",
        detail.pr.key()
    );

    let hunks = parse_unified_diff(&patch);
    println!("patch_bytes={} hunks={}", patch.len(), hunks.len());
    let mut cache = FileCache::new();
    for hunk in &hunks {
        let loaded = cache
            .get_or_load(&local, &repo, &detail.head_sha, &hunk.path)
            .unwrap_or_else(|e| panic!("file_at head {}: {e}", hunk.path));
        assert!(
            loaded.is_some() || hunk.status == FileStatus::Deleted,
            "missing at head: {} ({:?})",
            hunk.path,
            hunk.status
        );
    }
    println!(
        "loaded {} files at head from {} hunks",
        cache.len(),
        hunks.len()
    );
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

#[test]
#[ignore = "talks to GitHub through the gh CLI"]
fn queue_is_cached_then_refreshed() {
    use git::{JsonCache, QUEUE_KEY, QueueItem, Update, load_then_refresh};
    let dir = tempfile::TempDir::new().unwrap();
    let cache = JsonCache::new(dir.path());
    let gh = GithubRest::new(SystemRunner);

    let mut first = Vec::new();
    let fresh = load_then_refresh(&cache, QUEUE_KEY, || gh.queue(), |u| first.push(u));
    let fresh = fresh.expect("queue fetched");
    assert!(matches!(first.as_slice(), [Update::Fresh(_)]), "{first:?}");

    // Second start: the cached queue is available before any network call.
    let started = std::time::Instant::now();
    let cached = cache
        .load::<Vec<QueueItem>>(QUEUE_KEY)
        .expect("cache written");
    println!(
        "cached queue: {} items in {:?}",
        cached.value.len(),
        started.elapsed()
    );
    assert_eq!(cached.value, fresh);

    let mut second = Vec::new();
    load_then_refresh(&cache, QUEUE_KEY, || gh.queue(), |u| second.push(u));
    assert!(
        matches!(second.first(), Some(Update::Cached(_))),
        "{second:?}"
    );
}

#[test]
#[ignore = "needs network and a gh login"]
fn conversation_of_a_real_pr() {
    let gh = GithubRest::new(SystemRunner);
    let pr = git::PrRef::new("0xmmhh", "graftui", 72);
    let entries = gh.conversation(&pr).expect("conversation");
    println!("{} entries", entries.len());
    for e in &entries {
        println!("{} {:?} {}", e.created_at, e.kind, e.author);
    }
}

/// T-169: the write paths against the real GitHub, as the TEST account only.
/// Run with `GH_TOKEN=$(gh auth token -u 0xjjdd) cargo test -p git --test live_github
/// review_round_trip -- --ignored --nocapture`. It refuses to post as anyone else,
/// and removes what it posted (a submitted review itself cannot be deleted; it is empty).
#[test]
#[ignore = "posts to GitHub as the test account 0xjjdd"]
fn review_round_trip_as_the_test_account() {
    use git::{EntryKind, ReviewComment, Side, Verdict};
    let gh = GithubRest::new(SystemRunner);
    assert_eq!(
        gh.viewer_login().expect("viewer"),
        "0xjjdd",
        "refusing to post: not the test account (set GH_TOKEN)"
    );
    let pr = git::PrRef::new("0xjjdd", "review-playground", 1);
    let head = gh.head_sha(&pr).expect("head");
    let mark = "[app-test T-169]";
    let comment = |line: u32, what: &str| ReviewComment {
        path: "src/paginate.ts".into(),
        side: Side::New,
        line,
        body: format!("{mark} {what}"),
    };

    // "Comment now" on a changed line.
    gh.post_inline_comment(&pr, &head, &comment(4, "comment now"))
        .expect("inline comment");

    // One review with a held comment. It is the author's own PR, so the
    // approval must go out as a plain comment, and the notice says so.
    let sent = gh
        .submit_review(
            &pr,
            &head,
            true,
            Verdict::Approve,
            "",
            &[comment(6, "held")],
        )
        .expect("submit");
    assert_eq!(sent.event, "COMMENT");
    assert!(sent.notice.is_some(), "own PR: the user is told");
    assert_eq!(sent.comment_count, 1);

    // Both comments show in the conversation; reply in a thread.
    let inline = |entries: &[git::Entry]| -> Vec<(u64, String)> {
        entries
            .iter()
            .filter(|e| e.body.starts_with(mark))
            .filter_map(|e| match e.kind {
                EntryKind::Inline { id: Some(id), .. } => Some((id, e.body.clone())),
                _ => None,
            })
            .collect()
    };
    let found = inline(&gh.conversation(&pr).expect("conversation"));
    assert_eq!(found.len(), 2, "both inline comments: {found:?}");
    gh.reply_inline(&pr, found[0].0, &format!("{mark} reply"))
        .expect("reply");
    gh.add_comment(&pr, &format!("{mark} pr comment"))
        .expect("pr comment");
    let after = gh.conversation(&pr).expect("conversation");
    assert_eq!(inline(&after).len(), 3, "the reply is in the thread");
    assert!(
        after
            .iter()
            .any(|e| e.kind == EntryKind::Comment && e.body.ends_with("pr comment"))
    );

    // Clean up what this test posted.
    let api = |args: &[&str]| {
        std::process::Command::new("gh")
            .arg("api")
            .args(args)
            .output()
            .expect("gh")
    };
    for (id, _) in inline(&after) {
        api(&[
            "--method",
            "DELETE",
            &format!("repos/0xjjdd/review-playground/pulls/comments/{id}"),
        ]);
    }
    let listed = api(&[
        "repos/0xjjdd/review-playground/issues/1/comments",
        "--jq",
        &format!(".[]|select(.body|startswith(\"{mark}\"))|.id"),
    ]);
    for id in String::from_utf8_lossy(&listed.stdout).lines() {
        api(&[
            "--method",
            "DELETE",
            &format!("repos/0xjjdd/review-playground/issues/comments/{id}"),
        ]);
    }
    let left = inline(&gh.conversation(&pr).expect("conversation"));
    assert!(left.is_empty(), "cleanup left {left:?}");
}

/// T-169: the second round. PR #3 of the playground was reviewed by 0xmmhh
/// at one commit and then got another. Read-only (run it as 0xmmhh, the
/// normal login): the review is found, the head moved, and the lines changed
/// since the review are known.
#[test]
#[ignore = "needs network and the 0xmmhh login; PR #3 must have a commit after the review"]
fn second_round_after_a_new_commit() {
    let gh = GithubRest::new(SystemRunner);
    assert_eq!(gh.viewer_login().expect("viewer"), "0xmmhh");
    let pr = git::PrRef::new("0xjjdd", "review-playground", 3);
    let mine = gh
        .my_review(&pr)
        .expect("reviews")
        .expect("0xmmhh reviewed #3");
    let detail = gh.pr_detail(&pr).expect("detail");
    assert_ne!(
        mine.commit, detail.head_sha,
        "the PR got a commit after the review"
    );

    let tmp = tempfile::TempDir::new().unwrap();
    let local = LocalGit::new(SystemRunner);
    local.ensure_pr(tmp.path(), &detail).expect("ensure_pr");
    let repo = local.repo_dir(tmp.path(), &detail.pr);
    let (changed, commits) = local
        .changed_since(&repo, &mine.commit, &detail.head_sha)
        .expect("changed_since");
    println!("commits since the review: {commits}, changed: {changed:?}");
    assert!(commits >= 1);
    assert!(changed.contains_key("src/client.ts"), "{changed:?}");
}
