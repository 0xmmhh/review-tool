mod ask_panel;
mod changes;
mod comments;
mod composer;
mod description;
mod devhooks;
mod keys;
mod markdown_view;
mod open;
mod queue_screen;
mod render;
mod settings_setup;
mod sidebar;
mod step_done;
mod submit;
mod widgets;
mod workspace;

use crate::ask;
use crate::assets::Icon;
use crate::chrome;
use crate::components::{self, ButtonKind};
use crate::diffview;
use crate::markdown;
use crate::motion;
use crate::queue::{self, QueueModel, QueueStatus, Row as QueueRow, Target};
use crate::rows;
use crate::session::Session;
use crate::yank;
use diff::{Hunk, HunkId};
use git::{
    GithubRest, JsonCache, PrDetail, PrRef, QUEUE_KEY, QueueItem, QueueSection, SystemRunner,
    detail_key,
};
use gpui::{
    Context, FocusHandle, Focusable, IntoElement, KeyDownEvent, Render, ScrollHandle, Window, div,
    prelude::*, px, relative, rgb, rgba,
};
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use shell::keymap::{Feed, Key, Keymap, Mode, SEQUENCE_TIMEOUT_MS};
use shell::theme::scale;

/// Screens visited, so the sidebar's arrows can go back and forward like a
/// browser's. Recorded once per frame from `nav.screen` (no call site that
/// changes the screen needs to know about it); each entry remembers which PR
/// was open, so a screen of a PR that is no longer loaded is not restored.
#[derive(Default)]
struct History {
    entries: Vec<(Screen, Option<Target>)>,
    pos: usize,
}

impl History {
    fn observe(&mut self, screen: &Screen, open: &Option<Target>) {
        match self.entries.get_mut(self.pos) {
            None => self.entries.push((screen.clone(), open.clone())),
            Some(e) if e.0 == *screen => e.1.clone_from(open),
            Some(_) => {
                self.entries.truncate(self.pos + 1);
                self.entries.push((screen.clone(), open.clone()));
                self.pos += 1;
            }
        }
    }

    /// The entry `d` steps away, if it can be shown now.
    fn target(&self, d: isize, open: &Option<Target>) -> Option<&Screen> {
        let i = usize::try_from(self.pos as isize + d).ok()?;
        let (screen, was_open) = self.entries.get(i)?;
        (matches!(screen, Screen::Queue) || was_open == open).then_some(screen)
    }
}

/// Corner radius of cards: round for glass, nearly square for Solid.
fn card_radius() -> f32 {
    crate::settings::rr(14.)
}
/// A click on a `path:line` link: (path, line).
type RefHandler = Rc<dyn Fn(String, u32, &mut gpui::App)>;

/// The PR's page on github.com.
fn pr_url(pr: &PrRef) -> String {
    format!(
        "https://github.com/{}/{}/pull/{}",
        pr.owner, pr.repo, pr.number
    )
}

/// A branch name in a small monospace chip.
fn branch_chip(t: &Theme, name: &str) -> gpui::Stateful<gpui::Div> {
    // Cut in the middle: branches share their start (`dependabot/cargo/…`)
    // and differ at the end (T-123).
    let shown = queue::middle(name, 40);
    let whole = name.to_string();
    div()
        .id(gpui::ElementId::Name(format!("branch-{name}").into()))
        .when(shown != whole, |d| {
            d.tooltip(components::tooltip(t, &whole, None))
        })
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .px(px(7.))
        .rounded(px(crate::settings::rr(6.)))
        .bg(rgba(t.colors.glass_hover))
        .font_family(diffview::mono())
        .text_size(crate::components::fs(13.))
        .text_color(rgb(t.colors.muted))
        .child(shown)
}

/// A step's title for display: the fallback plan's "Review src/a.rs" leads
/// with the file, not the repeated verb (T-136).
fn step_title(title: &str) -> String {
    let plain = queue::plain_title(title);
    match plain.strip_prefix("Review ") {
        Some(rest) if rest.contains('/') || rest.contains('.') => rest.to_string(),
        _ => plain,
    }
}

/// A step row's second line. The file name is left out when the title
/// already says it (the fallback plan titles a step by its path); the
/// count reads in words.
fn step_subtitle(title: &str, files: &str, done: u32, total: u32) -> String {
    let (name, more) = match files.split_once(" +") {
        Some((n, m)) => (n, Some(m)),
        None => (files, None),
    };
    let count = format!("{done} of {total} reviewed");
    let title = step_title(title);
    let shown = if !name.is_empty() && title.contains(name) {
        more.map(|m| format!("+{m} more files"))
    } else if files.is_empty() {
        None
    } else {
        Some(files.to_string())
    };
    match shown {
        Some(f) => format!("{f}, {count}"),
        None => count,
    }
}

/// The fallback plan's instruction restates its title and says nothing new.
fn is_fallback_instruction(text: &str) -> bool {
    text.starts_with("Read the changes in ") && text.ends_with("what the description says.")
}

/// Text this long can be cut by an ellipsis somewhere: it gets a tooltip
/// with the whole value (T-126).
fn can_be_cut(text: &str) -> bool {
    text.chars().count() > 36
}

/// Scroll `scroll` the least that brings `row` (painted bounds) fully into
/// its container, leaving room for the bar floating over the bottom.
fn keep_in_view(scroll: &ScrollHandle, row: gpui::Bounds<gpui::Pixels>) {
    let view = scroll.bounds();
    let (top, bottom) = (view.top() + px(12.), view.bottom() - px(76.));
    let mut offset = scroll.offset();
    if row.top() < top {
        offset.y += top - row.top();
    } else if row.bottom() > bottom {
        offset.y -= row.bottom() - bottom;
    } else {
        return;
    }
    offset.y = offset.y.clamp(-scroll.max_offset().y, px(0.));
    scroll.set_offset(offset);
}

/// M9: the "Thinking…" pulse, 0.45…1 over a 1.2 s loop.
fn shimmer(now: Instant) -> f32 {
    if motion::reduced_motion() {
        return 1.;
    }
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let t = now
        .saturating_duration_since(*EPOCH.get_or_init(Instant::now))
        .as_secs_f32();
    let wave = (t / 1.2 * std::f32::consts::TAU).cos() * 0.5 + 0.5;
    0.45 + 0.55 * wave
}

/// Width of the collapsed sidebar (clears the traffic lights).
const RAIL_W: f32 = 84.;

/// Width of the docked Ask panel, its padding included.
const ASK_W: f32 = 440.;

/// Space between the file cards of a step.
const CARD_GAP: f32 = 12.;
/// Sidebar width in the videos (logical px).
/// The sidebar's width range: it narrows with the window (a quarter of
/// it) between these, and below `NARROW_W` gives way to the rail (T-120).
const SIDEBAR_MIN_W: f32 = 280.;
const SIDEBAR_MAX_W: f32 = 460.;
/// Below this window width the sidebar gives way to the rail (T-115).
const NARROW_W: f32 = 860.;
/// A pause longer than this does not count as time spent reviewing.
const IDLE: Duration = Duration::from_secs(90);
/// The diff column's least width beside the Ask panel before the sidebar
/// folds to the rail, and before the panel lies over the diff (T-116).
const MAIN_MIN_W: f32 = 560.;
const MAIN_OVERLAY_W: f32 = 420.;
use shell::{KeyAction, Navigator, Progress, Screen, Tab, Theme};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How the app was started.
pub struct Options {
    /// Fetch the queue from GitHub (`gh`).
    pub github: bool,
    /// Show the local working-tree review in the queue.
    pub has_local: bool,
}

pub struct AppView {
    pub focus: FocusHandle,
    nav: Navigator,
    theme: Theme,
    /// The palette `theme` was built from (T-131).
    palette: String,
    s: Session,
    help: bool,
    /// The signed-in GitHub login, for the sidebar footer (T-142).
    viewer: Option<String>,
    /// The last question asked, to ask again after a failure (T-136).
    last_question: Option<String>,
    /// The keys screen: the selected row, waiting for a new key, a note
    /// (a conflict), and its scroll (T-133).
    help_sel: usize,
    help_capture: bool,
    help_msg: Option<String>,
    help_scroll: ScrollHandle,
    help_query: String,
    help_searching: bool,
    keymap: Keymap,
    started: Instant,
    sidebar: bool,
    approved: HashSet<HunkId>,
    hunk_cur: usize,
    line_cur: usize,
    /// The cursor stands on a revealed context line: step, hunk, the hunk line it
    /// sits next to, and which line. Stale once any of the first three move (T-168).
    ext_cur: Option<(usize, usize, usize, rows::Reveal)>,
    /// Context lines revealed above each hunk.
    expand: HashMap<HunkId, u32>,
    /// Context lines revealed below each hunk (`]`).
    expand_below: HashMap<HunkId, u32>,
    unfolded: HashSet<HunkId>,
    /// Changes not yet reviewed that `space` folded to their header row.
    folded: HashSet<HunkId>,
    scroll: ScrollHandle,
    /// Eased scrolling of the diff column (MOTION.md M4).
    smooth: motion::SmoothScroll,
    /// Bring the cursor line into the comfort band on the next frame.
    follow: bool,
    /// In-flight transitions (MOTION.md M4–M7).
    fx: Fx,
    /// Where the hero title takes off and lands, and the root's origin
    /// (T-103).
    desc_title_spot: crate::transitions::Spot,
    side_title_spot: crate::transitions::Spot,
    root_spot: crate::transitions::Spot,
    /// The tab shown last frame (M12 notices switches here) and where each
    /// sidebar tab and their strip were laid out.
    last_tab: Option<Tab>,
    /// Whether the full sidebar showed last frame (T-124).
    last_side: Option<bool>,
    /// The sidebar open over the diff, from the rail, when the window has no
    /// room for it beside the diff (T-134).
    side_overlay: bool,
    /// Whether an overlay (settings, setup, keys) showed last frame (T-127).
    last_overlay: bool,
    /// `⇧N`: the agent notes are hidden from the diff for now. Not saved;
    /// Settings → AI notes turns them off for good.
    notes_hidden: bool,
    /// Notes shown whole ("Show more"), by index into `Session::notes`.
    expanded_notes: HashSet<usize>,
    /// Comment cards in the diff hidden with "Hide" / shown whole, by key.
    hidden_comments: HashSet<String>,
    expanded_comments: HashSet<String>,
    /// The comment whose "Delete" was pressed once: it asks before sending.
    confirm_delete: Option<u64>,
    /// Frames left to keep a jumped-to note in the middle of the diff.
    center_note: u8,
    /// The workspace and the Ask pill, for the M8 morph (T-104).
    ws_spot: crate::transitions::Spot,
    /// The description's floating start bar, measured (T-217).
    desc_bar_spot: crate::transitions::Spot,
    /// The folder tabs' box, measured: the Ask panel starts below it.
    tabs_spot: crate::transitions::Spot,
    /// The key bar under the diff, shown (`true`) or hidden by Help / `⇧H`;
    /// `None` until then: shown when the window is wide enough.
    key_bar: Option<bool>,
    pill_spot: crate::transitions::Spot,
    /// The review queue (GitHub PRs + the local review).
    queue: QueueModel,
    /// Whether the queue is fetched from GitHub (off for `--demo`).
    github: bool,
    /// What the description/workspace screens show.
    open: Option<Target>,
    /// Screens visited, for the back and forward arrows (T-153).
    history: History,
    /// Detail of the open PR (cached, then fresh) and the last fetch error.
    detail: Option<PrDetail>,
    detail_error: Option<String>,
    /// Checkout + diff of the open PR (T-030).
    prepare: Prepare,
    /// The local review while a PR's session is active in `s`.
    local_stash: Option<Session>,
    /// What the workspace is reviewing; `d` → `Enter` returns to it.
    reviewing: Option<Target>,
    /// The sidebar's step list, kept on the current step (T-061).
    steps_scroll: ScrollHandle,
    /// The AI summary's body in the sidebar.
    summary_scroll: ScrollHandle,
    /// The PR's conversation (T-023/T-062): cached, then fresh.
    conversation: Option<(PrRef, Vec<git::Entry>)>,
    conversation_error: Option<String>,
    conv_scroll: ScrollHandle,
    /// The queue's scroll and the last painted bounds of its rows, so the
    /// selection can be kept on screen (T-124).
    queue_scroll: ScrollHandle,
    /// How far the unified diff is scrolled sideways, px (T-124).
    hscroll: Rc<std::cell::Cell<f32>>,
    queue_rows: Rc<RefCell<Vec<gpui::Bounds<gpui::Pixels>>>>,
    /// The reply composer, created on first render of the tab (needs a window).
    reply: Option<gpui::Entity<TextareaState>>,
    /// The Verdict tab's text to the author (T-081).
    verdict_text: Option<gpui::Entity<TextareaState>>,
    /// The text field that has the keyboard (keymap `Insert` mode).
    composing: Option<Field>,
    /// Move focus on the next frame: `Some(Some(f))` into a field,
    /// `Some(None)` back to the app; plus clear the reply composer.
    focus_field: Option<Option<Field>>,
    clear_reply: bool,
    /// The inline comment composer's field and where it is open:
    /// (step, step-local hunk, line) (T-080).
    comment_field: Option<gpui::Entity<TextareaState>>,
    composer_at: Option<(usize, usize, usize)>,
    clear_comment: bool,
    /// A review is being submitted (T-082); clear its text once done.
    submitting: bool,
    clear_verdict: bool,
    /// CI check runs of the PR under review (T-081), or the fetch error.
    checks: Option<(PrRef, Result<Vec<git::CheckRun>, String>)>,
    verdict_scroll: ScrollHandle,
    /// A reply is being posted.
    posting: bool,
    /// Fetch the conversation again (set by keys, done where `cx` is at hand).
    conv_refresh: bool,
    /// The Ask panel (T-073): open, its conversation, its field, the agent
    /// (started on the first question, kept for follow-ups) and the
    /// running answer's cancel handle.
    ask_open: bool,
    ask_msgs: Vec<ask::Msg>,
    ask_field: Option<gpui::Entity<TextareaState>>,
    clear_ask: bool,
    ask_agent: AskAgent,
    ask_cancel: Arc<Mutex<Option<agent::acp::Canceller>>>,
    desc_draft: Option<DescDraft>,
    /// The window is narrower than [`NARROW_W`].
    narrow: bool,
    /// The window's width (last frame).
    win_w: f32,
    win_h: f32,
    /// Time spent on each review (session key), counted between keys and
    /// clicks less than [`IDLE`] apart (T-116).
    active: HashMap<String, Duration>,
    last_input: Option<Instant>,
    /// The review just sent for this PR: what the Submit tab shows then.
    submitted: Option<Submitted>,
    /// Your latest review of this PR on GitHub and what is new since.
    round: Option<Round>,
    /// Load `round` at the next frame (a review started or was sent).
    round_refresh: bool,
    /// `R` in the workspace: reload the open PR (T-121).
    refresh_requested: bool,
    /// "Write another review" on this PR: the sent card steps aside.
    again: Option<PrRef>,
    /// The thread on a line picked in Comments (`]t`): ↵ replies in it.
    thread_sel: Option<usize>,
    /// The queue is being fetched again (`r`) since then.
    refreshing: Option<Instant>,
    desc_field: Option<gpui::Entity<TextareaState>>,
    filter_field: Option<gpui::Entity<TextareaState>>,
    /// The running queue refresh is the timed one: no toast, no spinner.
    quiet_refresh: bool,
    clear_filter: bool,
    fill_desc: Option<String>,
    desc_cancel: Arc<Mutex<Option<agent::acp::Canceller>>>,
    ask_scroll: ScrollHandle,
    /// The PR description page (j/k scroll it).
    desc_scroll: ScrollHandle,
    /// Clicks on note cards ("Hide", "Show more"), set at start.
    note_handler: Option<diffview::NoteHandler>,
    comment_handler: Option<diffview::CommentHandler>,
    row_handler: Option<diffview::RowHandler>,
    /// The session being planned by the agent (its key) and since when;
    /// the last planning error (T-071).
    planning: Option<(String, Instant)>,
    plan_error: Option<String>,
    /// When the previous frame started (`REVIEW_PROFILE`).
    last_frame: Option<Instant>,
    /// `card_models` per step, built once per frame (T-092).
    frame_cards: RefCell<HashMap<usize, Rc<Vec<rows::CardModel>>>>,
    /// GitHub profile pictures (downloaded in the background).
    avatars: crate::avatars::Avatars,
    /// The settings panel while open (T-090), its click handler, and the
    /// text field of the row being edited (filled with `fill_agent` once).
    settings: Option<crate::settings_panel::Panel>,
    settings_handler: Option<crate::settings_panel::Handler>,
    /// Clicks on `path:line` links in text (T-074).
    ref_handler: Option<RefHandler>,
    agent_field: Option<gpui::Entity<TextareaState>>,
    fill_agent: Option<String>,
    settings_scroll: ScrollHandle,
    /// The first-run checklist while open, and its click handler (T-111).
    setup: Option<crate::setup::State>,
    /// Whether the configured agent is installed; `None` until checked (T-167).
    agent_ok: Option<bool>,
    setup_handler: Option<crate::setup::Handler>,
    /// The PR's importance changed: plan it again (T-110).
    replan: bool,
    /// Step, scroll offset, viewport height and focused hunk at the last
    /// seen-lines pass (T-041).
    seen_sig: Option<(usize, i32, i32, usize)>,
    /// Visual line mode: where `V` was pressed (T-032).
    visual: Option<yank::Pos>,
    /// A short confirmation at the bottom ("Copied path:L1-L2") and when.
    toast: Option<(String, Instant)>,
    /// The toast reports a failure.
    toast_error: bool,
}

/// A planning job: the session's key, where the agent runs, what it plans.
struct PlanJob {
    key: String,
    cwd: std::path::PathBuf,
    req: agent::PlanRequest,
}

/// Use the cached plan of `s` if there is one; otherwise the job to ask the
/// agent for it. `None` also for an empty diff or a repo-less session.
fn plan_job(s: &mut Session) -> Option<PlanJob> {
    if s.hunks.is_empty() || s.repo.as_os_str().is_empty() || s.planned_by_agent {
        return None;
    }
    if let Some(plan) = s.cached_plan() {
        s.apply_plan(&plan, true);
        return None;
    }
    Some(PlanJob {
        key: s.key.clone(),
        cwd: s.repo.clone(),
        req: s.plan_request(),
    })
}

/// The signed-in GitHub login, asked once per run (T-121).
fn my_login(gh: &GithubRest<SystemRunner>) -> Option<String> {
    static LOGIN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    LOGIN.get_or_init(|| gh.viewer_login().ok()).clone()
}

/// What others added to a PR's conversation since `before`, as one toast
/// line ("0xjjdd approved", "2 new comments"), or None (T-121).
fn activity_toast(before: &[git::Entry], after: &[git::Entry], me: Option<&str>) -> Option<String> {
    let last = before
        .iter()
        .map(|e| e.created_at.as_str())
        .max()
        .unwrap_or("");
    let new: Vec<&git::Entry> = after
        .iter()
        .filter(|e| e.created_at.as_str() > last && Some(e.author.as_str()) != me)
        .collect();
    // A review says the most: approve / request changes first.
    let review = new.iter().rev().find_map(|e| match &e.kind {
        git::EntryKind::Review { state } => match state.as_str() {
            "APPROVED" => Some(format!("{} approved", e.author)),
            "CHANGES_REQUESTED" => Some(format!("{} requested changes", e.author)),
            _ => None,
        },
        _ => None,
    });
    match (review, new.as_slice()) {
        (Some(r), _) => Some(r),
        (None, []) => None,
        (None, [one]) => Some(format!("{} commented", one.author)),
        (None, many) => Some(format!("{} new comments", many.len())),
    }
}

/// How a markdown block's text is drawn as runs (T-122): its base colour
/// and weight, and the byte ranges of inline code (monospaced).
struct TextLook {
    color: u32,
    weight: gpui::FontWeight,
    mono: Vec<std::ops::Range<usize>>,
}

/// A step's diff, ready to draw (T-120): the file sections that scroll
/// and the fixed header of the diff frame with its focus (0..1).
struct StepCards {
    cards: Vec<gpui::Div>,
    head: Option<gpui::Div>,
    focus: f32,
    /// Height of the cards as drawn (folded ones count only their header).
    height: f32,
}

/// The agent's display name: the command's first word (`omp`).
fn agent_name() -> String {
    crate::settings::agent_cmd()
        .split_whitespace()
        .next()
        .and_then(|w| w.rsplit('/').next())
        .unwrap_or("agent")
        .to_string()
}

/// The login shell's `PATH`, looked up once (the agent lives in `~/.local/bin`).
fn login_path() -> Option<&'static str> {
    static PATH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    PATH.get_or_init(agent::acp::login_path).as_deref()
}

/// The app's text fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    /// The Conversation tab's reply.
    Reply,
    /// The Verdict tab's text to the author.
    Verdict,
    /// The inline comment composer under a diff line (T-080).
    Comment,
    /// The Ask panel's question (T-073).
    Ask,
    /// The agent command in the settings panel (T-090).
    Agent,
    /// The author's description draft (T-114).
    Description,
    /// The queue's `/` filter (T-117).
    Filter,
}

/// Your latest review of the open PR as GitHub has it, and what changed
/// since (T-117).
struct Round {
    pr: PrRef,
    review: git::MyReview,
    /// Commits pushed after the review.
    commits: usize,
    /// Hunks touching lines that changed since the review.
    new: HashSet<HunkId>,
}

/// A review sent to GitHub from this window (T-116).
#[derive(Clone)]
struct Submitted {
    pr: PrRef,
    /// GitHub's event: APPROVE, REQUEST_CHANGES or COMMENT.
    event: String,
    /// Line comments sent with it (known for reviews sent from here).
    comments: Option<usize>,
    notice: Option<String>,
    /// When GitHub got it (ISO 8601; for reviews loaded from GitHub).
    at: Option<String>,
    /// Commits pushed after it, and the changes they touched (T-117).
    commits: usize,
    new: usize,
}

/// The agent's draft of your own PR's description, being written or edited
/// (T-114). Nothing reaches GitHub until ⌘↵.
struct DescDraft {
    pr: PrRef,
    writing: bool,
    saving: bool,
    error: Option<String>,
    /// Write (the editor) or Preview (rendered markdown, the default).
    write: bool,
    /// The text the preview shows: the stream, then the last edit.
    text: String,
    /// When each preview block appeared, for its fade-in (T-115).
    born: Vec<Instant>,
}

impl DescDraft {
    /// Show `text`; blocks that are new fade in from now.
    fn show(&mut self, text: String, now: Instant) {
        let n = markdown::parse(&text).len();
        self.born.truncate(n);
        while self.born.len() < n {
            self.born.push(now);
        }
        self.text = text;
    }
}

// Tab and shift-tab: gpui-component's Root binds them to focus cycling, so
// the view binds them itself in its own (deeper) key context.
gpui::actions!(review, [NextTabKey, PrevTabKey]);
/// The view's key context, deeper than Root's.
pub const KEY_CONTEXT: &str = "ReviewApp";

// The Ask panel's buttons (T-073).
gpui::actions!(ask_panel, [OpenAsk, SubmitAsk, StopAsk, SendReply]);
// The sidebar's "Show more" under a long agent summary (T-124).
gpui::actions!(
    sidebar,
    [
        RetryAct,
        ReadDescriptionAct,
        AskBackAct,
        VisualYankAct,
        VisualEscAct,
        ConfirmAct,
        CancelAct,
        NextThreadAct
    ]
);
gpui::actions!(
    describe,
    [DraftDesc, SaveDesc, DiscardDesc, DescWrite, DescPreview]
);

/// The question agent of the review: (session key, client, ACP session).
type AskAgent = Arc<Mutex<Option<(String, Arc<agent::acp::AcpClient>, String)>>>;

// The Verdict's submit buttons (T-082).
gpui::actions!(
    verdict,
    [
        SubmitApprove,
        SubmitRequestChanges,
        SubmitComment,
        CopyForAgentBtn,
        OpenGithubBtn,
        ReviewAgainBtn
    ]
);

#[derive(Clone, PartialEq, gpui::Action)]
#[action(no_json)]
struct OpenAiNote(usize);

/// Delete your comment on GitHub: first "Delete" asks, the second sends
/// (id, inline). Cancel drops the question.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(no_json)]
struct AskDeleteComment(u64);
#[derive(Clone, PartialEq, gpui::Action)]
#[action(no_json)]
struct DeleteComment(u64, bool);
#[derive(Clone, PartialEq, gpui::Action)]
#[action(no_json)]
struct CancelDeleteComment;

/// Opacity of an approved, folded row that is not selected (T-130).
const APPROVED_DIM: f32 = 0.6;

/// How long an error toast stays up.
const TOAST_ERROR: Duration = Duration::from_millis(4000);

/// How long a toast stays up.
const TOAST: Duration = Duration::from_millis(1600);

/// Getting a PR ready to review.
enum Prepare {
    Idle,
    Running(PrRef),
    Ready(PrRef, Box<Session>),
    Failed(PrRef, String),
}

/// Clone/fetch/worktree and diff a PR; runs on the background executor.
fn prepare_pr(detail: &PrDetail) -> Result<(std::path::PathBuf, Vec<Hunk>), String> {
    let root = crate::settings::workspace().ok_or("no home directory")?;
    let git = git::LocalGit::new(SystemRunner);
    let worktree = git.ensure_pr(&root, detail).map_err(|e| e.to_string())?;
    let repo = git.repo_dir(&root, &detail.pr);
    let patch = git
        .pr_diff(&repo, &detail.base_sha, &detail.head_sha)
        .map_err(|e| e.to_string())?;
    Ok((worktree, diff::parse_unified_diff(&patch)))
}

/// Start times of the transitions that are playing.
#[derive(Default)]
struct Fx {
    /// The queue row under the pointer and when it got there: its hover fill
    /// fades in (T-137).
    row_hover: Option<(String, Instant)>,
    /// M4: focus left step-local hunk `.0` at `.1`.
    focus: Option<(usize, Instant)>,
    /// M5: newly revealed lines above/below a hunk fading in.
    reveal: HashMap<HunkId, (usize, usize, Instant)>,
    /// M6: a hunk collapsing into (`true`) or out of (`false`) "Looks good".
    collapse: HashMap<HunkId, (bool, Instant)>,
    /// M7: the step's cards entering.
    step_enter: Option<Instant>,
    /// M7: the previous step's cards fading out.
    step_exit: Option<(usize, Instant)>,
    /// M6: the step that just became complete ("all good" slides in).
    all_good: Option<(usize, Instant)>,
    /// M6: a sidebar step bar animating from this fraction.
    bar_from: HashMap<usize, (f32, Instant)>,
    /// M7: the sidebar highlight leaving this step.
    step_change: Option<(usize, Instant)>,
    /// M10: the comment composer opening.
    composer_in: Option<Instant>,
    /// M10 backwards: the composer folding away after esc / Cancel (T-114).
    composer_out: Option<Instant>,
    /// M11: the VISUAL LINE pill appearing.
    visual_in: Option<Instant>,
    /// M12: the workspace tab content entering.
    tab_change: Option<Instant>,
    /// The sidebar folding into the rail or opening again (T-124).
    side_slide: Option<Instant>,
    /// Settings, setup or the key sheet opening (T-127).
    overlay_in: Option<Instant>,
    verdict_in: Option<Instant>,
    /// M9: when each tool line of the Ask log first appeared.
    tool_in: RefCell<HashMap<String, Instant>>,
    /// M8: the Ask pill morphing into the docked panel (`true`) or back.
    ask_dock: Option<(bool, Instant)>,
    /// M2: queue → description (the queue fades, the sheet drops in).
    sheet: Option<Instant>,
    /// M3: description → workspace (the sidebar builds in) and the title
    /// flying into the sidebar.
    ws_enter: Option<Instant>,
    hero: Option<crate::transitions::Hero>,
}

/// Eased progress of a transition that started at `start`.
fn eased(start: Instant, dur: Duration, now: Instant) -> f32 {
    if motion::reduced_motion() {
        return 1.;
    }
    motion::ease_out_quint(now.saturating_duration_since(start).as_secs_f32() / dur.as_secs_f32())
}

/// Eased progress of a screen transition piece (T-103): it starts `delay`
/// after `start` and takes `dur`.
fn eased_after(start: Instant, delay: Duration, dur: Duration, now: Instant) -> f32 {
    if motion::reduced_motion() {
        return 1.;
    }
    motion::ease_out_quint(crate::transitions::progress(start, delay, dur, now))
}

/// M6: the sidebar step bar fills; "all good" then "Next step" slide in.
const BAR_FILL: Duration = Duration::from_millis(300);
const NEXT_STEP_DELAY: Duration = Duration::from_millis(80);
/// M12: the Verdict donut and bars grow on first show.
const DONUT_IN: Duration = Duration::from_millis(300);
const ALL_GOOD_IN: Duration = Duration::from_millis(250);

/// M6 and M7 timings measured from the videos.
const COLLAPSE: Duration = Duration::from_millis(300);
// T-137: a step change should not make the reviewer wait (was 90 + 380 ms).
const STEP_ENTER_DELAY: Duration = Duration::from_millis(40);
const STEP_ENTER: Duration = motion::dur::CONTENT;

/// The sidebar opens over the layout time and folds away quicker (T-137).
fn side_slide_dur(opening: bool) -> Duration {
    if opening {
        motion::dur::LAYOUT
    } else {
        motion::dur::CONTENT
    }
}

impl Fx {
    /// Whether anything is still moving at `now` (prunes finished entries).
    fn active(&mut self, now: Instant) -> bool {
        let live = |start: Instant, d: Duration| now.saturating_duration_since(start) < d;
        self.reveal.retain(|_, v| live(v.2, motion::dur::CONTENT));
        self.collapse.retain(|_, v| live(v.1, COLLAPSE));
        if self.focus.is_some_and(|f| !live(f.1, motion::dur::MICRO)) {
            self.focus = None;
        }
        if self
            .step_enter
            .is_some_and(|s| !live(s, STEP_ENTER_DELAY + STEP_ENTER))
        {
            self.step_enter = None;
        }
        if self
            .step_exit
            .is_some_and(|(_, s)| !live(s, STEP_ENTER_DELAY))
        {
            self.step_exit = None;
        }
        let done = |f: &mut Option<Instant>, d: Duration| {
            if f.is_some_and(|s| !live(s, d)) {
                *f = None;
            }
        };
        done(&mut self.composer_in, motion::dur::CONTENT);
        done(&mut self.visual_in, motion::dur::MICRO);
        done(&mut self.verdict_in, DONUT_IN);
        done(&mut self.side_slide, motion::dur::LAYOUT);
        done(&mut self.overlay_in, motion::dur::CONTENT);
        if self
            .tab_change
            .is_some_and(|s| !live(s, motion::dur::CONTENT))
        {
            self.tab_change = None;
        }
        let tools_moving = self
            .tool_in
            .borrow()
            .values()
            .any(|&s| live(s, motion::dur::MICRO));
        if self
            .ask_dock
            .is_some_and(|(_, s)| !live(s, motion::dur::LAYOUT))
        {
            self.ask_dock = None;
        }
        self.bar_from.retain(|_, v| live(v.1, BAR_FILL));
        if self.all_good.is_some_and(|(_, s)| !live(s, ALL_GOOD_IN)) {
            self.all_good = None;
        }
        if self
            .step_change
            .is_some_and(|(_, s)| !live(s, motion::dur::CONTENT))
        {
            self.step_change = None;
        }
        {
            use crate::transitions as tr;
            if self
                .sheet
                .is_some_and(|s| !live(s, tr::BAR_DELAY + motion::dur::CONTENT + tr::SHEET_IN))
            {
                self.sheet = None;
            }
            let stagger_end = tr::STAGGER * 8 + tr::BLOCK_IN;
            if self.ws_enter.is_some_and(|s| !live(s, stagger_end)) {
                self.ws_enter = None;
            }
            if self
                .hero
                .as_ref()
                .is_some_and(|h| h.start.is_some_and(|s| !live(s, tr::HERO)))
            {
                self.hero = None;
            }
        }
        self.focus.is_some()
            || self
                .row_hover
                .as_ref()
                .is_some_and(|(_, s)| live(*s, motion::dur::MICRO))
            || tools_moving
            || self.composer_in.is_some()
            || self.composer_out.is_some()
            || self.visual_in.is_some()
            || self.verdict_in.is_some()
            || self.tab_change.is_some()
            || self.side_slide.is_some()
            || self.overlay_in.is_some()
            || self.ask_dock.is_some()
            || !self.bar_from.is_empty()
            || self.all_good.is_some()
            || self.step_change.is_some()
            || self.sheet.is_some()
            || self.ws_enter.is_some()
            || self.hero.is_some()
            || self.step_enter.is_some()
            || self.step_exit.is_some()
            || !self.reveal.is_empty()
            || !self.collapse.is_empty()
    }
}

impl AppView {
    pub fn new(s: Session, opts: Options, cx: &mut Context<Self>) -> Self {
        let status = if opts.github {
            QueueStatus::Loading
        } else {
            QueueStatus::Offline
        };
        let focus = cx.focus_handle();
        chrome::set_view_focus(focus.clone());
        let mut me = Self {
            focus,
            nav: Navigator::new(0),
            theme: crate::settings::theme(),
            palette: crate::settings::palette_id(),
            approved: s.approvals(),
            s,
            help: false,
            keymap: Keymap::with_overrides(&crate::settings::keys()),
            viewer: None,
            last_question: None,
            help_sel: 0,
            help_capture: false,
            help_msg: None,
            help_scroll: ScrollHandle::new(),
            help_query: String::new(),
            help_searching: false,
            started: Instant::now(),
            sidebar: true,
            hunk_cur: 0,
            line_cur: 0,
            ext_cur: None,
            expand: HashMap::new(),
            expand_below: HashMap::new(),
            unfolded: HashSet::new(),
            folded: HashSet::new(),
            scroll: ScrollHandle::new(),
            smooth: motion::SmoothScroll::default(),
            follow: false,
            fx: Fx::default(),
            desc_title_spot: Default::default(),
            side_title_spot: Default::default(),
            root_spot: Default::default(),
            ws_spot: Default::default(),
            desc_bar_spot: Default::default(),
            tabs_spot: Default::default(),
            key_bar: None,
            last_tab: None,
            last_side: None,
            side_overlay: false,
            last_overlay: false,
            notes_hidden: false,
            expanded_notes: HashSet::new(),
            hidden_comments: HashSet::new(),
            expanded_comments: HashSet::new(),
            confirm_delete: None,
            center_note: 0,
            pill_spot: Default::default(),
            queue: QueueModel::new(opts.has_local, status),
            github: opts.github,
            open: None,
            history: History::default(),
            detail: None,
            detail_error: None,
            prepare: Prepare::Idle,
            local_stash: None,
            reviewing: None,
            visual: None,
            toast: None,
            toast_error: false,
            steps_scroll: ScrollHandle::new(),
            summary_scroll: ScrollHandle::new(),
            conversation: None,
            conversation_error: None,
            conv_scroll: ScrollHandle::new(),
            queue_scroll: ScrollHandle::new(),
            hscroll: Rc::default(),
            queue_rows: Rc::default(),
            reply: None,
            verdict_text: None,
            composing: None,
            focus_field: None,
            clear_reply: false,
            checks: None,
            verdict_scroll: ScrollHandle::new(),
            comment_field: None,
            composer_at: None,
            clear_comment: false,
            submitting: false,
            clear_verdict: false,
            posting: false,
            conv_refresh: false,
            last_frame: None,
            frame_cards: Default::default(),
            avatars: Default::default(),
            settings: None,
            settings_handler: None,
            ref_handler: None,
            agent_field: None,
            fill_agent: None,
            settings_scroll: ScrollHandle::new(),
            replan: false,
            setup: None,
            agent_ok: None,
            setup_handler: None,
            planning: None,
            plan_error: None,
            note_handler: None,
            comment_handler: None,
            row_handler: None,
            ask_open: false,
            ask_msgs: Vec::new(),
            ask_field: None,
            clear_ask: false,
            ask_agent: Arc::default(),
            ask_cancel: Arc::default(),
            desc_draft: None,
            narrow: false,
            win_w: 1280.,
            win_h: 800.,
            active: HashMap::new(),
            last_input: None,
            submitted: None,
            round: None,
            round_refresh: false,
            refresh_requested: false,
            again: None,
            thread_sel: None,
            refreshing: None,
            desc_field: None,
            filter_field: None,
            quiet_refresh: false,
            clear_filter: false,
            fill_desc: None,
            desc_cancel: Arc::default(),
            ask_scroll: ScrollHandle::new(),
            desc_scroll: ScrollHandle::new(),
            seen_sig: None,
        };
        if me.github {
            // Cached queue first (instant), then the fresh one (DECISIONS: cache).
            let cache = JsonCache::new(JsonCache::default_dir());
            if let Some(c) = cache.load::<Vec<QueueItem>>(QUEUE_KEY) {
                me.queue.set_items(c.value);
                me.queue.status = QueueStatus::Cached(c.saved_at);
            }
            me.refresh_queue(cx);
            // Who is signed in: the sidebar footer shows them (T-142).
            cx.spawn(async move |this, cx| {
                let login = cx
                    .background_executor()
                    .spawn(async { my_login(&GithubRest::new(SystemRunner)) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.viewer = login;
                    cx.notify();
                });
            })
            .detach();
            // T-117: the queue keeps itself fresh, quietly, every 5 minutes.
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(300))
                        .await;
                    if this
                        .update(cx, |view, cx| {
                            view.quiet_refresh = true;
                            view.refresh_queue(cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            // T-121: an open PR stays fresh too (comments, reviews, commits),
            // every minute, unless a field has the keys.
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(60))
                        .await;
                    if this
                        .update(cx, |view, cx| {
                            let on_pr = matches!(
                                view.nav.screen,
                                Screen::Workspace { .. } | Screen::Description { .. }
                            );
                            if on_pr && view.composing.is_none() {
                                view.refresh_open_pr(false, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            // T-111: a new user sees what is missing (gh, sign-in, agent).
            me.recheck_setup(cx, true);
            // REVIEW_SETUP=1 opens the Setup screen at launch, `=test` also
            // runs "Test connection" (dev).
            if let Ok(mode) = std::env::var("REVIEW_SETUP") {
                me.open_setup(cx);
                if mode == "test" {
                    me.setup_event(crate::setup::Event::TestAgent, cx);
                }
            }
        }
        me.refresh_agent_ok(cx);
        let view = cx.entity().downgrade();
        me.ref_handler = Some(Rc::new({
            let view = view.clone();
            move |path: String, line, app: &mut gpui::App| {
                let _ = view.update(app, |v, cx| v.goto_ref(&path, line, cx));
            }
        }));
        me.setup_handler = Some(Rc::new({
            let view = view.clone();
            move |ev, app: &mut gpui::App| {
                let _ = view.update(app, |v, cx| v.setup_event(ev, cx));
            }
        }));
        me.settings_handler = Some(Rc::new({
            let view = view.clone();
            move |ev, app: &mut gpui::App| {
                let _ = view.update(app, |v, cx| v.settings_event(ev, cx));
            }
        }));
        me.note_handler = Some(std::rc::Rc::new({
            let view = view.clone();
            move |idx, act, app: &mut gpui::App| {
                let _ = view.update(app, |v, cx| v.note_action(idx, act, cx));
            }
        }));
        me.comment_handler = Some(std::rc::Rc::new({
            let view = view.clone();
            move |key: &str, act, app: &mut gpui::App| {
                let _ = view.update(app, |v, cx| v.comment_action(key, act, cx));
            }
        }));
        me.row_handler = Some(std::rc::Rc::new(move |a, app: &mut gpui::App| {
            let _ = view.update(app, |v, cx| v.row_action(a, cx));
        }));
        me.sync_queue_count();
        // REVIEW_OPEN=owner/repo#N opens that PR at start (dev); with
        // REVIEW_AUTOSTART=1 the review starts as soon as it is prepared.
        if let Ok(spec) = std::env::var("REVIEW_OPEN")
            && let Some((repo, number)) = spec.split_once('#')
            && let Some((owner, name)) = repo.split_once('/')
            && let Ok(number) = number.parse()
        {
            let target = Target::Pr(PrRef::new(owner, name, number));
            // REVIEW_DELAY_MS waits before opening (dev: time to start a
            // screen recording of the transitions).
            match std::env::var("REVIEW_DELAY_MS")
                .ok()
                .and_then(|v| v.parse().ok())
            {
                Some(ms) => {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(ms))
                            .await;
                        let _ = this.update(cx, |view, cx| {
                            view.open_target(target, cx);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                None => me.open_target(target, cx),
            }
        }
        // REVIEW_START=workspace skips straight to the workspace (dev).
        if std::env::var("REVIEW_START").as_deref() == Ok("workspace") {
            me.open = Some(Target::Local);
            me.nav.open_pr(0);
            me.start_review();
            me.after_start_hooks(cx);
        }
        // REVIEW_KEYS="ljl?" replays typed characters through the keymap
        // (dev; useful where real keystrokes can't be synthesised).
        if let Ok(keys) = std::env::var("REVIEW_KEYS") {
            me.replay_keys(&keys, cx);
        }
        // REVIEW_KEYS_LATE="jjj|⌘b" replays keys after REVIEW_LATE_S seconds
        // (default 9, once GitHub's data is in; dev, for screenshots). `|`
        // separates groups, played 200 ms apart; a group is played whole, so
        // `⌘b` keeps its modifier.
        if let Ok(keys) = std::env::var("REVIEW_KEYS_LATE") {
            let keys = keys.replace("\\n", "\n").replace("\\e", "\u{1b}");
            let wait = std::env::var("REVIEW_LATE_S")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(9);
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(wait))
                    .await;
                for group in keys.split('|') {
                    let group = group.to_string();
                    let _ = this.update(cx, |view, cx| {
                        view.replay_keys(&group, cx);
                        cx.notify();
                    });
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                }
            })
            .detach();
        }
        me
    }

    /// A key or click while reviewing: count the time since the last one.
    fn note_activity(&mut self) {
        let now = Instant::now();
        if matches!(self.nav.screen, Screen::Workspace { .. })
            && let Some(last) = self.last_input
        {
            let gap = now.duration_since(last);
            if gap < IDLE {
                *self.active.entry(self.s.key.clone()).or_default() += gap;
            }
        }
        self.last_input = Some(now);
    }

    /// A short message at the bottom for [`TOAST`].
    /// Messages that report a failure ("Could not …", "… could not plan")
    /// show as errors: red, and up longer (T-091).
    fn show_toast(&mut self, msg: String, cx: &mut Context<Self>) {
        let error = msg.to_ascii_lowercase().contains("could not");
        self.toast_error = error;
        self.toast = Some((msg, Instant::now()));
        let wait = if error { TOAST_ERROR } else { TOAST };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }
}

/// The next (or previous) changed block after `cur = (hunk, line)` in a step
/// whose hunks have change blocks starting at `blocks[hunk]`.
fn next_change(
    blocks: &[Vec<usize>],
    cur: (usize, usize),
    forward: bool,
) -> Option<(usize, usize)> {
    let mut all = blocks
        .iter()
        .enumerate()
        .flat_map(|(h, starts)| starts.iter().map(move |&l| (h, l)));
    if forward {
        all.find(|&p| p > cur)
    } else {
        all.rfind(|&p| p < cur)
    }
}

/// The PR's state pill: label and color (unknown detail reads as open).
fn pr_state(t: &Theme, detail: Option<&PrDetail>) -> (&'static str, u32) {
    match detail.map(|d| (d.state.as_str(), d.is_draft)) {
        Some((_, true)) => ("Draft", t.colors.muted),
        Some(("MERGED", _)) => ("Merged", 0xa371f7),
        Some(("CLOSED", _)) => ("Closed", t.colors.deletion),
        _ => ("Open", t.colors.success),
    }
}

/// A small status pill such as "Open" or "Local": a hairline outline, a
/// coloured dot and quiet text (T-112).
fn pill(t: &Theme, label: &'static str, color: u32) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(8.))
        .rounded(px(crate::settings::pill()))
        .border_1()
        .border_color(rgba(t.colors.hairline_strong))
        .text_color(rgb(t.colors.muted))
        .text_size(crate::components::fs(13.))
        .child(div().size(px(6.)).rounded_full().bg(rgb(color)))
        .child(label)
}

/// A step's subtitle file part: `name.rs`, or `name.rs +2` when the step
/// spans more files (v1-03).
fn step_files(s: &Session, step: usize) -> String {
    files_label(
        s.steps[step]
            .hunks
            .iter()
            .map(|&k| s.hunks[k].path.as_str()),
    )
}

/// The first file's name plus how many other distinct files follow.
fn files_label<'a>(paths: impl Iterator<Item = &'a str>) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for p in paths {
        if !seen.contains(&p) {
            seen.push(p);
        }
    }
    let Some(first) = seen.first() else {
        return String::new();
    };
    let name = first.rsplit('/').next().unwrap_or(first);
    match seen.len() {
        1 => name.to_string(),
        n => format!("{name} +{}", n - 1),
    }
}

/// `~/dev/repo` instead of `/Users/me/dev/repo`.
fn home_relative(path: &std::path::Path) -> String {
    shell::platform::home_relative(path)
}

impl Focusable for AppView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

/// j/k, ^D/^U, gg/G on a plain scrolling page.
fn scroll_by(handle: &ScrollHandle, a: KeyAction) {
    let max = f32::from(handle.max_offset().y);
    let y = -f32::from(handle.offset().y);
    let y = match a {
        KeyAction::MoveDown => y + 80.,
        KeyAction::MoveUp => y - 80.,
        KeyAction::HalfPageDown => y + 400.,
        KeyAction::HalfPageUp => y - 400.,
        KeyAction::GoTop => 0.,
        KeyAction::GoBottom => max,
        _ => return,
    };
    handle.set_offset(gpui::point(px(0.), px(-y.clamp(0., max))));
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_step_row_does_not_repeat_the_file_its_title_names() {
        use super::step_subtitle;
        let t = "Review crates/shell/src/keymap.rs";
        assert_eq!(step_subtitle(t, "keymap.rs", 0, 8), "0 of 8 reviewed");
        assert_eq!(
            step_subtitle(t, "keymap.rs +2", 1, 8),
            "+2 more files, 1 of 8 reviewed"
        );
        // An agent's title says nothing about files: the name stays.
        assert_eq!(
            step_subtitle("Add the cache layer", "cache.rs +1", 0, 3),
            "cache.rs +1, 0 of 3 reviewed"
        );
        assert_eq!(step_subtitle("x", "", 0, 0), "0 of 0 reviewed");
    }

    #[test]
    fn history_goes_back_and_forward_and_forgets_the_future_on_a_new_screen() {
        use super::*;
        let pr = |n| Some(Target::Pr(git::PrRef::new("o", "r", n)));
        let mut h = History::default();
        let (a, b, c) = (
            Screen::Queue,
            Screen::Description { pr: 1 },
            Screen::Workspace {
                pr: 1,
                tab: Tab::Changes,
            },
        );
        h.observe(&a, &None);
        h.observe(&b, &pr(1));
        h.observe(&c, &pr(1));
        assert_eq!(h.target(-1, &pr(1)), Some(&b));
        assert_eq!(h.target(1, &pr(1)), None);
        h.pos = 0;
        assert_eq!(h.target(1, &pr(1)), Some(&b));
        // Another PR is open now: its screens are not restored, the queue is.
        assert_eq!(h.target(1, &pr(2)), None);
        h.pos = 1;
        assert_eq!(h.target(-1, &pr(2)), Some(&a));
        // A new screen from the middle drops what was ahead.
        h.observe(&a, &None);
        assert_eq!(h.entries.len(), 3);
        assert_eq!(h.target(1, &None), None);
    }

    use super::*;

    fn entry(author: &str, at: &str, kind: git::EntryKind) -> git::Entry {
        git::Entry {
            id: None,
            bot: false,
            author: author.to_string(),
            body: String::new(),
            created_at: at.to_string(),
            kind,
        }
    }

    #[test]
    fn activity_toast_names_new_activity_by_others() {
        let c = || git::EntryKind::Comment;
        let old = vec![entry("ann", "2026-11-28T10:00:00Z", c())];
        assert_eq!(activity_toast(&old, &old, Some("me")), None);
        let mine = [old.clone(), vec![entry("me", "2026-11-28T11:00:00Z", c())]].concat();
        assert_eq!(activity_toast(&old, &mine, Some("me")), None);
        let one = [old.clone(), vec![entry("ann", "2026-11-28T11:00:00Z", c())]].concat();
        assert_eq!(
            activity_toast(&old, &one, Some("me")).as_deref(),
            Some("ann commented")
        );
        let two = [one.clone(), vec![entry("bob", "2026-11-28T12:00:00Z", c())]].concat();
        assert_eq!(
            activity_toast(&old, &two, Some("me")).as_deref(),
            Some("2 new comments")
        );
        let approve = git::EntryKind::Review {
            state: "APPROVED".to_string(),
        };
        let rev = [two, vec![entry("bob", "2026-11-28T13:00:00Z", approve)]].concat();
        assert_eq!(
            activity_toast(&old, &rev, Some("me")).as_deref(),
            Some("bob approved")
        );
    }
    use super::{files_label, next_change};

    #[test]
    fn step_subtitle_names_the_first_file_and_counts_the_rest() {
        let label = |p: &[&str]| files_label(p.iter().copied());
        assert_eq!(label(&["a/x.rs", "a/x.rs"]), "x.rs");
        assert_eq!(label(&["a/x.rs", "b/y.rs", "a/x.rs", "c.rs"]), "x.rs +2");
        assert_eq!(label(&[]), "");
    }

    #[test]
    fn change_jumps_cross_hunks_and_stop_at_the_ends() {
        let blocks = vec![vec![2, 6], vec![], vec![1]];
        assert_eq!(next_change(&blocks, (0, 0), true), Some((0, 2)));
        assert_eq!(next_change(&blocks, (0, 2), true), Some((0, 6)));
        assert_eq!(next_change(&blocks, (0, 6), true), Some((2, 1)));
        assert_eq!(next_change(&blocks, (2, 1), true), None);
        assert_eq!(next_change(&blocks, (2, 1), false), Some((0, 6)));
        assert_eq!(next_change(&blocks, (0, 3), false), Some((0, 2)));
        assert_eq!(next_change(&blocks, (0, 2), false), None);
    }
}
