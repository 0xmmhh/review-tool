-- M-store schema: per-PR review state + caches.
-- pr keys are "owner/repo#number" strings (see store::pr_key).

CREATE TABLE IF NOT EXISTS prs (
    pr      TEXT NOT NULL PRIMARY KEY,
    opened  INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS approvals (
    pr          TEXT NOT NULL,
    hunk_id     TEXT NOT NULL,
    -- Position-free hunk identity (diff::content_key) for D7 re-matching.
    content_key TEXT,
    approved_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    PRIMARY KEY (pr, hunk_id)
);

CREATE TABLE IF NOT EXISTS seen_lines (
    pr    TEXT NOT NULL,
    path  TEXT NOT NULL,
    line  INTEGER NOT NULL,
    PRIMARY KEY (pr, path, line)
);

CREATE TABLE IF NOT EXISTS drafts (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    pr      TEXT NOT NULL,
    hunk_id TEXT NOT NULL,
    side    TEXT NOT NULL,
    line    INTEGER NOT NULL,
    text    TEXT NOT NULL,
    via     TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS drafts_pr ON drafts (pr);

CREATE TABLE IF NOT EXISTS plan_cache (
    pr        TEXT NOT NULL,
    sha       TEXT NOT NULL,
    plan_json TEXT NOT NULL,
    PRIMARY KEY (pr, sha)
);

CREATE TABLE IF NOT EXISTS chat (
    pr        TEXT NOT NULL PRIMARY KEY,
    chat_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS cursor (
    pr    TEXT NOT NULL PRIMARY KEY,
    step  INTEGER NOT NULL,
    hunk  TEXT
);

-- How important the reviewer marked a PR (T-110): normal, important, critical.
CREATE TABLE IF NOT EXISTS pr_prefs (
    pr         TEXT NOT NULL PRIMARY KEY,
    importance TEXT NOT NULL DEFAULT 'normal'
);
