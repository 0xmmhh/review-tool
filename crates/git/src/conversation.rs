//! The PR's Conversation tab (T-023): issue comments, reviews and their
//! inline comments as one timeline, plus posting a reply comment.
//!
//! Reads and the reply go through [`Runner`] (`gh`), so tests never touch
//! the network.

use serde::{Deserialize, Serialize};

use crate::github::{lookup, required_string, string_at};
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
        /// The comment this one answers (the thread's first), when it is a reply.
        #[serde(default)]
        reply_to: Option<u64>,
        /// The diff around the comment, as GitHub sends it: an `@@` header,
        /// then lines starting with ` `, `+` or `-`.
        #[serde(default)]
        diff_hunk: Option<String>,
        /// Which side `line` counts on: `LEFT` (old file) or `RIGHT` (new).
        #[serde(default)]
        side: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// GitHub's id of the comment (to delete it); None for a review.
    #[serde(default)]
    pub id: Option<u64>,
    /// Written by a bot account (GitHub's `user.type`), not a person.
    #[serde(default)]
    pub bot: bool,
    pub author: String,
    pub body: String,
    /// ISO 8601, as GitHub sends it (sorts chronologically as text).
    pub created_at: String,
    pub kind: EntryKind,
}

/// Cache key of a PR's conversation.
pub fn conversation_key(pr: &PrRef) -> String {
    format!("conv-{}-{}-{}", pr.owner, pr.repo, pr.number)
}

impl<R: Runner> GithubRest<R> {
    /// The PR's conversation, oldest first: every comment, review and inline
    /// comment (`gh api --paginate` follows all pages).
    pub fn conversation(&self, pr: &PrRef) -> Result<Vec<Entry>, GitError> {
        let get = |what: &str| {
            let endpoint = format!("repos/{}/{}/{what}?per_page=100", pr.owner, pr.repo);
            self.runner
                .run("gh", &["api", "--paginate", &endpoint], None, None)
        };
        let comments = get(&format!("issues/{}/comments", pr.number))?;
        let reviews = get(&format!("pulls/{}/reviews", pr.number))?;
        let inline = get(&format!("pulls/{}/comments", pr.number))?;
        parse_conversation(&comments, &reviews, &inline)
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

    /// Delete your comment `id`: an inline one (`pulls/comments`) or one on
    /// the PR (`issues/comments`). Outward-facing: callers must have the
    /// user's go-ahead (the app asks before it calls this).
    pub fn delete_comment(&self, pr: &PrRef, id: u64, inline: bool) -> Result<(), GitError> {
        let kind = if inline { "pulls" } else { "issues" };
        let endpoint = format!("repos/{}/{}/{kind}/comments/{id}", pr.owner, pr.repo);
        self.runner.run(
            "gh",
            &["api", "-X", "DELETE", endpoint.as_str()],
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

/// The items of a `gh api --paginate` reply: one JSON array per page,
/// written one after the other.
fn pages(json: &str) -> Result<Vec<serde_json::Value>, GitError> {
    let mut out = Vec::new();
    for page in serde_json::Deserializer::from_str(json).into_iter::<serde_json::Value>() {
        match page.map_err(|e| GitError::Parse(e.to_string()))? {
            serde_json::Value::Array(items) => out.extend(items),
            other => {
                let why = string_at(&other, &["message"])
                    .unwrap_or_else(|| "unexpected reply from GitHub".to_string());
                return Err(GitError::Parse(why));
            }
        }
    }
    Ok(out)
}

fn author(node: &serde_json::Value) -> String {
    string_at(node, &["user", "login"]).unwrap_or_else(|| "ghost".to_string())
}

fn is_bot(node: &serde_json::Value) -> bool {
    string_at(node, &["user", "type"]).as_deref() == Some("Bot")
}

fn number(node: &serde_json::Value, key: &str) -> Option<u64> {
    lookup(node, &[key]).and_then(serde_json::Value::as_u64)
}

/// Build the timeline from the replies of the three REST lists: comments on
/// the PR, reviews, and inline comments. Oldest first. Reviews with no text
/// are kept only for their state (approve / request changes); a bare
/// "commented" review just owns inline comments. Your own pending review,
/// with its comments, is not shown: nobody else sees it.
pub fn parse_conversation(
    comments: &str,
    reviews: &str,
    inline: &str,
) -> Result<Vec<Entry>, GitError> {
    let mut out = Vec::new();
    for c in pages(comments)? {
        out.push(Entry {
            id: number(&c, "id"),
            bot: is_bot(&c),
            author: author(&c),
            body: string_at(&c, &["body"]).unwrap_or_default(),
            created_at: required_string(&c, &["created_at"], "comment created_at")?,
            kind: EntryKind::Comment,
        });
    }
    let mut pending = Vec::new();
    for r in pages(reviews)? {
        let state = string_at(&r, &["state"]).unwrap_or_default();
        let Some(at) = string_at(&r, &["submitted_at"]).filter(|_| state != "PENDING") else {
            pending.extend(number(&r, "id"));
            continue;
        };
        let body = string_at(&r, &["body"]).unwrap_or_default();
        if !body.trim().is_empty() || state != "COMMENTED" {
            out.push(Entry {
                id: None,
                bot: is_bot(&r),
                author: author(&r),
                body,
                created_at: at,
                kind: EntryKind::Review { state },
            });
        }
    }
    for c in pages(inline)? {
        if number(&c, "pull_request_review_id").is_some_and(|id| pending.contains(&id)) {
            continue;
        }
        out.push(Entry {
            id: number(&c, "id"),
            bot: is_bot(&c),
            author: author(&c),
            body: string_at(&c, &["body"]).unwrap_or_default(),
            created_at: required_string(&c, &["created_at"], "inline created_at")?,
            kind: EntryKind::Inline {
                path: string_at(&c, &["path"]).unwrap_or_default(),
                line: number(&c, "line").and_then(|n| u32::try_from(n).ok()),
                id: number(&c, "id"),
                reply_to: number(&c, "in_reply_to_id"),
                diff_hunk: string_at(&c, &["diff_hunk"]).filter(|h| !h.is_empty()),
                side: string_at(&c, &["side"]),
            },
        });
    }
    // Stable: a review stays before its own inline comments on equal times.
    out.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FakeRunner;

    const COMMENTS: &str = r#"[
        {"user":{"login":"ann"},"body":"Looks neat","created_at":"2026-11-02T10:00:00Z"},
        {"id":41,"user":{"login":"ci[bot]","type":"Bot"},"body":"bot note","created_at":"2026-11-01T09:00:00Z"}
    ]"#;
    const REVIEWS: &str = r#"[
        {"id":1,"user":{"login":"bob"},"body":"","state":"COMMENTED","submitted_at":"2026-11-03T08:00:00Z"},
        {"id":2,"user":{"login":"cat"},"body":"","state":"APPROVED","submitted_at":"2026-11-04T08:00:00Z"},
        {"id":3,"user":{"login":"me"},"body":"draft","state":"PENDING"}
    ]"#;
    const INLINE: &str = r#"[
        {"id":77,"pull_request_review_id":1,"user":{"login":"bob"},"body":"nit","created_at":"2026-11-03T08:00:00Z",
         "path":"src/a.rs","line":12,"side":"RIGHT","in_reply_to_id":null,"diff_hunk":"@@ -10,3 +10,4 @@\n a\n+b"},
        {"id":78,"pull_request_review_id":1,"user":{"login":"bob"},"body":"old","created_at":"2026-11-03T08:00:01Z",
         "path":"src/b.rs","line":null,"diff_hunk":""},
        {"id":79,"pull_request_review_id":3,"user":{"login":"me"},"body":"mine","created_at":"2026-11-05T08:00:00Z",
         "path":"src/a.rs","line":3}
    ]"#;

    #[test]
    fn timeline_merges_comments_reviews_and_inline_comments_by_time() {
        let t = parse_conversation(COMMENTS, REVIEWS, INLINE).unwrap();
        let summary: Vec<(String, EntryKind)> = t
            .iter()
            .map(|e| (e.author.clone(), e.kind.clone()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("ci[bot]".into(), EntryKind::Comment),
                ("ann".into(), EntryKind::Comment),
                (
                    "bob".into(),
                    EntryKind::Inline {
                        path: "src/a.rs".into(),
                        line: Some(12),
                        id: Some(77),
                        reply_to: None,
                        diff_hunk: Some("@@ -10,3 +10,4 @@\n a\n+b".into()),
                        side: Some("RIGHT".into()),
                    }
                ),
                (
                    "bob".into(),
                    EntryKind::Inline {
                        path: "src/b.rs".into(),
                        line: None,
                        id: Some(78),
                        reply_to: None,
                        diff_hunk: None,
                        side: None,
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
    fn comments_carry_their_id_and_whether_a_bot_wrote_them() {
        let t = parse_conversation(COMMENTS, REVIEWS, INLINE).unwrap();
        let bot = t.iter().find(|e| e.author == "ci[bot]").unwrap();
        assert_eq!((bot.id, bot.bot), (Some(41), true));
        let ann = t.iter().find(|e| e.author == "ann").unwrap();
        assert_eq!((ann.id, ann.bot), (None, false));
        let nit = t.iter().find(|e| e.body == "nit").unwrap();
        assert_eq!(nit.id, Some(77));
    }

    #[test]
    fn delete_calls_the_right_endpoint() {
        let gh = GithubRest::new(FakeRunner::new().with("gh", &["api", "-X", "DELETE"], ""));
        let pr = PrRef::new("o", "r", 7);
        gh.delete_comment(&pr, 9, true).unwrap();
        gh.delete_comment(&pr, 10, false).unwrap();
        let calls = gh.runner.calls.borrow();
        assert_eq!(
            calls[0].1,
            ["api", "-X", "DELETE", "repos/o/r/pulls/comments/9"]
        );
        assert_eq!(
            calls[1].1,
            ["api", "-X", "DELETE", "repos/o/r/issues/comments/10"]
        );
    }

    #[test]
    fn a_reply_names_the_comment_it_answers() {
        let inline = r#"[{"id":5,"user":{"login":"a"},"body":"r","created_at":"2026-11-03T08:00:00Z",
            "path":"x.rs","line":1,"in_reply_to_id":4}]"#;
        let t = parse_conversation("[]", "[]", inline).unwrap();
        assert!(matches!(
            t[0].kind,
            EntryKind::Inline {
                reply_to: Some(4),
                ..
            }
        ));
    }

    #[test]
    fn every_page_of_a_paginated_reply_counts() {
        // `gh api --paginate` writes one array per page, back to back.
        let page = |n: u32| {
            format!(
                r#"[{{"user":{{"login":"u"}},"body":"c{n}","created_at":"2026-11-{n:02}T10:00:00Z"}}]"#
            )
        };
        let paged = format!("{}{}\n{}", page(1), page(2), page(3));
        let t = parse_conversation(&paged, "[]", "[]").unwrap();
        let bodies: Vec<&str> = t.iter().map(|e| e.body.as_str()).collect();
        assert_eq!(bodies, ["c1", "c2", "c3"]);
    }

    #[test]
    fn an_error_reply_is_an_error() {
        assert!(parse_conversation(r#"{"message":"Not Found"}"#, "[]", "[]").is_err());
        assert!(parse_conversation("[]", "not json", "[]").is_err());
    }

    #[test]
    fn the_conversation_reads_all_three_lists_with_all_pages() {
        let runner = FakeRunner::new()
            .with(
                "gh",
                &[
                    "api",
                    "--paginate",
                    "repos/o/r/issues/7/comments?per_page=100",
                ],
                COMMENTS,
            )
            .with(
                "gh",
                &[
                    "api",
                    "--paginate",
                    "repos/o/r/pulls/7/reviews?per_page=100",
                ],
                REVIEWS,
            )
            .with(
                "gh",
                &[
                    "api",
                    "--paginate",
                    "repos/o/r/pulls/7/comments?per_page=100",
                ],
                INLINE,
            );
        let gh = GithubRest::new(runner);
        let t = gh.conversation(&PrRef::new("o", "r", 7)).unwrap();
        assert_eq!(t.len(), 5);
        assert_eq!(gh.runner.calls.borrow().len(), 3);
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
