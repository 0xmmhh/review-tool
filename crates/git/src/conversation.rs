//! The PR's Conversation tab (T-023): issue comments, reviews and their
//! inline comments as one timeline, plus posting a reply comment.
//!
//! Reads and the reply go through [`Runner`] (`gh`), so tests never touch
//! the network.

use serde::{Deserialize, Serialize};

use crate::github::{lookup, parse_json, reject_graphql_errors, required_string, string_at};
use crate::{GitError, GithubRest, PrRef, Runner};

/// What one timeline entry is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    /// A comment on the PR itself.
    Comment,
    /// A submitted review: `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`, `DISMISSED`.
    Review { state: String },
    /// An inline comment of a review, on `path` at `line` (None when outdated).
    /// `id` is GitHub's id for replying in its thread (T-117).
    Inline {
        path: String,
        line: Option<u32>,
        #[serde(default)]
        id: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub author: String,
    pub body: String,
    /// ISO 8601, as GitHub sends it (sorts chronologically as text).
    pub created_at: String,
    pub kind: EntryKind,
}

const CONVERSATION_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      comments(first: 100) { nodes { author { login } body createdAt } }
      reviews(first: 100) { nodes {
        author { login } body state submittedAt
        comments(first: 100) { nodes { author { login } body createdAt path line databaseId } }
      } }
    }
  }
}"#;

/// Cache key of a PR's conversation.
pub fn conversation_key(pr: &PrRef) -> String {
    format!("conv-{}-{}-{}", pr.owner, pr.repo, pr.number)
}

impl<R: Runner> GithubRest<R> {
    /// The PR's conversation, oldest first.
    pub fn conversation(&self, pr: &PrRef) -> Result<Vec<Entry>, GitError> {
        let query = format!("query={CONVERSATION_QUERY}");
        let owner = format!("owner={}", pr.owner);
        let name = format!("name={}", pr.repo);
        let number = format!("number={}", pr.number);
        let json = self.runner.run(
            "gh",
            &[
                "api", "graphql", "-f", &query, "-f", &owner, "-f", &name, "-F", &number,
            ],
            None,
            None,
        )?;
        parse_conversation(&json)
    }

    /// Reply to inline comment `id` in its thread. Outward-facing: callers
    /// must have the user's go-ahead.
    pub fn reply_inline(&self, pr: &PrRef, id: u64, body: &str) -> Result<(), GitError> {
        if body.trim().is_empty() {
            return Err(GitError::Parse("empty reply".to_string()));
        }
        let endpoint = format!(
            "repos/{}/{}/pulls/{}/comments/{id}/replies",
            pr.owner, pr.repo, pr.number
        );
        let body = format!("body={body}");
        self.runner.run(
            "gh",
            &["api", endpoint.as_str(), "-f", body.as_str()],
            None,
            None,
        )?;
        Ok(())
    }

    /// Post `body` as a comment on the PR. Outward-facing: callers must have
    /// the user's go-ahead.
    pub fn add_comment(&self, pr: &PrRef, body: &str) -> Result<(), GitError> {
        if body.trim().is_empty() {
            return Err(GitError::Parse("empty comment".to_string()));
        }
        let number = pr.number.to_string();
        let repo = format!("{}/{}", pr.owner, pr.repo);
        self.runner.run(
            "gh",
            &[
                "pr",
                "comment",
                &number,
                "--repo",
                &repo,
                "--body-file",
                "-",
            ],
            None,
            Some(body.as_bytes()),
        )?;
        Ok(())
    }
}

fn nodes<'a>(value: &'a serde_json::Value, path: &[&str]) -> &'a [serde_json::Value] {
    lookup(value, path)
        .and_then(serde_json::Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn author(node: &serde_json::Value) -> String {
    string_at(node, &["author", "login"]).unwrap_or_else(|| "ghost".to_string())
}

/// Parse the conversation query's response into a timeline, oldest first.
/// Reviews with no text are kept only for their state (approve / request
/// changes); a bare "commented" review just carries its inline comments.
pub fn parse_conversation(json: &str) -> Result<Vec<Entry>, GitError> {
    let value = parse_json(json)?;
    reject_graphql_errors(&value)?;
    let pull = lookup(&value, &["data", "repository", "pullRequest"])
        .filter(|p| !p.is_null())
        .ok_or_else(|| GitError::Parse("pull request not found".to_string()))?;
    let mut out = Vec::new();
    for c in nodes(pull, &["comments", "nodes"]) {
        out.push(Entry {
            author: author(c),
            body: string_at(c, &["body"]).unwrap_or_default(),
            created_at: required_string(c, &["createdAt"], "comment createdAt")?,
            kind: EntryKind::Comment,
        });
    }
    for r in nodes(pull, &["reviews", "nodes"]) {
        let state = string_at(r, &["state"]).unwrap_or_default();
        let body = string_at(r, &["body"]).unwrap_or_default();
        // Pending reviews have no submittedAt and are not visible to others.
        let Some(at) = string_at(r, &["submittedAt"]) else {
            continue;
        };
        if !body.trim().is_empty() || state != "COMMENTED" {
            out.push(Entry {
                author: author(r),
                body,
                created_at: at,
                kind: EntryKind::Review { state },
            });
        }
        for c in nodes(r, &["comments", "nodes"]) {
            out.push(Entry {
                author: author(c),
                body: string_at(c, &["body"]).unwrap_or_default(),
                created_at: required_string(c, &["createdAt"], "inline createdAt")?,
                kind: EntryKind::Inline {
                    path: string_at(c, &["path"]).unwrap_or_default(),
                    line: lookup(c, &["line"])
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok()),
                    id: lookup(c, &["databaseId"]).and_then(serde_json::Value::as_u64),
                },
            });
        }
    }
    // Stable: a review stays before its own inline comments on equal times.
    out.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FakeRunner;

    const JSON: &str = r#"{"data":{"repository":{"pullRequest":{
      "comments":{"nodes":[
        {"author":{"login":"ann"},"body":"Looks neat","createdAt":"2026-11-02T10:00:00Z"},
        {"author":null,"body":"bot note","createdAt":"2026-11-01T09:00:00Z"}
      ]},
      "reviews":{"nodes":[
        {"author":{"login":"bob"},"body":"","state":"COMMENTED","submittedAt":"2026-11-03T08:00:00Z",
         "comments":{"nodes":[
           {"author":{"login":"bob"},"body":"nit","createdAt":"2026-11-03T08:00:00Z","path":"src/a.rs","line":12,"databaseId":77},
           {"author":{"login":"bob"},"body":"old","createdAt":"2026-11-03T08:00:01Z","path":"src/b.rs","line":null}
         ]}},
        {"author":{"login":"cat"},"body":"","state":"APPROVED","submittedAt":"2026-11-04T08:00:00Z",
         "comments":{"nodes":[]}},
        {"author":{"login":"me"},"body":"draft","state":"PENDING","submittedAt":null,
         "comments":{"nodes":[]}}
      ]}
    }}}}"#;

    #[test]
    fn timeline_merges_comments_reviews_and_inline_comments_by_time() {
        let t = parse_conversation(JSON).unwrap();
        let summary: Vec<(String, EntryKind)> = t
            .iter()
            .map(|e| (e.author.clone(), e.kind.clone()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("ghost".into(), EntryKind::Comment),
                ("ann".into(), EntryKind::Comment),
                (
                    "bob".into(),
                    EntryKind::Inline {
                        path: "src/a.rs".into(),
                        line: Some(12),
                        id: Some(77)
                    }
                ),
                (
                    "bob".into(),
                    EntryKind::Inline {
                        path: "src/b.rs".into(),
                        line: None,
                        id: None
                    }
                ),
                (
                    "cat".into(),
                    EntryKind::Review {
                        state: "APPROVED".into()
                    }
                ),
            ]
        );
    }

    #[test]
    fn missing_pull_request_is_an_error() {
        assert!(parse_conversation(r#"{"data":{"repository":{"pullRequest":null}}}"#).is_err());
    }

    #[test]
    fn reply_pipes_the_body_to_gh_pr_comment() {
        let runner = FakeRunner::new().with(
            "gh",
            &["pr", "comment", "7", "--repo", "o/r", "--body-file", "-"],
            "",
        );
        let gh = GithubRest::new(runner);
        gh.add_comment(&PrRef::new("o", "r", 7), "thanks!").unwrap();
        let calls = gh.runner.calls.borrow();
        assert_eq!(calls[0].0, "gh");
        assert!(gh.add_comment(&PrRef::new("o", "r", 7), "  ").is_err());
    }
}
