//! M-git: local checkout management, hunk stability, CI checks, review submission.
//!
//! Seams (CONTRACT.md): `ensure_checkout(pr) -> path`, `hunks(pr, sha)` (raw
//! patch fetch + [`retain_approvals`]; Hunk parsing itself lives in M-diff),
//! `submit_review(pr, verdict, held)`, `checks(pr)`.
//!
//! Adapters: [`LocalGit`] shells out to the `git` CLI, [`GithubRest`] shells
//! out to the `gh` CLI (auth via `gh auth token`, no token handling here).
//! All process execution goes through [`Runner`] so tests use [`FakeRunner`]
//! and never touch the network or disk. This crate has no HTTP/client deps.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Canonical hunk id: `sha1(path | old_start,count | new_start,count | norm_lines)`.
/// Computed by M-diff; here it is an opaque string used only for equality.
pub type HunkId = String;

// ---------------------------------------------------------------------------
// PR reference
// ---------------------------------------------------------------------------

/// Which pull request we are operating on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrRef {
    pub owner: String,
    pub repo: String,
    pub number: u64,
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
        let mut cmd = Command::new(prog);
        cmd.args(args);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        if stdin.is_some() {
            cmd.stdin(Stdio::piped());
        }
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
        workspace_root.join(format!("{}-{}", pr.owner, pr.repo))
    }

    /// `<root>/<owner>-<repo>-pr<N>` — the detached worktree for this PR.
    pub fn worktree_dir(&self, workspace_root: &Path, pr: &PrRef) -> PathBuf {
        workspace_root.join(format!("{}-{}-pr{}", pr.owner, pr.repo, pr.number))
    }

    fn git(&self, args: &[&str], cwd: Option<&Path>) -> Result<String, GitError> {
        self.runner.run(&self.git_bin, args, cwd, None)
    }

    /// Ensure the repo is cloned, the PR head is fetched, and a detached
    /// worktree at the head SHA exists. Returns the worktree path.
    pub fn ensure_checkout(
        &self,
        workspace_root: &Path,
        pr: &PrRef,
    ) -> Result<PathBuf, GitError> {
        let repo_dir = self.repo_dir(workspace_root, pr);
        if !repo_dir.join(".git").exists() {
            let url = pr.repo_url();
            let repo_str = repo_dir.to_string_lossy().to_string();
            self.git(
                &["clone", url.as_str(), repo_str.as_str()],
                Some(workspace_root),
            )?;
        }
        let fetch_ref = pr.fetch_ref();
        self.git(&["fetch", "origin", fetch_ref.as_str()], Some(&repo_dir))?;
        let sha = self.git(&["rev-parse", "FETCH_HEAD"], Some(&repo_dir))?;
        let worktree = self.worktree_dir(workspace_root, pr);
        if !worktree.exists() {
            let wt_str = worktree.to_string_lossy().to_string();
            self.git(
                &["worktree", "add", "--detach", wt_str.as_str(), sha.as_str()],
                Some(&repo_dir),
            )?;
        } else {
            self.git(&["checkout", "--detach", sha.as_str()], Some(&worktree))?;
        }
        Ok(worktree)
    }

    /// Raw unified patch of the PR head vs its merge base (feeds M-diff).
    pub fn fetch_patch(&self, repo_dir: &Path, base: &str, head: &str) -> Result<String, GitError> {
        self.git(
            &["diff", "--unified=3", base, head, "--"],
            Some(repo_dir),
        )
    }
}

// ---------------------------------------------------------------------------
// Hunk stability: approvals survive re-fetch unless the hunk changed
// ---------------------------------------------------------------------------

/// Keep stored approvals whose hunk id still exists in the fresh hunk list.
pub fn retain_approvals(previous: &HashSet<HunkId>, current: &[HunkId]) -> HashSet<HunkId> {
    let fresh: HashSet<&HunkId> = current.iter().collect();
    previous
        .iter()
        .filter(|id| fresh.contains(id))
        .cloned()
        .collect()
}

/// Split the fresh hunk list into still-approved (`kept`) and new/changed (`reset`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HunkChurn {
    pub kept: Vec<HunkId>,
    pub reset: Vec<HunkId>,
}

pub fn classify_hunks(previous: &HashSet<HunkId>, current: &[HunkId]) -> HunkChurn {
    let (mut kept, mut reset) = (Vec::new(), Vec::new());
    for id in current {
        if previous.contains(id) {
            kept.push(id.clone());
        } else {
            reset.push(id.clone());
        }
    }
    HunkChurn { kept, reset }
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

impl Verdict {
    fn event(self) -> &'static str {
        match self {
            Verdict::Approve => "APPROVE",
            Verdict::RequestChanges => "REQUEST_CHANGES",
            Verdict::Comment => "COMMENT",
        }
    }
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
            Some("This is your own pull request, so GitHub takes a comment from you but no approval."),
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
        let mut args = vec!["api", endpoint];
        let owned: Vec<String> = fields
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        let refs: Vec<&str> = owned.iter().map(|s| s.as_str()).collect();
        args.extend(refs);
        self.runner.run("gh", &args, None, None)
    }

    /// Head SHA of the PR (`refs/pull/N/head`).
    pub fn head_sha(&self, pr: &PrRef) -> Result<String, GitError> {
        let out = self.api(
            &format!("repos/{}/{}/pulls/{}", pr.owner, pr.repo, pr.number),
            &[("jq", ".head.sha")],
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
    /// as one GitHub review. Empty body + no comments is rejected client-side.
    pub fn submit_review(
        &self,
        pr: &PrRef,
        is_own_pr: bool,
        verdict: Verdict,
        body: &str,
        comments: &[ReviewComment],
    ) -> Result<SubmittedReview, GitError> {
        if body.trim().is_empty() && comments.is_empty() {
            return Err(GitError::Rejected(
                "nothing to submit: empty verdict text and no comments".to_string(),
            ));
        }
        let (effective, notice) = resolve_verdict(is_own_pr, verdict);
        let payload = serde_json::json!({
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

    /// Post one inline comment immediately ("Comment now" path).
    pub fn post_inline_comment(
        &self,
        pr: &PrRef,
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
        self.api(
            endpoint.as_str(),
            &[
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pr() -> PrRef {
        PrRef::new("octo", "hunk", 1013)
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

    #[test]
    fn ensure_checkout_clones_fetches_and_adds_worktree() {
        let missing_root = std::env::temp_dir().join(format!(
            "triag-test-{}-missing",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&missing_root);
        let git = LocalGit::new(
            FakeRunner::new()
                .with("git", &["clone"], "cloned")
                .with("git", &["fetch"], "")
                .with("git", &["rev-parse"], "abc123\n")
                .with("git", &["worktree"], ""),
        );
        let path = git.ensure_checkout(&missing_root, &pr()).unwrap();
        assert_eq!(path, missing_root.join("octo-hunk-pr1013"));
        let calls = git.runner.calls.borrow();
        let progs: Vec<&str> = calls.iter().map(|(p, _)| p.as_str()).collect();
        assert!(progs.contains(&"git"));
        assert!(calls.iter().any(|(_, a)| a.iter().any(|s| s == "clone")));
        assert!(calls
            .iter()
            .any(|(_, a)| a.iter().any(|s| s == "refs/pull/1013/head")));
    }

    #[test]
    fn ensure_checkout_reuses_existing_worktree() {
        let root = std::env::temp_dir().join(format!("triag-test-{}", std::process::id()));
        let wt = root.join("octo-hunk-pr1013");
        std::fs::create_dir_all(&wt).unwrap();
        let git = LocalGit::new(
            FakeRunner::new()
                .with("git", &["fetch"], "")
                .with("git", &["rev-parse"], "abc123")
                .with("git", &["checkout"], ""),
        );
        // Repo dir exists with .git so no clone runs.
        std::fs::create_dir_all(root.join("octo-hunk").join(".git")).unwrap();
        let path = git.ensure_checkout(&root, &pr()).unwrap();
        assert_eq!(path, wt);
        let calls = git.runner.calls.borrow();
        assert!(calls.iter().any(|(_, a)| a.iter().any(|s| s == "--detach")));
        assert!(!calls.iter().any(|(_, a)| a.iter().any(|s| s == "clone")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn approvals_survive_refetch_only_for_unchanged_hunks() {
        let prev: HashSet<HunkId> =
            ["a".to_string(), "b".to_string()].into_iter().collect();
        let current = vec!["b".to_string(), "c".to_string()];
        let kept = retain_approvals(&prev, &current);
        assert_eq!(kept, ["b".to_string()].into_iter().collect());
        let churn = classify_hunks(&prev, &current);
        assert_eq!(churn.kept, vec!["b".to_string()]);
        assert_eq!(churn.reset, vec!["c".to_string()]);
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
    fn rejects_empty_review_before_network() {
        let gh = GithubRest::new(FakeRunner::new());
        let err = gh
            .submit_review(&pr(), false, Verdict::Comment, "  ", &[])
            .unwrap_err();
        assert!(matches!(err, GitError::Rejected(_)));
        assert!(gh.runner.calls.borrow().is_empty());
    }

    #[test]
    fn rfc3339_math() {
        assert_eq!(
            rfc3339_diff_secs("2026-01-01T00:00:00Z", "2026-01-01T00:05:47Z"),
            Some(347)
        );
        assert_eq!(rfc3339_diff_secs("2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339_diff_secs("bad", "2026-01-01T00:00:00Z"), None);
        assert_eq!(
            rfc3339_diff_secs("2026-01-01T00:01:00Z", "2026-01-01T00:00:00Z"),
            None
        );
    }
}
