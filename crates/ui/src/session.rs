//! Local review session: diff from a git checkout, fallback plan, persistence.
//! No network and no agent: everything here works offline (MVP).

use diff::{Hunk, HunkContext, HunkId, Lang, Line, LineKind, ParsedFile};
use shell::SyntaxRole;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use std::rc::Rc;

/// Changed-token byte ranges for each line of a hunk.
pub type WordSpans = Vec<Vec<Range<usize>>>;

pub struct StepInfo {
    pub title: String,
    pub instruction: String,
    /// Indices into `Session::hunks`, in review order.
    pub hunks: Vec<usize>,
}

pub struct Session {
    /// Whether `steps` come from the agent (else one step per file).
    pub planned_by_agent: bool,
    /// Hunks the plan collapsed under a category ("Low risk").
    categories: HashMap<usize, String>,
    /// The agent's inline notes (shown by T-072).
    pub notes: Vec<agent::Note>,
    /// The agent's intro to the PR (T-114); empty without one.
    pub summary: String,
    pub repo: PathBuf,
    pub repo_name: String,
    pub branch: String,
    /// Human description of what is being diffed.
    pub target: String,
    pub hunks: Vec<Hunk>,
    pub steps: Vec<StepInfo>,
    pub store: Option<Rc<store::Store>>,
    pub key: String,
    /// The GitHub PR under review (`None` for local and demo reviews).
    pub pr: Option<git::PrDetail>,
    /// The revision of the diff's old side; `None` without a repository (demo).
    pub base: Option<String>,
    files: RefCell<HashMap<String, Rc<Vec<String>>>>,
    parsed: RefCell<HashMap<String, Option<Rc<ParsedFile>>>>,
    old_parsed: RefCell<HashMap<String, Option<Rc<ParsedFile>>>>,
    /// Changed-token spans per hunk line (T-012), computed once per hunk.
    words: RefCell<HashMap<usize, Rc<WordSpans>>>,
    /// Changed lines that were on screen (T-041), loaded on first use.
    seen: RefCell<Option<HashSet<(String, u32)>>>,
    /// Per hunk, the nearest other hunks of its file (computed once).
    neighbors: Vec<Neighbors>,
    /// `context` per hunk, computed once (T-092).
    contexts: RefCell<HashMap<usize, Option<HunkContext>>>,
    /// The PR's importance, read from the store once (T-110).
    importance: std::cell::Cell<Option<agent::style::Importance>>,
}

/// The nearest other hunks of a hunk's file, in new-side lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Neighbors {
    /// Last line of the closest hunk above, if any.
    pub above: Option<u32>,
    /// First line of the closest hunk below, if any.
    pub below: Option<u32>,
}

/// [`Neighbors`] for every hunk; quadratic only within one file.
fn neighbors(hunks: &[Hunk]) -> Vec<Neighbors> {
    let mut by_path: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, h) in hunks.iter().enumerate() {
        by_path.entry(h.path.as_str()).or_default().push(i);
    }
    let mut out = vec![Neighbors::default(); hunks.len()];
    for ids in by_path.values() {
        for &i in ids {
            let h = &hunks[i];
            let others = ids.iter().filter(|&&o| o != i).map(|&o| &hunks[o]);
            out[i] = Neighbors {
                above: others
                    .clone()
                    .filter(|o| o.new.end <= h.new.start)
                    .map(|o| o.new.end.saturating_sub(1))
                    .max(),
                below: others
                    .filter(|o| o.new.start >= h.new.end)
                    .map(|o| o.new.start)
                    .min(),
            };
        }
    }
    out
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = shell::platform::command("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

impl Session {
    /// With an explicit base, diff committed changes. Otherwise compare the
    /// working tree against the branch's merge base with main/master, or HEAD.
    pub fn load(repo: &Path, base: Option<&str>) -> Result<Self, String> {
        let repo = repo
            .canonicalize()
            .map(shell::platform::simplify)
            .map_err(|e| format!("{}: {e}", repo.display()))?;
        let root = git(&repo, &["rev-parse", "--show-toplevel"])
            .map_err(|err| format!("{}: {err}", repo.display()))?;
        let repo = PathBuf::from(root.trim_end_matches(['\r', '\n']));
        let branch = git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
            .unwrap_or_default()
            .trim()
            .to_string();
        let (target, scope, base, raw) = if let Some(b) = base {
            let range = format!("{b}...HEAD");
            let raw = git(&repo, &["diff", "--no-color", &range, "--"])?;
            let base = git(&repo, &["merge-base", b, "HEAD"])?;
            (range.clone(), range, base, raw)
        } else {
            let branch_base = ["main", "master"]
                .into_iter()
                .filter(|_| !matches!(branch.as_str(), "main" | "master"))
                .find_map(|b| {
                    git(&repo, &["merge-base", b, "HEAD"])
                        .ok()
                        .map(|rev| (b, rev))
                });
            let (target, scope, base) = match branch_base {
                Some((b, rev)) => (format!("{b} → working tree"), format!("{b}...HEAD"), rev),
                None => ("uncommitted".into(), "uncommitted".into(), "HEAD".into()),
            };
            let raw = git(&repo, &["diff", "--no-color", base.trim(), "--"])?;
            (target, scope, base, raw)
        };
        let repo_name = repo
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let hunks = diff::parse_unified_diff(&raw);
        // Progress lives in the app's own database, keyed by the repository's
        // full path (review 2026-12-06, SEC-12): a database inside the
        // reviewed repository's `.git` could have been written by someone
        // else, and two repositories with the same name kept apart.
        let store = app_store();
        let key = local_key(&repo, &scope);
        Ok(Self {
            base: Some(base.trim().into()),
            ..Self::from_hunks(repo, repo_name, branch, target, hunks, store, key)
        })
    }

    /// A GitHub PR checked out at `worktree` (its head), with `hunks` from
    /// `git diff base...head`. Progress lives in the app database under the
    /// PR's key, so it survives re-cloning.
    pub fn from_pr(worktree: PathBuf, detail: &git::PrDetail, hunks: Vec<Hunk>) -> Self {
        let store = app_store();
        let key = store::pr_key(&detail.pr.owner, &detail.pr.repo, detail.pr.number);
        let base = git(
            &worktree,
            &[
                "merge-base",
                detail.base_sha.as_str(),
                detail.head_sha.as_str(),
            ],
        )
        .map(|b| b.trim().to_string())
        .ok()
        .or_else(|| Some(detail.base_sha.clone()));
        Self {
            pr: Some(detail.clone()),
            base,
            ..Self::from_hunks(
                worktree,
                detail.pr.repo.clone(),
                detail.title.clone(),
                format!("{} ← {}", detail.base_ref, detail.head_ref),
                hunks,
                store,
                key,
            )
        }
    }

    /// No local review (started outside a repo, or with nothing changed).
    pub fn empty() -> Self {
        Self::from_hunks(
            PathBuf::new(),
            String::new(),
            String::new(),
            String::new(),
            Vec::new(),
            None,
            "none".into(),
        )
    }

    /// Built-in sample so the app is explorable without a repo (`--demo`).
    pub fn demo() -> Self {
        let hunks = diff::parse_unified_diff(crate::demo::DIFF);
        Self::from_hunks(
            PathBuf::new(),
            "demo".into(),
            "demo".into(),
            "sample diff".into(),
            hunks,
            None,
            "demo".into(),
        )
    }

    fn from_hunks(
        repo: PathBuf,
        repo_name: String,
        branch: String,
        target: String,
        hunks: Vec<Hunk>,
        store: Option<store::Store>,
        key: String,
    ) -> Self {
        let mut s = Self {
            neighbors: neighbors(&hunks),
            contexts: Default::default(),
            importance: Default::default(),
            repo,
            repo_name,
            branch,
            target,
            hunks,
            store: store.map(Rc::new),
            key,
            pr: None,
            base: None,
            steps: Vec::new(),
            planned_by_agent: false,
            categories: HashMap::new(),
            notes: Vec::new(),
            summary: String::new(),
            files: Default::default(),
            parsed: Default::default(),
            old_parsed: Default::default(),
            words: Default::default(),
            seen: Default::default(),
        };
        let plan = agent::fallback_plan(&s.plan_request());
        s.apply_plan(&plan, false);
        s
    }

    /// What the agent plans from: the title, the description and every
    /// hunk with its diff (T-071).
    pub fn plan_request(&self) -> agent::PlanRequest {
        agent::PlanRequest {
            pr_title: self
                .pr
                .as_ref()
                .map_or_else(|| self.branch.clone(), |d| d.title.clone()),
            pr_body: self.pr.as_ref().map(|d| d.body.clone()).unwrap_or_default(),
            hunks: self
                .hunks
                .iter()
                .map(|h| agent::HunkRef {
                    id: h.id.0.clone(),
                    path: h.path.clone(),
                    // `+  128| text`: the file line number (new side, old side
                    // for deletions) so notes can point at real lines.
                    diff: h
                        .lines
                        .iter()
                        .map(|l| {
                            let (mark, no) = match l.kind {
                                LineKind::Add => ('+', l.new_no),
                                LineKind::Del => ('-', l.old_no),
                                LineKind::Context => (' ', l.new_no),
                            };
                            format!("{mark}{:>5}| {}", no.unwrap_or(0), l.text)
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                })
                .collect(),
            guidance: self.review_style().plan_rules(),
        }
    }

    /// How important the reviewer marked this review (T-110).
    pub fn importance(&self) -> agent::style::Importance {
        if let Some(i) = self.importance.get() {
            return i;
        }
        let i = self
            .store
            .as_ref()
            .and_then(|st| st.importance_get(&self.key).ok().flatten())
            .map_or_else(Default::default, |s| agent::style::Importance::parse(&s));
        self.importance.set(Some(i));
        i
    }

    pub fn set_importance(&self, importance: agent::style::Importance) {
        self.importance.set(Some(importance));
        if let Some(st) = &self.store {
            let _ = st.importance_put(&self.key, &importance.label().to_ascii_lowercase());
        }
    }

    /// The settings' review style, raised by this PR's importance.
    pub fn review_style(&self) -> agent::style::ReviewStyle {
        crate::settings::review_style().for_pr(self.importance())
    }

    /// Use `plan` for the steps, categories and notes. `by_agent` marks a
    /// real plan (vs. the one-step-per-file fallback).
    pub fn apply_plan(&mut self, plan: &agent::Plan, by_agent: bool) {
        let index: HashMap<&str, usize> = self
            .hunks
            .iter()
            .enumerate()
            .map(|(i, h)| (h.id.0.as_str(), i))
            .collect();
        self.steps = plan
            .steps
            .iter()
            .map(|st| StepInfo {
                title: st.title.clone(),
                instruction: st.instruction.clone(),
                hunks: st
                    .hunks
                    .iter()
                    .filter_map(|h| index.get(h.id.as_str()).copied())
                    .collect(),
            })
            .filter(|st| !st.hunks.is_empty())
            .collect();
        self.categories = plan
            .steps
            .iter()
            .flat_map(|st| &st.hunks)
            .filter_map(|h| {
                let i = *index.get(h.id.as_str())?;
                Some((i, h.category.clone()?))
            })
            .collect();
        self.notes = plan.notes.clone();
        if crate::worst::enabled() {
            crate::worst::plan(&mut self.steps, &mut self.notes);
        }
        self.summary = plan.summary.clone();
        if crate::worst::enabled() {
            self.summary = crate::worst::summary();
        }
        self.planned_by_agent = by_agent;
    }

    /// Where an agent note sits: the hunk index and the line index in it.
    /// Match the exact file line on the note's side.
    pub fn note_pos(&self, n: &agent::Note) -> Option<(usize, usize)> {
        let i = self.hunks.iter().position(|h| h.id.0 == n.hunk_id)?;
        let lines = &self.hunks[i].lines;
        let line = lines
            .iter()
            .position(|l| draft_anchor(l) == Some((n.line.side.as_str(), n.line.number)))?;
        Some((i, line))
    }

    /// Hide or show note `i`; saved with the cached plan, so it stays so.
    pub fn set_note_hidden(&mut self, i: usize, hidden: bool) {
        match self.notes.get_mut(i) {
            Some(n) if n.hidden != hidden => n.hidden = hidden,
            _ => return,
        }
        if let Some(mut plan) = self.cached_plan() {
            plan.notes = self.notes.clone();
            self.cache_plan(&plan);
        }
    }

    /// The agent's plan for this exact diff, if one was cached.
    pub fn cached_plan(&self) -> Option<agent::Plan> {
        let key = agent::planning::plan_key(&self.plan_request());
        let json = self
            .store
            .as_ref()?
            .plan_cache_get(&self.key, &key)
            .ok()??;
        serde_json::from_str(&json).ok()
    }

    /// Remember the agent's plan for this diff.
    pub fn cache_plan(&self, plan: &agent::Plan) {
        let key = agent::planning::plan_key(&self.plan_request());
        if let (Some(st), Ok(json)) = (&self.store, serde_json::to_string(plan)) {
            let _ = st.plan_cache_put(&self.key, &key, &json);
        }
    }

    /// Lines of `path` in the working tree (cached). Empty when unreadable/demo.
    pub fn file(&self, path: &str) -> Rc<Vec<String>> {
        self.files
            .borrow_mut()
            .entry(path.to_string())
            .or_insert_with(|| {
                Rc::new(
                    read_inside(&self.repo, path)
                        .map(|s| s.lines().map(String::from).collect())
                        .unwrap_or_default(),
                )
            })
            .clone()
    }

    /// The file parsed with tree-sitter (cached); `None` for unsupported
    /// languages or unreadable files.
    pub fn parsed(&self, path: &str) -> Option<Rc<ParsedFile>> {
        if let Some(cached) = self.parsed.borrow().get(path) {
            return cached.clone();
        }
        let parsed = Lang::from_path(path).and_then(|lang| {
            let lines = self.file(path);
            if lines.is_empty() {
                return None;
            }
            ParsedFile::parse(lang, &(lines.join("\n") + "\n")).map(Rc::new)
        });
        self.parsed
            .borrow_mut()
            .insert(path.to_string(), parsed.clone());
        parsed
    }

    /// The old side of `path` (at `base`) parsed with tree-sitter (cached);
    /// `None` for unsupported languages, new files and the demo.
    pub fn old_parsed(&self, path: &str) -> Option<Rc<ParsedFile>> {
        if let Some(cached) = self.old_parsed.borrow().get(path) {
            return cached.clone();
        }
        let parsed = Lang::from_path(path).and_then(|lang| {
            let base = self.base.as_deref()?;
            let source = git(&self.repo, &["show", &format!("{base}:{path}")]).ok()?;
            ParsedFile::parse(lang, &source).map(Rc::new)
        });
        self.old_parsed
            .borrow_mut()
            .insert(path.to_string(), parsed.clone());
        parsed
    }

    /// Syntax spans of one diff line: deleted lines from the old file, the
    /// rest from the new one. Empty when the parsed line differs from the
    /// diff's text (a stale checkout) or the language is unsupported.
    pub fn line_syntax(&self, path: &str, line: &Line) -> Vec<(Range<usize>, SyntaxRole)> {
        let (file, no) = match line.kind {
            LineKind::Del => (self.old_parsed(path), line.old_no),
            _ => (self.parsed(path), line.new_no),
        };
        let (Some(file), Some(no)) = (file, no) else {
            return Vec::new();
        };
        let Some(i) = (no as usize).checked_sub(1) else {
            return Vec::new();
        };
        if file.line(i) != line.text {
            return Vec::new();
        }
        file.highlights()
            .get(i)
            .map(|spans| spans.iter().map(|s| (s.start..s.end, s.role)).collect())
            .unwrap_or_default()
    }

    /// The seen-lines key of a changed diff line: new-side lines by path and
    /// number, deleted lines under `path#old`. Context lines have none.
    pub fn seen_key(path: &str, line: &Line) -> Option<(String, u32)> {
        match line.kind {
            LineKind::Add => Some((path.to_string(), line.new_no?)),
            LineKind::Del => Some((format!("{path}#old"), line.old_no?)),
            LineKind::Context => None,
        }
    }

    fn with_seen<T>(&self, f: impl FnOnce(&mut HashSet<(String, u32)>) -> T) -> T {
        let mut seen = self.seen.borrow_mut();
        let set = seen.get_or_insert_with(|| {
            self.store
                .as_ref()
                .and_then(|st| st.seen_lines(&self.key).ok())
                .unwrap_or_default()
                .into_iter()
                .collect()
        });
        f(set)
    }

    /// Whether this changed line has been on screen.
    /// Remember these changed lines as seen; only new ones reach the store.
    pub fn mark_seen<'a>(&self, lines: impl IntoIterator<Item = (&'a str, &'a Line)>) {
        let fresh: Vec<(String, u32)> = self.with_seen(|set| {
            lines
                .into_iter()
                .filter_map(|(path, l)| Self::seen_key(path, l))
                .filter(|k| set.insert(k.clone()))
                .collect()
        });
        if let (Some(store), false) = (&self.store, fresh.is_empty()) {
            let refs: Vec<(&str, u32)> = fresh.iter().map(|(p, n)| (p.as_str(), *n)).collect();
            let _ = store.mark_seen_batch(&self.key, &refs);
        }
    }

    /// Comments held for the review (T-080), oldest first.
    pub fn drafts(&self) -> Vec<store::Draft> {
        self.store
            .as_ref()
            .and_then(|st| st.drafts(&self.key).ok())
            .unwrap_or_default()
    }

    /// Hold a comment on `line` of hunk `i` for the review.
    pub fn add_draft(&self, i: usize, line: &Line, text: &str) -> Result<(), String> {
        let store = self.store.as_ref().ok_or("this review has no store")?;
        let (side, no) = draft_anchor(line).ok_or("this line has no number")?;
        store
            .save_draft(
                &self.key,
                &store::Draft {
                    id: None,
                    hunk_id: self.hunks[i].id.0.clone(),
                    side: side.into(),
                    line: no,
                    text: text.to_string(),
                    via: "composer".into(),
                },
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Drop held comments (after submitting or handing them to an agent).
    pub fn clear_drafts(&self) {
        if let Some(st) = &self.store {
            for d in self.drafts() {
                if let Some(id) = d.id {
                    let _ = st.delete_draft(&self.key, id);
                }
            }
        }
    }

    /// The hunk and line index showing line `no` of `path` on `side`
    /// (`"old"` / `"new"`), if the diff shows it.
    pub fn line_at(&self, path: &str, side: &str, no: u32) -> Option<(usize, usize)> {
        self.hunks.iter().enumerate().find_map(|(i, h)| {
            (h.path == path)
                .then(|| {
                    h.lines
                        .iter()
                        .position(|l| draft_anchor(l) == Some((side, no)))
                })
                .flatten()
                .map(|k| (i, k))
        })
    }

    /// Where a held comment sits: the hunk index and the line index in it.
    pub fn draft_pos(&self, d: &store::Draft) -> Option<(usize, usize)> {
        let i = self.hunks.iter().position(|h| h.id.0 == d.hunk_id)?;
        let k = self.hunks[i]
            .lines
            .iter()
            .position(|l| draft_anchor(l) == Some((d.side.as_str(), d.line)))?;
        Some((i, k))
    }

    /// Changed-token spans for each line of hunk `i` (cached).
    pub fn word_spans(&self, i: usize) -> Rc<WordSpans> {
        if let Some(cached) = self.words.borrow().get(&i) {
            return cached.clone();
        }
        let h = &self.hunks[i];
        let (old, new) = (self.old_parsed(&h.path), self.parsed(&h.path));
        let spans: Rc<WordSpans> = Rc::new(
            diff::intra_line_spans(h, old.as_deref(), new.as_deref())
                .into_iter()
                .map(|line| line.into_iter().map(|s| s.start..s.end).collect())
                .collect(),
        );
        self.words.borrow_mut().insert(i, spans.clone());
        spans
    }

    /// Function context of hunk `i` (C.3a): extend to a near signature, or
    /// show a scope row for a far one. Deleted files use the old side.
    pub fn context(&self, i: usize) -> Option<HunkContext> {
        if let Some(c) = self.contexts.borrow().get(&i) {
            return c.clone();
        }
        let h = &self.hunks[i];
        let file = self.parsed(&h.path);
        let old = file.is_none().then(|| self.old_parsed(&h.path)).flatten();
        let c = diff::hunk_context(h, file.as_deref(), old.as_deref());
        self.contexts.borrow_mut().insert(i, c.clone());
        c
    }

    /// The nearest other hunks of hunk `i`'s file.
    pub fn neighbors(&self, i: usize) -> Neighbors {
        self.neighbors[i]
    }

    /// Hunks that touch nothing but imports/blank lines are "Low risk" (collapsed by default).
    /// The category a hunk is folded under: the agent's, or for the
    /// fallback plan "Low risk" when it only touches imports.
    pub fn category(&self, hunk: usize) -> Option<&str> {
        if self.planned_by_agent {
            return self.categories.get(&hunk).map(String::as_str);
        }
        let h = &self.hunks[hunk];
        let changed: Vec<_> = h
            .lines
            .iter()
            .filter(|l| l.kind != LineKind::Context)
            .collect();
        let plumbing = !changed.is_empty()
            && changed.iter().all(|l| {
                let t = l.text.trim();
                t.is_empty()
                    || t.starts_with("use ")
                    || t.starts_with("import ")
                    || t.starts_with("from ")
                    || t.starts_with("mod ")
                    || t.starts_with("#include")
            });
        plumbing.then_some("Low risk")
    }

    pub fn approvals(&self) -> std::collections::HashSet<HunkId> {
        let Some(s) = &self.store else {
            return Default::default();
        };
        // Approvals survive re-fetch: unchanged hunks keep theirs, shifted
        // but unchanged hunks get theirs moved (D7), changed ones are reset.
        let current: Vec<(HunkId, String)> = self
            .hunks
            .iter()
            .map(|h| (h.id.clone(), diff::content_key(h)))
            .collect();
        if let Ok(previous) = s.approval_keys(&self.key) {
            let previous: Vec<(HunkId, Option<String>)> = previous
                .into_iter()
                .map(|(id, key)| (HunkId(id), key))
                .collect();
            let plan = diff::rematch(&previous, &current);
            let moved: Vec<(String, String)> = plan
                .moved
                .into_iter()
                .map(|(old, new)| (old.0, new.0))
                .collect();
            let dropped: Vec<String> = plan.dropped.into_iter().map(|id| id.0).collect();
            let _ = s.apply_rematch(&self.key, &moved, &dropped);
        }
        s.approvals(&self.key)
            .unwrap_or_default()
            .into_iter()
            .map(HunkId)
            .collect()
    }

    pub fn set_approved(&self, id: &HunkId, on: bool) {
        if let Some(s) = &self.store {
            let key = self
                .hunks
                .iter()
                .find(|h| &h.id == id)
                .map(diff::content_key);
            let _ = if on {
                match key {
                    Some(key) => s.approve_keyed(&self.key, &id.0, &key),
                    None => s.approve(&self.key, &id.0),
                }
            } else {
                s.unapprove(&self.key, &id.0)
            };
        }
    }

    pub fn save_step(&self, step: usize) {
        if let Some(s) = &self.store {
            let _ = s.cursor_put(&self.key, step as u32, None);
        }
    }

    pub fn saved_step(&self) -> usize {
        self.store
            .as_ref()
            .and_then(|s| s.cursor_get(&self.key).ok().flatten())
            .map_or(0, |c| c.step as usize)
    }
}

/// Which side and number a comment on `line` anchors to (GitHub's LEFT for
/// deleted lines, RIGHT otherwise).
pub fn draft_anchor(line: &Line) -> Option<(&'static str, u32)> {
    match line.kind {
        LineKind::Del => Some(("old", line.old_no?)),
        _ => Some(("new", line.new_no?)),
    }
}

/// Create the app's folder readable by this user only (0700 off Windows):
/// it holds drafts, chats with the agent, cached PRs and the agent command.
/// Everything the app saves lives under it, so the folder's mode covers them.
pub fn secure_app_dir() {
    let Some(dir) = app_support_dir() else {
        return;
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("review: could not create {}: {e}", dir.display());
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let private = std::fs::Permissions::from_mode(0o700);
        if let Err(e) = std::fs::set_permissions(&dir, private) {
            eprintln!("review: could not make {} private: {e}", dir.display());
        }
    }
}

/// The largest file shown from the working tree (a minified bundle or a
/// data file in a PR would only slow the view down).
const MAX_FILE: u64 = 8 * 1024 * 1024;

/// `path` of the working tree at `repo`, only when it is a regular file that
/// really lies inside `repo` (review 2026-12-06, SEC-9): a PR can add a
/// symlink such as `notes.txt -> ~/.ssh/id_ed25519`, and what this returns is
/// drawn on screen and can be sent to the agent.
fn read_inside(repo: &Path, path: &str) -> Option<String> {
    let root = repo.canonicalize().ok()?;
    let full = repo.join(path).canonicalize().ok()?;
    if !full.starts_with(&root) {
        return None;
    }
    let meta = std::fs::metadata(&full).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    std::fs::read_to_string(full).ok()
}

/// The app's database of review progress (`review.db` in the app folder).
fn app_store() -> Option<store::Store> {
    let d = app_support_dir()?;
    std::fs::create_dir_all(&d).ok()?;
    store::Store::open(d.join("review.db")).ok()
}

/// Forget the saved progress of every local review of `repo` (the sandbox's
/// reset).
pub fn forget_local(repo: &Path) {
    if let Some(s) = app_store() {
        let prefix = local_key(repo, "");
        if let Err(e) = s.forget(&prefix) {
            eprintln!(
                "review: could not forget the progress of {}: {e}",
                repo.display()
            );
        }
    }
}

/// A local review's key: `local/<full path>#0@<scope>`. The `local/` prefix
/// marks it as the local review (`open.rs` keeps it aside while a PR is open).
fn local_key(repo: &Path, scope: &str) -> String {
    let full = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    store::pr_key("local", &full.to_string_lossy(), 0) + &format!("@{scope}")
}

/// The app's folder (`shell::platform::data_dir`; `$REVIEW_HOME` overrides it).
pub fn app_support_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("REVIEW_HOME") {
        return Some(PathBuf::from(dir));
    }
    // Tests never touch the user's real files.
    #[cfg(test)]
    {
        static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        Some(
            DIR.get_or_init(|| tempfile::tempdir().unwrap())
                .path()
                .into(),
        )
    }
    #[cfg(not(test))]
    shell::platform::data_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_read_only_from_inside_the_repository() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), "key\n").unwrap();
        let repo = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(repo.path().join("src")).unwrap();
        std::fs::write(repo.path().join("src/a.rs"), "fn a() {}\n").unwrap();
        assert_eq!(
            read_inside(repo.path(), "src/a.rs").as_deref(),
            Some("fn a() {}\n")
        );
        assert_eq!(read_inside(repo.path(), "../secret"), None);
        #[cfg(unix)]
        {
            let link = repo.path().join("notes.txt");
            std::os::unix::fs::symlink(outside.path().join("secret"), &link).unwrap();
            assert_eq!(read_inside(repo.path(), "notes.txt"), None);
            // A link that stays inside the repository is fine.
            std::os::unix::fs::symlink(repo.path().join("src/a.rs"), repo.path().join("b.rs"))
                .unwrap();
            assert!(read_inside(repo.path(), "b.rs").is_some());
        }
        assert_eq!(read_inside(repo.path(), "src"), None);
    }

    #[test]
    fn local_reviews_of_same_named_repos_have_their_own_keys() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let (ra, rb) = (a.path().join("app"), b.path().join("app"));
        std::fs::create_dir_all(&ra).unwrap();
        std::fs::create_dir_all(&rb).unwrap();
        let (ka, kb) = (local_key(&ra, "uncommitted"), local_key(&rb, "uncommitted"));
        assert_ne!(ka, kb);
        assert!(
            ka.starts_with("local/") && ka.ends_with("#0@uncommitted"),
            "{ka}"
        );
    }

    #[test]
    fn neighbors_are_the_closest_hunks_of_the_same_file() {
        let diff = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n\
                    @@ -1,1 +1,1 @@\n-a\n+b\n\
                    @@ -10,1 +10,1 @@\n-a\n+b\n\
                    @@ -20,1 +20,1 @@\n-a\n+b\n\
                    diff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n\
                    @@ -5,1 +5,1 @@\n-a\n+b\n";
        let n = neighbors(&diff::parse_unified_diff(diff));
        assert_eq!(
            n[0],
            Neighbors {
                above: None,
                below: Some(10)
            }
        );
        assert_eq!(
            n[1],
            Neighbors {
                above: Some(1),
                below: Some(20)
            }
        );
        assert_eq!(
            n[2],
            Neighbors {
                above: Some(10),
                below: None
            }
        );
        assert_eq!(n[3], Neighbors::default());
    }

    fn sh(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    fn repo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        sh(d.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(
            d.path().join("a.rs"),
            "use std::fmt;\n\nimpl Foo {\n    fn bar() {\n        let x = 1;\n    }\n}\n",
        )
        .unwrap();
        std::fs::write(d.path().join("b.rs"), "fn b() {}\n").unwrap();
        sh(d.path(), &["add", "."]);
        sh(d.path(), &["commit", "-qm", "init"]);
        d
    }

    #[test]
    fn uncommitted_diff_becomes_steps_per_file() {
        let d = repo();
        std::fs::write(
            d.path().join("a.rs"),
            "use std::fmt;\n\nimpl Foo {\n    fn bar() {\n        let x = 2;\n    }\n}\n",
        )
        .unwrap();
        sh(d.path(), &["add", "a.rs"]);
        std::fs::write(d.path().join("b.rs"), "fn b() { 1 }\n").unwrap();
        let s = Session::load(d.path(), None).unwrap();
        assert_eq!(s.target, "uncommitted");
        assert_eq!(s.hunks.len(), 2);
        assert_eq!(s.steps.len(), 2);
        assert_eq!(s.steps[0].hunks, vec![0]);
    }

    #[test]
    fn branch_diff_against_main() {
        let d = repo();
        sh(d.path(), &["checkout", "-qb", "feat"]);
        std::fs::write(d.path().join("b.rs"), "fn b() { 2 }\n").unwrap();
        sh(d.path(), &["commit", "-qam", "change"]);
        let s = Session::load(d.path(), None).unwrap();
        assert_eq!(s.target, "main → working tree");
        assert_eq!(s.branch, "feat");
        assert_eq!(s.hunks.len(), 1);
    }

    #[test]
    fn branch_steps_include_committed_staged_and_unstaged_changes() {
        let d = repo();
        sh(d.path(), &["checkout", "-qb", "feat"]);
        std::fs::write(d.path().join("committed.rs"), "fn committed() {}\n").unwrap();
        sh(d.path(), &["add", "committed.rs"]);
        sh(d.path(), &["commit", "-qm", "add committed file"]);

        std::fs::write(d.path().join("a.rs"), "fn staged() {}\n").unwrap();
        sh(d.path(), &["add", "a.rs"]);
        std::fs::write(d.path().join("b.rs"), "fn unstaged() {}\n").unwrap();

        let planned = |session: Session| {
            session
                .steps
                .iter()
                .flat_map(|step| &step.hunks)
                .flat_map(|&i| &session.hunks[i].lines)
                .filter(|line| line.kind == LineKind::Add)
                .map(|line| line.text.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            planned(Session::load(d.path(), None).unwrap()),
            ["fn staged() {}", "fn unstaged() {}", "fn committed() {}"],
        );
        assert_eq!(
            planned(Session::load(d.path(), Some("main")).unwrap()),
            ["fn committed() {}"],
        );
    }

    #[test]
    fn approvals_and_step_persist_across_reload() {
        let d = repo();
        std::fs::write(d.path().join("b.rs"), "fn b() { 3 }\n").unwrap();
        let s = Session::load(d.path(), None).unwrap();
        let id = s.hunks[0].id.clone();
        s.set_approved(&id, true);
        s.save_step(0);
        let s2 = Session::load(d.path(), None).unwrap();
        assert!(s2.approvals().contains(&id));
        s2.set_approved(&id, false);
        assert!(
            Session::load(d.path(), None)
                .unwrap()
                .approvals()
                .is_empty()
        );
    }

    #[test]
    fn approval_survives_an_edit_above_the_hunk() {
        let d = repo();
        // A file long enough that an edit at the top and one at the bottom
        // land in separate hunks.
        let body: String = (1..=30).map(|i| format!("fn f{i}() {{}}\n")).collect();
        std::fs::write(d.path().join("c.rs"), &body).unwrap();
        sh(d.path(), &["add", "."]);
        sh(d.path(), &["commit", "-qm", "c"]);

        let changed = body.replace("fn f28() {}", "fn f28() { todo!() }");
        std::fs::write(d.path().join("c.rs"), &changed).unwrap();
        let s = Session::load(d.path(), None).unwrap();
        assert_eq!(s.hunks.len(), 1);
        let id = s.hunks[0].id.clone();
        s.set_approved(&id, true);

        // An edit at the top shifts the hunk: its id changes, its content does not.
        std::fs::write(d.path().join("c.rs"), format!("// a\n// b\n{changed}")).unwrap();
        let s2 = Session::load(d.path(), None).unwrap();
        assert_eq!(s2.hunks.len(), 2);
        let moved = s2
            .hunks
            .iter()
            .find(|h| h.lines.iter().any(|l| l.text.contains("todo!()")))
            .unwrap();
        assert_ne!(moved.id, id);
        let approvals = s2.approvals();
        assert!(approvals.contains(&moved.id), "approval did not move");
        assert_eq!(approvals.len(), 1);

        // Changing the approved hunk itself resets the approval.
        let edited = changed.replace("todo!()", "unimplemented!()");
        std::fs::write(d.path().join("c.rs"), format!("// a\n// b\n{edited}")).unwrap();
        assert!(
            Session::load(d.path(), None)
                .unwrap()
                .approvals()
                .is_empty()
        );
    }

    #[test]
    fn pr_session_keys_progress_by_pr_and_reads_the_worktree() {
        // The app folder is a per-run temp dir in tests (app_support_dir).
        let wt = repo();
        std::fs::write(wt.path().join("b.rs"), "fn b() { 9 }\n").unwrap();
        let hunks = Session::load(wt.path(), None).unwrap().hunks;
        let detail = git::PrDetail {
            pr: git::PrRef::new("octo", "hunk", 7),
            title: "Make b return 9".into(),
            body: String::new(),
            author: "octo".into(),
            state: "OPEN".into(),
            is_draft: false,
            base_sha: "a".into(),
            head_sha: "b".into(),
            base_ref: "main".into(),
            head_ref: "nine".into(),
            viewer_is_author: false,
            comments: 0,
            url: String::new(),
            created_at: String::new(),
            additions: 0,
            deletions: 0,
            changed_files: 0,
        };
        let s = Session::from_pr(wt.path().to_path_buf(), &detail, hunks.clone());
        assert_eq!(s.key, "octo/hunk#7");
        assert_eq!(s.branch, "Make b return 9");
        assert_eq!(s.target, "main ← nine");
        assert_eq!(s.steps.len(), 1);
        assert_eq!(s.file("b.rs").as_slice(), ["fn b() { 9 }"]);
        s.set_approved(&s.hunks[0].id, true);
        assert!(app_support_dir().unwrap().join("review.db").exists());

        // Re-opening the PR (e.g. after a restart) restores the approval.
        let again = Session::from_pr(wt.path().to_path_buf(), &detail, hunks);
        assert!(again.approvals().contains(&again.hunks[0].id));
    }

    #[test]
    fn shifted_draft_can_be_reattached_without_losing_text() {
        let repo = repo();
        let path = repo.path().join("b.rs");
        std::fs::write(&path, "fn b() { 9 }\n").unwrap();
        let session = Session::load(repo.path(), None).unwrap();
        let line = session.hunks[0]
            .lines
            .iter()
            .find(|l| l.kind == LineKind::Add)
            .unwrap();
        session
            .add_draft(0, line, "Keep this exact comment")
            .unwrap();
        drop(session);

        std::fs::write(&path, "\nfn b() { 9 }\n").unwrap();
        let session = Session::load(repo.path(), None).unwrap();
        let old = session.drafts().pop().unwrap();
        assert_eq!(session.draft_pos(&old), None);
        let line = session.hunks[0]
            .lines
            .iter()
            .find(|l| l.new_no == Some(2))
            .unwrap();
        session.add_draft(0, line, &old.text).unwrap();
        session
            .store
            .as_ref()
            .unwrap()
            .delete_draft(&session.key, old.id.unwrap())
            .unwrap();
        drop(session);

        let session = Session::load(repo.path(), None).unwrap();
        let drafts = session.drafts();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].text, "Keep this exact comment");
        let (hunk, line) = session.draft_pos(&drafts[0]).unwrap();
        assert_eq!(session.hunks[hunk].lines[line].new_no, Some(2));
    }

    #[test]
    fn import_only_hunk_is_plumbing() {
        let d = repo();
        std::fs::write(d.path().join("a.rs"), "use std::fmt;\nuse std::io;\n\nimpl Foo {\n    fn bar() {\n        let x = 1;\n    }\n}\n").unwrap();
        let s = Session::load(d.path(), None).unwrap();
        assert_eq!(s.category(0), Some("Low risk"));
    }

    #[test]
    fn notes_only_anchor_to_exact_file_lines_and_sides() {
        let s = Session::demo();
        let h = &s.hunks[0];
        let k = h
            .lines
            .iter()
            .position(|l| l.kind == LineKind::Add)
            .unwrap();
        let note = |side: &str, number: u32| agent::Note {
            hunk_id: h.id.0.clone(),
            line: agent::NoteLine {
                side: side.into(),
                number,
            },
            tag: "Risk".into(),
            title: String::new(),
            text: "t".into(),
            hidden: false,
        };
        // The added line's real new-side number.
        let no = h.lines[k].new_no.unwrap();
        assert_eq!(s.note_pos(&note("new", no)), Some((0, k)));
        assert_ne!(s.note_pos(&note("old", no)), Some((0, k)));
        assert_eq!(s.note_pos(&note("new", 0)), None);
        assert_eq!(s.note_pos(&note("new", 99_999)), None);
    }

    #[test]
    fn not_a_repo_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        assert!(Session::load(d.path(), None).is_err());
    }
}
