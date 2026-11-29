//! GitHub review queue and PR detail through the `gh` CLI.
//!
//! Both reads go through [`Runner`], so tests use [`FakeRunner`] with recorded
//! JSON fixtures and never touch the network.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{GitError, GithubRest, PrRef, Runner};

/// Which queue prompt a PR matched. Priority: `WaitingForYou` > `Reviewed` > `Yours` > `Involved`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QueueSection {
    Yours,
    WaitingForYou,
    /// Open PRs you already reviewed (and are no longer asked to review).
    Reviewed,
    Involved,
}

impl QueueSection {
    /// The GitHub search string for this section.
    fn search_query(self) -> &'static str {
        match self {
            QueueSection::Yours => "is:pr is:open author:@me archived:false",
            QueueSection::WaitingForYou => "is:pr is:open review-requested:@me archived:false",
            QueueSection::Reviewed => {
                "is:pr is:open reviewed-by:@me -author:@me -review-requested:@me archived:false"
            }
            QueueSection::Involved => {
                "is:pr is:open involves:@me -author:@me -review-requested:@me -reviewed-by:@me archived:false"
            }
        }
    }
}

/// One PR row of the Review Queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    pub pr: PrRef,
    pub title: String,
    pub author: String,
    pub comments: u32,
    pub updated_at: String,
    pub section: QueueSection,
    pub is_draft: bool,
}

/// Everything the Description screen needs about one PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrDetail {
    pub pr: PrRef,
    pub title: String,
    pub body: String,
    pub author: String,
    pub state: String,
    pub is_draft: bool,
    pub base_sha: String,
    pub head_sha: String,
    pub base_ref: String,
    pub head_ref: String,
    pub viewer_is_author: bool,
    pub comments: u32,
    pub url: String,
    /// When the PR was opened (RFC 3339); empty in caches from before.
    #[serde(default)]
    pub created_at: String,
    /// Diff size as GitHub counts it.
    #[serde(default)]
    pub additions: u32,
    #[serde(default)]
    pub deletions: u32,
    #[serde(default)]
    pub changed_files: u32,
}

const SEARCH_QUERY: &str = r#"query($searchQuery: String!) {
  search(query: $searchQuery, type: ISSUE, first: 50) {
    nodes { ... on PullRequest {
      number title isDraft updatedAt url
      author { login }
      repository { name owner { login } }
      comments { totalCount }
    } }
  }
}"#;

const DETAIL_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      number title body state isDraft url createdAt
      additions deletions changedFiles
      baseRefName headRefName baseRefOid headRefOid
      author { login }
      comments { totalCount }
      reviewThreads { totalCount }
    }
  }
}"#;

fn search_args(section: QueueSection) -> Vec<String> {
    vec![
        "api".to_string(),
        "graphql".to_string(),
        "-f".to_string(),
        format!("query={SEARCH_QUERY}"),
        "-f".to_string(),
        format!("searchQuery={}", section.search_query()),
    ]
}

fn detail_args(pr: &PrRef) -> Vec<String> {
    vec![
        "api".to_string(),
        "graphql".to_string(),
        "-f".to_string(),
        format!("query={DETAIL_QUERY}"),
        "-f".to_string(),
        format!("owner={}", pr.owner),
        "-f".to_string(),
        format!("name={}", pr.repo),
        "-F".to_string(),
        format!("number={}", pr.number),
    ]
}

impl<R: Runner> GithubRest<R> {
    /// Login of the authenticated user (`gh api user --jq .login`).
    pub fn viewer_login(&self) -> Result<String, GitError> {
        let out = self
            .runner
            .run("gh", &["api", "user", "--jq", ".login"], None, None)?;
        let login = out.trim().to_string();
        if login.is_empty() {
            return Err(GitError::Parse("empty viewer login".to_string()));
        }
        Ok(login)
    }

    /// The three Review Queue searches, merged.
    pub fn queue(&self) -> Result<Vec<QueueItem>, GitError> {
        let mut sections = Vec::with_capacity(4);
        for section in [
            QueueSection::WaitingForYou,
            QueueSection::Reviewed,
            QueueSection::Yours,
            QueueSection::Involved,
        ] {
            let json = self.gh(&search_args(section))?;
            sections.push(parse_search(&json, section)?);
        }
        Ok(merge_sections(sections))
    }

    /// Description-screen payload for one PR.
    pub fn pr_detail(&self, pr: &PrRef) -> Result<PrDetail, GitError> {
        let viewer = self.viewer_login()?;
        let json = self.gh(&detail_args(pr))?;
        parse_detail(&json, &viewer, Some(pr))
    }

    fn gh(&self, args: &[String]) -> Result<String, GitError> {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.runner.run("gh", &refs, None, None)
    }
}

/// Parse one `search` GraphQL response (`data.search.nodes`).
pub fn parse_search(json: &str, section: QueueSection) -> Result<Vec<QueueItem>, GitError> {
    let value = parse_json(json)?;
    reject_graphql_errors(&value)?;
    let nodes = lookup(&value, &["data", "search", "nodes"])
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| GitError::Parse("missing data.search.nodes".to_string()))?;
    let mut items = Vec::with_capacity(nodes.len());
    for node in nodes {
        // Non-PR issues come back as `{}` because the inline fragment misses.
        if !node.as_object().is_some_and(|object| !object.is_empty()) {
            continue;
        }
        let number = required_u64(node, &["number"], "search node number")?;
        let owner = required_string(node, &["repository", "owner", "login"], "repository owner")?;
        let repo = required_string(node, &["repository", "name"], "repository name")?;
        items.push(QueueItem {
            pr: PrRef::new(&owner, &repo, number),
            title: required_string(node, &["title"], "search node title")?,
            author: string_at(node, &["author", "login"]).unwrap_or_else(|| "ghost".to_string()),
            comments: count_at(node, &["comments", "totalCount"], "comment count")?,
            updated_at: required_string(node, &["updatedAt"], "updatedAt")?,
            section,
            is_draft: required_bool(node, &["isDraft"], "isDraft")?,
        });
    }
    Ok(items)
}

/// Parse one `pullRequest` GraphQL response. `viewer` decides `viewer_is_author`.
pub fn parse_pr_detail(json: &str, viewer: &str) -> Result<PrDetail, GitError> {
    parse_detail(json, viewer, None)
}

fn parse_detail(json: &str, viewer: &str, pr_hint: Option<&PrRef>) -> Result<PrDetail, GitError> {
    let value = parse_json(json)?;
    reject_graphql_errors(&value)?;
    let repository = lookup(&value, &["data", "repository"]);
    let pull = match repository.and_then(|repo| repo.get("pullRequest")) {
        Some(pull) if !pull.is_null() => pull,
        _ => {
            let message = match pr_hint {
                Some(pr) => format!("pull request not found: {}", pr.key()),
                None => "pull request not found".to_string(),
            };
            return Err(GitError::Parse(message));
        }
    };
    let number = required_u64(pull, &["number"], "pull request number")?;
    let url = required_string(pull, &["url"], "pull request url")?;
    let (owner, repo) = repository_identity(repository, &url)?;
    let author = string_at(pull, &["author", "login"]).unwrap_or_else(|| "ghost".to_string());
    let comments = count_at(pull, &["comments", "totalCount"], "comment count")?;
    let review_threads = count_at(
        pull,
        &["reviewThreads", "totalCount"],
        "review thread count",
    )?;
    Ok(PrDetail {
        pr: PrRef::new(&owner, &repo, number),
        title: required_string(pull, &["title"], "pull request title")?,
        body: string_at(pull, &["body"]).unwrap_or_default(),
        author: author.clone(),
        state: required_string(pull, &["state"], "pull request state")?,
        is_draft: required_bool(pull, &["isDraft"], "isDraft")?,
        base_sha: required_string(pull, &["baseRefOid"], "baseRefOid")?,
        head_sha: required_string(pull, &["headRefOid"], "headRefOid")?,
        base_ref: required_string(pull, &["baseRefName"], "baseRefName")?,
        head_ref: required_string(pull, &["headRefName"], "headRefName")?,
        viewer_is_author: author == viewer,
        comments: comments + review_threads,
        url,
        created_at: string_at(pull, &["createdAt"]).unwrap_or_default(),
        additions: optional_u32(pull, &["additions"]),
        deletions: optional_u32(pull, &["deletions"]),
        changed_files: optional_u32(pull, &["changedFiles"]),
    })
}

/// Merge `[WaitingForYou, Yours, Involved]`, first section wins, each sorted
/// newest first.
pub fn merge_sections(sections: Vec<Vec<QueueItem>>) -> Vec<QueueItem> {
    let mut seen: HashSet<PrRef> = HashSet::new();
    let mut merged = Vec::new();
    for section in sections {
        let mut items: Vec<QueueItem> = section
            .into_iter()
            .filter(|item| seen.insert(item.pr.clone()))
            .collect();
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        merged.extend(items);
    }
    merged
}

pub(crate) fn parse_json(json: &str) -> Result<serde_json::Value, GitError> {
    serde_json::from_str(json).map_err(|e| GitError::Parse(e.to_string()))
}

pub(crate) fn reject_graphql_errors(value: &serde_json::Value) -> Result<(), GitError> {
    let first = value
        .get("errors")
        .and_then(serde_json::Value::as_array)
        .and_then(|errors| errors.first());
    match first {
        Some(error) => Err(GitError::Command {
            prog: "gh".to_string(),
            message: error
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown GraphQL error")
                .to_string(),
        }),
        None => Ok(()),
    }
}

pub(crate) fn lookup<'a>(
    mut value: &'a serde_json::Value,
    path: &[&str],
) -> Option<&'a serde_json::Value> {
    for key in path {
        value = value.get(*key)?;
    }
    Some(value)
}

pub(crate) fn string_at(value: &serde_json::Value, path: &[&str]) -> Option<String> {
    lookup(value, path)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

pub(crate) fn required_string(
    value: &serde_json::Value,
    path: &[&str],
    what: &str,
) -> Result<String, GitError> {
    string_at(value, path).ok_or_else(|| GitError::Parse(format!("missing {what}")))
}

fn optional_u32(value: &serde_json::Value, path: &[&str]) -> u32 {
    lookup(value, path)
        .and_then(serde_json::Value::as_u64)
        .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
}

fn required_u64(value: &serde_json::Value, path: &[&str], what: &str) -> Result<u64, GitError> {
    lookup(value, path)
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| GitError::Parse(format!("missing {what}")))
}

fn required_bool(value: &serde_json::Value, path: &[&str], what: &str) -> Result<bool, GitError> {
    lookup(value, path)
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| GitError::Parse(format!("missing {what}")))
}

fn count_at(value: &serde_json::Value, path: &[&str], what: &str) -> Result<u32, GitError> {
    let count = required_u64(value, path, what)?;
    u32::try_from(count).map_err(|_| GitError::Parse(format!("{what} out of range")))
}

/// `owner`/`repo` from the repository object; the detail query does not always
/// select them, so the PR url is the fallback.
fn repository_identity(
    repository: Option<&serde_json::Value>,
    url: &str,
) -> Result<(String, String), GitError> {
    let owner = repository.and_then(|repo| string_at(repo, &["owner", "login"]));
    let name = repository.and_then(|repo| string_at(repo, &["name"]));
    match (owner, name) {
        (Some(owner), Some(name)) => Ok((owner, name)),
        _ => pr_from_url(url)
            .ok_or_else(|| GitError::Parse("missing repository owner/name".to_string())),
    }
}

/// `https://github.com/<owner>/<repo>/pull/<n>` -> `(owner, repo)`.
fn pr_from_url(url: &str) -> Option<(String, String)> {
    let path = url.strip_prefix("https://github.com/")?;
    let mut parts = path.split('/');
    let owner = parts.next().filter(|part| !part.is_empty())?;
    let repo = parts.next().filter(|part| !part.is_empty())?;
    if parts.next()? != "pull" || parts.next()?.parse::<u64>().is_err() {
        return None;
    }
    Some((owner.to_string(), repo.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FakeRunner;

    const SEARCH_WAITING: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/search_waiting.json"
    ));
    const SEARCH_YOURS: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/search_yours.json"
    ));
    const SEARCH_INVOLVED: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/search_involved.json"
    ));
    const PR_DETAIL: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/pr_detail.json"
    ));

    fn with_args(runner: FakeRunner, args: &[String], stdout: &str) -> FakeRunner {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        runner.with("gh", &refs, stdout)
    }

    fn detail_pr() -> PrRef {
        PrRef::new("dmtrKovalenko", "fff", 1013)
    }

    #[test]
    fn search_queries_match_the_card() {
        assert_eq!(
            QueueSection::WaitingForYou.search_query(),
            "is:pr is:open review-requested:@me archived:false"
        );
        assert_eq!(
            QueueSection::Yours.search_query(),
            "is:pr is:open author:@me archived:false"
        );
        assert_eq!(
            QueueSection::Involved.search_query(),
            "is:pr is:open involves:@me -author:@me -review-requested:@me -reviewed-by:@me archived:false"
        );
        assert_eq!(
            QueueSection::Reviewed.search_query(),
            "is:pr is:open reviewed-by:@me -author:@me -review-requested:@me archived:false"
        );
    }

    #[test]
    fn parse_search_reads_fields_and_skips_empty_nodes() {
        let waiting = parse_search(SEARCH_WAITING, QueueSection::WaitingForYou).unwrap();
        assert_eq!(waiting.len(), 2);
        assert_eq!(waiting[0].pr, PrRef::new("octo", "hunk", 42));
        assert_eq!(waiting[0].title, "feat: parse adaptive line ranges");
        assert_eq!(waiting[0].author, "octocat");
        assert_eq!(waiting[0].comments, 2);
        assert_eq!(waiting[0].updated_at, "2026-11-19T08:00:00Z");
        assert!(waiting[0].is_draft);
        assert_eq!(waiting[0].section, QueueSection::WaitingForYou);

        let fff = &waiting[1];
        assert_eq!(fff.pr, detail_pr());
        assert_eq!(
            fff.title,
            "chore: update Rust tooling, adopt stable APIs and fix Clippy"
        );
        assert_eq!(fff.author, "ghost");
        assert_eq!(fff.comments, 4);
        assert_eq!(fff.updated_at, "2026-11-20T10:15:00Z");
        assert!(!fff.is_draft);

        let yours = parse_search(SEARCH_YOURS, QueueSection::Yours).unwrap();
        assert_eq!(yours.len(), 2);
        assert!(yours.iter().all(|item| item.section == QueueSection::Yours));
        assert_eq!(yours[0].pr, PrRef::new("dmtrKovalenko", "fff", 900));
        assert_eq!(yours[1].pr, PrRef::new("octo", "hunk", 77));

        let involved = parse_search(SEARCH_INVOLVED, QueueSection::Involved).unwrap();
        assert_eq!(involved.len(), 2);
        assert_eq!(involved[0].pr, detail_pr());
        assert_eq!(involved[1].pr, PrRef::new("octo", "hunk", 55));
    }

    #[test]
    fn merge_sections_dedups_in_priority_order_and_sorts_newest_first() {
        let sections = vec![
            parse_search(SEARCH_WAITING, QueueSection::WaitingForYou).unwrap(),
            parse_search(SEARCH_YOURS, QueueSection::Yours).unwrap(),
            parse_search(SEARCH_INVOLVED, QueueSection::Involved).unwrap(),
        ];
        let merged = merge_sections(sections);

        let keys: Vec<String> = merged.iter().map(|item| item.pr.key()).collect();
        assert_eq!(
            keys,
            vec![
                "dmtrKovalenko/fff#1013",
                "octo/hunk#42",
                "dmtrKovalenko/fff#900",
                "octo/hunk#77",
                "octo/hunk#55",
            ]
        );

        let duplicates: Vec<&QueueItem> = merged
            .iter()
            .filter(|item| item.pr == detail_pr())
            .collect();
        assert_eq!(duplicates.len(), 1);
        assert_eq!(duplicates[0].section, QueueSection::WaitingForYou);
        assert_eq!(duplicates[0].updated_at, "2026-11-20T10:15:00Z");

        // Newest first inside each section (the waiting fixture is out of order).
        assert!(merged[0].updated_at > merged[1].updated_at);
        assert_eq!(merged[0].section, QueueSection::WaitingForYou);
        assert_eq!(merged[2].section, QueueSection::Yours);
        assert_eq!(merged[4].section, QueueSection::Involved);
    }

    #[test]
    fn queue_runs_the_four_searches_and_merges_them() {
        let runner = FakeRunner::new();
        let runner = with_args(
            runner,
            &search_args(QueueSection::WaitingForYou),
            SEARCH_WAITING,
        );
        let runner = with_args(
            runner,
            &search_args(QueueSection::Reviewed),
            r#"{"data":{"search":{"nodes":[]}}}"#,
        );
        let runner = with_args(runner, &search_args(QueueSection::Yours), SEARCH_YOURS);
        let runner = with_args(
            runner,
            &search_args(QueueSection::Involved),
            SEARCH_INVOLVED,
        );
        let gh = GithubRest::new(runner);

        let items = gh.queue().unwrap();
        let keys: Vec<String> = items.iter().map(|item| item.pr.key()).collect();
        assert_eq!(
            keys,
            vec![
                "dmtrKovalenko/fff#1013",
                "octo/hunk#42",
                "dmtrKovalenko/fff#900",
                "octo/hunk#77",
                "octo/hunk#55",
            ]
        );

        let calls = gh.runner.calls.borrow();
        assert_eq!(calls.len(), 4);
        let searches: Vec<&str> = calls
            .iter()
            .filter_map(|(_, args)| {
                args.iter()
                    .find(|arg| arg.starts_with("searchQuery="))
                    .map(String::as_str)
            })
            .collect();
        assert_eq!(
            searches,
            vec![
                "searchQuery=is:pr is:open review-requested:@me archived:false",
                "searchQuery=is:pr is:open reviewed-by:@me -author:@me -review-requested:@me archived:false",
                "searchQuery=is:pr is:open author:@me archived:false",
                "searchQuery=is:pr is:open involves:@me -author:@me -review-requested:@me -reviewed-by:@me archived:false",
            ]
        );
    }

    #[test]
    fn pr_detail_marks_the_viewer_as_author_and_sums_comments() {
        let pr = detail_pr();
        let runner =
            FakeRunner::new().with("gh", &["api", "user", "--jq", ".login"], "dmtrKovalenko");
        let runner = with_args(runner, &detail_args(&pr), PR_DETAIL);
        let gh = GithubRest::new(runner);

        let detail = gh.pr_detail(&pr).unwrap();
        assert_eq!(detail.pr, pr);
        assert_eq!(
            detail.title,
            "chore: update Rust tooling, adopt stable APIs and fix Clippy"
        );
        assert!(detail.body.contains("Clippy backlog"));
        assert_eq!(detail.author, "dmtrKovalenko");
        assert_eq!(detail.state, "OPEN");
        assert!(!detail.is_draft);
        assert_eq!(detail.base_sha, "9f1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f708192");
        assert_eq!(detail.head_sha, "0a1b2c3d4e5f60718293a4b5c6d7e8f901234567");
        assert_eq!(detail.base_ref, "main");
        assert_eq!(detail.head_ref, "chore/rust-tooling");
        assert!(detail.viewer_is_author);
        assert_eq!(detail.comments, 7);
        assert_eq!(detail.url, "https://github.com/dmtrKovalenko/fff/pull/1013");

        let calls = gh.runner.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert!(calls[0].1.iter().any(|arg| arg == "--jq"));
        assert!(calls[1].1.iter().any(|arg| arg == "-F"));
        assert!(calls[1].1.iter().any(|arg| arg == "number=1013"));
    }

    #[test]
    fn null_body_and_author_are_defaulted() {
        let json = r#"{
            "data": { "repository": {
                "name": "hunk", "owner": { "login": "octo" },
                "pullRequest": {
                    "number": 7, "title": "t", "body": null, "state": "CLOSED",
                    "isDraft": false, "url": "https://github.com/octo/hunk/pull/7",
                    "baseRefName": "main", "headRefName": "x",
                    "baseRefOid": "aaa", "headRefOid": "bbb",
                    "author": null,
                    "comments": { "totalCount": 1 },
                    "reviewThreads": { "totalCount": 2 }
                }
            } }
        }"#;
        let detail = parse_pr_detail(json, "me").unwrap();
        assert_eq!(detail.body, "");
        assert_eq!(detail.author, "ghost");
        assert!(!detail.viewer_is_author);
        assert_eq!(detail.comments, 3);
        // Fields missing from the response (and from old caches) default.
        assert_eq!((detail.created_at.as_str(), detail.additions), ("", 0));
    }

    #[test]
    fn detail_reads_opened_date_and_diff_size() {
        let json = r#"{
            "data": { "repository": {
                "name": "hunk", "owner": { "login": "octo" },
                "pullRequest": {
                    "number": 7, "title": "t", "body": "", "state": "OPEN",
                    "isDraft": false, "url": "https://github.com/octo/hunk/pull/7",
                    "createdAt": "2026-11-20T09:00:00Z",
                    "additions": 120, "deletions": 4, "changedFiles": 3,
                    "baseRefName": "main", "headRefName": "x",
                    "baseRefOid": "aaa", "headRefOid": "bbb",
                    "author": { "login": "me" },
                    "comments": { "totalCount": 0 },
                    "reviewThreads": { "totalCount": 0 }
                }
            } }
        }"#;
        let d = parse_pr_detail(json, "me").unwrap();
        assert_eq!(d.created_at, "2026-11-20T09:00:00Z");
        assert_eq!((d.additions, d.deletions, d.changed_files), (120, 4, 3));
    }

    #[test]
    fn graphql_errors_surface_the_first_message() {
        let error_payload = r#"{"errors":[{"message":"Bad credentials"}]}"#;
        let err = parse_search(error_payload, QueueSection::Yours).unwrap_err();
        assert!(err.to_string().contains("Bad credentials"));

        let pr = PrRef::new("octo", "hunk", 7);
        let runner = FakeRunner::new()
            .with("gh", &["api", "user", "--jq", ".login"], "me")
            .with("gh", &["api", "graphql"], error_payload);
        let err = GithubRest::new(runner).pr_detail(&pr).unwrap_err();
        assert!(err.to_string().contains("Bad credentials"));
    }

    #[test]
    fn missing_pull_request_reports_the_pr_key() {
        let pr = PrRef::new("octo", "hunk", 7);
        let runner = FakeRunner::new().with("gh", &["api", "user", "--jq", ".login"], "me");
        let runner = with_args(runner, &detail_args(&pr), r#"{"data":{"repository":null}}"#);
        let err = GithubRest::new(runner).pr_detail(&pr).unwrap_err();
        assert!(
            err.to_string()
                .contains("pull request not found: octo/hunk#7")
        );
    }

    #[test]
    fn pr_from_url_extracts_owner_and_repo() {
        assert_eq!(
            pr_from_url("https://github.com/dmtrKovalenko/fff/pull/1013"),
            Some(("dmtrKovalenko".to_string(), "fff".to_string()))
        );
        assert_eq!(
            pr_from_url("https://github.com/octo/hunk/pull/7"),
            Some(("octo".to_string(), "hunk".to_string()))
        );
        assert_eq!(pr_from_url("https://example.com/octo/hunk/pull/7"), None);
        assert_eq!(pr_from_url("https://github.com/octo/hunk/issues/7"), None);
    }
}
