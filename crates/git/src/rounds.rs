//! A second round of review (T-117): your latest review of a PR, as
//! GitHub has it (made here or on github.com), and the lines that changed
//! since the commit it was made on.

use crate::{GitError, GithubRest, LocalGit, PrRef, Runner};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

/// Your latest submitted review of a PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MyReview {
    /// APPROVED, CHANGES_REQUESTED or COMMENTED.
    pub state: String,
    /// The PR head it was made on.
    pub commit: String,
    /// ISO 8601.
    pub submitted_at: String,
}

/// New-side line ranges per path that changed between two commits.
pub type Changed = HashMap<String, Vec<Range<u32>>>;

/// The latest review by `login` in GitHub's `pulls/N/reviews` response
/// (oldest first); pending and dismissed ones don't count.
pub fn latest_review(json: &str, login: &str) -> Result<Option<MyReview>, GitError> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| GitError::Parse(e.to_string()))?;
    let reviews = v.as_array().map_or(&[][..], Vec::as_slice);
    let s = |r: &serde_json::Value, k: &str| r.get(k).and_then(|x| x.as_str()).map(str::to_string);
    Ok(reviews
        .iter()
        .filter(|r| r.pointer("/user/login").and_then(|x| x.as_str()) == Some(login))
        .filter_map(|r| {
            let state = s(r, "state")?;
            if state == "PENDING" || state == "DISMISSED" {
                return None;
            }
            Some(MyReview {
                state,
                commit: s(r, "commit_id")?,
                submitted_at: s(r, "submitted_at")?,
            })
        })
        .max_by(|a, b| a.submitted_at.cmp(&b.submitted_at)))
}

/// New-side ranges from `git diff -U0` output; a pure deletion marks the
/// line after it.
pub fn parse_changed(patch: &str) -> Changed {
    let mut out: Changed = HashMap::new();
    let mut path: Option<String> = None;
    for line in patch.lines() {
        if let Some(p) = line.strip_prefix("+++ ") {
            path = p.strip_prefix("b/").map(str::to_string);
        } else if let (Some(rest), Some(p)) = (line.strip_prefix("@@ "), path.as_ref()) {
            // @@ -a,b +c,d @@
            let Some(new) = rest.split_whitespace().find(|w| w.starts_with('+')) else {
                continue;
            };
            let mut it = new[1..].split(',');
            let start: u32 = it.next().and_then(|n| n.parse().ok()).unwrap_or(1);
            let count: u32 = it.next().and_then(|n| n.parse().ok()).unwrap_or(1);
            let range = if count == 0 {
                start.max(1)..start.max(1) + 1
            } else {
                start..start + count
            };
            out.entry(p.clone()).or_default().push(range);
        }
    }
    out
}

impl<R: Runner> GithubRest<R> {
    /// Your latest review of `pr`, if you made one.
    pub fn my_review(&self, pr: &PrRef) -> Result<Option<MyReview>, GitError> {
        let login = self.viewer_login()?;
        let endpoint = format!(
            "repos/{}/{}/pulls/{}/reviews?per_page=100",
            pr.owner, pr.repo, pr.number
        );
        let json = self
            .runner
            .run("gh", &["api", endpoint.as_str()], None, None)?;
        latest_review(&json, &login)
    }
}

impl<R: Runner> LocalGit<R> {
    /// Lines changed from `from` to `to` in `repo_dir`, and how many commits
    /// lie between them. Fetches `from` if the clone lacks it.
    pub fn changed_since(
        &self,
        repo_dir: &Path,
        from: &str,
        to: &str,
    ) -> Result<(Changed, usize), GitError> {
        let have = format!("{from}^{{commit}}");
        if self
            .git(&["cat-file", "-e", have.as_str()], Some(repo_dir))
            .is_err()
        {
            self.git(&["fetch", "origin", from], Some(repo_dir))?;
        }
        let range = format!("{from}..{to}");
        let count = self
            .git(&["rev-list", "--count", range.as_str()], Some(repo_dir))?
            .trim()
            .parse()
            .unwrap_or(0);
        let patch = self.git(
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--unified=0",
                from,
                to,
                "--",
            ],
            Some(repo_dir),
        )?;
        Ok((parse_changed(&patch), count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_real_review_of_the_viewer_wins() {
        let json = r#"[
          {"user":{"login":"me"},"state":"CHANGES_REQUESTED","commit_id":"a1","submitted_at":"2026-11-27T10:00:00Z"},
          {"user":{"login":"other"},"state":"APPROVED","commit_id":"b2","submitted_at":"2026-11-27T12:00:00Z"},
          {"user":{"login":"me"},"state":"COMMENTED","commit_id":"c3","submitted_at":"2026-11-27T11:00:00Z"},
          {"user":{"login":"me"},"state":"DISMISSED","commit_id":"d4","submitted_at":"2026-11-27T13:00:00Z"}
        ]"#;
        let r = latest_review(json, "me").unwrap().unwrap();
        assert_eq!((r.state.as_str(), r.commit.as_str()), ("COMMENTED", "c3"));
        assert_eq!(latest_review(json, "nobody").unwrap(), None);
    }

    #[test]
    fn changed_ranges_come_from_the_new_side() {
        let patch = "diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n@@ -3,2 +3,4 @@ fn x\n+a\n@@ -10 +12,0 @@\n-gone\n";
        let c = parse_changed(patch);
        assert_eq!(c["src/a.ts"], vec![3..7, 12..13]);
    }
}
