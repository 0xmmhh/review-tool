//! M-git: local checkout management, hunk stability, CI checks, review submission.
//!
//! Seams (CONTRACT.md): `ensure_pr(detail) -> path`, `pr_diff(base, head)`,
//! `file_at(sha, path)` + [`FileCache`] (approvals follow hunks via
//! `diff::rematch`; Hunk parsing itself lives in M-diff),
//! `submit_review(pr, verdict, held)`, `checks(pr)`.
//!
//! Adapters: [`LocalGit`] shells out to the `git` CLI, [`GithubRest`] shells
//! out to the `gh` CLI (auth via `gh auth token`, no token handling here).
//! All process execution goes through [`Runner`] so tests use [`FakeRunner`]
//! and never touch the network or disk. This crate has no HTTP/client deps.

pub mod cache;
pub mod conversation;
pub mod files;
pub mod github;
pub mod rounds;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use cache::{Cached, JsonCache, QUEUE_KEY, Update, detail_key, load_then_refresh};
pub use conversation::{Entry, EntryKind, conversation_key, parse_conversation};
pub use files::FileCache;
pub use github::*;
pub use rounds::{Changed, MyReview};

/// Canonical hunk id: `sha1(path | old_start,count | new_start,count | norm_lines)`.
/// Computed by M-diff; here it is an opaque string used only for equality.
pub type HunkId = String;

// ---------------------------------------------------------------------------
// PR reference
// ---------------------------------------------------------------------------

/// Which pull request we are operating on.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrRef {
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

/// An owner or repo name made safe for one path segment. GitHub names use
/// only letters, digits, `-`, `_` and `.`; anything else (a `/`, `..` from a
/// pasted link or a hand-edited cache) becomes `_`, so the folder always
/// stays inside the workspace.
fn dir_part(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() || clean.starts_with('.') {
        format!("_{clean}")
    } else {
        clean
    }
}

impl PrRef {
    pub fn new(owner: &str, repo: &str, number: u64) -> Self {
        Self {
            owner: owner.to_string(),
            repo: repo.to_string(),
            number,
        }
    }

    /// `"owner/repo#number"` — the key M-store uses for per-PR rows.
    pub fn key(&self) -> String {
        format!("{}/{}#{}", self.owner, self.repo, self.number)
    }

    /// `refs/pull/N/head` — the ref fetched for the PR head.
    pub fn fetch_ref(&self) -> String {
        format!("refs/pull/{}/head", self.number)
    }

    pub fn repo_url(&self) -> String {
        format!("https://github.com/{}/{}.git", self.owner, self.repo)
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitError {
    /// A CLI exited non-zero or failed to spawn; holds prog + stderr-ish text.
    Command { prog: String, message: String },
    /// Unexpected `gh` JSON shape.
    Parse(String),
    /// Review rejected before any network call (e.g. empty held review).
    Rejected(String),
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::Command { prog, message } => write!(f, "{prog} failed: {message}"),
            GitError::Parse(message) => write!(f, "could not parse gh output: {message}"),
            GitError::Rejected(message) => write!(f, "review rejected: {message}"),
        }
    }
}

impl std::error::Error for GitError {}

/// The folder holds anything at all (an empty one takes a clone as is).
fn dir_has_entries(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some()) || dir.is_file()
}

/// Rename `path` to `<path>.stale-<n>` (the first free `n`), so a checkout
/// can use the path without deleting what was there.
fn move_aside(path: &Path) -> Result<PathBuf, GitError> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().to_string());
    let free = (1..1000)
        .map(|n| path.with_file_name(format!("{name}.stale-{n}")))
        .find(|p| !p.exists())
        .ok_or_else(|| GitError::Command {
            prog: "rename".to_string(),
            message: format!("no free name to move {} aside", path.display()),
        })?;
    std::fs::rename(path, &free).map_err(|e| GitError::Command {
        prog: "rename".to_string(),
        message: format!("could not move {} aside: {e}", path.display()),
    })?;
    Ok(free)
}

// ---------------------------------------------------------------------------
// Runner abstraction
// ---------------------------------------------------------------------------

/// Executes external commands. [`SystemRunner`] is real; tests use [`FakeRunner`].
pub trait Runner {
    /// Run `prog` with `args` in `cwd`; pipe `stdin` to the child when `Some`.
    fn run(
        &self,
        prog: &str,
        args: &[&str],
        cwd: Option<&Path>,
        stdin: Option<&[u8]>,
    ) -> Result<String, GitError>;
}

/// Runs real subprocesses, capturing stdout; non-zero exit becomes [`GitError::Command`].
pub struct SystemRunner;

/// `git -c …` options that make `gh` the credential helper for github.com
/// (the empty helper first drops any configured one, e.g. a credential
/// manager that would open a login window).
pub const GIT_AUTH_ARGS: &[&str] = &[
    "-c",
    "credential.https://github.com.helper=",
    "-c",
    "credential.https://github.com.helper=!gh auth git-credential",
];

/// Whether `prog` runs git (`git` or a path ending in `/git`).
fn is_git(prog: &str) -> bool {
    Path::new(prog).file_name().is_some_and(|n| n == "git")
}

impl Runner for SystemRunner {
    fn run(
        &self,
        prog: &str,
        args: &[&str],
        cwd: Option<&Path>,
        stdin: Option<&[u8]>,
    ) -> Result<String, GitError> {
        use std::io::Write;
        use std::process::Stdio;
        let mut cmd = shell::platform::command(prog);
        if is_git(prog) {
            // Authenticate GitHub over HTTPS with `gh`'s token and never
            // prompt: a GUI app has no terminal, and a credential manager's
            // login window left `git fetch` hanging for good (lazypihole#18).
            cmd.args(GIT_AUTH_ARGS)
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GCM_INTERACTIVE", "never");
        }
        cmd.args(args);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        if stdin.is_some() {
            cmd.stdin(Stdio::piped());
        }
        // `spawn` inherits stdout/stderr by default; pipe them so output is captured.
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| GitError::Command {
            prog: prog.to_string(),
            message: e.to_string(),
        })?;
        if let Some(input) = stdin {
            child
                .stdin
                .as_mut()
                .ok_or_else(|| GitError::Command {
                    prog: prog.to_string(),
                    message: "could not pipe stdin".to_string(),
                })?
                .write_all(input)
                .map_err(|e| GitError::Command {
                    prog: prog.to_string(),
                    message: e.to_string(),
                })?;
        }
        let out = child.wait_with_output().map_err(|e| GitError::Command {
            prog: prog.to_string(),
            message: e.to_string(),
        })?;
        if !out.status.success() {
            return Err(GitError::Command {
                prog: prog.to_string(),
                message: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

/// In-memory fake for tests: canned outputs per `prog + args` prefix, call log.
#[derive(Debug, Default)]
pub struct FakeRunner {
    /// Exact `prog + "\x00" + args.join("\x00")` -> stdout. Longest-prefix match wins.
    pub outputs: HashMap<String, String>,
    pub calls: RefCell<Vec<(String, Vec<String>)>>,
}

impl FakeRunner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, prog: &str, args: &[&str], stdout: &str) -> Self {
        let mut key = prog.to_string();
        for a in args {
            key.push('\0');
            key.push_str(a);
        }
        self.outputs.insert(key, stdout.to_string());
        self
    }

    fn lookup_key(prog: &str, args: &[&str]) -> String {
        let mut key = prog.to_string();
        for a in args {
            key.push('\0');
            key.push_str(a);
        }
        key
    }
}

impl Runner for FakeRunner {
    fn run(
        &self,
        prog: &str,
        args: &[&str],
        cwd: Option<&Path>,
        stdin: Option<&[u8]>,
    ) -> Result<String, GitError> {
        let _ = stdin; // fakes match on prog+args only
        self.calls.borrow_mut().push((
            prog.to_string(),
            args.iter()
                .map(|s| s.to_string())
                .chain(cwd.map(|p| format!("cwd={}", p.display())))
                .collect(),
        ));
        let full = Self::lookup_key(prog, args);
        // Longest registered key wins so generic fallbacks can coexist.
        let mut best_key_len = 0usize;
        let mut best_val: Option<&String> = None;
        for (k, v) in &self.outputs {
            if full.starts_with(k.as_str()) && k.len() > best_key_len {
                best_key_len = k.len();
                best_val = Some(v);
            }
        }
        best_val.cloned().ok_or_else(|| GitError::Command {
            prog: prog.to_string(),
            message: format!("no fake output for: {prog} {}", args.join(" ")),
        })
    }
}

// ---------------------------------------------------------------------------
// LocalGit: workspace checkouts
// ---------------------------------------------------------------------------

/// Manages the triage workspace: one bare-ish clone per repo plus one
/// detached worktree per open PR, so diff expansion reads local files only.
pub struct LocalGit<R: Runner = SystemRunner> {
    runner: R,
    git_bin: String,
}

impl<R: Runner> LocalGit<R> {
    pub fn new(runner: R) -> Self {
        Self {
            runner,
            git_bin: "git".to_string(),
        }
    }

    pub fn with_git_bin(mut self, bin: &str) -> Self {
        self.git_bin = bin.to_string();
        self
    }

    /// `<root>/<owner>-<repo>` — the shared clone.
    pub fn repo_dir(&self, workspace_root: &Path, pr: &PrRef) -> PathBuf {
        workspace_root.join(format!("{}-{}", dir_part(&pr.owner), dir_part(&pr.repo)))
    }

    /// `<root>/<owner>-<repo>-pr<N>` — the detached worktree for this PR.
    pub fn worktree_dir(&self, workspace_root: &Path, pr: &PrRef) -> PathBuf {
        workspace_root.join(format!(
            "{}-{}-pr{}",
            dir_part(&pr.owner),
            dir_part(&pr.repo),
            pr.number
        ))
    }

    fn git(&self, args: &[&str], cwd: Option<&Path>) -> Result<String, GitError> {
        self.runner.run(&self.git_bin, args, cwd, None)
    }

    /// Clone if missing, fetch base and head commits, create/update a detached
    /// worktree at head. Returns the worktree path.
    pub fn ensure_pr(&self, workspace_root: &Path, detail: &PrDetail) -> Result<PathBuf, GitError> {
        let repo_dir = self.repo_dir(workspace_root, &detail.pr);
        if !repo_dir.join(".git").exists() {
            std::fs::create_dir_all(workspace_root).map_err(|e| GitError::Command {
                prog: "create_dir_all".to_string(),
                message: e.to_string(),
            })?;
            // Something already at the clone's path (a clone of a big repo
            // that was stopped half way, or a folder of the user's): moved
            // aside, never deleted, so the clone gets an empty place.
            if dir_has_entries(&repo_dir) {
                move_aside(&repo_dir)?;
            }
            let repo_arg = repo_dir.to_string_lossy().to_string();
            let repo_spec = format!("{}/{}", detail.pr.owner, detail.pr.repo);
            self.runner.run(
                "gh",
                &[
                    "repo",
                    "clone",
                    repo_spec.as_str(),
                    repo_arg.as_str(),
                    "--",
                    "--filter=blob:none",
                ],
                Some(workspace_root),
                None,
            )?;
        }
        let head = detail.head_sha.as_str();
        let base = detail.base_sha.as_str();
        if self
            .git(&["fetch", "origin", head, base], Some(&repo_dir))
            .is_err()
        {
            // Some servers refuse fetching by SHA; fall back to the PR ref and
            // verify the SHAs are present afterwards.
            let fetch_ref = detail.pr.fetch_ref();
            self.git(
                &[
                    "fetch",
                    "origin",
                    fetch_ref.as_str(),
                    detail.base_ref.as_str(),
                ],
                Some(&repo_dir),
            )?;
            let head_commit = format!("{head}^{{commit}}");
            let base_commit = format!("{base}^{{commit}}");
            self.git(&["cat-file", "-e", head_commit.as_str()], Some(&repo_dir))?;
            self.git(&["cat-file", "-e", base_commit.as_str()], Some(&repo_dir))?;
        }
        let worktree = self.worktree_dir(workspace_root, &detail.pr);
        // An existing worktree moves to the new head. Only a real one: in a
        // folder without its `.git` link git would walk up and check out
        // whatever repository holds the workspace.
        if worktree.join(".git").exists()
            && self
                .git(&["checkout", "--detach", head], Some(&worktree))
                .is_ok()
        {
            return Ok(worktree);
        }
        // Not a worktree any more (its clone was removed, files changed in
        // it, or another folder took its name): moved aside, not deleted.
        if worktree.exists() {
            move_aside(&worktree)?;
        }
        let wt_arg = worktree.to_string_lossy().to_string();
        let add = ["worktree", "add", "--detach", wt_arg.as_str(), head];
        if self.git(&add, Some(&repo_dir)).is_err() {
            // git still lists a worktree there whose folder is gone, and
            // refuses the path until it forgets it.
            self.git(&["worktree", "prune"], Some(&repo_dir))?;
            self.git(&add, Some(&repo_dir))?;
        }
        Ok(worktree)
    }

    /// Unified diff of `head` against merge-base(base, head), i.e. `git diff base...head`.
    pub fn pr_diff(
        &self,
        repo_dir: &Path,
        base_sha: &str,
        head_sha: &str,
    ) -> Result<String, GitError> {
        let range = format!("{base_sha}...{head_sha}");
        self.git(
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--unified=3",
                range.as_str(),
                "--",
            ],
            Some(repo_dir),
        )
    }

    /// File lines at `sha`; Ok(None) if the path does not exist at that commit.
    pub fn file_at(
        &self,
        repo_dir: &Path,
        sha: &str,
        path: &str,
    ) -> Result<Option<Vec<String>>, GitError> {
        let spec = format!("{sha}:{path}");
        match self.git(&["show", spec.as_str()], Some(repo_dir)) {
            Ok(out) => Ok(Some(out.lines().map(str::to_string).collect())),
            Err(GitError::Command { message, .. })
                if message.contains("does not exist")
                    || message.contains("exists on disk, but not in") =>
            {
                Ok(None)
            }
            Err(err) => Err(err),
        }
    }
}

// ---------------------------------------------------------------------------
// CI checks
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Passed,
    Skipped,
    Failed,
    Pending,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    pub name: String,
    pub source: String,
    pub duration_secs: Option<u64>,
    pub status: CheckStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChecksSummary {
    pub passed: u64,
    pub skipped: u64,
    pub failed: u64,
    pub pending: u64,
}

impl ChecksSummary {
    pub fn of(runs: &[CheckRun]) -> Self {
        let mut s = Self::default();
        for r in runs {
            match r.status {
                CheckStatus::Passed => s.passed += 1,
                CheckStatus::Skipped => s.skipped += 1,
                CheckStatus::Failed => s.failed += 1,
                CheckStatus::Pending => s.pending += 1,
            }
        }
        s
    }

    /// Green banner condition: no failures and nothing still running.
    pub fn all_passed(&self) -> bool {
        self.failed == 0 && self.pending == 0 && self.passed > 0
    }
}

/// Map a `gh api` check-run object to [`CheckStatus`].
/// `conclusion`: success/skipped/failure/timed_out/action_required/cancelled/…
/// `status`: queued/in_progress/completed.
pub fn check_status(conclusion: Option<&str>, status: &str) -> CheckStatus {
    if status != "completed" {
        return CheckStatus::Pending;
    }
    match conclusion {
        Some("success") => CheckStatus::Passed,
        Some("skipped") | Some("neutral") => CheckStatus::Skipped,
        Some(_) => CheckStatus::Failed,
        None => CheckStatus::Pending,
    }
}

/// Parse `gh api .../check-runs` output (object with a `check_runs` array).
/// Pure function — unit-tested, no subprocess involved.
pub fn parse_check_runs(value: &serde_json::Value) -> Result<Vec<CheckRun>, GitError> {
    let arr = value
        .get("check_runs")
        .and_then(|v| v.as_array())
        .ok_or_else(|| GitError::Parse("missing check_runs array".to_string()))?;
    let mut runs = Vec::with_capacity(arr.len());
    for run in arr {
        let name = run
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| GitError::Parse("check run without name".to_string()))?;
        let status = run.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let conclusion = run.get("conclusion").and_then(|v| v.as_str());
        let source = run
            .get("app")
            .and_then(|v| v.get("slug"))
            .and_then(|v| v.as_str())
            .unwrap_or("GitHub Actions")
            .to_string();
        let duration_secs = match (
            run.get("started_at").and_then(|v| v.as_str()),
            run.get("completed_at").and_then(|v| v.as_str()),
        ) {
            (Some(s), Some(e)) => rfc3339_diff_secs(s, e),
            _ => None,
        };
        runs.push(CheckRun {
            name: name.to_string(),
            source,
            duration_secs,
            status: check_status(conclusion, status),
        });
    }
    // Failing runs first — the Verdict screen lists red at the top.
    runs.sort_by_key(|r| match r.status {
        CheckStatus::Failed => 0,
        CheckStatus::Pending => 1,
        CheckStatus::Passed => 2,
        CheckStatus::Skipped => 3,
    });
    Ok(runs)
}

/// `end - start` in seconds for `YYYY-MM-DDTHH:MM:SSZ` (or `+00:00`) stamps.
/// Returns `None` on unparsable input or negative span. No chrono dependency.
pub fn rfc3339_diff_secs(start: &str, end: &str) -> Option<u64> {
    let s = rfc3339_to_unix(start)?;
    let e = rfc3339_to_unix(end)?;
    e.checked_sub(s).and_then(|d| u64::try_from(d).ok())
}

fn rfc3339_to_unix(stamp: &str) -> Option<i64> {
    // Accept "YYYY-MM-DDTHH:MM:SSZ", "+00:00" suffix, optional ".sss".
    let t = stamp.strip_suffix('Z').or_else(|| {
        stamp
            .strip_suffix("+00:00")
            .or_else(|| stamp.strip_suffix("+00:00:00"))
    })?;
    let (date, time) = t.split_once('T')?;
    let mut d = date.split('-');
    let (y, m, day): (i64, i64, i64) = (
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
    );
    let time = time.split('.').next()?;
    let mut tm = time.split(':');
    let (hh, mm, ss): (i64, i64, i64) = (
        tm.next()?.parse().ok()?,
        tm.next()?.parse().ok()?,
        tm.next()?.parse().ok()?,
    );
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days since 1970-01-01 (Howard Hinnant's civil algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hh * 3600 + mm * 60 + ss)
}

// ---------------------------------------------------------------------------
// Review submission
// ---------------------------------------------------------------------------

/// Which side of the diff a comment anchors to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Old,
    New,
}

impl Side {
    fn gh_name(self) -> &'static str {
        match self {
            Side::Old => "LEFT",
            Side::New => "RIGHT",
        }
    }
}

/// The reviewer's chosen outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Approve,
    RequestChanges,
    Comment,
}

/// What GitHub actually receives after the own-PR rule is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveVerdict {
    Approve,
    RequestChanges,
    Comment,
}

impl EffectiveVerdict {
    fn event(self) -> &'static str {
        match self {
            EffectiveVerdict::Approve => "APPROVE",
            EffectiveVerdict::RequestChanges => "REQUEST_CHANGES",
            EffectiveVerdict::Comment => "COMMENT",
        }
    }
}

/// GitHub forbids approving your own PR: an Approve becomes a Comment and the
/// UI must show the returned notice ("This is your own pull request, so
/// GitHub takes a comment from you but no approval.").
pub fn resolve_verdict(
    is_own_pr: bool,
    verdict: Verdict,
) -> (EffectiveVerdict, Option<&'static str>) {
    if is_own_pr && verdict == Verdict::Approve {
        (
            EffectiveVerdict::Comment,
            Some(
                "This is your own pull request, so GitHub takes a comment from you but no approval.",
            ),
        )
    } else {
        let effective = match verdict {
            Verdict::Approve => EffectiveVerdict::Approve,
            Verdict::RequestChanges => EffectiveVerdict::RequestChanges,
            Verdict::Comment => EffectiveVerdict::Comment,
        };
        (effective, None)
    }
}

/// A held inline comment, already resolved to a file path by the caller
/// (hunk_id -> path mapping lives in M-diff/M-store).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewComment {
    pub path: String,
    pub side: Side,
    pub line: u32,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmittedReview {
    /// The event GitHub recorded (post own-PR rule).
    pub event: String,
    /// The own-PR notice, if the verdict was downgraded.
    pub notice: Option<String>,
    pub comment_count: usize,
}

// ---------------------------------------------------------------------------
// GithubRest adapter
// ---------------------------------------------------------------------------

/// GitHub API via the `gh` CLI (auth comes from `gh auth token`).
pub struct GithubRest<R: Runner = SystemRunner> {
    runner: R,
}

impl<R: Runner> GithubRest<R> {
    pub fn new(runner: R) -> Self {
        Self { runner }
    }

    fn api(&self, endpoint: &str, fields: &[(&str, &str)]) -> Result<String, GitError> {
        // Each pair is a flag and its value: `("-f", "body=…")`, `("--jq", ".x")`.
        let mut args = vec!["api", endpoint];
        for (flag, value) in fields {
            args.extend([*flag, *value]);
        }
        self.runner.run("gh", &args, None, None)
    }

    /// Head SHA of the PR (`refs/pull/N/head`).
    pub fn head_sha(&self, pr: &PrRef) -> Result<String, GitError> {
        let out = self.api(
            &format!("repos/{}/{}/pulls/{}", pr.owner, pr.repo, pr.number),
            &[("--jq", ".head.sha")],
        )?;
        let sha = out.trim_matches('"').trim().to_string();
        if sha.is_empty() {
            return Err(GitError::Parse("empty head sha".to_string()));
        }
        Ok(sha)
    }

    /// CI check runs for the PR head, failures first.
    pub fn checks(&self, pr: &PrRef) -> Result<Vec<CheckRun>, GitError> {
        let sha = self.head_sha(pr)?;
        let out = self.api(
            &format!("repos/{}/{}/commits/{}/check-runs", pr.owner, pr.repo, sha),
            &[],
        )?;
        let value: serde_json::Value =
            serde_json::from_str(&out).map_err(|e| GitError::Parse(e.to_string()))?;
        parse_check_runs(&value)
    }

    /// Submit the pending review: verdict (+ own-PR rule) with all held comments
    /// as one GitHub review. Only an approval can have no text or comments.
    pub fn submit_review(
        &self,
        pr: &PrRef,
        reviewed_head: &str,
        is_own_pr: bool,
        verdict: Verdict,
        body: &str,
        comments: &[ReviewComment],
    ) -> Result<SubmittedReview, GitError> {
        let (effective, notice) = resolve_verdict(is_own_pr, verdict);
        if effective != EffectiveVerdict::Approve && body.trim().is_empty() && comments.is_empty() {
            return Err(GitError::Rejected(
                "nothing to submit: empty verdict text and no comments".to_string(),
            ));
        }
        if self.head_sha(pr)? != reviewed_head {
            return Err(GitError::Rejected(
                "The PR has new commits. Refresh and review the latest changes before submitting."
                    .into(),
            ));
        }
        let payload = serde_json::json!({
            "commit_id": reviewed_head,
            "body": body,
            "event": effective.event(),
            "comments": comments.iter().map(|c| serde_json::json!({
                "path": c.path,
                "line": c.line,
                "side": c.side.gh_name(),
                "body": c.body,
            })).collect::<Vec<_>>(),
        });
        let payload = serde_json::to_vec(&payload).map_err(|e| GitError::Parse(e.to_string()))?;
        self.runner.run(
            "gh",
            &[
                "api",
                &format!("repos/{}/{}/pulls/{}/reviews", pr.owner, pr.repo, pr.number),
                "--method",
                "POST",
                "--input",
                "-",
            ],
            None,
            Some(&payload),
        )?;
        Ok(SubmittedReview {
            event: effective.event().to_string(),
            notice: notice.map(|s| s.to_string()),
            comment_count: comments.len(),
        })
    }

    /// Replace the PR's description (the author's own PR, T-114).
    pub fn update_pr_body(&self, pr: &PrRef, body: &str) -> Result<(), GitError> {
        let payload = serde_json::to_vec(&serde_json::json!({ "body": body }))
            .map_err(|e| GitError::Parse(e.to_string()))?;
        self.runner.run(
            "gh",
            &[
                "api",
                &format!("repos/{}/{}/pulls/{}", pr.owner, pr.repo, pr.number),
                "--method",
                "PATCH",
                "--input",
                "-",
            ],
            None,
            Some(&payload),
        )?;
        Ok(())
    }

    /// Post one inline comment immediately ("Comment now" path).
    /// GitHub requires the commit the line belongs to (`commit_id`): the head.
    pub fn post_inline_comment(
        &self,
        pr: &PrRef,
        commit_id: &str,
        comment: &ReviewComment,
    ) -> Result<(), GitError> {
        let endpoint = format!(
            "repos/{}/{}/pulls/{}/comments",
            pr.owner, pr.repo, pr.number
        );
        let body = format!("body={}", comment.body);
        let path = format!("path={}", comment.path);
        let line = format!("line={}", comment.line);
        let side = format!("side={}", comment.side.gh_name());
        let commit = format!("commit_id={commit_id}");
        self.api(
            endpoint.as_str(),
            &[
                ("-f", commit.as_str()),
                ("-f", body.as_str()),
                ("-f", path.as_str()),
                ("-F", line.as_str()),
                ("-f", side.as_str()),
            ],
        )?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

/// Test-only runners. [`FakeRunner`] cannot produce a custom stderr message,
/// so tests that need one (e.g. `file_at`'s missing-path detection) use this.
#[cfg(test)]
pub(crate) mod testing {
    use std::cell::RefCell;
    use std::path::Path;

    use crate::{GitError, Runner};

    /// Fails every call with the same message; logs calls like [`FakeRunner`].
    #[derive(Debug)]
    pub struct FailingRunner {
        pub message: String,
        pub calls: RefCell<Vec<(String, Vec<String>)>>,
    }

    impl FailingRunner {
        pub fn new(message: &str) -> Self {
            Self {
                message: message.to_string(),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl Runner for FailingRunner {
        fn run(
            &self,
            prog: &str,
            args: &[&str],
            cwd: Option<&Path>,
            _stdin: Option<&[u8]>,
        ) -> Result<String, GitError> {
            self.calls.borrow_mut().push((
                prog.to_string(),
                args.iter()
                    .map(|s| s.to_string())
                    .chain(cwd.map(|p| format!("cwd={}", p.display())))
                    .collect(),
            ));
            Err(GitError::Command {
                prog: prog.to_string(),
                message: self.message.clone(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FailingRunner;

    #[test]
    fn comment_now_posts_on_the_head_commit() {
        let gh = GithubRest::new(FakeRunner::new().with(
            "gh",
            &[
                "api",
                "repos/octo/hunk/pulls/1013/comments",
                "-f",
                "commit_id=abc",
                "-f",
                "body=why two locks?",
                "-f",
                "path=src/a.rs",
                "-F",
                "line=84",
                "-f",
                "side=LEFT",
            ],
            "{}",
        ));
        let c = ReviewComment {
            path: "src/a.rs".into(),
            side: Side::Old,
            line: 84,
            body: "why two locks?".into(),
        };
        gh.post_inline_comment(&pr(), "abc", &c).unwrap();
        assert_eq!(gh.runner.calls.borrow().len(), 1);
    }

    #[test]
    fn checks_ask_gh_for_the_head_sha_then_its_check_runs() {
        let gh = GithubRest::new(
            FakeRunner::new()
                .with("gh", &["api", "repos/octo/hunk/pulls/1013", "--jq", ".head.sha"], "abc\n")
                .with(
                    "gh",
                    &["api", "repos/octo/hunk/commits/abc/check-runs"],
                    r#"{"check_runs":[{"name":"build","status":"completed","conclusion":"success"}]}"#,
                ),
        );
        let runs = gh.checks(&pr()).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, CheckStatus::Passed);
    }

    fn pr() -> PrRef {
        PrRef::new("octo", "hunk", 1013)
    }

    #[test]
    fn workspace_dirs_stay_inside_the_root() {
        let git = LocalGit::new(FakeRunner::new());
        let root = Path::new("/tmp/ws");
        let bad = PrRef::new("../../etc", "..", 7);
        let repo = git.repo_dir(root, &bad);
        let tree = git.worktree_dir(root, &bad);
        for dir in [&repo, &tree] {
            assert_eq!(dir.parent(), Some(root), "{dir:?}");
            assert!(
                !dir.components()
                    .any(|c| c == std::path::Component::ParentDir)
            );
        }
        assert_eq!(repo, Path::new("/tmp/ws/_.._.._etc-_.."));
        assert_eq!(dir_part("Octo-Cat_1.x"), "Octo-Cat_1.x");
        assert_eq!(dir_part(""), "_");
    }

    #[test]
    fn pr_ref_paths_and_refs() {
        let pr = pr();
        assert_eq!(pr.key(), "octo/hunk#1013");
        assert_eq!(pr.fetch_ref(), "refs/pull/1013/head");
        assert_eq!(pr.repo_url(), "https://github.com/octo/hunk.git");
        let root = Path::new("/tmp/triage-workspace");
        assert_eq!(
            LocalGit::new(FakeRunner::new()).repo_dir(root, &pr),
            Path::new("/tmp/triage-workspace/octo-hunk")
        );
        assert_eq!(
            LocalGit::new(FakeRunner::new()).worktree_dir(root, &pr),
            Path::new("/tmp/triage-workspace/octo-hunk-pr1013")
        );
    }

    const BASE_SHA: &str = "9f1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f708192";
    const HEAD_SHA: &str = "0a1b2c3d4e5f60718293a4b5c6d7e8f901234567";

    fn detail() -> PrDetail {
        PrDetail {
            pr: pr(),
            title: "chore: rust tooling".to_string(),
            body: String::new(),
            author: "octo".to_string(),
            state: "OPEN".to_string(),
            is_draft: false,
            base_sha: BASE_SHA.to_string(),
            head_sha: HEAD_SHA.to_string(),
            base_ref: "main".to_string(),
            head_ref: "chore/rust-tooling".to_string(),
            viewer_is_author: false,
            comments: 0,
            url: "https://github.com/octo/hunk/pull/1013".to_string(),
            created_at: String::new(),
            additions: 0,
            deletions: 0,
            changed_files: 0,
        }
    }

    #[test]
    fn ensure_pr_clones_fetches_and_adds_worktree_in_order() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().join("workspace");
        let git = LocalGit::new(
            FakeRunner::new()
                .with("gh", &["repo", "clone", "octo/hunk"], "")
                .with("git", &["fetch", "origin", HEAD_SHA, BASE_SHA], "")
                .with("git", &["worktree", "add", "--detach"], ""),
        );

        let path = git.ensure_pr(&root, &detail()).unwrap();
        assert_eq!(path, root.join("octo-hunk-pr1013"));

        let calls = git.runner.calls.borrow();
        assert_eq!(calls.len(), 3);

        // 1. gh repo clone owner/repo <repo_dir_absolute> -- --filter=blob:none
        assert_eq!(calls[0].0, "gh");
        let repo_arg = root.join("octo-hunk").to_string_lossy().to_string();
        assert_eq!(
            &calls[0].1[..6],
            &[
                "repo",
                "clone",
                "octo/hunk",
                repo_arg.as_str(),
                "--",
                "--filter=blob:none",
            ]
        );
        assert_eq!(calls[0].1[6], format!("cwd={}", root.display()));

        // 2. git fetch origin <head> <base>, in the clone.
        assert_eq!(calls[1].0, "git");
        assert_eq!(&calls[1].1[..4], &["fetch", "origin", HEAD_SHA, BASE_SHA]);
        assert_eq!(calls[1].1[4], format!("cwd={}", repo_arg));

        // 3. git worktree add --detach <wt> <head>, in the clone.
        let wt_arg = root.join("octo-hunk-pr1013").to_string_lossy().to_string();
        assert_eq!(calls[2].0, "git");
        assert_eq!(
            &calls[2].1[..5],
            &["worktree", "add", "--detach", wt_arg.as_str(), HEAD_SHA]
        );
        assert_eq!(calls[2].1[5], format!("cwd={}", repo_arg));
    }

    #[test]
    fn ensure_pr_moves_a_half_made_clone_aside_and_clones_again() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().to_path_buf();
        let repo_dir = root.join("octo-hunk");
        std::fs::create_dir_all(&repo_dir).unwrap();
        std::fs::write(repo_dir.join("leftover"), "x").unwrap();
        let git = LocalGit::new(
            FakeRunner::new()
                .with("gh", &["repo", "clone", "octo/hunk"], "")
                .with("git", &["fetch", "origin", HEAD_SHA, BASE_SHA], "")
                .with("git", &["worktree", "add", "--detach"], ""),
        );
        git.ensure_pr(&root, &detail()).unwrap();
        // The old folder is kept beside, not deleted; the clone ran.
        assert!(root.join("octo-hunk.stale-1").join("leftover").exists());
        assert_eq!(git.runner.calls.borrow()[0].1[..2], ["repo", "clone"]);
    }

    #[test]
    fn ensure_pr_replaces_a_folder_that_is_not_a_worktree() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().to_path_buf();
        std::fs::create_dir_all(root.join("octo-hunk").join(".git")).unwrap();
        // The PR's folder exists but has no `.git` link: no checkout in it.
        let wt = root.join("octo-hunk-pr1013");
        std::fs::create_dir_all(&wt).unwrap();
        let git = LocalGit::new(
            FakeRunner::new()
                .with("git", &["fetch", "origin", HEAD_SHA, BASE_SHA], "")
                .with("git", &["worktree", "add", "--detach"], ""),
        );
        git.ensure_pr(&root, &detail()).unwrap();
        assert!(root.join("octo-hunk-pr1013.stale-1").exists());
        let calls = git.runner.calls.borrow();
        assert!(
            !calls
                .iter()
                .any(|(_, a)| a.first().is_some_and(|s| s == "checkout"))
        );
        assert!(calls.iter().any(|(_, a)| a[..2] == ["worktree", "add"]));
    }

    #[test]
    fn ensure_pr_falls_back_to_the_pull_ref_when_sha_fetch_fails() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let repo_dir = root.join("octo-hunk");
        std::fs::create_dir_all(repo_dir.join(".git")).unwrap();
        let git = LocalGit::new(
            FakeRunner::new()
                .with("git", &["fetch", "origin", "refs/pull/1013/head"], "")
                .with("git", &["cat-file", "-e"], "")
                .with("git", &["worktree", "add", "--detach"], ""),
        );

        git.ensure_pr(root, &detail()).unwrap();

        let calls = git.runner.calls.borrow();
        // Failed SHA fetch, pull-ref fetch, two cat-file checks, worktree add.
        assert_eq!(calls.len(), 5);
        assert_eq!(&calls[0].1[..4], &["fetch", "origin", HEAD_SHA, BASE_SHA]);
        assert_eq!(
            &calls[1].1[..4],
            &["fetch", "origin", "refs/pull/1013/head", "main"]
        );
        let head_commit = format!("{HEAD_SHA}^{{commit}}");
        let base_commit = format!("{BASE_SHA}^{{commit}}");
        assert_eq!(&calls[2].1[..3], &["cat-file", "-e", head_commit.as_str()]);
        assert_eq!(&calls[3].1[..3], &["cat-file", "-e", base_commit.as_str()]);
        assert_eq!(
            &calls[4].1[..5],
            &[
                "worktree",
                "add",
                "--detach",
                root.join("octo-hunk-pr1013").to_string_lossy().as_ref(),
                HEAD_SHA,
            ]
        );
    }

    #[test]
    fn ensure_pr_checkouts_an_existing_worktree_detached_at_head() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let repo_dir = root.join("octo-hunk");
        std::fs::create_dir_all(repo_dir.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("octo-hunk-pr1013")).unwrap();
        // A real worktree has a `.git` file pointing at its clone.
        std::fs::write(root.join("octo-hunk-pr1013").join(".git"), "gitdir: x").unwrap();
        let git = LocalGit::new(
            FakeRunner::new()
                .with("git", &["fetch", "origin", HEAD_SHA, BASE_SHA], "")
                .with("git", &["checkout", "--detach"], ""),
        );

        let path = git.ensure_pr(root, &detail()).unwrap();
        assert_eq!(path, root.join("octo-hunk-pr1013"));

        let calls = git.runner.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert!(!calls.iter().any(|(_, a)| a.iter().any(|s| s == "clone")));
        assert_eq!(&calls[1].1[..3], &["checkout", "--detach", HEAD_SHA]);
        assert_eq!(
            calls[1].1[3],
            format!("cwd={}", root.join("octo-hunk-pr1013").display())
        );
    }

    #[test]
    fn pr_diff_uses_a_three_dot_range_as_one_argument() {
        let git = LocalGit::new(FakeRunner::new().with(
            "git",
            &["diff"],
            "--- a.txt\n+++ a.txt\n-two\n+TWO\n",
        ));
        let out = git.pr_diff(Path::new("/repo"), BASE_SHA, HEAD_SHA).unwrap();
        assert_eq!(out, "--- a.txt\n+++ a.txt\n-two\n+TWO\n");

        let calls = git.runner.calls.borrow();
        assert_eq!(calls.len(), 1);
        let args = &calls[0].1;
        let range = format!("{BASE_SHA}...{HEAD_SHA}");
        assert_eq!(
            &args[..6],
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--unified=3",
                range.as_str(),
                "--",
            ]
        );
        // The range is one argument, not two separate SHAs.
        assert_eq!(args.iter().filter(|a| a.contains("...")).count(), 1);
    }

    #[test]
    fn file_at_splits_lines_and_maps_missing_paths_to_none() {
        let git =
            LocalGit::new(FakeRunner::new().with("git", &["show", "abc:a.txt"], "one\ntwo\n"));
        let lines = git
            .file_at(Path::new("/repo"), "abc", "a.txt")
            .unwrap()
            .unwrap();
        assert_eq!(lines, vec!["one".to_string(), "two".to_string()]);
        assert_eq!(git.runner.calls.borrow()[0].1[1], "abc:a.txt");

        let missing = LocalGit::new(FailingRunner::new(
            "fatal: path 'gone.txt' does not exist in 'abc'",
        ));
        assert_eq!(
            missing
                .file_at(Path::new("/repo"), "abc", "gone.txt")
                .unwrap(),
            None
        );
        let on_disk = LocalGit::new(FailingRunner::new(
            "fatal: path 'x.txt' exists on disk, but not in 'abc'",
        ));
        assert_eq!(
            on_disk.file_at(Path::new("/repo"), "abc", "x.txt").unwrap(),
            None
        );

        let other = LocalGit::new(FailingRunner::new("fatal: not a git repository"));
        let err = other
            .file_at(Path::new("/repo"), "abc", "a.txt")
            .unwrap_err();
        assert!(err.to_string().contains("not a git repository"));
    }

    #[test]
    fn own_pr_approvals_become_comments() {
        let (eff, notice) = resolve_verdict(true, Verdict::Approve);
        assert_eq!(eff, EffectiveVerdict::Comment);
        assert!(notice.unwrap().contains("own pull request"));
        let (eff, notice) = resolve_verdict(false, Verdict::Approve);
        assert_eq!(eff, EffectiveVerdict::Approve);
        assert_eq!(notice, None);
        let (eff, _) = resolve_verdict(true, Verdict::RequestChanges);
        assert_eq!(eff, EffectiveVerdict::RequestChanges);
    }

    #[test]
    fn parses_check_runs_and_sorts_failures_first() {
        let v: serde_json::Value = serde_json::json!({
            "check_runs": [
                {"name": "Build", "status": "completed", "conclusion": "success",
                 "app": {"slug": "github-actions"},
                 "started_at": "2026-01-01T00:00:00Z", "completed_at": "2026-01-01T00:05:47Z"},
                {"name": "Lint", "status": "completed", "conclusion": "skipped",
                 "started_at": "2026-01-01T00:00:00Z", "completed_at": "2026-01-01T00:00:03Z"},
                {"name": "Test", "status": "completed", "conclusion": "failure",
                 "started_at": "2026-01-01T00:00:00Z", "completed_at": "2026-01-01T00:01:00Z"},
                {"name": "Docs", "status": "in_progress", "conclusion": null},
            ]
        });
        let runs = parse_check_runs(&v).unwrap();
        assert_eq!(runs[0].name, "Test");
        assert_eq!(runs[0].status, CheckStatus::Failed);
        assert_eq!(runs[1].status, CheckStatus::Pending);
        assert_eq!(runs[2].duration_secs, Some(347));
        assert_eq!(runs[3].status, CheckStatus::Skipped);
        let summary = ChecksSummary::of(&runs);
        assert_eq!(
            summary,
            ChecksSummary {
                passed: 1,
                skipped: 1,
                failed: 1,
                pending: 1
            }
        );
        assert!(!summary.all_passed());
        let ok = ChecksSummary::of(&runs[2..3]);
        assert!(ok.all_passed());
    }

    #[test]
    fn submits_approval_without_a_message_or_comments() {
        struct ReviewRunner;
        impl Runner for ReviewRunner {
            fn run(
                &self,
                _: &str,
                args: &[&str],
                _: Option<&Path>,
                stdin: Option<&[u8]>,
            ) -> Result<String, GitError> {
                if args.ends_with(&["--jq", ".head.sha"]) {
                    return Ok("a".into());
                }
                let payload: serde_json::Value = serde_json::from_slice(stdin.unwrap()).unwrap();
                assert_eq!(payload["commit_id"], "a");
                assert_eq!(payload["event"], "APPROVE");
                Ok("{}".into())
            }
        }
        let gh = GithubRest::new(ReviewRunner);
        let sent = gh
            .submit_review(&pr(), "a", false, Verdict::Approve, "", &[])
            .unwrap();
        assert_eq!(sent.event, "APPROVE");
    }

    #[test]
    fn rejects_stale_review_without_posting() {
        let gh = GithubRest::new(FakeRunner::new().with(
            "gh",
            &["api", "repos/octo/hunk/pulls/1013", "--jq", ".head.sha"],
            "b",
        ));
        let err = gh
            .submit_review(&pr(), "a", false, Verdict::Approve, "", &[])
            .unwrap_err();
        assert!(matches!(err, GitError::Rejected(_)));
        assert_eq!(gh.runner.calls.borrow().len(), 1);
    }

    #[test]
    fn rejects_empty_review_before_network() {
        let gh = GithubRest::new(FakeRunner::new());
        for (own_pr, verdict) in [
            (false, Verdict::Comment),
            (false, Verdict::RequestChanges),
            (true, Verdict::Approve),
        ] {
            let err = gh
                .submit_review(&pr(), "a", own_pr, verdict, "  ", &[])
                .unwrap_err();
            assert!(matches!(err, GitError::Rejected(_)));
        }
        assert!(gh.runner.calls.borrow().is_empty());
    }

    #[test]
    fn rfc3339_math() {
        assert_eq!(
            rfc3339_diff_secs("2026-01-01T00:00:00Z", "2026-01-01T00:05:47Z"),
            Some(347)
        );
        assert_eq!(
            rfc3339_diff_secs("2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"),
            Some(0)
        );
        assert_eq!(rfc3339_diff_secs("bad", "2026-01-01T00:00:00Z"), None);
        assert_eq!(
            rfc3339_diff_secs("2026-01-01T00:01:00Z", "2026-01-01T00:00:00Z"),
            None
        );
    }
}
