# Architecture

See `DECISIONS.md` for the why. This file is the **interface contract**: cards implement these signatures exactly. Existing code that is not listed here keeps its current API; read it in the crate.

## Crate graph

```
shell ─┬────────────┐
diff  ─┼─> model ─┐ │   (diff depends on shell for SyntaxRole)
agent ─┘          ├─> ui (bin "review")
git ──────────────┤
store ────────────┘
```
Only `ui` depends on GPUI. `model` never does I/O: it receives data and returns state and effects.

## Data flow

1. **Queue**: `ui` spawns `git::GithubRest::queue()` in the background, shows the cached `Vec<QueueItem>` first, then the fresh one.
2. **Open PR** `n`:
   - `GithubRest::pr_detail` and `LocalGit::ensure_checkout`, then `LocalGit::diff(base_sha, head_sha)`, then `diff::parse_unified_diff` gives the hunks.
   - `FileCache` loads the base and head versions of every touched file.
   - `diff::lang` parses each file once, giving `ParsedFile`: highlight spans plus a tree for scope lookup.
   - `store.reopen(pr)` returns `ReviewState`, then `store` re-matches approvals (D7).
   - At the same time, `agent::Planner::plan(PlanRequest)` is sent to the ACP thread. Until it answers, `agent::fallback_plan` is used.
3. **Review**: `model::ReviewModel::new(inputs)` → `rows()` → the ui renders. Each key goes `shell::keymap::Keymap::feed` → `KeyAction` → `ReviewModel::apply(action)` → `Vec<Effect>` (persist, copy, ask agent, open URL). `ui` executes the effects.
4. **Verdict / submit**: `ReviewModel::verdict_summary()` plus `GithubRest::submit_review(...)`, which already exists.

## shell

```rust
// shell/src/lib.rs
pub const APP_NAME: &str = "review";

// shell/src/theme.rs  (pure data; colors are 0xRRGGBB or 0xRRGGBBAA as u32)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance { Light, Dark }

#[derive(Debug, Clone, PartialEq)]
pub struct Colors {
    pub brand: u32, pub brand_fg: u32,
    pub ink: u32, pub muted: u32, pub faint: u32,
    pub surface: u32, pub sunken: u32, pub sunken2: u32, pub code_bg: u32,
    pub hairline: u32, pub hairline_strong: u32,            // RGBA
    pub glass_subtle: u32, pub glass_surface: u32, pub glass_hover: u32, pub glass_strong: u32, pub glass_border: u32, // RGBA
    pub accent: u32, pub accent_hover: u32, pub accent_pressed: u32, pub accent_border: u32,
    pub success: u32, pub deletion: u32, pub note_fg: u32, pub note_bg: u32,
    pub tooltip_bg: u32, // RGBA
    pub frame: u32,      // window backdrop behind the content surface
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiffColors {
    pub text: u32, pub muted: u32, pub faint: u32, pub border: u32,
    pub add_bg: u32, pub del_bg: u32, pub add_word_bg: u32, pub del_word_bg: u32,
    pub add_rail: u32, pub del_rail: u32, pub hunk_bg: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyntaxRole { Comment, Keyword, String, Escape, Number, Boolean, TypeName, TypeBuiltin, Constructor,
    Function, FunctionBuiltin, Macro, Property, Constant, Variable, VariableSpecial, Parameter, Operator,
    Punctuation, Tag, Attribute, Label, Invalid, Plain }

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub appearance: Appearance,
    pub colors: Colors,
    pub diff: DiffColors,
    pub repo_color: Option<u32>,
}
impl Theme {
    pub fn dark() -> Self;
    pub fn light() -> Self;
    pub fn syntax(&self, role: SyntaxRole) -> u32;
    /// Port of 1git RepositoryTheme.create: tints surfaces/accents with a repo color.
    pub fn with_repo_color(&self, color: u32) -> Self;
}
pub fn mix(base: u32, tint: u32, amount: f32) -> u32;      // RGB only
pub fn contrast(a: u32, b: u32) -> f32;                    // WCAG ratio
pub const REPO_COLOR_PRESETS: [(&str, u32); 8];

pub mod scale {  // logical px
    pub const TEXT: [(&str, f32, f32); 7];  // (name, size, line_height) 2xs..2xl
    pub fn spacing(step: f32) -> f32;       // 4px scale, panics on unknown step
    pub const RADIUS_XS: f32 = 2.; pub const RADIUS_SM: f32 = 4.; pub const RADIUS_LG: f32 = 6.;
    pub const RADIUS_XL: f32 = 8.; pub const RADIUS_2XL: f32 = 14.;
    pub const CODE_FONT: &str = "Menlo"; pub const CODE_SIZE: f32 = 11.; pub const CODE_LINE: f32 = 20.;
    // layout: see T-002
}

// shell/src/keymap.rs  (new; keys.rs keeps KeyAction + keycap)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode { Normal, VisualLine, Insert, Overlay }

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key { pub key: String, pub ctrl: bool, pub alt: bool, pub shift: bool, pub cmd: bool } // key: gpui keystroke key, e.g. "j", "enter", "escape", "]"

pub enum Feed { Actions(Vec<KeyAction>), Pending, Unbound }   // see T-007 for exact sequence rules
pub const SEQUENCE_TIMEOUT_MS: u64 = 600;

pub struct Keymap { /* table + pending buffer */ }
impl Keymap {
    pub fn default_bindings() -> Self;
    pub fn feed(&mut self, mode: Mode, key: &Key, now_ms: u64) -> Feed;
    pub fn tick(&mut self, now_ms: u64) -> Option<KeyAction>;   // resolves a timed-out prefix ("[" -> ExpandAbove)
    pub fn reset(&mut self);
    pub fn is_pending(&self) -> bool;
    pub fn keycap(&self, action: KeyAction) -> &'static str;
    pub fn cheat_sheet(&self) -> Vec<(&'static str /*group*/, Vec<(&'static str /*keycap*/, &'static str /*label*/)>)>;
}
```

## diff

```rust
// existing: hunk.rs (Hunk, HunkId, Line, LineKind, FileStatus, Side, parse_unified_diff, diff_spans, Span)
// existing: expand.rs (Gap, ScopeRow, HunkContext, function_context, NEAR_CONTEXT_LINES)

// diff/src/lang.rs (new)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang { Rust, TypeScript, Tsx, JavaScript, Python, Go, Bash, Json, Toml }
impl Lang { pub fn from_path(path: &str) -> Option<Lang>; }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledSpan { pub start: usize, pub end: usize, pub role: shell::theme::SyntaxRole } // byte offsets within one line

pub struct ParsedFile { /* tree + source */ }
impl ParsedFile {
    pub fn parse(lang: Lang, source: &str) -> Option<ParsedFile>;
    pub fn line_count(&self) -> usize;
    /// Highlight spans per line (index = 0-based line), computed once and cached.
    pub fn highlights(&self) -> &[Vec<StyledSpan>];
    /// Leaf-token byte ranges inside one 0-based line (for diff_spans).
    pub fn line_tokens(&self, line: usize) -> Vec<std::ops::Range<usize>>;
}

// diff/src/scope.rs (new)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope { pub kind: ScopeKind, pub start_line: u32, pub end_line: u32, pub signature: String } // 1-based lines
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind { Function, Method, Impl, Class, Trait, Module, Other }
/// Innermost scope containing 1-based `line`. None at top level.
pub fn enclosing_scope(file: &ParsedFile, line: u32) -> Option<Scope>;

// diff/src/context.rs (new; supersedes expand::function_context for real files)
pub fn hunk_context(hunk: &Hunk, new_file: Option<&ParsedFile>, old_file: Option<&ParsedFile>) -> Option<HunkContext>;
```

## git

```rust
// existing: PrRef, Runner, SystemRunner, FakeRunner, LocalGit, GithubRest (head_sha, checks, submit_review, post_inline_comment), CheckRun, Verdict...

// git/src/github.rs (new; methods on GithubRest)
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QueueItem {
    pub pr: PrRef, pub title: String, pub author: String, pub comments: u32,
    pub updated_at: String /*RFC3339*/, pub section: QueueSection, pub is_draft: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum QueueSection { Yours, WaitingForYou, Involved }

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PrDetail {
    pub pr: PrRef, pub title: String, pub body: String, pub author: String, pub state: String,
    pub base_sha: String, pub head_sha: String, pub base_ref: String, pub head_ref: String,
    pub viewer_is_author: bool, pub comments: u32,
}
impl<R: Runner> GithubRest<R> {
    pub fn viewer_login(&self) -> Result<String, GitError>;
    pub fn queue(&self) -> Result<Vec<QueueItem>, GitError>;
    pub fn pr_detail(&self, pr: &PrRef) -> Result<PrDetail, GitError>;
}

// git/src/files.rs (new)
pub struct FileCache { /* (sha, path) -> Arc<Vec<String>> */ }
impl FileCache {
    pub fn new() -> Self;
    pub fn get_or_load<R: Runner>(&mut self, git: &LocalGit<R>, repo: &Path, sha: &str, path: &str) -> Result<Arc<Vec<String>>, GitError>;
}
```

## agent

```rust
// existing: Plan, Step, PlannedHunk, Note, NoteLine, Draft, DraftVia, PlanRequest, HunkRef, fallback_plan, Anchor, ChatMsg, ToolCall, ToolKind, Chunk, AgentTransport

// agent/src/validate.rs (new)
pub fn validate_plan(plan: &Plan, hunk_ids: &[String]) -> Result<(), Vec<String /*problem*/>>; // every id exactly once, no unknown ids, notes reference known hunks
pub fn repair_plan(plan: Plan, hunk_ids: &[String]) -> Plan; // drop unknown/duplicate ids, append missing ids as a final "Remaining changes" step

// agent/src/acp.rs (new) — real ACP client, own thread
pub struct AgentConfig { pub command: String, pub args: Vec<String>, pub label: String, pub cwd: std::path::PathBuf }
pub enum AgentCommand { Plan { request_id: u64, req: PlanRequest }, Ask { request_id: u64, anchor: Anchor, question: String }, Cancel { request_id: u64 }, Shutdown }
pub enum AgentEvent {
    PlanReady { request_id: u64, plan: Plan },
    PlanFailed { request_id: u64, error: String },
    Status { request_id: u64, text: String },          // "Thinking", "Writing"
    ToolCall { request_id: u64, call: ToolCall },
    TextDelta { request_id: u64, text: String },       // streamed markdown
    Done { request_id: u64 },
    Error { request_id: u64, error: String },
}
pub struct AgentHandle { pub tx: async_channel::Sender<AgentCommand>, pub rx: async_channel::Receiver<AgentEvent> }
pub fn spawn_agent(config: AgentConfig) -> AgentHandle;
```

## model (new crate)

```rust
pub struct ReviewInputs {
    pub pr_key: String,
    pub hunks: Vec<diff::Hunk>,
    pub plan: agent::Plan,
    pub approved: std::collections::HashSet<diff::HunkId>,
    pub contexts: std::collections::HashMap<diff::HunkId, diff::HunkContext>,
    pub files: std::collections::HashMap<String /*path*/, std::sync::Arc<Vec<String>> /*head lines*/>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    FileHeader { path: String, status: diff::FileStatus, hunks_in_step: u32 },
    ReadAbove { path: String },                                         // "[ read file above"
    Scope { hunk: diff::HunkId, signature: String, start_line: u32, len: u32 }, // "[ read 20 lines" "{ all N lines"
    Gap { path: String, hidden: u32, gap_index: usize },                // "] N lines collapsed"
    Line { hunk: diff::HunkId, line: diff::Line, spans: Vec<diff::Span>, focused_hunk: bool, dim_after_focus: bool },
    CollapsedHunk { hunk: diff::HunkId, label: String },                // category, e.g. "Plumbing"
    ApprovedHunk { hunk: diff::HunkId, path: String, scope: Option<String> }, // "Looks good"
    Note { hunk: diff::HunkId, note: agent::Note },
    Composer { hunk: diff::HunkId, side: diff::Side, line: u32 },
}

pub enum Effect { PersistApproval { hunk: diff::HunkId, approved: bool }, PersistCursor, CopyToClipboard(String),
    OpenComposer { hunk: diff::HunkId, side: diff::Side, line: u32 }, AskAgent { anchor: agent::Anchor }, ScrollTo(usize) }

pub struct ReviewModel { /* ... */ }
impl ReviewModel {
    pub fn new(inputs: ReviewInputs) -> Self;
    pub fn rows(&self) -> &[Row];
    pub fn cursor_row(&self) -> usize;
    pub fn step(&self) -> usize;  pub fn step_count(&self) -> usize;
    pub fn step_progress(&self, step: usize) -> (u32 /*approved*/, u32 /*total*/);
    pub fn total_progress(&self) -> (u32, u32);
    pub fn apply(&mut self, action: shell::KeyAction) -> Vec<Effect>;
    pub fn current_anchor(&self) -> agent::Anchor;
}
```
`model` gets detailed in its own cards (M3). Treat this block as a sketch until those cards exist.

## ui
Module layout, to be refined in the UI cards:
`main.rs` (bootstrap: platform, `gpui_component::init`, theme, window), `app.rs` (root view + screen routing), `chrome.rs` (title-bar tabs, icon rail, content surface, frame backdrop), `components/` (keycap, mnemonic label, section label, buttons, list row, floating bar), `screens/{queue,description,workspace,verdict}.rs`, `diff_view.rs` (row renderer over `model::Row`), `agent_panel.rs`, `composer.rs`, `theme_gpui.rs` (`shell::Theme` → gpui `Hsla`/`Rgba`).
