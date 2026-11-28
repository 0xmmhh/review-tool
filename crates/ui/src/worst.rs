//! Worst-case external data for stress-testing the UI (T-123,
//! `REVIEW_WORST=1`). Everything GitHub (or the agent) sends is replaced or
//! stretched at the boundary: nothing here is drawn differently, and nothing
//! is cached or sent anywhere.
//!
//! Every value is either a real naming pattern or a limit GitHub enforces:
//! login 39 chars, repository name 100, PR title 256, ref name 255 bytes,
//! comment body 65 536 chars.

use git::{Entry, EntryKind, PrDetail, PrRef, QueueItem, QueueSection};

/// Is the worst-case mode on?
pub fn enabled() -> bool {
    std::env::var("REVIEW_WORST").is_ok_and(|v| !v.is_empty() && v != "0")
}

/// `REVIEW_WORST=2`: the odd rows come first, so a screenshot without
/// scrolling shows them (the longest comments move to the end).
fn second_look() -> bool {
    std::env::var("REVIEW_WORST").is_ok_and(|v| v == "2")
}

/// 39 characters: the longest login GitHub accepts.
pub const LONG_LOGIN: &str = "bartholomew-fitzgerald-northwind-holdi";
/// A believable 256-character PR title (the GitHub limit).
pub const LONG_TITLE: &str = "feat(indexer)!: rewrite the incremental path-shortening cache so that evictions happen before inserts, migrate every caller of `PathCache::evict_many` to the new `truncate` API, and keep the legacy behaviour behind `--legacy-eviction` until the 4.0 release (fixes #1284, #1291, #1307, closes #998)";
const LONG_BRANCH: &str = "dependabot/cargo/crates/fff-nvim/tree-sitter-language-pack-0.27.2-with-a-very-long-suffix-for-the-lockfile-refresh";
const LONG_OWNER: &str = "northwind-industries-holdings-platform";
const LONG_REPO: &str =
    "monorepo-with-a-really-long-name-because-someone-migrated-svn-history-and-kept-the-path";

/// The queue with its first rows stretched and extra rows added, so every
/// section holds something odd. Real PRs stay real: they must still open.
pub fn queue(mut items: Vec<QueueItem>) -> Vec<QueueItem> {
    let now = "2026-11-28T09:00:00Z";
    for (i, it) in items.iter_mut().enumerate() {
        match i % 4 {
            0 => {
                it.title = LONG_TITLE.into();
                it.author = LONG_LOGIN.into();
                it.comments = 12_345;
            }
            1 => {
                it.title = "修正: パス短縮キャッシュのエビクション順序 🚀 (#1284)".into();
                it.author = "a".into();
                it.comments = 1;
            }
            2 => {
                it.title = "إصلاح ترتيب الإخلاء في ذاكرة التخزين المؤقت".into();
                it.comments = 0;
            }
            _ => {
                it.title = "x".into();
                it.is_draft = true;
            }
        }
    }
    let extra =
        |n: u64, section, owner: &str, repo: &str, title: &str, author: &str, c| QueueItem {
            pr: PrRef::new(owner, repo, n),
            title: title.into(),
            author: author.into(),
            comments: c,
            updated_at: now.into(),
            section,
            is_draft: false,
        };
    items.push(extra(
        98_765,
        QueueSection::WaitingForYou,
        LONG_OWNER,
        LONG_REPO,
        LONG_TITLE,
        LONG_LOGIN,
        99_999,
    ));
    items.push(extra(
        1,
        QueueSection::WaitingForYou,
        "a",
        "b",
        "Fix",
        "ghost",
        0,
    ));
    items.push(extra(
        7,
        QueueSection::Yours,
        "o",
        "r",
        "Reviewers: <b>bold</b> &amp; **stars** `tick` [link](x) \\n",
        "dependabot[bot]",
        1,
    ));
    items.push(extra(
        42,
        QueueSection::Involved,
        LONG_OWNER,
        "AaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAaAa",
        "Ünïcödé — ÅÄÖ ẞ Việt Nam ที่นี่ 한국어 עברית 🧑‍🧑‍🧒‍🧒👩🏽‍💻",
        "renovate[bot]",
        3,
    ));
    if second_look() {
        // Extras first within their section; the real PRs keep their order.
        let split = items.len() - 4;
        let extras = items.split_off(split);
        items.splice(0..0, extras);
    }
    items
}

/// A PR's detail with title, body, branches, author and counts stretched.
/// Hashes and the repo stay real so the checkout still works.
pub fn detail(mut d: PrDetail) -> PrDetail {
    d.title = LONG_TITLE.into();
    d.author = LONG_LOGIN.into();
    d.base_ref = "release/2026.11.x-long-term-support-with-backports".into();
    d.head_ref = LONG_BRANCH.into();
    d.comments = 12_345;
    d.additions = 1_234_567;
    d.deletions = 987_654;
    d.changed_files = 3_001;
    d.body = body();
    d
}

fn body() -> String {
    let url = "https://github.com/northwind-industries-holdings-platform/monorepo-with-a-really-long-name/pull/98765/files#diff-5f2a8c1b9e7d4c3a6b0f1e2d3c4b5a69788796a5b4c3d2e1f0a9b8c7d6e5f4a3b";
    format!(
        "# {LONG_TITLE}\n\n\
         ## Summary\n\n\
         Replaces `PathCache::evict_many_entries_by_least_recently_used_timestamp_and_size_class` with a single call. \
         See {url} for the full diff and https://example.com/{} for the benchmark.\n\n\
         | column | another column | the third, longer column header |\n|---|---|---|\n| a | b | c |\n| {url} | 1 | 2 |\n\n\
         ### Checklist\n\n\
         - [x] tests\n- [ ] docs: {}\n- [ ] a very long unbroken token {}\n\n\
         ```rust\nfn this_line_is_much_longer_than_any_window_will_ever_be(argument_one: &HashMap<String, Vec<String>>, argument_two: &mut BTreeMap<u64, Option<Box<dyn Fn(usize) -> Result<(), Box<dyn Error + Send + Sync>>>>>) -> Result<(), ()> {{ Ok(()) }}\n```\n\n\
         > quoted: {LONG_TITLE}\n\n\
         日本語の段落です。折り返しは文字の間で起こるべきで、スペースがなくても読めること。 🚀🚀🚀\n\n\
         ![an image](https://example.com/{}.png)\n\n---\n\n\
         <details><summary>raw html</summary><b>bold</b></details>\n",
        "a".repeat(120),
        "x".repeat(90),
        "Z".repeat(140),
        "i".repeat(90),
    )
}

/// A long agent summary, to try the sidebar card and `gs`.
pub fn summary() -> String {
    [
        "Adds retry with exponential backoff to Client.get for 5xx and 429 responses, ",
        "with configurable retries and an injectable fetch. The change touches the public ",
        "ClientOptions interface and the error path: a thrown error now keeps the final ",
        "status and the request path. Risk is moderate: the doubling delay is capped at ",
        "30 s, but nothing limits the total wait, so a caller with many retries can block ",
        "for minutes. Tests cover the retryable statuses, not the cap.",
    ]
    .concat()
}

/// A conversation of hostile-but-real comments, one per shape.
pub fn conversation() -> Vec<Entry> {
    let long = "This is a very long review comment that goes on and on because the reviewer wrote a whole essay about the eviction order, the lock contention, the benchmark numbers and why the old code did it differently. ".repeat(40);
    let url = format!(
        "https://github.com/{LONG_OWNER}/{LONG_REPO}/pull/98765/files#diff-{}",
        "a1b2c3d4".repeat(12)
    );
    let mk = |author: &str, body: &str, kind: EntryKind, i: u32| Entry {
        author: author.into(),
        body: body.into(),
        created_at: format!("2026-11-{:02}T10:{:02}:00Z", 20 + i / 20, i % 60),
        kind,
    };
    let inline = |path: &str, line| EntryKind::Inline {
        path: path.into(),
        line,
        id: None,
    };
    let deep = "crates/very-long-crate-name-for-testing/src/some/deeply/nested/module/with_a_really_long_file_name_that_keeps_going_and_going.rs";
    let mut all = vec![
        mk(LONG_LOGIN, &long, EntryKind::Comment, 0),
        mk("a", "ok", EntryKind::Comment, 1),
        mk("dependabot[bot]", &url, EntryKind::Comment, 2),
        mk(
            LONG_LOGIN,
            "",
            EntryKind::Review {
                state: "CHANGES_REQUESTED".into(),
            },
            3,
        ),
        mk(
            "renovate[bot]",
            "LGTM 👍 — 日本語のコメント، وتعليق بالعربية",
            EntryKind::Review {
                state: "APPROVED".into(),
            },
            4,
        ),
        mk(LONG_LOGIN, &long, inline(deep, Some(4_821)), 5),
        mk("a", "reply", inline(deep, Some(4_821)), 6),
        mk("ghost", "outdated, no line", inline("src/gone.rs", None), 7),
        mk(
            "b",
            &format!("```\n{}\n```\n\n`{}`", "x".repeat(300), "y".repeat(120)),
            EntryKind::Comment,
            8,
        ),
        mk(
            "c",
            "<script>alert(1)</script> &lt;b&gt; **not closed",
            EntryKind::Comment,
            9,
        ),
        mk(
            "d",
            "- a\n  - b\n    - c\n      - d\n        - e\n          - f\n            - g\n",
            EntryKind::Comment,
            10,
        ),
    ];
    if second_look() {
        // Giant comments go last, so a screenshot shows the other shapes.
        let (big, rest): (Vec<_>, Vec<_>) = all.drain(..).partition(|e| e.body.len() > 3000);
        all = rest.into_iter().chain(big).collect();
    }
    all
}
