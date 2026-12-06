//! M-store: per-PR review state in SQLite.
//!
//! Tables (see `../schema.sql`, applied verbatim on open):
//! `approvals[hunk_id]`, `seen_lines[path:line]`, `drafts`, `plan_cache[pr+sha]`,
//! `chat[pr]`, `cursor[pr]`, plus `prs.opened` for the queue's "Opened" badge.
//!
//! Keys: PRs are `"owner/repo#number"` strings ([`pr_key`]); hunk ids are the
//! opaque `HunkId` strings computed by M-diff (compared only for equality, so
//! approvals survive a re-fetch iff the hunk is unchanged).

use std::collections::HashSet;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

const SCHEMA: &str = include_str!("../schema.sql");

/// Build the `"owner/repo#number"` key used for all per-PR rows.
pub fn pr_key(owner: &str, repo: &str, number: u64) -> String {
    format!("{owner}/{repo}#{number}")
}

#[derive(Debug)]
pub enum StoreError {
    Sql(rusqlite::Error),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Sql(e) => write!(f, "store: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Sql(e)
    }
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

// ---------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------

/// CONTRACT.md `Draft`: which line the composer anchored to, and where the
/// text should go. `id` is the SQLite row id (`None` before insert).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub id: Option<i64>,
    pub hunk_id: String,
    pub side: String,
    pub line: u32,
    pub text: String,
    pub via: String,
}

/// Current step + focused hunk, restored on reopen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub step: u32,
    pub hunk: Option<String>,
}

/// Everything M-shell needs to restore a PR session in one query batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewState {
    pub opened: bool,
    pub approvals: HashSet<String>,
    pub cursor: Option<Cursor>,
    pub drafts: Vec<Draft>,
    pub chat: Option<String>,
}

// ---------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        // Several sessions (the local review and a PR) share one file.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let store = Self { conn };
        store.init()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.init()?;
        Ok(store)
    }

    fn init(&self) -> Result<()> {
        self.conn.execute_batch(SCHEMA)?;
        // Databases created before D7 lack `approvals.content_key`.
        let has_key = self
            .conn
            .prepare("SELECT 1 FROM pragma_table_info('approvals') WHERE name = 'content_key'")?
            .exists([])?;
        if !has_key {
            self.conn
                .execute("ALTER TABLE approvals ADD COLUMN content_key TEXT", [])?;
        }
        Ok(())
    }

    /// Forget everything saved for the reviews whose key starts with
    /// `prefix` (approvals, seen lines, drafts, plans, chat, cursor, prefs).
    pub fn forget(&self, prefix: &str) -> Result<()> {
        for table in [
            "prs",
            "approvals",
            "seen_lines",
            "drafts",
            "plan_cache",
            "chat",
            "cursor",
            "pr_prefs",
        ] {
            self.conn.execute(
                &format!("DELETE FROM {table} WHERE substr(pr, 1, length(?1)) = ?1"),
                params![prefix],
            )?;
        }
        Ok(())
    }

    fn touch(&self, pr: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO prs (pr, opened) VALUES (?1, 1)
             ON CONFLICT (pr) DO UPDATE SET opened = 1",
            params![pr],
        )?;
        Ok(())
    }

    /// Mark the PR as opened (drives the queue's "Opened" badge).
    pub fn open_pr(&self, pr: &str) -> Result<()> {
        self.touch(pr)
    }

    /// Whether this PR has local review progress (queue "Opened" badge).
    pub fn is_opened(&self, pr: &str) -> bool {
        self.conn
            .query_row("SELECT opened FROM prs WHERE pr = ?1", params![pr], |row| {
                row.get::<_, i64>(0)
            })
            .optional()
            .map(|v| v.is_some_and(|o| o != 0))
            .unwrap_or(false)
    }

    // -- approvals ----------------------------------------------------------

    pub fn approve(&self, pr: &str, hunk_id: &str) -> Result<()> {
        self.touch(pr)?;
        self.conn.execute(
            "INSERT INTO approvals (pr, hunk_id) VALUES (?1, ?2)
             ON CONFLICT (pr, hunk_id) DO NOTHING",
            params![pr, hunk_id],
        )?;
        Ok(())
    }

    /// Approve and remember the hunk's content key, so the approval survives
    /// a PR update that only shifts the hunk (D7).
    pub fn approve_keyed(&self, pr: &str, hunk_id: &str, content_key: &str) -> Result<()> {
        self.touch(pr)?;
        self.conn.execute(
            "INSERT INTO approvals (pr, hunk_id, content_key) VALUES (?1, ?2, ?3)
             ON CONFLICT (pr, hunk_id) DO UPDATE SET content_key = excluded.content_key",
            params![pr, hunk_id, content_key],
        )?;
        Ok(())
    }

    /// Every approval with its content key (`None` for pre-D7 rows).
    pub fn approval_keys(&self, pr: &str) -> Result<Vec<(String, Option<String>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT hunk_id, content_key FROM approvals WHERE pr = ?1 ORDER BY approved_at, hunk_id",
        )?;
        let rows = stmt
            .query_map(params![pr], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Apply a re-match decision in one transaction: re-point `moved`
    /// approvals (old id → new id) and delete `dropped` ones.
    pub fn apply_rematch(
        &self,
        pr: &str,
        moved: &[(String, String)],
        dropped: &[String],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for (old, new) in moved {
            tx.execute(
                "UPDATE approvals SET hunk_id = ?3 WHERE pr = ?1 AND hunk_id = ?2",
                params![pr, old, new],
            )?;
        }
        for id in dropped {
            tx.execute(
                "DELETE FROM approvals WHERE pr = ?1 AND hunk_id = ?2",
                params![pr, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn unapprove(&self, pr: &str, hunk_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM approvals WHERE pr = ?1 AND hunk_id = ?2",
            params![pr, hunk_id],
        )?;
        Ok(())
    }

    pub fn approvals(&self, pr: &str) -> Result<HashSet<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT hunk_id FROM approvals WHERE pr = ?1")?;
        let ids = stmt
            .query_map(params![pr], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<HashSet<_>, _>>()?;
        Ok(ids)
    }

    // -- seen lines ---------------------------------------------------------

    /// Record one diff line as seen on screen (Verdict "Read" coverage).
    pub fn mark_seen(&self, pr: &str, path: &str, line: u32) -> Result<()> {
        self.conn.execute(
            "INSERT INTO seen_lines (pr, path, line) VALUES (?1, ?2, ?3)
             ON CONFLICT (pr, path, line) DO NOTHING",
            params![pr, path, line as i64],
        )?;
        Ok(())
    }

    /// Record many lines in one transaction (the view marks a screenful at once).
    pub fn mark_seen_batch(&self, pr: &str, lines: &[(&str, u32)]) -> Result<()> {
        self.conn.execute_batch("BEGIN")?;
        for (path, line) in lines {
            if let Err(e) = self.mark_seen(pr, path, *line) {
                self.conn.execute_batch("ROLLBACK")?;
                return Err(e);
            }
        }
        self.conn.execute_batch("COMMIT")?;
        Ok(())
    }

    /// Every seen line of `pr`.
    pub fn seen_lines(&self, pr: &str) -> Result<Vec<(String, u32)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, line FROM seen_lines WHERE pr = ?1")?;
        let rows = stmt.query_map(params![pr], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u32))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn seen_count(&self, pr: &str) -> Result<u64> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM seen_lines WHERE pr = ?1",
            params![pr],
            |row| row.get(0),
        )?;
        Ok(n as u64)
    }

    pub fn is_seen(&self, pr: &str, path: &str, line: u32) -> Result<bool> {
        let hit: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM seen_lines WHERE pr = ?1 AND path = ?2 AND line = ?3",
                params![pr, path, line as i64],
                |row| row.get(0),
            )
            .optional()?;
        Ok(hit.is_some())
    }

    // -- drafts ---------------------------------------------------------------

    pub fn save_draft(&self, pr: &str, draft: &Draft) -> Result<i64> {
        self.touch(pr)?;
        self.conn.execute(
            "INSERT INTO drafts (pr, hunk_id, side, line, text, via)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                pr,
                draft.hunk_id,
                draft.side,
                draft.line as i64,
                draft.text,
                draft.via
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn drafts(&self, pr: &str) -> Result<Vec<Draft>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, hunk_id, side, line, text, via FROM drafts WHERE pr = ?1 ORDER BY id",
        )?;
        let drafts = stmt
            .query_map(params![pr], |row| {
                Ok(Draft {
                    id: Some(row.get(0)?),
                    hunk_id: row.get(1)?,
                    side: row.get(2)?,
                    line: {
                        let n: i64 = row.get(3)?;
                        n as u32
                    },
                    text: row.get(4)?,
                    via: row.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(drafts)
    }

    pub fn delete_draft(&self, pr: &str, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM drafts WHERE pr = ?1 AND id = ?2",
            params![pr, id],
        )?;
        Ok(())
    }

    // -- plan cache -----------------------------------------------------------

    /// Hit iff this exact `(pr, head sha)` was planned before.
    pub fn plan_cache_get(&self, pr: &str, sha: &str) -> Result<Option<String>> {
        let hit: Option<String> = self
            .conn
            .query_row(
                "SELECT plan_json FROM plan_cache WHERE pr = ?1 AND sha = ?2",
                params![pr, sha],
                |row| row.get(0),
            )
            .optional()?;
        Ok(hit)
    }

    pub fn plan_cache_put(&self, pr: &str, sha: &str, plan_json: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO plan_cache (pr, sha, plan_json) VALUES (?1, ?2, ?3)
             ON CONFLICT (pr, sha) DO UPDATE SET plan_json = excluded.plan_json",
            params![pr, sha, plan_json],
        )?;
        Ok(())
    }

    // -- chat -----------------------------------------------------------------

    pub fn chat_get(&self, pr: &str) -> Result<Option<String>> {
        let hit: Option<String> = self
            .conn
            .query_row(
                "SELECT chat_json FROM chat WHERE pr = ?1",
                params![pr],
                |row| row.get(0),
            )
            .optional()?;
        Ok(hit)
    }

    pub fn chat_put(&self, pr: &str, chat_json: &str) -> Result<()> {
        self.touch(pr)?;
        self.conn.execute(
            "INSERT INTO chat (pr, chat_json) VALUES (?1, ?2)
             ON CONFLICT (pr) DO UPDATE SET chat_json = excluded.chat_json",
            params![pr, chat_json],
        )?;
        Ok(())
    }

    // -- per-PR preferences (T-110) ------------------------------------------

    /// The importance the reviewer gave the PR (`None` = never set).
    pub fn importance_get(&self, pr: &str) -> Result<Option<String>> {
        let hit: Option<String> = self
            .conn
            .query_row(
                "SELECT importance FROM pr_prefs WHERE pr = ?1",
                params![pr],
                |row| row.get(0),
            )
            .optional()?;
        Ok(hit)
    }

    pub fn importance_put(&self, pr: &str, importance: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO pr_prefs (pr, importance) VALUES (?1, ?2)
             ON CONFLICT (pr) DO UPDATE SET importance = excluded.importance",
            params![pr, importance],
        )?;
        Ok(())
    }

    // -- cursor ---------------------------------------------------------------

    pub fn cursor_get(&self, pr: &str) -> Result<Option<Cursor>> {
        let hit: Option<(i64, Option<String>)> = self
            .conn
            .query_row(
                "SELECT step, hunk FROM cursor WHERE pr = ?1",
                params![pr],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(hit.map(|(step, hunk)| Cursor {
            step: step as u32,
            hunk,
        }))
    }

    pub fn cursor_put(&self, pr: &str, step: u32, hunk: Option<&str>) -> Result<()> {
        self.touch(pr)?;
        self.conn.execute(
            "INSERT INTO cursor (pr, step, hunk) VALUES (?1, ?2, ?3)
             ON CONFLICT (pr) DO UPDATE SET step = excluded.step, hunk = excluded.hunk",
            params![pr, step as i64, hunk],
        )?;
        Ok(())
    }

    // -- reopen ---------------------------------------------------------------

    /// Restore the full session for a PR: approvals, cursor, drafts, chat,
    /// plus the "Opened" badge flag.
    pub fn reopen(&self, pr: &str) -> Result<ReviewState> {
        Ok(ReviewState {
            opened: self.is_opened(pr),
            approvals: self.approvals(pr)?,
            cursor: self.cursor_get(pr)?,
            drafts: self.drafts(pr)?,
            chat: self.chat_get(pr)?,
        })
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    #[test]
    fn forget_drops_only_the_reviews_with_that_prefix() {
        let s = Store::open_in_memory().unwrap();
        s.approve("local//a/app#0@uncommitted", "h1").unwrap();
        s.approve("local//a/app#0@main", "h1").unwrap();
        s.approve("local//a/app2#0@main", "h1").unwrap();
        s.forget("local//a/app#0@").unwrap();
        assert!(
            s.approvals("local//a/app#0@uncommitted")
                .unwrap()
                .is_empty()
        );
        assert!(s.approvals("local//a/app#0@main").unwrap().is_empty());
        assert_eq!(s.approvals("local//a/app2#0@main").unwrap().len(), 1);
    }

    use super::*;

    fn draft(hunk: &str, text: &str) -> Draft {
        Draft {
            id: None,
            hunk_id: hunk.to_string(),
            side: "new".to_string(),
            line: 60,
            text: text.to_string(),
            via: "AddToReview".to_string(),
        }
    }

    #[test]
    fn pr_key_shape() {
        assert_eq!(pr_key("octo", "hunk", 1013), "octo/hunk#1013");
    }

    #[test]
    fn insert_then_reopen_restores_approval_and_cursor() {
        let store = Store::open_in_memory().unwrap();
        let pr = pr_key("octo", "hunk", 1013);
        assert!(!store.is_opened(&pr));

        store.approve(&pr, "hunk-a").unwrap();
        store.approve(&pr, "hunk-b").unwrap();
        store.cursor_put(&pr, 3, Some("hunk-b")).unwrap();
        store
            .save_draft(&pr, &draft("hunk-a", "why two locks?"))
            .unwrap();
        store.chat_put(&pr, r#"{"messages":[]}"#).unwrap();
        assert!(store.is_opened(&pr));

        let state = store.reopen(&pr).unwrap();
        assert!(state.opened);
        assert_eq!(
            state.approvals,
            ["hunk-a".to_string(), "hunk-b".to_string()]
                .into_iter()
                .collect()
        );
        assert_eq!(
            state.cursor,
            Some(Cursor {
                step: 3,
                hunk: Some("hunk-b".to_string())
            })
        );
        assert_eq!(state.drafts.len(), 1);
        assert_eq!(state.drafts[0].text, "why two locks?");
        assert_eq!(state.chat, Some(r#"{"messages":[]}"#.to_string()));

        // Undo path.
        store.unapprove(&pr, "hunk-a").unwrap();
        assert_eq!(
            store.approvals(&pr).unwrap(),
            ["hunk-b".to_string()].into_iter().collect()
        );
    }

    #[test]
    fn plan_cache_hits_on_pr_plus_sha() {
        let store = Store::open_in_memory().unwrap();
        let pr = pr_key("octo", "hunk", 7);
        let plan = r#"{"steps":[],"notes":[]}"#;
        assert_eq!(store.plan_cache_get(&pr, "sha1").unwrap(), None);

        store.plan_cache_put(&pr, "sha1", plan).unwrap();
        assert_eq!(
            store.plan_cache_get(&pr, "sha1").unwrap(),
            Some(plan.to_string())
        );
        // Same PR, new head sha -> miss (re-plan).
        assert_eq!(store.plan_cache_get(&pr, "sha2").unwrap(), None);
        // Same sha, different PR -> miss.
        assert_eq!(
            store
                .plan_cache_get(&pr_key("octo", "other", 7), "sha1")
                .unwrap(),
            None
        );
    }

    #[test]
    fn keyed_approvals_can_be_moved_and_dropped() {
        let store = Store::open_in_memory().unwrap();
        let pr = pr_key("octo", "hunk", 7);
        store.approve_keyed(&pr, "old-a", "key-a").unwrap();
        store.approve_keyed(&pr, "old-b", "key-b").unwrap();
        store.approve(&pr, "legacy").unwrap();
        let keys = store.approval_keys(&pr).unwrap();
        assert!(keys.contains(&("old-a".to_string(), Some("key-a".to_string()))));
        assert!(keys.contains(&("legacy".to_string(), None)));

        store
            .apply_rematch(
                &pr,
                &[("old-a".to_string(), "new-a".to_string())],
                &["old-b".to_string()],
            )
            .unwrap();
        let ids = store.approvals(&pr).unwrap();
        assert_eq!(
            ids,
            ["new-a", "legacy"].iter().map(|s| s.to_string()).collect()
        );
        // The content key travels with the moved approval.
        assert!(
            store
                .approval_keys(&pr)
                .unwrap()
                .contains(&("new-a".to_string(), Some("key-a".to_string())))
        );
    }

    #[test]
    fn pre_d7_databases_gain_the_content_key_column() {
        let dir = std::env::temp_dir().join(format!("store-d7-{}", std::process::id()));
        let _ = std::fs::remove_file(&dir);
        {
            let conn = Connection::open(&dir).unwrap();
            conn.execute_batch(
                "CREATE TABLE approvals (pr TEXT NOT NULL, hunk_id TEXT NOT NULL,
                 approved_at TEXT NOT NULL DEFAULT 'x', PRIMARY KEY (pr, hunk_id));
                 INSERT INTO approvals (pr, hunk_id) VALUES ('p', 'h');",
            )
            .unwrap();
        }
        let store = Store::open(&dir).unwrap();
        assert_eq!(
            store.approval_keys("p").unwrap(),
            vec![("h".to_string(), None)]
        );
        store.approve_keyed("p", "h2", "k").unwrap();
        drop(store);
        // Re-opening a migrated database is a no-op.
        Store::open(&dir).unwrap();
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn seen_lines_and_drafts_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        let pr = pr_key("octo", "hunk", 11);
        store
            .mark_seen_batch(&pr, &[("a.rs", 10), ("a.rs", 11), ("b.rs", 3)])
            .unwrap();
        store.mark_seen(&pr, "a.rs", 10).unwrap(); // idempotent
        assert_eq!(store.seen_count(&pr).unwrap(), 3);
        assert!(store.is_seen(&pr, "b.rs", 3).unwrap());
        assert!(!store.is_seen(&pr, "b.rs", 4).unwrap());
        let mut all = store.seen_lines(&pr).unwrap();
        all.sort();
        assert_eq!(
            all,
            vec![("a.rs".into(), 10), ("a.rs".into(), 11), ("b.rs".into(), 3)]
        );

        let id = store.save_draft(&pr, &draft("h1", "nit")).unwrap();
        assert_eq!(store.drafts(&pr).unwrap().len(), 1);
        store.delete_draft(&pr, id).unwrap();
        assert!(store.drafts(&pr).unwrap().is_empty());
    }

    #[test]
    fn importance_is_kept_per_pr() {
        let store = Store::open_in_memory().unwrap();
        let pr = pr_key("octo", "hunk", 12);
        assert_eq!(store.importance_get(&pr).unwrap(), None);
        store.importance_put(&pr, "critical").unwrap();
        store.importance_put(&pr, "important").unwrap();
        assert_eq!(
            store.importance_get(&pr).unwrap().as_deref(),
            Some("important")
        );
        assert_eq!(
            store.importance_get(&pr_key("octo", "hunk", 13)).unwrap(),
            None
        );
    }

    #[test]
    fn reopen_of_unknown_pr_is_empty_but_valid() {
        let store = Store::open_in_memory().unwrap();
        let state = store.reopen(&pr_key("octo", "hunk", 404)).unwrap();
        assert_eq!(state, ReviewState::default());
    }
}
