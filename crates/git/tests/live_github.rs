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
