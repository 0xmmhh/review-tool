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

/// A sidebar tab's place in the strip.
fn tab_index(tab: Tab) -> usize {
    match tab {
        Tab::Changes => 0,
        Tab::Conversation => 1,
        Tab::Verdict => 2,
    }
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
    keymap: Keymap,
    started: Instant,
    sidebar: bool,
    approved: HashSet<HunkId>,
    hunk_cur: usize,
    line_cur: usize,
    /// Context lines revealed above each hunk.
    expand: HashMap<HunkId, u32>,
    /// Context lines revealed below each hunk (`]`).
    expand_below: HashMap<HunkId, u32>,
    unfolded: HashSet<HunkId>,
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
    /// The agent summary shown whole, not in four lines (T-124).
    summary_open: bool,
    tab_spots: [crate::transitions::Spot; 3],
    tabs_spot: crate::transitions::Spot,
    /// The workspace and the Ask pill, for the M8 morph (T-104).
    ws_spot: crate::transitions::Spot,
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
    /// Fetch the CI checks again (on entering the Verdict tab).
    checks_refresh: bool,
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
    /// Clicks on note cards ("Comment with this", "Dismiss"), set at start.
    note_handler: Option<diffview::NoteHandler>,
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
        ToggleSummaryAct,
        RetryAct,
        ReadDescriptionAct,
        AskBackAct,
        VisualYankAct,
        VisualEscAct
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
    /// M6: when each hunk was approved (its header dot turns green).
    approved_at: HashMap<HunkId, Instant>,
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
    /// M12: the sidebar tab highlight leaving this tab; the Verdict's first
    /// show (the donut and bars grow).
    tab_change: Option<(Tab, Instant)>,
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
        self.approved_at.retain(|_, s| live(*s, motion::dur::MICRO));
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
            .is_some_and(|(_, s)| !live(s, motion::dur::CONTENT))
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
            || !self.approved_at.is_empty()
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
        let mut me = Self {
            focus: cx.focus_handle(),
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
            started: Instant::now(),
            sidebar: true,
            hunk_cur: 0,
            line_cur: 0,
            expand: HashMap::new(),
            expand_below: HashMap::new(),
            unfolded: HashSet::new(),
            scroll: ScrollHandle::new(),
            smooth: motion::SmoothScroll::default(),
            follow: false,
            fx: Fx::default(),
            desc_title_spot: Default::default(),
            side_title_spot: Default::default(),
            root_spot: Default::default(),
            ws_spot: Default::default(),
            last_tab: None,
            last_side: None,
            side_overlay: false,
            last_overlay: false,
            summary_open: false,
            tab_spots: Default::default(),
            tabs_spot: Default::default(),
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
            setup_handler: None,
            planning: None,
            plan_error: None,
            note_handler: None,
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
            checks_refresh: false,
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
        }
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
            move |idx, comment, app: &mut gpui::App| {
                let _ = view.update(app, |v, cx| v.note_action(idx, comment, cx));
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

    /// Dev hooks that act once a review has started (`REVIEW_ASK`,
    /// `REVIEW_DRAFT`, `REVIEW_HOLD`, `REVIEW_KEYS_AFTER_START`): after a PR's
    /// autostart, or at launch with `REVIEW_START=workspace`.
    fn after_start_hooks(&mut self, cx: &mut Context<Self>) {
        // REVIEW_ASK="question" opens the Ask panel and asks it
        // about the cursor line (dev; runs the real agent).
        // REVIEW_WORST_ASK=1: a long made-up conversation in the panel (dev).
        if crate::worst::enabled() && std::env::var_os("REVIEW_WORST_ASK").is_some() {
            self.ask_open = true;
            self.ask_msgs = crate::worst::ask();
        }
        if let Ok(q) = std::env::var("REVIEW_ASK") {
            self.ask_open = true;
            self.ask_question(q, cx);
        }
        // REVIEW_DRAFT="text" holds a comment on the cursor line
        // (dev; local only, never posted).
        if let Ok(text) = std::env::var("REVIEW_DRAFT")
            && let Some(&k) = self.step_hunks().get(self.hunk_cur)
        {
            let line = self.s.hunks[k].lines[self.line_cur].clone();
            let _ = self.s.add_draft(k, &line, &text);
        }
        // REVIEW_HOLD="j:60" presses `j` 60 times at key-repeat
        // pace (33 ms), like a held key (dev; with REVIEW_PROFILE).
        if let Ok(hold) = std::env::var("REVIEW_HOLD")
            && let Some((key, n)) = hold.split_once(':')
            && let Ok(n) = n.parse::<usize>()
        {
            let key = key.to_string();
            cx.spawn(async move |this, cx| {
                for _ in 0..n {
                    cx.background_executor()
                        .timer(Duration::from_millis(33))
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        let start = Instant::now();
                        view.replay_keys(&key, cx);
                        if std::env::var_os("REVIEW_PROFILE").is_some() {
                            eprintln!(
                                "review: hold key handled in {:.1} ms",
                                start.elapsed().as_secs_f32() * 1000.
                            );
                        }
                    });
                }
            })
            .detach();
        }
        // REVIEW_KEYS_AFTER_START="d\n" replays keys in the review
        // (dev; `\n` is Enter).
        if let Ok(keys) = std::env::var("REVIEW_KEYS_AFTER_START") {
            let keys = keys
                .replace("\\n", "\n")
                .replace("\\t", "\t")
                .replace("\\e", "\u{1b}");
            // With REVIEW_DELAY_MS, `|`-separated groups play 700 ms apart
            // after a 1 s pause, so a recording shows each motion.
            if std::env::var_os("REVIEW_DELAY_MS").is_some() {
                let groups: Vec<String> = keys.split('|').map(str::to_string).collect();
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1000))
                        .await;
                    for g in groups {
                        let _ = this.update(cx, |view, cx| {
                            view.replay_keys(&g, cx);
                            cx.notify();
                        });
                        cx.background_executor()
                            .timer(Duration::from_millis(700))
                            .await;
                    }
                })
                .detach();
                return;
            }
            self.replay_keys(&keys, cx);
            eprintln!(
                "review: after keys screen={:?} step={} cursor={:?} visual={:?}",
                self.nav.screen,
                self.nav.step,
                (self.hunk_cur, self.line_cur),
                self.visual
            );
        }
    }

    /// Feed typed characters through the keymap (dev hooks).
    fn replay_keys(&mut self, keys: &str, cx: &mut Context<Self>) {
        let (mut ctrl, mut cmd) = (false, false);
        for (i, c) in keys.chars().enumerate() {
            // `^j` is ctrl-j, `⌘j` is cmd-j.
            if c == '^' && !ctrl {
                ctrl = true;
                continue;
            }
            if c == '⌘' && !cmd {
                cmd = true;
                continue;
            }
            let ch = if ctrl || cmd {
                c.to_ascii_lowercase()
            } else {
                c
            }
            .to_string();
            let name = match c {
                '\n' => "enter",
                '\t' => "tab",
                '\u{1b}' => "escape",
                ' ' => "space",
                _ => ch.as_str(),
            };
            // The keys screen owns the keyboard while it is open.
            if self.help && self.help_press(name, Some(&ch), (ctrl, false, false, cmd), cx) {
                (ctrl, cmd) = (false, false);
                continue;
            }
            let key = Key::from_platform(name, Some(&ch), ctrl, false, false, cmd);
            (ctrl, cmd) = (false, false);
            if let Feed::Actions(actions) = self.keymap.feed(self.mode(), &key, i as u64) {
                for action in actions {
                    self.dispatch(action, cx);
                }
            }
        }
        if let Some(action) = self.keymap.tick(u64::MAX) {
            self.dispatch(action, cx);
        }
    }

    fn start_review(&mut self) {
        if matches!(self.nav.screen, Screen::Queue) {
            self.nav.open_pr(0);
        }
        self.nav.start_review(self.s.steps.len());
        self.reviewing = self.open.clone();
        self.nav.step = self
            .s
            .saved_step()
            .min(self.s.steps.len().saturating_sub(1));
        self.steps_scroll.scroll_to_item(self.nav.step);
        self.reset_cursor();
    }

    /// Which keymap mode owns the keyboard right now.
    fn mode(&self) -> Mode {
        if self.help {
            Mode::Overlay
        } else if self.composing.is_some() {
            Mode::Insert
        } else if self.visual.is_some() && matches!(self.nav.screen, Screen::Workspace { .. }) {
            Mode::VisualLine
        } else {
            Mode::Normal
        }
    }

    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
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

    /// Time spent on the review open now.
    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        motion::for_key(|| self.on_key_inner(ev, cx));
    }

    fn on_key_inner(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        self.note_activity();
        if std::env::var_os("REVIEW_PROFILE").is_some() {
            eprintln!(
                "review: key {:?} char {:?} mode {:?}",
                ev.keystroke.key,
                ev.keystroke.key_char,
                self.mode()
            );
        }
        if self.help && self.help_key(ev, cx) {
            return;
        }
        if self.settings.is_some() && self.composing.is_none() && self.settings_key(ev, cx) {
            return;
        }
        // The setup checklist takes the keys (T-113).
        if let Some(st) = self.setup.as_ref() {
            if let Some(e) = crate::setup::key(st, &ev.keystroke.key) {
                self.setup_event(e, cx);
            }
            return;
        }
        // ⌘↵ saves the description draft from its Preview too (T-115).
        if ev.keystroke.key == "enter"
            && ev.keystroke.modifiers.platform
            && matches!(self.nav.screen, Screen::Description { .. })
            && self.desc_draft.is_some()
        {
            self.save_description(cx);
            return cx.notify();
        }
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let key = Key::from_platform(
            &k.key,
            k.key_char.as_deref(),
            m.control,
            m.alt,
            m.shift,
            m.platform,
        );
        let fed = self.keymap.feed(self.mode(), &key, self.now_ms());
        match fed {
            Feed::Actions(actions) => {
                for action in actions {
                    self.dispatch(action, cx);
                }
            }
            // A prefix (`g`, `[`, `]`, `z`): resolve it on its own if no
            // second key arrives in time.
            Feed::Pending => {
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(SEQUENCE_TIMEOUT_MS + 10))
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        if let Some(action) = view.keymap.tick(view.now_ms()) {
                            view.dispatch(action, cx);
                        }
                    });
                })
                .detach();
            }
            Feed::Unbound => {}
        }
    }

    /// Help, setup or Settings on top: keys belong to it, not to the screen below.
    fn overlay_open(&self) -> bool {
        self.help || self.setup.is_some() || self.settings.is_some()
    }

    fn dispatch(&mut self, action: KeyAction, cx: &mut Context<Self>) {
        if self.help {
            if matches!(action, KeyAction::Help | KeyAction::Cancel) {
                self.help = false;
            }
            return cx.notify();
        }
        if self.overlay_open() && matches!(action, KeyAction::NextTab | KeyAction::PrevTab) {
            return;
        }
        if action == KeyAction::Help {
            self.help = true;
            return cx.notify();
        }
        if action == KeyAction::Settings {
            self.open_settings(cx);
            return cx.notify();
        }
        if action == KeyAction::RetryAgent {
            self.retry_agent(cx);
            return cx.notify();
        }
        if action == KeyAction::DraftDescription {
            self.draft_description(cx);
            return cx.notify();
        }
        if action == KeyAction::ToggleSummary {
            self.summary_open = !self.summary_open;
            return cx.notify();
        }
        // `o`: the selected (queue) or open PR in the browser.
        if action == KeyAction::OpenOnGithub {
            let target = match self.nav.screen {
                Screen::Queue => self.queue.target(),
                _ => self.open.clone(),
            };
            match target {
                Some(Target::Pr(pr)) => cx.open_url(&pr_url(&pr)),
                _ => self.show_toast("A local review has no GitHub page".into(), cx),
            }
            return cx.notify();
        }
        if self.side_overlay && action == KeyAction::Cancel {
            self.side_overlay = false;
            return cx.notify();
        }
        match self.nav.screen.clone() {
            Screen::Queue => match action {
                // Any move keeps the selected row on screen (T-124).
                KeyAction::MoveDown
                | KeyAction::MoveUp
                | KeyAction::HalfPageDown
                | KeyAction::HalfPageUp
                | KeyAction::GoTop
                | KeyAction::GoBottom => {
                    match action {
                        KeyAction::MoveDown => self.queue.move_selection(1),
                        KeyAction::MoveUp => self.queue.move_selection(-1),
                        KeyAction::HalfPageDown => self.queue.move_selection(5),
                        KeyAction::HalfPageUp => self.queue.move_selection(-5),
                        KeyAction::GoTop => self.queue.move_selection(isize::MIN / 2),
                        _ => self.queue.move_selection(isize::MAX / 2),
                    }
                    self.queue_follow_selection();
                }
                KeyAction::Confirm => {
                    if let Some(target) = self.queue.target() {
                        self.open_target(target, cx);
                    }
                }
                KeyAction::ReviewFirst => {
                    if let Some(target) = self.queue.select_first_waiting() {
                        self.open_target(target, cx);
                    }
                }
                KeyAction::Refresh => self.refresh_queue(cx),
                // `/` filters the queue; esc drops the filter (T-117).
                KeyAction::Filter => {
                    self.composing = Some(Field::Filter);
                    self.focus_field = Some(Some(Field::Filter));
                }
                KeyAction::Cancel if !self.queue.filter.is_empty() => self.drop_filter(),
                KeyAction::BackToQueue => cx.quit(),
                _ => {}
            },
            Screen::Description { .. } => match action {
                // With a draft: ↵ edits it, esc throws it away.
                KeyAction::Confirm if self.desc_draft.as_ref().is_some_and(|d| !d.writing) => {
                    self.desc_to_write();
                }
                KeyAction::NextTab | KeyAction::PrevTab
                    if self.desc_draft.as_ref().is_some_and(|d| !d.writing) =>
                {
                    self.desc_to_write();
                }
                KeyAction::MoveDown
                | KeyAction::MoveUp
                | KeyAction::HalfPageDown
                | KeyAction::HalfPageUp
                | KeyAction::GoTop
                | KeyAction::GoBottom
                    if self.desc_draft.is_some() =>
                {
                    scroll_by(&self.desc_scroll, action)
                }
                KeyAction::Cancel if self.desc_draft.is_some() => self.discard_description(),
                KeyAction::Refresh => self.refresh_requested = true,
                KeyAction::Confirm => self.confirm_description(),
                KeyAction::MoveDown
                | KeyAction::MoveUp
                | KeyAction::HalfPageDown
                | KeyAction::HalfPageUp
                | KeyAction::GoTop
                | KeyAction::GoBottom => scroll_by(&self.desc_scroll, action),
                KeyAction::BackToQueue | KeyAction::Cancel => self.nav.back(),
                _ => {}
            },
            Screen::Workspace { .. } if self.composing.is_some() => {
                if action == KeyAction::Cancel && self.composing == Some(Field::Comment) {
                    self.cancel_composer();
                } else if action == KeyAction::Cancel && self.ask_open {
                    // esc in the Ask field closes the panel at once.
                    self.composing = None;
                    self.focus_field = Some(None);
                    self.ask_open = false;
                    self.fx.ask_dock = Some((false, Instant::now()));
                } else if action == KeyAction::Cancel {
                    self.composing = None;
                    self.focus_field = Some(None);
                }
            }
            Screen::Workspace {
                tab: Tab::Verdict, ..
            } if self.verdict_key(action, cx) => {}
            Screen::Workspace {
                tab: Tab::Conversation,
                ..
            } if self.conversation_key(action, cx) => {}
            Screen::Workspace { .. } if self.visual_key(action, cx) => {}
            Screen::Workspace {
                tab: Tab::Changes, ..
            } if self.note_key(action, cx) => {}
            Screen::Workspace { .. } => {
                let (before, step) = (self.hunk_cur, self.nav.step);
                self.workspace_key(action);
                if self.hunk_cur != before && self.nav.step == step {
                    self.fx.focus = Some((before, Instant::now()));
                }
            }
        }
        if std::mem::take(&mut self.replan) {
            let level = self.s.importance().label();
            self.s.planned_by_agent = false;
            match plan_job(&mut self.s) {
                Some(job) => {
                    self.show_toast(format!("Marked {level}, planning again"), cx);
                    self.spawn_planning(job, cx);
                }
                None => self.show_toast(format!("Marked {level}"), cx),
            }
        }
        if std::mem::take(&mut self.refresh_requested) {
            self.refresh_open_pr(true, cx);
        }
        if std::mem::take(&mut self.conv_refresh) {
            self.load_conversation(cx);
        }
        if std::mem::take(&mut self.checks_refresh) {
            self.round_refresh = true;
            self.load_checks(cx);
        }
        cx.notify();
    }

    /// Keys of the Verdict tab: `j/k` scroll, `↵` writes the verdict,
    /// `Y` copies the review for an agent.
    fn verdict_key(&mut self, action: KeyAction, cx: &mut Context<Self>) -> bool {
        if let Some(sent) = self.sent_view() {
            match action {
                KeyAction::BackToQueue => {
                    self.go_to_queue(cx);
                    return true;
                }
                KeyAction::Confirm if sent.new > 0 => {
                    self.go_first_new();
                    return true;
                }
                KeyAction::Confirm => {
                    self.review_again();
                    return true;
                }
                _ => {}
            }
        }
        if matches!(action, KeyAction::GoTop | KeyAction::GoBottom) {
            scroll_by(&self.verdict_scroll, action);
            return true;
        }
        let step = match action {
            KeyAction::MoveDown => 80.,
            KeyAction::MoveUp => -80.,
            KeyAction::HalfPageDown => 400.,
            KeyAction::HalfPageUp => -400.,
            KeyAction::Confirm => {
                self.composing = Some(Field::Verdict);
                self.focus_field = Some(Some(Field::Verdict));
                return true;
            }
            KeyAction::CopyForAgent => {
                let text = self.agent_handoff(cx);
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                // "…on the clipboard, and off this review" (v1-15).
                self.s.clear_drafts();
                self.show_toast("Copied the review for an agent".into(), cx);
                return true;
            }
            _ => return false,
        };
        let max = f32::from(self.verdict_scroll.max_offset().y);
        if std::env::var_os("REVIEW_PROFILE").is_some() {
            let b = self.verdict_scroll.bounds();
            let kids: Vec<String> = (0..4)
                .filter_map(|i| self.verdict_scroll.bounds_for_item(i))
                .map(|c| {
                    format!(
                        "{:.0}+{:.0}",
                        f32::from(c.top() - b.top()),
                        f32::from(c.size.height)
                    )
                })
                .collect();
            eprintln!(
                "review: verdict scroll h={:.0} max={max:.0} children={kids:?}",
                f32::from(b.size.height)
            );
        }
        let y = (-f32::from(self.verdict_scroll.offset().y) + step).clamp(0., max);
        self.verdict_scroll.set_offset(gpui::point(px(0.), px(-y)));
        true
    }

    /// "Copy as AI prompt": what to fix, as plain text for a coding agent.
    /// Line comments (`path:line — text`) join this with T-080.
    fn agent_handoff(&self, cx: &Context<Self>) -> String {
        let what = match &self.s.pr {
            Some(d) => format!("{} — {}", d.pr.key(), d.title),
            None => format!("{} ({})", self.s.branch, self.s.target),
        };
        let verdict = self
            .verdict_text
            .as_ref()
            .map(|v| v.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let p = self.progress();
        let mut out = format!(
            "Review of {what}\n{} of {} changes reviewed.\n",
            p.approved, p.total
        );
        if !verdict.is_empty() {
            out.push_str(&format!("\n{verdict}\n"));
        }
        let comments: Vec<String> = self
            .s
            .drafts()
            .iter()
            .filter_map(|d| {
                let (i, _) = self.s.draft_pos(d)?;
                Some(format!("{}:{} — {}", self.s.hunks[i].path, d.line, d.text))
            })
            .collect();
        if !comments.is_empty() {
            out.push_str("\nLine comments:\n");
            for c in comments {
                out.push_str(&format!("- {c}\n"));
            }
        }
        out
    }

    /// What the Submit tab says was sent: the review just sent from here,
    /// else your latest one on GitHub (T-117), unless you chose to write
    /// another.
    fn sent_view(&self) -> Option<Submitted> {
        let pr = &self.s.pr.as_ref()?.pr;
        if self.again.as_ref() == Some(pr) {
            return None;
        }
        let round = self.round.as_ref().filter(|r| r.pr == *pr);
        // You went through everything pushed since your review: the old
        // verdict card steps aside for the form, to give a new one (T-144).
        if round
            .is_some_and(|r| !r.new.is_empty() && r.new.iter().all(|id| self.approved.contains(id)))
        {
            return None;
        }
        let local = self.submitted.as_ref().filter(|x| x.pr == *pr);
        match (local, round) {
            (Some(x), r) => Some(Submitted {
                commits: r.map_or(0, |r| r.commits),
                new: r.map_or(0, |r| r.new.len()),
                ..x.clone()
            }),
            (None, Some(r)) => Some(Submitted {
                pr: pr.clone(),
                event: match r.review.state.as_str() {
                    "APPROVED" => "APPROVE",
                    "CHANGES_REQUESTED" => "REQUEST_CHANGES",
                    _ => "COMMENT",
                }
                .to_string(),
                comments: None,
                notice: None,
                at: Some(r.review.submitted_at.clone()),
                commits: r.commits,
                new: r.new.len(),
            }),
            (None, None) => None,
        }
    }

    /// "Write another review": the sent card steps aside for the form.
    fn review_again(&mut self) {
        self.again = self.s.pr.as_ref().map(|d| d.pr.clone());
        self.submitted = None;
    }

    /// Whether hunk `id` changed after your last review of this PR.
    fn is_new_since(&self, id: &HunkId) -> bool {
        self.round
            .as_ref()
            .is_some_and(|r| self.s.pr.as_ref().is_some_and(|d| d.pr == r.pr) && r.new.contains(id))
    }

    /// Your latest review of the open PR on GitHub (made here or on
    /// github.com) and the lines changed since its commit (T-117).
    fn load_round(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.s.pr.clone() else {
            return;
        };
        let Some(root) = crate::settings::workspace() else {
            return;
        };
        let job_detail = d.clone();
        let job = cx.background_executor().spawn(async move {
            let d = job_detail;
            let Some(review) = GithubRest::new(SystemRunner)
                .my_review(&d.pr)
                .map_err(|e| e.to_string())?
            else {
                return Ok::<_, String>(None);
            };
            if review.commit == d.head_sha {
                return Ok(Some((review, git::Changed::new(), 0)));
            }
            let lg = git::LocalGit::new(SystemRunner);
            let repo = lg.repo_dir(&root, &d.pr);
            let (changed, commits) = lg
                .changed_since(&repo, &review.commit, &d.head_sha)
                .map_err(|e| e.to_string())?;
            Ok(Some((review, changed, commits)))
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if view.s.pr.as_ref().is_none_or(|x| x.pr != d.pr) {
                    return;
                }
                match result {
                    Ok(Some((review, changed, commits))) => {
                        let new = view
                            .s
                            .hunks
                            .iter()
                            .filter(|h| {
                                changed.get(&h.path).is_some_and(|rs| {
                                    rs.iter().any(|r| {
                                        r.start < h.new.end.max(h.new.start + 1)
                                            && h.new.start < r.end
                                    })
                                })
                            })
                            .map(|h| h.id.clone())
                            .collect();
                        view.round = Some(Round {
                            pr: d.pr.clone(),
                            review,
                            commits,
                            new,
                        });
                    }
                    Ok(None) => view.round = None,
                    Err(e) => eprintln!("review: could not load your last review: {e}"),
                }
                view.frame_cards.borrow_mut().clear();
                cx.notify();
            });
        })
        .detach();
    }

    /// `↵` on "Review the new changes": the first hunk changed since your review.
    fn go_first_new(&mut self) {
        let Some(r) = &self.round else {
            return;
        };
        let first = self.s.steps.iter().enumerate().find_map(|(si, st)| {
            st.hunks
                .iter()
                .position(|&k| r.new.contains(&self.s.hunks[k].id))
                .map(|h| (si, h))
        });
        let Some((step, h)) = first else {
            return;
        };
        self.nav.set_tab(Tab::Changes);
        if step != self.nav.step {
            self.go_step(step as isize - self.nav.step as isize);
        }
        self.hunk_cur = h;
        self.line_cur = 0;
        let k = self.s.steps[step].hunks[h];
        let id = self.s.hunks[k].id.clone();
        if self.collapsed(k) {
            self.unfolded.insert(id);
        }
        self.follow = true;
    }

    /// CI check runs of the PR under review, in the background.
    fn load_checks(&mut self, cx: &mut Context<Self>) {
        let Some(pr) = self.s.pr.as_ref().map(|d| d.pr.clone()) else {
            return;
        };
        let job_pr = pr.clone();
        let job = cx
            .background_executor()
            .spawn(async move { GithubRest::new(SystemRunner).checks(&job_pr) });
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(|e| e.to_string());
            let _ = this.update(cx, |view, cx| {
                if view.s.pr.as_ref().is_some_and(|d| d.pr == pr) {
                    view.checks = Some((pr, result));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// ⌘↵ posts the reply, esc leaves the composer; `true` when handled.
    fn composer_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        match k.key.as_str() {
            // The Ask field: ↵ asks, ⇧↵ is a new line (v1-10).
            "enter" if self.composing == Some(Field::Ask) && !k.modifiers.shift => {
                self.submit_ask(cx)
            }
            // The agent command is one line: ↵ saves it.
            "enter" if self.composing == Some(Field::Agent) => self.save_agent_cmd(cx),
            // ⌘⇧↵ requests changes, ⌥⌘↵ only comments (T-113).
            "enter"
                if k.modifiers.platform
                    && (k.modifiers.shift || k.modifiers.alt)
                    && self.composing == Some(Field::Verdict) =>
            {
                let own = self.s.pr.as_ref().is_some_and(|d| d.viewer_is_author);
                let verdict = if k.modifiers.shift && !own {
                    git::Verdict::RequestChanges
                } else {
                    git::Verdict::Comment
                };
                self.submit_review(verdict, cx)
            }
            // ⌥⌘↵ in the line composer posts the comment at once (T-118).
            "enter"
                if k.modifiers.platform
                    && k.modifiers.alt
                    && self.composing == Some(Field::Comment)
                    && self.s.pr.is_some() =>
            {
                self.comment_now(cx)
            }
            "enter" if k.modifiers.platform => match self.composing {
                Some(Field::Reply) => self.post_reply(cx),
                Some(Field::Comment) => self.add_to_review(cx),
                Some(Field::Ask) => self.submit_ask(cx),
                Some(Field::Agent) => self.save_agent_cmd(cx),
                Some(Field::Description) => self.save_description(cx),
                Some(Field::Filter) => return false,
                // The primary verdict: approve, or comment on your own PR.
                Some(Field::Verdict) => {
                    let own = self.s.pr.as_ref().is_some_and(|d| d.viewer_is_author);
                    self.submit_review(
                        if own {
                            git::Verdict::Comment
                        } else {
                            git::Verdict::Approve
                        },
                        cx,
                    )
                }
                None => return false,
            },
            "escape" if self.composing == Some(Field::Comment) => self.cancel_composer(),
            "escape" if self.composing == Some(Field::Filter) => self.drop_filter(),
            // esc or ⇧⌘P (as on GitHub) from Write back to Preview.
            "escape" if self.composing == Some(Field::Description) => self.desc_to_preview(cx),
            "p" if self.composing == Some(Field::Description)
                && k.modifiers.platform
                && k.modifiers.shift =>
            {
                self.desc_to_preview(cx)
            }
            // esc in the Ask field closes the whole panel.
            "escape" if self.composing == Some(Field::Ask) && self.ask_open => {
                self.composing = None;
                self.focus_field = Some(None);
                self.ask_open = false;
                self.fx.ask_dock = Some((false, Instant::now()));
            }
            "escape" => {
                self.composing = None;
                self.focus_field = Some(None);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// How many of the agent's notes sit in step `i`.
    fn step_notes(&self, i: usize) -> usize {
        let Some(st) = self.s.steps.get(i) else {
            return 0;
        };
        if !crate::settings::ai_notes() {
            return 0;
        }
        self.s
            .notes
            .iter()
            .filter_map(|n| self.s.note_pos(n))
            .filter(|(k, _)| st.hunks.contains(k))
            .count()
    }

    /// `a`: dock the Ask panel and put the cursor in its field.
    fn open_ask(&mut self) {
        if !self.ask_open {
            self.fx.ask_dock = Some((true, Instant::now()));
        }
        self.ask_open = true;
        self.composing = Some(Field::Ask);
        self.focus_field = Some(Some(Field::Ask));
    }

    /// What a question is about now: the chip label and the code. The
    /// visual selection if there is one, else the cursor line with a few
    /// lines around it.
    fn ask_context(&self) -> Option<(String, String)> {
        let &k = self.step_hunks().get(self.hunk_cur)?;
        let h = &self.s.hunks[k];
        let line_no = |l: &diff::Line| l.new_no.or(l.old_no);
        if let Some(a) = self.visual {
            let hunks: Vec<&Hunk> = self
                .step_hunks()
                .iter()
                .map(|&k| &self.s.hunks[k])
                .collect();
            let text = yank::yank(&hunks, a, (self.hunk_cur, self.line_cur));
            let label = yank::label(&text).to_string();
            let name = label.rsplit('/').next().unwrap_or(&label).to_string();
            return Some((name, text));
        }
        let l = h.lines.get(self.line_cur)?;
        let lo = self.line_cur.saturating_sub(3);
        let hi = (self.line_cur + 4).min(h.lines.len());
        let code = h.lines[lo..hi]
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        Some((ask::anchor_label(&h.path, line_no(l), &l.text), code))
    }

    /// Whether an answer is streaming.
    fn ask_running(&self) -> bool {
        matches!(
            self.ask_msgs.last(),
            Some(ask::Msg::Agent { running: true, .. })
        )
    }

    /// `↵` in the Ask field: send the question with its anchor; the answer
    /// streams in while the reviewer keeps working (non-blocking).
    fn submit_ask(&mut self, cx: &mut Context<Self>) {
        let Some(field) = &self.ask_field else {
            return;
        };
        let question = field.read(cx).value().trim().to_string();
        self.ask_question(question, cx);
        self.clear_ask = true;
    }

    /// Ask the agent `question` about the current context.
    fn ask_question(&mut self, question: String, cx: &mut Context<Self>) {
        if question.is_empty() || self.ask_running() {
            return;
        }
        let (label, code) = self
            .ask_context()
            .unwrap_or_else(|| (self.s.repo_name.clone(), String::new()));
        let rules = self.s.review_style().answer_rules();
        let full_anchor = match self.step_hunks().get(self.hunk_cur) {
            Some(&k) => format!("{} ({label})", self.s.hunks[k].path),
            None => label.clone(),
        };
        self.last_question = Some(question.clone());
        self.ask_msgs.push(ask::Msg::User {
            anchor: label,
            text: question.clone(),
        });
        self.ask_msgs.push(ask::Msg::answer());
        self.ask_scroll.scroll_to_bottom();
        let pr = match &self.s.pr {
            Some(d) => format!("{} \"{}\"", d.pr.key(), d.title),
            None => format!("on branch {}", self.s.branch),
        };
        let (key, cwd) = (self.s.key.clone(), self.s.repo.clone());
        let (agent_slot, cancel) = (self.ask_agent.clone(), self.ask_cancel.clone());
        let updates: Arc<Mutex<Vec<agent::acp::Update>>> = Arc::default();
        let done: Arc<Mutex<Option<Result<String, String>>>> = Arc::default();
        let (up, fin) = (updates.clone(), done.clone());
        std::thread::spawn(move || {
            let run = || -> Result<String, String> {
                let (client, session, first) = {
                    let mut slot = agent_slot.lock().map_err(|_| "agent lock".to_string())?;
                    match slot.as_ref() {
                        Some((k, c, s)) if *k == key => (c.clone(), s.clone(), false),
                        _ => {
                            let c = Arc::new(
                                agent::acp::AcpClient::spawn(
                                    &crate::settings::agent_cmd(),
                                    &cwd,
                                    login_path(),
                                )
                                .map_err(|e| e.0)?,
                            );
                            let s = c.new_session(&cwd).map_err(|e| e.0)?;
                            *slot = Some((key.clone(), c.clone(), s.clone()));
                            (c, s, true)
                        }
                    }
                };
                if let Ok(mut c) = cancel.lock() {
                    *c = Some(client.canceller(&session));
                }
                let prompt =
                    ask::question_prompt(first, &pr, &rules, &full_anchor, &code, &question);
                client
                    .prompt(&session, &prompt, |u| {
                        if let Ok(mut v) = up.lock() {
                            v.push(u);
                        }
                    })
                    .map_err(|e| e.0)
            };
            let result = run();
            if let Ok(mut d) = fin.lock() {
                *d = Some(result);
            }
        });
        // Fold the streamed updates into the answer, 20 times a second.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let finished = this.update(cx, |view, cx| {
                    let fresh: Vec<_> = updates
                        .lock()
                        .map(|mut v| v.drain(..).collect())
                        .unwrap_or_default();
                    let result = done.lock().ok().and_then(|mut d| d.take());
                    let Some(msg) = view.ask_msgs.last_mut() else {
                        return true;
                    };
                    let grew = !fresh.is_empty();
                    for u in fresh {
                        ask::apply(msg, u);
                    }
                    let finished = result.is_some();
                    if let (Some(r), ask::Msg::Agent { running, error, .. }) = (result, msg) {
                        *running = false;
                        match r {
                            Ok(stop) if stop == "cancelled" => *error = Some("Stopped".into()),
                            Ok(_) => {}
                            Err(e) => *error = Some(e),
                        }
                    }
                    if grew || finished {
                        view.ask_scroll.scroll_to_bottom();
                        cx.notify();
                    }
                    finished
                });
                if finished.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// `gd`: the agent drafts the description of your own PR (T-114). The
    /// draft streams into an editor on the description page; ⌘↵ saves it.
    fn draft_description(&mut self, cx: &mut Context<Self>) {
        let pr = match &self.open {
            Some(Target::Pr(p)) => p.clone(),
            _ => {
                return self.show_toast(
                    "Only a GitHub pull request has a description to write".into(),
                    cx,
                );
            }
        };
        let Some(d) = self.detail.as_ref().filter(|d| d.pr == pr) else {
            return self.show_toast("Wait for the pull request to load".into(), cx);
        };
        if !d.viewer_is_author {
            let msg = format!(
                "Only the author can rewrite the description (this PR is by {})",
                d.author
            );
            return self.show_toast(msg, cx);
        }
        if self.desc_draft.as_ref().is_some_and(|d| d.writing) {
            return;
        }
        let session = if self.s.pr.as_ref().is_some_and(|x| x.pr == pr) {
            Some(&self.s)
        } else {
            match &self.prepare {
                Prepare::Ready(p, s) if *p == pr => Some(&**s),
                _ => None,
            }
        };
        let Some(session) = session else {
            return self.show_toast("Wait for the checkout to finish".into(), cx);
        };
        let (style, rules) = crate::settings::desc_style();
        let prompt =
            agent::describe::description_prompt(&session.plan_request(), &d.body, style, &rules);
        let cwd = session.repo.clone();
        if matches!(self.nav.screen, Screen::Workspace { .. }) {
            self.nav.read_description();
        }
        self.desc_draft = Some(DescDraft {
            pr: pr.clone(),
            writing: true,
            saving: false,
            error: None,
            write: false,
            text: String::new(),
            born: Vec::new(),
        });
        self.fill_desc = Some(String::new());
        self.desc_scroll.set_offset(gpui::point(px(0.), px(0.)));
        let text: Arc<Mutex<String>> = Arc::default();
        let done: Arc<Mutex<Option<Result<String, String>>>> = Arc::default();
        let (tx, fin, cancel) = (text.clone(), done.clone(), self.desc_cancel.clone());
        std::thread::spawn(move || {
            let run = || -> Result<String, String> {
                let client =
                    agent::acp::AcpClient::spawn(&crate::settings::agent_cmd(), &cwd, login_path())
                        .map_err(|e| e.0)?;
                let session = client.new_session(&cwd).map_err(|e| e.0)?;
                if let Ok(mut c) = cancel.lock() {
                    *c = Some(client.canceller(&session));
                }
                client
                    .prompt(&session, &prompt, |u| {
                        let Ok(mut s) = tx.lock() else {
                            return;
                        };
                        match u {
                            agent::acp::Update::Text(t) => s.push_str(&t),
                            // Text before a tool call is the agent narrating
                            // ("drafting your description…"), not the draft.
                            agent::acp::Update::Tool { .. } => s.clear(),
                            _ => {}
                        }
                    })
                    .map_err(|e| e.0)
            };
            let result = run();
            if let Ok(mut d) = fin.lock() {
                *d = Some(result);
            }
        });
        // Show the draft as it streams in, 10 times a second.
        cx.spawn(async move |this, cx| {
            let mut shown = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let stop = this.update(cx, |view, cx| {
                    // Thrown away (esc) or replaced by a newer draft.
                    let Some(draft) = view.desc_draft.as_mut().filter(|d| d.pr == pr && d.writing)
                    else {
                        return true;
                    };
                    let result = done.lock().ok().and_then(|mut d| d.take());
                    let now = text.lock().map(|t| t.clone()).unwrap_or_default();
                    // The stream renders as markdown, block by block; the
                    // page follows it down unless you scrolled up (T-115).
                    if now.len() != shown || result.is_some() {
                        shown = now.len();
                        draft.show(agent::describe::clean(&now), Instant::now());
                        let s = &view.desc_scroll;
                        let left = f32::from(s.max_offset().y) + f32::from(s.offset().y);
                        if left < 200. {
                            s.scroll_to_bottom();
                        }
                    }
                    // Also keeps the "writing…" shimmer moving.
                    cx.notify();
                    let Some(result) = result else {
                        return false;
                    };
                    draft.writing = false;
                    match result {
                        Err(e) => draft.error = Some(e),
                        Ok(_) if now.trim().is_empty() => {
                            draft.error = Some(format!("{} wrote nothing", agent_name()));
                        }
                        Ok(_) => view.fill_desc = Some(draft.text.clone()),
                    }
                    cx.notify();
                    true
                });
                if stop.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The draft's Write tab: the editor, focused.
    fn desc_to_write(&mut self) {
        if let Some(d) = self.desc_draft.as_mut() {
            d.write = true;
            self.composing = Some(Field::Description);
            self.focus_field = Some(Some(Field::Description));
        }
    }

    /// The draft's Preview tab: what you wrote, rendered.
    fn desc_to_preview(&mut self, cx: &mut Context<Self>) {
        let text = self
            .desc_field
            .as_ref()
            .map(|f| f.read(cx).value().to_string())
            .unwrap_or_default();
        if let Some(d) = self.desc_draft.as_mut() {
            d.write = false;
            d.born.clear();
            d.show(text, Instant::now());
        }
        self.composing = None;
        self.focus_field = Some(None);
    }

    /// esc on the description page: drop the draft (and stop the agent).
    fn discard_description(&mut self) {
        if let Some(c) = self.desc_cancel.lock().ok().and_then(|mut c| c.take()) {
            c.cancel();
        }
        self.desc_draft = None;
        if self.composing == Some(Field::Description) {
            self.composing = None;
            self.focus_field = Some(None);
        }
    }

    /// ⌘↵ in the draft: replace the PR's description on GitHub.
    fn save_description(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.desc_draft.as_mut().filter(|d| !d.writing && !d.saving) else {
            return;
        };
        let body = self
            .desc_field
            .as_ref()
            .map(|f| f.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if body.is_empty() {
            draft.error = Some("The description is empty".into());
            return;
        }
        draft.saving = true;
        draft.error = None;
        let pr = draft.pr.clone();
        let (job_pr, job_body) = (pr.clone(), body.clone());
        let job = cx
            .background_executor()
            .spawn(async move { GithubRest::new(SystemRunner).update_pr_body(&job_pr, &job_body) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(()) => {
                        for d in [view.detail.as_mut(), view.s.pr.as_mut()]
                            .into_iter()
                            .flatten()
                        {
                            if d.pr == pr {
                                d.body = body.clone();
                            }
                        }
                        view.discard_description();
                        view.show_toast("Saved the description on GitHub".into(), cx);
                    }
                    Err(e) => {
                        if let Some(d) = view.desc_draft.as_mut() {
                            d.saving = false;
                            d.error = Some(format!("Could not save: {e}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// "✕ Stop": cancel the running answer.
    fn stop_ask(&mut self) {
        if let Some(c) = self.ask_cancel.lock().ok().and_then(|c| c.clone()) {
            c.cancel();
        }
    }

    /// Every agent note in review order: (note, step, hunk in the step, line).
    fn notes_in_order(&self) -> Vec<(usize, usize, usize, usize)> {
        if !crate::settings::ai_notes() {
            return Vec::new();
        }
        let mut v: Vec<_> = (self.s.notes.iter().enumerate())
            .filter_map(|(i, n)| {
                let (k, line) = self.s.note_pos(n)?;
                let (step, h) =
                    self.s.steps.iter().enumerate().find_map(|(si, st)| {
                        st.hunks.iter().position(|&x| x == k).map(|h| (si, h))
                    })?;
                Some((i, step, h, line))
            })
            .collect();
        v.sort_by_key(|&(_, s, h, l)| (s, h, l));
        v
    }

    /// `]n` / `[n` jump between the agent's notes, `⇧M` and `x` act on the
    /// one under the cursor (T-113); `true` when handled.
    fn note_key(&mut self, a: KeyAction, cx: &mut Context<Self>) -> bool {
        let here = (self.nav.step, self.hunk_cur, self.line_cur);
        match a {
            KeyAction::NextNote | KeyAction::PrevNote => {
                let notes = self.notes_in_order();
                let target = if a == KeyAction::NextNote {
                    notes.iter().find(|n| (n.1, n.2, n.3) > here)
                } else {
                    notes.iter().rev().find(|n| (n.1, n.2, n.3) < here)
                };
                let Some(&(_, step, h, line)) = target else {
                    let msg = if notes.is_empty() {
                        "The agent left no notes"
                    } else {
                        "No more notes this way"
                    };
                    self.show_toast(msg.into(), cx);
                    return true;
                };
                if step != self.nav.step {
                    self.go_step(step as isize - self.nav.step as isize);
                }
                if let Some(&k) = self.step_hunks().get(h)
                    && self.collapsed(k)
                {
                    self.unfolded.insert(self.s.hunks[k].id.clone());
                }
                self.hunk_cur = h;
                self.line_cur = line;
                self.follow = true;
            }
            KeyAction::NoteComment | KeyAction::NoteDismiss => {
                let at = self
                    .notes_in_order()
                    .into_iter()
                    .find(|n| (n.1, n.2, n.3) == here);
                match at {
                    Some((i, ..)) => self.note_action(i, a == KeyAction::NoteComment, cx),
                    None => self.show_toast(
                        "No agent note on this line, ]n jumps to the next one".into(),
                        cx,
                    ),
                }
            }
            _ => return false,
        }
        true
    }

    /// A note card's button: "Comment with this" holds the note's text as a
    /// review comment on its line; both it and "Dismiss" drop the note.
    fn note_action(&mut self, idx: usize, comment: bool, cx: &mut Context<Self>) {
        let Some(n) = self.s.notes.get(idx).cloned() else {
            return;
        };
        if comment && let Some((k, line)) = self.s.note_pos(&n) {
            let l = self.s.hunks[k].lines[line].clone();
            let msg = match self.s.add_draft(k, &l, &n.text) {
                Ok(()) => "The note is now a comment in your review".to_string(),
                Err(e) => format!("Could not hold the comment: {e}"),
            };
            self.show_toast(msg, cx);
        }
        self.s.dismiss_note(idx);
        cx.notify();
    }

    /// `m`: a comment composer under the cursor line (T-080, v1-05).
    fn open_composer(&mut self) {
        let Some(&k) = self.step_hunks().get(self.hunk_cur) else {
            return;
        };
        if self.collapsed(k) {
            return;
        }
        self.composer_at = Some((self.nav.step, self.hunk_cur, self.line_cur));
        self.fx.composer_out = None;
        self.fx.composer_in = Some(Instant::now());
        self.clear_comment = true;
        self.composing = Some(Field::Comment);
        self.focus_field = Some(Some(Field::Comment));
        self.follow = true;
    }

    /// The composer's text and the line it is about, if open.
    fn composer_target(&self, cx: &Context<Self>) -> Option<(usize, usize, String)> {
        let (step, i, line) = self.composer_at?;
        let &k = self.s.steps.get(step)?.hunks.get(i)?;
        let text = self
            .comment_field
            .as_ref()?
            .read(cx)
            .value()
            .trim()
            .to_string();
        Some((k, line, text))
    }

    /// esc / Cancel: the composer folds away the way it opened (T-114);
    /// `tick_motion` drops it once the fold is over.
    fn cancel_composer(&mut self) {
        if self.composer_at.is_none() {
            return;
        }
        self.composing = None;
        self.focus_field = Some(None);
        self.fx.composer_in = None;
        self.fx.composer_out = Some(Instant::now());
    }

    fn close_composer(&mut self) {
        self.fx.composer_out = None;
        self.composer_at = None;
        self.clear_comment = true;
        self.composing = None;
        self.focus_field = Some(None);
    }

    /// "Add to review" (⌘↵): hold the comment until the verdict.
    fn add_to_review(&mut self, cx: &mut Context<Self>) {
        let Some((k, line, text)) = self.composer_target(cx) else {
            return;
        };
        if !text.is_empty() {
            let msg = match self.s.add_draft(k, &self.s.hunks[k].lines[line], &text) {
                Ok(()) => {
                    let n = self.s.drafts().len();
                    format!(
                        "Held for your review, {n} comment{}",
                        if n == 1 { "" } else { "s" }
                    )
                }
                Err(e) => format!("Could not hold the comment: {e}"),
            };
            self.show_toast(msg, cx);
        }
        self.close_composer();
    }

    /// "Comment now": post this one comment to GitHub at once.
    fn comment_now(&mut self, cx: &mut Context<Self>) {
        let (Some((k, line, text)), Some(d)) = (self.composer_target(cx), self.s.pr.clone()) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let l = &self.s.hunks[k].lines[line];
        let Some((side, no)) = crate::session::draft_anchor(l) else {
            return;
        };
        let comment = git::ReviewComment {
            path: self.s.hunks[k].path.clone(),
            side: if side == "old" {
                git::Side::Old
            } else {
                git::Side::New
            },
            line: no,
            body: text,
        };
        self.close_composer();
        let job = cx.background_executor().spawn(async move {
            GithubRest::new(SystemRunner).post_inline_comment(&d.pr, &d.head_sha, &comment)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                let msg = match result {
                    Ok(()) => "Commented on GitHub".to_string(),
                    Err(e) => format!("Could not comment: {e}"),
                };
                view.show_toast(msg, cx);
                view.conv_refresh = true;
                view.load_conversation(cx);
            });
        })
        .detach();
    }

    /// Submit the verdict text and every held comment as one GitHub review
    /// (T-082). The own-PR rule turns an approval into a comment.
    fn submit_review(&mut self, verdict: git::Verdict, cx: &mut Context<Self>) {
        let Some(d) = self.s.pr.clone() else {
            return;
        };
        if self.submitting {
            return;
        }
        let body = self
            .verdict_text
            .as_ref()
            .map(|v| v.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let comments: Vec<git::ReviewComment> = self
            .s
            .drafts()
            .iter()
            .filter_map(|dr| {
                let (i, _) = self.s.draft_pos(dr)?;
                Some(git::ReviewComment {
                    path: self.s.hunks[i].path.clone(),
                    side: if dr.side == "old" {
                        git::Side::Old
                    } else {
                        git::Side::New
                    },
                    line: dr.line,
                    body: dr.text.clone(),
                })
            })
            .collect();
        self.submitting = true;
        self.composing = None;
        self.focus_field = Some(None);
        let sent_pr = d.pr.clone();
        let job = cx.background_executor().spawn(async move {
            GithubRest::new(SystemRunner).submit_review(
                &d.pr,
                d.viewer_is_author,
                verdict,
                &body,
                &comments,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                view.submitting = false;
                let msg = match result {
                    Ok(done) => {
                        view.s.clear_drafts();
                        view.clear_verdict = true;
                        view.submitted = Some(Submitted {
                            pr: sent_pr,
                            event: done.event.clone(),
                            comments: Some(done.comment_count),
                            notice: done.notice.clone(),
                            at: None,
                            commits: 0,
                            new: 0,
                        });
                        view.again = None;
                        view.round_refresh = true;
                        // It leaves "Waiting for you" on GitHub's side.
                        view.refresh_queue(cx);
                        let mut m = format!(
                            "Review submitted: {} with {} comment{}",
                            done.event.to_lowercase().replace('_', " "),
                            done.comment_count,
                            if done.comment_count == 1 { "" } else { "s" }
                        );
                        if let Some(n) = done.notice {
                            m.push_str(&format!(" ({n})"));
                        }
                        view.load_conversation(cx);
                        m
                    }
                    Err(e) => format!("Could not submit: {e}"),
                };
                view.show_toast(msg, cx);
            });
        })
        .detach();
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

    /// Keys of the Conversation tab: `j/k` scroll, `↵` writes a reply.
    fn conversation_key(&mut self, action: KeyAction, _cx: &mut Context<Self>) -> bool {
        if matches!(action, KeyAction::GoTop | KeyAction::GoBottom) {
            scroll_by(&self.conv_scroll, action);
            return true;
        }
        let step = match action {
            KeyAction::MoveDown => 80.,
            KeyAction::MoveUp => -80.,
            KeyAction::HalfPageDown => 400.,
            KeyAction::HalfPageUp => -400.,
            KeyAction::Confirm if self.s.pr.is_some() => {
                self.composing = Some(Field::Reply);
                self.focus_field = Some(Some(Field::Reply));
                return true;
            }
            // `]t` / `[t`: the next / previous thread on a line (T-117).
            KeyAction::NextThread | KeyAction::PrevThread => {
                let places = self.thread_places();
                if places.is_empty() {
                    return true;
                }
                let n = places.len();
                self.thread_sel = Some(match (self.thread_sel, action) {
                    (None, KeyAction::NextThread) => 0,
                    (None, _) => n - 1,
                    (Some(i), KeyAction::NextThread) => (i + 1).min(n - 1),
                    (Some(i), _) => i.saturating_sub(1),
                });
                let offset = usize::from(self.conversation_error.is_some());
                if let Some((item, _, _)) = places.get(self.thread_sel.unwrap_or(0)) {
                    self.conv_scroll.scroll_to_item(*item + offset);
                }
                return true;
            }
            KeyAction::Cancel if self.thread_sel.is_some() => {
                self.thread_sel = None;
                return true;
            }
            _ => return false,
        };
        let max = f32::from(self.conv_scroll.max_offset().y);
        let y = (-f32::from(self.conv_scroll.offset().y) + step).clamp(0., max);
        self.conv_scroll.set_offset(gpui::point(px(0.), px(-y)));
        true
    }

    /// Threads on lines in the Comments timeline: (item index, the id to
    /// reply to, "path:line").
    fn thread_places(&self) -> Vec<(usize, Option<u64>, String)> {
        let Some((_, entries)) = &self.conversation else {
            return Vec::new();
        };
        crate::timeline::timeline(entries)
            .iter()
            .enumerate()
            .filter_map(|(i, item)| match item {
                crate::timeline::Item::Thread {
                    path,
                    line,
                    entries,
                } => {
                    let id = entries.iter().find_map(|e| match &e.kind {
                        git::EntryKind::Inline { id, .. } => *id,
                        _ => None,
                    });
                    let place = line.map_or(path.to_string(), |l| format!("{path}:{l}"));
                    Some((i, id, place))
                }
                _ => None,
            })
            .collect()
    }

    /// The conversation of the PR under review: from the cache at once,
    /// then from GitHub in the background.
    fn load_conversation(&mut self, cx: &mut Context<Self>) {
        self.fetch_conversation(false, cx);
    }

    /// Reload the open PR's comments and reviews. With `announce`, what
    /// others added since the last load is said in a toast (T-121).
    fn fetch_conversation(&mut self, announce: bool, cx: &mut Context<Self>) {
        let Some(pr) = self.s.pr.as_ref().map(|d| d.pr.clone()) else {
            return;
        };
        // Dev: a long made-up conversation instead of GitHub's (T-115).
        if crate::worst::enabled() {
            self.conversation = Some((pr, crate::worst::conversation()));
            self.conversation_error = None;
            return;
        }
        if let Some(n) = std::env::var("REVIEW_MOCK_COMMENTS")
            .ok()
            .and_then(|n| n.parse().ok())
        {
            self.conversation = Some((pr, crate::timeline::mock(n)));
            self.conversation_error = None;
            return;
        }
        if self.conversation.as_ref().is_none_or(|(p, _)| *p != pr) {
            self.conversation = JsonCache::new(JsonCache::default_dir())
                .load::<Vec<git::Entry>>(&git::conversation_key(&pr))
                .map(|c| (pr.clone(), c.value));
        }
        self.conversation_error = None;
        let fetch_pr = pr.clone();
        let fetch = cx.background_executor().spawn(async move {
            let gh = GithubRest::new(SystemRunner);
            let me = if announce { my_login(&gh) } else { None };
            gh.conversation(&fetch_pr).map(|e| (e, me))
        });
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            let _ = this.update(cx, |view, cx| {
                if view.s.pr.as_ref().is_none_or(|d| d.pr != pr) {
                    return;
                }
                match result {
                    Ok((entries, me)) => {
                        let _ = JsonCache::new(JsonCache::default_dir())
                            .save(&git::conversation_key(&pr), &entries);
                        let before = view
                            .conversation
                            .as_ref()
                            .filter(|(p, _)| *p == pr)
                            .map(|(_, e)| e.clone());
                        if let (true, Some(before)) = (announce, before)
                            && let Some(msg) = activity_toast(&before, &entries, me.as_deref())
                        {
                            view.show_toast(msg, cx);
                        }
                        view.conversation = Some((pr, entries));
                    }
                    Err(err) => view.conversation_error = Some(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Post the composer's text as a PR comment (the user pressed ⌘↵), then
    /// reload the conversation.
    fn post_reply(&mut self, cx: &mut Context<Self>) {
        let (Some(reply), Some(pr)) = (&self.reply, self.s.pr.as_ref().map(|d| d.pr.clone()))
        else {
            return;
        };
        let body = reply.read(cx).value().to_string();
        if body.trim().is_empty() || self.posting {
            return;
        }
        self.posting = true;
        let job_pr = pr.clone();
        // A selected thread gets the reply in it (T-117).
        let thread = self
            .thread_sel
            .and_then(|i| self.thread_places().get(i).and_then(|(_, id, _)| *id));
        let job = cx.background_executor().spawn(async move {
            let gh = GithubRest::new(SystemRunner);
            match thread {
                Some(id) => gh.reply_inline(&job_pr, id, &body),
                None => gh.add_comment(&job_pr, &body),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                view.posting = false;
                match result {
                    Ok(()) => {
                        view.clear_reply = true;
                        view.composing = None;
                        view.focus_field = Some(None);
                        view.toast = Some((format!("Commented on {}", pr.key()), Instant::now()));
                        view.load_conversation(cx);
                    }
                    Err(err) => view.conversation_error = Some(format!("Could not post: {err}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Composer focus and clearing need the window: done at the start of a frame.
    fn sync_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.s.pr.is_some() && self.reply.is_none() {
            self.reply = Some(cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 8)
                    .placeholder("Reply to the conversation…")
            }));
        }
        if self.verdict_text.is_none() {
            self.verdict_text = Some(cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(3, 10)
                    .placeholder("Add a note for the author, shown above your line comments")
            }));
        }
        if self.ask_field.is_none() {
            let field = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 6)
                    // ↵ asks, ⇧↵ is a new line (v1-10). The field's own
                    // binding takes ↵ before the view sees it.
                    .submit_on_enter(true)
                    .placeholder("Ask about this line, or anything in the repository")
            });
            cx.subscribe(&field, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = ev {
                    this.submit_ask(cx);
                    cx.notify();
                }
            })
            .detach();
            self.ask_field = Some(field);
        }
        if let Some(a) = self.ask_field.clone()
            && std::mem::take(&mut self.clear_ask)
        {
            a.update(cx, |r, cx| r.set_value("", window, cx));
        }
        if self.agent_field.is_none() {
            let field = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .submit_on_enter(true)
                    .placeholder(agent::acp::DEFAULT_AGENT_CMD)
            });
            cx.subscribe(&field, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.save_agent_cmd(cx);
                    cx.notify();
                }
            })
            .detach();
            self.agent_field = Some(field);
        }
        if let Some(a) = self.agent_field.clone()
            && let Some(text) = self.fill_agent.take()
        {
            a.update(cx, |r, cx| r.set_value(text, window, cx));
        }
        if self.filter_field.is_none() {
            let field = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .submit_on_enter(true)
                    .placeholder("Filter by title, repository, author or #number")
            });
            cx.subscribe(&field, |this, f, ev: &InputEvent, cx| match ev {
                InputEvent::Change => {
                    let v = f.read(cx).value().to_string();
                    this.queue.set_filter(&v);
                    cx.notify();
                }
                // ↵ keeps the filter and gives j/k back to the list.
                InputEvent::PressEnter { .. } => {
                    this.composing = None;
                    this.focus_field = Some(None);
                    cx.notify();
                }
                _ => {}
            })
            .detach();
            self.filter_field = Some(field);
        }
        if let Some(f) = self.filter_field.clone()
            && std::mem::take(&mut self.clear_filter)
        {
            f.update(cx, |r, cx| r.set_value("", window, cx));
        }
        if self.desc_field.is_none() {
            self.desc_field = Some(cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(8, 28)
                    .placeholder("The description of your pull request")
            }));
        }
        if let Some(f) = self.desc_field.clone()
            && let Some(text) = self.fill_desc.take()
        {
            f.update(cx, |r, cx| r.set_value(text, window, cx));
        }
        if self.comment_field.is_none() {
            self.comment_field = Some(cx.new(|cx| {
                TextareaState::new(window, cx).placeholder("Leave a comment on this line")
            }));
        }
        if let Some(reply) = self.reply.clone()
            && std::mem::take(&mut self.clear_reply)
        {
            reply.update(cx, |r, cx| r.set_value("", window, cx));
        }
        if let Some(c) = self.comment_field.clone()
            && std::mem::take(&mut self.clear_comment)
        {
            c.update(cx, |r, cx| r.set_value("", window, cx));
        }
        if let Some(v) = self.verdict_text.clone()
            && std::mem::take(&mut self.clear_verdict)
        {
            v.update(cx, |r, cx| r.set_value("", window, cx));
        }
        match self.focus_field.take() {
            Some(Some(f)) => {
                if let Some(field) = self.field(f).cloned() {
                    field.update(cx, |r, cx| r.focus(window, cx));
                }
            }
            Some(None) => window.focus(&self.focus, cx),
            None => {}
        }
    }

    /// `⌘,` or the gear: open the settings panel (T-090).
    fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            let fonts = cx.text_system().all_font_names();
            let agents = crate::settings::installed_agents();
            self.settings = Some(crate::settings_panel::Panel::new(&fonts, agents));
        }
    }

    fn close_settings(&mut self) {
        self.settings = None;
        if self.composing == Some(Field::Agent) {
            self.composing = None;
            self.focus_field = Some(None);
        }
    }

    /// Keys while the settings panel is open; `true` when handled.
    /// Keys while the keys screen is open (T-133): `j k` pick a row, `↵`
    /// waits for a new key, `r` / `⌫` bring the default back. Everything else
    /// is swallowed (nothing reaches the screen behind it); `esc` and `?`
    /// close, or cancel a capture.
    fn help_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let mods = (m.control, m.alt, m.shift, m.platform);
        self.help_press(&k.key, k.key_char.as_deref(), mods, cx)
    }

    /// [`help_key`](Self::help_key) from a key name and modifiers
    /// (control, alt, shift, platform), so the dev hooks can drive it too.
    fn help_press(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        (control, alt, shift, platform): (bool, bool, bool, bool),
        cx: &mut Context<Self>,
    ) -> bool {
        use shell::keymap::sheet_actions;
        let actions = sheet_actions();
        let Some(&action) = actions.get(self.help_sel.min(actions.len().saturating_sub(1))) else {
            return true;
        };
        if self.help_capture {
            if key == "escape" {
                self.help_capture = false;
                self.help_msg = None;
            } else {
                let key = Key::from_platform(key, key_char, control, alt, shift, platform);
                match self.keymap.conflict(std::slice::from_ref(&key), action) {
                    Some(other) => {
                        let what = self
                            .keymap
                            .sheet_rows()
                            .into_iter()
                            .flat_map(|(_, rows)| rows)
                            .find(|(a, ..)| *a == other)
                            .map_or("another action", |(_, label, ..)| label);
                        self.help_msg = Some(format!("{} is already used: {what}", key.label()));
                    }
                    None => {
                        self.keymap.set_override(action, vec![key]);
                        self.help_capture = false;
                        self.help_msg = None;
                        self.save_keys();
                    }
                }
            }
            cx.notify();
            return true;
        }
        match (key, platform) {
            ("escape", _) => {
                self.help = false;
                self.help_msg = None;
            }
            // `?` is Shift + `/`, or its own key, depending on the layout.
            ("?", _) | ("/", false) if key == "?" || shift => {
                self.help = false;
                self.help_msg = None;
            }
            ("j" | "down", false) => {
                self.help_sel = (self.help_sel + 1).min(actions.len() - 1);
                self.help_msg = None;
                self.help_scroll_to_selection();
            }
            ("k" | "up", false) => {
                self.help_sel = self.help_sel.saturating_sub(1);
                self.help_msg = None;
                self.help_scroll_to_selection();
            }
            ("enter", false) => self.start_capture(action),
            ("r" | "backspace" | "delete", false) => {
                if self.keymap.is_custom(action) {
                    self.keymap.clear_override(action);
                    self.save_keys();
                }
                self.help_msg = None;
            }
            _ => {}
        }
        cx.notify();
        true
    }

    /// `↵` / a click on a row of the keys screen: wait for the new key.
    fn start_capture(&mut self, action: KeyAction) {
        if shell::keymap::rebindable(action) {
            self.help_capture = true;
            self.help_msg = None;
        } else {
            self.help_msg = Some("This key stays as it is".to_string());
        }
    }

    fn save_keys(&mut self) {
        if let Err(e) = crate::settings::set_keys(&self.keymap.saved_overrides()) {
            self.help_msg = Some(format!("Could not save: {e}"));
        }
    }

    /// Bring the selected row into view (the list holds a heading per group).
    fn help_scroll_to_selection(&self) {
        let mut idx = 0;
        let mut child = 0;
        for (_, rows) in self.keymap.sheet_rows() {
            child += 1;
            for _ in rows {
                if idx == self.help_sel {
                    self.help_scroll.scroll_to_item(child);
                    return;
                }
                idx += 1;
                child += 1;
            }
        }
    }

    fn settings_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        use crate::settings_panel::Event;
        let k = &ev.keystroke;
        let Some(panel) = self.settings.as_ref() else {
            return false;
        };
        let sel = panel.sel;
        let s = crate::settings::get();
        // The search box takes the letters (T-139).
        if panel.searching {
            let m = &k.modifiers;
            let panel = self.settings.as_mut().expect("checked above");
            match k.key.as_str() {
                "escape" => {
                    panel.query.clear();
                    panel.searching = false;
                }
                "enter" | "down" => panel.searching = false,
                "backspace" => {
                    panel.query.pop();
                }
                _ => {
                    if let Some(c) = k.key_char.as_deref()
                        && !m.platform
                        && !m.control
                        && !c.chars().any(char::is_control)
                    {
                        panel.query.push_str(c);
                    }
                }
            }
            panel.keep_selection(&s);
            self.settings_scroll.scroll_to_item(0);
            cx.notify();
            return true;
        }
        let ev = match (k.key.as_str(), k.modifiers.platform) {
            ("/", false) => {
                let panel = self.settings.as_mut().expect("checked above");
                panel.searching = true;
                cx.notify();
                return true;
            }
            ("escape", _) if !panel.query.is_empty() => {
                let panel = self.settings.as_mut().expect("checked above");
                panel.query.clear();
                cx.notify();
                return true;
            }
            ("j" | "down", false) => Event::Select(panel.step(&s, 1)),
            ("k" | "up", false) => Event::Select(panel.step(&s, -1)),
            ("h" | "left", false) => Event::Change(sel, -1),
            ("l" | "right", false) => Event::Change(sel, 1),
            ("enter", false) if panel.item().is_text() => Event::Edit(sel),
            ("enter", false) => Event::Change(sel, 1),
            ("e", false) => Event::OpenFile,
            ("w", false) => Event::Setup,
            ("escape", _) | ("q", false) | (",", true) => Event::Close,
            // The panel has the keys: nothing else reaches the screen
            // behind it (T-132).
            _ => return true,
        };
        self.settings_event(ev, cx);
        true
    }

    fn settings_event(&mut self, ev: crate::settings_panel::Event, cx: &mut Context<Self>) {
        use crate::settings_panel::Event;
        let Some(panel) = self.settings.as_mut() else {
            return;
        };
        match ev {
            Event::Select(i) => {
                panel.sel = i.min(crate::settings_panel::ITEMS.len() - 1);
                let pos = panel
                    .visible(&crate::settings::get())
                    .iter()
                    .position(|&v| v == panel.sel)
                    .unwrap_or(0);
                self.settings_scroll.scroll_to_item(pos);
            }
            Event::Change(i, d) => {
                panel.sel = i;
                let item = panel.item();
                let mut s = crate::settings::get();
                if panel.change(&mut s, item, d) {
                    panel.error = crate::settings::set(s).err().map(|e| e.to_string());
                }
            }
            Event::Edit(i) => {
                panel.sel = i;
                let item = panel.item();
                panel.editing = Some(item);
                self.fill_agent = Some(item.text(&crate::settings::get()));
                self.composing = Some(Field::Agent);
                self.focus_field = Some(Some(Field::Agent));
            }
            Event::OpenFile => {
                if let Some(p) = crate::settings::path() {
                    cx.open_url(&format!("file://{}", p.display()));
                }
            }
            Event::Setup => {
                self.close_settings();
                self.open_setup(cx);
            }
            Event::Search => {
                if let Some(panel) = self.settings.as_mut() {
                    panel.searching = true;
                }
            }
            Event::Close => self.close_settings(),
        }
        cx.notify();
    }

    /// The first-run checklist (T-111): open it and run the checks.
    fn open_setup(&mut self, cx: &mut Context<Self>) {
        self.setup = Some(crate::setup::State::default());
        self.recheck_setup(cx, false);
    }

    /// Run the setup checks in the background. `auto`: only show the
    /// checklist if something is missing (the launch check).
    fn recheck_setup(&mut self, cx: &mut Context<Self>, auto: bool) {
        if let Some(st) = self.setup.as_mut() {
            st.check = None;
        }
        let job = cx
            .background_executor()
            .spawn(async move { crate::setup::run_checks() });
        cx.spawn(async move |this, cx| {
            let check = job.await;
            let _ = this.update(cx, |view, cx| {
                if auto && !check.all_good() {
                    view.setup = Some(crate::setup::State::default());
                }
                if let Some(st) = view.setup.as_mut() {
                    st.check = Some(check);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn setup_event(&mut self, ev: crate::setup::Event, cx: &mut Context<Self>) {
        use crate::setup::{Event, Login, LoginMsg};
        match ev {
            Event::SignIn => {
                if let Some(st) = self.setup.as_mut() {
                    st.login = Login::Starting;
                }
                let rx = crate::setup::start_login();
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(200))
                            .await;
                        let msg = match rx.try_recv() {
                            Ok(m) => m,
                            Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                            Err(_) => break,
                        };
                        let done = matches!(msg, LoginMsg::Done(_));
                        let _ = this.update(cx, |view, cx| {
                            match msg {
                                LoginMsg::Code(code) => {
                                    if let Some(st) = view.setup.as_mut() {
                                        st.login = Login::Code(code);
                                    }
                                    cx.open_url(crate::setup::DEVICE_URL);
                                }
                                LoginMsg::Done(Ok(())) => {
                                    if let Some(st) = view.setup.as_mut() {
                                        st.login = Login::Idle;
                                    }
                                    view.recheck_setup(cx, false);
                                    view.refresh_queue(cx);
                                }
                                LoginMsg::Done(Err(e)) => {
                                    if let Some(st) = view.setup.as_mut() {
                                        st.login = Login::Failed(e);
                                    }
                                }
                            }
                            cx.notify();
                        });
                        if done {
                            break;
                        }
                    }
                })
                .detach();
            }
            Event::OpenDevicePage => cx.open_url(crate::setup::DEVICE_URL),
            Event::Copy(text) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                self.show_toast("Copied".into(), cx);
            }
            Event::UseAgent(cmd) => {
                let mut s = crate::settings::get();
                s.agent_cmd = Some(cmd.to_string());
                let _ = crate::settings::set(s);
                self.recheck_setup(cx, false);
            }
            Event::Recheck => {
                self.recheck_setup(cx, false);
                if self.github {
                    self.refresh_queue(cx);
                }
            }
            Event::Close => self.setup = None,
        }
        cx.notify();
    }

    /// ↵ in a settings text field: keep what was typed in its row.
    fn save_agent_cmd(&mut self, cx: &mut Context<Self>) {
        let text = self
            .agent_field
            .as_ref()
            .map(|f| f.read(cx).value().to_string())
            .unwrap_or_default();
        if let Some(p) = self.settings.as_mut()
            && let Some(item) = p.editing.take()
        {
            let mut s = crate::settings::get();
            item.set_text(&mut s, &text);
            p.error = crate::settings::set(s).err().map(|e| e.to_string());
        }
        self.composing = None;
        self.focus_field = Some(None);
    }

    fn field(&self, f: Field) -> Option<&gpui::Entity<TextareaState>> {
        match f {
            Field::Reply => self.reply.as_ref(),
            Field::Verdict => self.verdict_text.as_ref(),
            Field::Comment => self.comment_field.as_ref(),
            Field::Ask => self.ask_field.as_ref(),
            Field::Agent => self.agent_field.as_ref(),
            Field::Description => self.desc_field.as_ref(),
            Field::Filter => self.filter_field.as_ref(),
        }
    }

    /// `V`, `y` and `esc` of visual line mode; `true` when `action` was one.
    fn visual_key(&mut self, action: KeyAction, cx: &mut Context<Self>) -> bool {
        match action {
            KeyAction::VisualLine => {
                self.visual = match self.visual {
                    Some(_) => None,
                    None => {
                        self.fx.visual_in = Some(Instant::now());
                        Some((self.hunk_cur, self.line_cur))
                    }
                };
            }
            KeyAction::Cancel if self.visual.is_some() => self.visual = None,
            KeyAction::Yank => {
                let hunks: Vec<&Hunk> = self
                    .step_hunks()
                    .iter()
                    .map(|&k| &self.s.hunks[k])
                    .collect();
                let cursor = (self.hunk_cur, self.line_cur);
                let text = yank::yank(&hunks, self.visual.unwrap_or(cursor), cursor);
                self.toast = Some((format!("Copied {}", yank::label(&text)), Instant::now()));
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                self.visual = None;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(TOAST).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            _ => return false,
        }
        true
    }

    /// Back to the queue from any screen: what the queue tab, the Home button
    /// and the rail's Queue icon do (`q`'s destination).
    /// Open what the queue row points at: the local review or a GitHub PR.
    fn open_target(&mut self, target: Target, cx: &mut Context<Self>) {
        // M2: from the queue, the description sheet drops in.
        if self.nav.screen == Screen::Queue {
            self.fx.sheet = Some(Instant::now());
        }
        let number = match &target {
            Target::Local => 0,
            Target::Pr(pr) => pr.number,
        };
        match &target {
            Target::Pr(pr) => self.load_detail(pr.clone(), cx),
            Target::Local => {
                self.activate_local();
                let busy = self
                    .planning
                    .as_ref()
                    .is_some_and(|(k, _)| *k == self.s.key);
                if !busy && let Some(job) = plan_job(&mut self.s) {
                    self.spawn_planning(job, cx);
                }
            }
        }
        self.open = Some(target);
        self.nav.open_pr(number);
    }

    /// Ask the agent for a plan in the background (T-071).
    fn spawn_planning(&mut self, job: PlanJob, cx: &mut Context<Self>) {
        let PlanJob { key, cwd, req } = job;
        eprintln!(
            "review: planning {key} with `{}`",
            crate::settings::agent_cmd()
        );
        self.planning = Some((key.clone(), Instant::now()));
        let task = cx.background_executor().spawn(async move {
            agent::planning::run(&crate::settings::agent_cmd(), &cwd, login_path(), &req)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| view.plan_done(&key, result, cx));
        })
        .detach();
    }

    /// The agent's plan arrived: cache it and use it wherever its session is.
    fn plan_done(
        &mut self,
        key: &str,
        result: Result<agent::Plan, String>,
        cx: &mut Context<Self>,
    ) {
        let took = self
            .planning
            .take_if(|(k, _)| k == key)
            .map_or(0., |(_, t)| t.elapsed().as_secs_f32());
        let plan = match result {
            Ok(plan) => plan,
            Err(err) => {
                eprintln!("review: planning {key} failed after {took:.0}s: {err}");
                self.plan_error = Some(err.clone());
                self.show_toast(format!("{} could not plan: {err}", agent_name()), cx);
                return;
            }
        };
        eprintln!(
            "review: planned {key} in {took:.0}s: {} steps, {} notes",
            plan.steps.len(),
            plan.notes.len()
        );
        self.plan_error = None;
        let msg = format!(
            "{} planned {} steps, {} notes",
            agent_name(),
            plan.steps.len(),
            plan.notes.len()
        );
        if self.s.key == key {
            self.s.cache_plan(&plan);
            self.s.apply_plan(&plan, true);
            // Mid-review: the steps changed under the cursor.
            if self.nav.total_steps > 0 {
                self.nav.total_steps = self.s.steps.len();
                self.nav.step = self.nav.step.min(self.s.steps.len().saturating_sub(1));
                self.fx = Fx::default();
                self.reset_cursor();
            }
            self.show_toast(msg, cx);
        } else if let Prepare::Ready(_, session) = &mut self.prepare
            && session.key == key
        {
            session.cache_plan(&plan);
            session.apply_plan(&plan, true);
        } else if let Some(local) = self.local_stash.as_mut().filter(|l| l.key == key) {
            local.cache_plan(&plan);
            local.apply_plan(&plan, true);
        }
        cx.notify();
    }

    /// `⇧R` or the Retry button: run the agent's failed job again, the last
    /// question first, else the plan (T-136).
    fn retry_agent(&mut self, cx: &mut Context<Self>) {
        let failed_answer = matches!(
            self.ask_msgs.last(),
            Some(ask::Msg::Agent {
                error: Some(_),
                running: false,
                ..
            })
        );
        if failed_answer && let Some(q) = self.last_question.clone() {
            let n = self.ask_msgs.len();
            self.ask_msgs.truncate(n.saturating_sub(2));
            self.ask_question(q, cx);
            return;
        }
        if self.plan_error.is_some() && self.planning.is_none() {
            self.s.planned_by_agent = false;
            if let Some(job) = plan_job(&mut self.s) {
                self.show_toast("Planning again…".to_string(), cx);
                self.spawn_planning(job, cx);
            }
        } else {
            self.show_toast("Nothing to retry".to_string(), cx);
        }
    }

    /// What the start bar says about the plan of `s`.
    fn plan_status(&self, s: &Session) -> String {
        if self.planning.as_ref().is_some_and(|(k, _)| *k == s.key) {
            return format!("{} is planning the review…", agent_name());
        }
        if s.planned_by_agent {
            let notes = s.notes.len();
            return format!(
                "{} planned {} steps, {} note{}",
                agent_name(),
                s.steps.len(),
                notes,
                if notes == 1 { "" } else { "s" }
            );
        }
        match &self.plan_error {
            Some(_) => format!(
                "The plan failed, using {} steps, one per file",
                s.steps.len()
            ),
            None => format!("{} steps, one per file", s.steps.len()),
        }
    }

    /// Check the PR out and diff it in the background; once done, the start
    /// bar offers "Start the review".
    fn start_prepare(&mut self, detail: PrDetail, cx: &mut Context<Self>) {
        let pr = detail.pr.clone();
        match &self.prepare {
            Prepare::Running(p) | Prepare::Ready(p, _) if *p == pr => return,
            _ => {}
        }
        self.prepare = Prepare::Running(pr.clone());
        let job_detail = detail.clone();
        let job = cx
            .background_executor()
            .spawn(async move { prepare_pr(&job_detail) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if !matches!(&view.prepare, Prepare::Running(p) if *p == pr) {
                    return;
                }
                if let Ok((worktree, hunks)) = &result {
                    eprintln!(
                        "review: prepared {} at {} ({} hunks)",
                        pr.key(),
                        worktree.display(),
                        hunks.len()
                    );
                }
                let mut job = None;
                view.prepare = match result {
                    Ok((worktree, hunks)) => {
                        let mut session = Session::from_pr(worktree, &detail, hunks);
                        job = plan_job(&mut session);
                        Prepare::Ready(pr.clone(), Box::new(session))
                    }
                    Err(err) => Prepare::Failed(pr.clone(), err),
                };
                if let Some(job) = job {
                    view.spawn_planning(job, cx);
                }
                // T-117: the review on screen is of an older head (the cached
                // detail opened it): switch to the new one, same tab.
                if let Screen::Workspace { tab, .. } = view.nav.screen
                    && view
                        .s
                        .pr
                        .as_ref()
                        .is_some_and(|d| d.pr == pr && d.head_sha != detail.head_sha)
                    && matches!(view.prepare, Prepare::Ready(..))
                {
                    view.start_pr_review();
                    view.nav.set_tab(tab);
                    view.show_toast(
                        format!("{} pushed new commits, showing the latest", detail.author),
                        cx,
                    );
                }
                if std::env::var("REVIEW_AUTOSTART").as_deref() == Ok("1")
                    && matches!(view.nav.screen, Screen::Description { .. })
                {
                    // With REVIEW_DELAY_MS the description stays up a moment,
                    // so a recording shows both transitions (T-103).
                    let pause = std::env::var_os("REVIEW_DELAY_MS")
                        .map_or(Duration::ZERO, |_| Duration::from_millis(1500));
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(pause).await;
                        let _ = this.update(cx, |view, cx| {
                            if !matches!(view.nav.screen, Screen::Description { .. }) {
                                return;
                            }
                            view.confirm_description();
                            if std::mem::take(&mut view.conv_refresh) {
                                view.load_conversation(cx);
                            }
                            view.after_start_hooks(cx);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `Enter` on the description: a freshly prepared PR starts its review,
    /// the one already under review resumes at its step (T-060).
    fn confirm_description(&mut self) {
        let title = self.description_title();
        let from = self.desc_title_spot.get();
        match (&self.prepare, &self.open) {
            (Prepare::Ready(p, _), Some(Target::Pr(open))) if p == open => self.start_pr_review(),
            _ if self.can_resume() => self.nav.resume_review(),
            (_, Some(Target::Local)) => self.start_review(),
            _ => {}
        }
        // M3: the title flies into the sidebar while the workspace builds in.
        if matches!(self.nav.screen, Screen::Workspace { .. }) {
            let now = Instant::now();
            self.side_title_spot.set(None);
            self.fx.hero = from.map(|from| crate::transitions::Hero {
                text: title,
                from,
                start: None,
            });
            self.fx.ws_enter = Some(now);
            self.fx.step_enter = Some(now + crate::transitions::MAIN_DELAY);
            self.fx.step_exit = None;
        }
    }

    /// The big title of the description screen.
    fn description_title(&self) -> String {
        match &self.open {
            Some(Target::Pr(pr)) => self
                .detail
                .as_ref()
                .filter(|d| &d.pr == pr)
                .map(|d| d.title.clone())
                .or_else(|| self.queue.item(pr).map(|it| it.title.clone()))
                .unwrap_or_else(|| pr.key()),
            _ => self.s.branch.clone(),
        }
    }

    /// M3: sidebar block `i` fading and rising in, one after another.
    fn ws_block(&self, i: usize, now: Instant) -> (f32, f32) {
        let Some(start) = self.fx.ws_enter else {
            return (1., 0.);
        };
        let p = eased_after(
            start,
            crate::transitions::STAGGER * i as u32,
            crate::transitions::BLOCK_IN,
            now,
        );
        (p, 6. * (1. - p))
    }

    /// M2: the start bar, after the sheet landed: (opacity, rise left).
    fn bar_in(&self, now: Instant) -> (f32, f32) {
        let Some(start) = self.fx.sheet else {
            return (1., 0.);
        };
        let p = eased_after(
            start,
            crate::transitions::BAR_DELAY,
            motion::dur::CONTENT,
            now,
        );
        (p, crate::transitions::BAR_RISE * (1. - p))
    }

    /// Whether the open description belongs to the review in the workspace.
    fn can_resume(&self) -> bool {
        self.open.is_some() && self.reviewing == self.open && self.nav.total_steps > 0
    }

    /// Make the prepared PR session the active one and enter the workspace.
    fn start_pr_review(&mut self) {
        let Prepare::Ready(_, session) = std::mem::replace(&mut self.prepare, Prepare::Idle) else {
            return;
        };
        let previous = std::mem::replace(&mut self.s, *session);
        // Your last review of it and what changed since (T-117).
        self.round = None;
        self.round_refresh = true;
        if self.local_stash.is_none() {
            // Only the local review is worth keeping; an old PR session is dropped.
            if !previous.key.starts_with("local/") || previous.hunks.is_empty() {
                drop(previous);
            } else {
                self.local_stash = Some(previous);
            }
        }
        self.reset_review_state();
        self.start_review();
        self.conv_refresh = true;
        eprintln!(
            "review: reviewing {} — {} steps, {} hunks, {} approved",
            self.s.key,
            self.s.steps.len(),
            self.s.hunks.len(),
            self.approved.len()
        );
    }

    /// Back to the local review's session if a PR's is active.
    fn activate_local(&mut self) {
        if let Some(local) = self.local_stash.take() {
            self.s = local;
            self.reviewing = None;
            self.reset_review_state();
        }
    }

    /// Per-session view state that must not leak between reviews.
    fn reset_review_state(&mut self) {
        self.seen_sig = None;
        self.thread_sel = None;
        self.ask_msgs.clear();
        self.checks = None;
        self.approved = self.s.approvals();
        self.expand.clear();
        self.expand_below.clear();
        self.unfolded.clear();
        self.fx = Fx::default();
    }

    /// Scroll the queue so the selected row is on screen (T-124), from the
    /// rows' last painted places.
    fn queue_follow_selection(&self) {
        let Some(i) = self.queue.selected_row_index() else {
            return;
        };
        let Some(mut row) = self.queue_rows.borrow().get(i).copied() else {
            return;
        };
        row.origin.y += self.queue_scroll.offset().y;
        keep_in_view(&self.queue_scroll, row);
    }

    /// An overlay as it opens (T-127): fades in over 250 ms while rising
    /// 8 px (`--duration-fast`, `--distance-base`). Nothing once it is open.
    fn overlay_in(&self, overlay: gpui::Div) -> gpui::Div {
        match self.fx.overlay_in {
            Some(start) => {
                let p = eased(start, motion::dur::CONTENT, Instant::now());
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .opacity(p)
                    .child(
                        div()
                            .relative()
                            .top(px(8. * (1. - p)))
                            .size_full()
                            .child(overlay),
                    )
            }
            None => overlay,
        }
    }

    /// The local working-tree review, wherever it currently is.
    fn local_session(&self) -> &Session {
        self.local_stash.as_ref().unwrap_or(&self.s)
    }

    /// PR detail: from the cache at once, then from GitHub in the background.
    fn load_detail(&mut self, pr: PrRef, cx: &mut Context<Self>) {
        let cache = JsonCache::new(JsonCache::default_dir());
        self.detail = cache
            .load::<PrDetail>(&detail_key(&pr))
            .map(|c| c.value)
            .filter(|d| d.pr == pr);
        self.detail_error = None;
        if let Some(d) = self.detail.clone() {
            self.start_prepare(d, cx);
        }
        let fetch_pr = pr.clone();
        let fetch = cx.background_executor().spawn(async move {
            GithubRest::new(SystemRunner).pr_detail(&fetch_pr).map(|d| {
                if crate::worst::enabled() {
                    crate::worst::detail(d)
                } else {
                    d
                }
            })
        });
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            let _ = this.update(cx, |view, cx| {
                // The user may have opened another PR meanwhile.
                if view.open != Some(Target::Pr(pr.clone())) {
                    return;
                }
                match result {
                    Ok(detail) => {
                        if !crate::worst::enabled() {
                            let _ = JsonCache::new(JsonCache::default_dir())
                                .save(&detail_key(&pr), &detail);
                        }
                        // A newer head than the cached detail: prepare again.
                        let stale = view
                            .detail
                            .as_ref()
                            .is_none_or(|d| d.head_sha != detail.head_sha);
                        view.detail = Some(detail.clone());
                        // Fresh title, body and comment count for the sidebar.
                        if view.s.pr.as_ref().is_some_and(|d| d.pr == pr) {
                            view.s.pr = Some(detail.clone());
                        }
                        if stale {
                            view.prepare = Prepare::Idle;
                            view.start_prepare(detail, cx);
                        }
                    }
                    Err(err) => view.detail_error = Some(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The open PR, fresh from GitHub (T-121): comments and reviews (new
    /// ones from others get a toast), the head (new commits switch the review
    /// to them, T-117), your last review and CI. `loud` is `R`; the quiet one
    /// runs every minute while a PR is open.
    fn refresh_open_pr(&mut self, loud: bool, cx: &mut Context<Self>) {
        let Some(Target::Pr(pr)) = self.open.clone() else {
            return;
        };
        eprintln!(
            "review: refreshing {} ({})",
            pr.key(),
            if loud { "R" } else { "timer" }
        );
        if loud {
            self.show_toast("Checking GitHub for updates…".to_string(), cx);
        }
        if self.s.pr.as_ref().is_some_and(|d| d.pr == pr) {
            self.fetch_conversation(true, cx);
            self.round_refresh = true;
            self.load_checks(cx);
        }
        self.load_detail(pr, cx);
    }

    /// `Queue · N` in the sidebar: open PRs plus the local review.
    fn sync_queue_count(&mut self) {
        self.nav.queue_count = self.queue.count() + usize::from(self.queue.has_local);
    }

    /// Fetch the queue from GitHub on the background executor, then save it
    /// to the cache and show it. Failures keep whatever is on screen.
    fn refresh_queue(&mut self, cx: &mut Context<Self>) {
        if !self.github || self.refreshing.is_some() {
            return;
        }
        let started = Instant::now();
        self.refreshing = Some(started);
        cx.notify();
        if let QueueStatus::Failed(_) = self.queue.status {
            self.queue.status = QueueStatus::Loading;
        }
        let fetch = cx.background_executor().spawn(async move {
            GithubRest::new(SystemRunner).queue().map(|items| {
                if crate::worst::enabled() {
                    crate::worst::queue(items)
                } else {
                    items
                }
            })
        });
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            // Long enough to be seen, even when GitHub is quick.
            let shown = started.elapsed();
            if shown < Duration::from_millis(600) {
                cx.background_executor()
                    .timer(Duration::from_millis(600) - shown)
                    .await;
            }
            let _ = this.update(cx, |view, cx| {
                view.refreshing = None;
                match result {
                    Ok(items) => {
                        if !crate::worst::enabled() {
                            let _ =
                                JsonCache::new(JsonCache::default_dir()).save(QUEUE_KEY, &items);
                        }
                        let n = items.len();
                        view.queue.set_items(items);
                        view.queue.status = QueueStatus::Fresh;
                        if matches!(view.nav.screen, Screen::Queue)
                            && !std::mem::take(&mut view.quiet_refresh)
                        {
                            let msg = match n {
                                1 => "Up to date, 1 pull request".to_string(),
                                n => format!("Up to date, {n} pull requests"),
                            };
                            view.show_toast(msg, cx);
                        }
                    }
                    Err(err) => view.queue.status = QueueStatus::Failed(err.to_string()),
                }
                view.sync_queue_count();
                cx.notify();
            });
        })
        .detach();
    }

    /// A back / forward arrow (sidebar toolbar and rail); greyed out when
    /// there is nowhere to go.
    fn history_button(
        &self,
        id: &'static str,
        icon: Icon,
        on: bool,
        d: isize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = &self.theme;
        chrome::no_drag(
            div()
                .id(id)
                .p(px(5.))
                .rounded(px(crate::settings::rr(6.)))
                .when(on, |d| {
                    d.cursor_pointer()
                        .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.history_go(d, cx);
                }))
                .child(components::icon(
                    icon,
                    18.,
                    if on { t.colors.muted } else { t.colors.faint },
                ))
                .opacity(if on { 1. } else { 0.45 }),
        )
    }

    /// The sidebar's arrows: `-1` back, `1` forward.
    fn history_go(&mut self, d: isize, cx: &mut Context<Self>) {
        if let Some(screen) = self.history.target(d, &self.open).cloned() {
            self.history.pos = (self.history.pos as isize + d) as usize;
            self.nav.screen = screen;
            cx.notify();
        }
    }

    fn go_to_queue(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.nav.screen, Screen::Queue) {
            self.nav.screen = Screen::Queue;
        }
        cx.notify();
    }

    /// Title-bar tabs for the current navigation state.
    /// A click on a key of a diff row: put the cursor on that change and do
    /// what the key does (T-156).
    fn row_action(&mut self, a: diffview::RowAction, cx: &mut Context<Self>) {
        use diffview::RowAction as R;
        let (h, key) = match a {
            R::Approve(h) => (h, KeyAction::Approve),
            R::Undo(h) => (h, KeyAction::UndoApprove),
            R::Comment(h) => (h, KeyAction::Comment),
            R::Toggle(h) => (h, KeyAction::ToggleFold),
            R::GapAbove(h) => (h, KeyAction::ExpandAbove),
            R::GapBelow(h) => (h, KeyAction::ExpandBelow),
        };
        if h != self.hunk_cur {
            self.hunk_cur = h;
            self.line_cur = 0;
        }
        self.dispatch(key, cx);
        cx.notify();
    }

    /// A click on a tab of the sidebar: what its key does.
    fn select_tab(&mut self, tab: Tab) {
        match tab {
            Tab::Changes => self.nav.set_tab(Tab::Changes),
            Tab::Conversation => self.workspace_key(KeyAction::ConversationTab),
            Tab::Verdict => self.workspace_key(KeyAction::VerdictTab),
        }
    }

    fn workspace_key(&mut self, a: KeyAction) {
        match a {
            KeyAction::NextStep => self.go_step(1),
            KeyAction::PrevStep => self.go_step(-1),
            KeyAction::ConversationTab => {
                self.nav.set_tab(Tab::Conversation);
                self.conv_refresh = true;
            }
            KeyAction::VerdictTab => {
                self.nav.set_tab(Tab::Verdict);
                self.checks_refresh = true;
            }
            // `tab` / `⇧tab` cycle the sidebar's three tabs (user, 2026-11-27).
            // `i`: how important this PR is; the agent plans it again.
            KeyAction::Importance => {
                let next = self.s.importance().next();
                self.s.set_importance(next);
                self.replan = true;
            }
            // `s`: unified ↔ split (saved in the settings).
            KeyAction::ToggleSplit => {
                let mut s = crate::settings::get();
                s.diff_view =
                    Some(crate::settings_panel::toggle_view(s.diff_view.as_deref()).into());
                let _ = crate::settings::set(s);
            }
            // `zw`: scroll long lines sideways ↔ wrap them; `zh` / `zl`
            // scroll the code (T-124).
            KeyAction::ToggleWrap => {
                let mut s = crate::settings::get();
                s.diff_wrap = Some(s.diff_wrap != Some(true));
                let _ = crate::settings::set(s);
                self.hscroll.set(0.);
                self.frame_cards.borrow_mut().clear();
                self.toast = Some((
                    if crate::settings::wrap_lines() {
                        "Long lines wrap"
                    } else {
                        "Long lines scroll sideways (zh zl)"
                    }
                    .into(),
                    Instant::now(),
                ));
            }
            KeyAction::ScrollLeft | KeyAction::ScrollRight => {
                let step = f32::from(diffview::code_px()) * 0.6 * 8.;
                self.scroll_code_x(if a == KeyAction::ScrollRight {
                    step
                } else {
                    -step
                });
            }
            KeyAction::NextTab | KeyAction::PrevTab => {
                let tabs = [Tab::Changes, Tab::Conversation, Tab::Verdict];
                if let Screen::Workspace { tab, .. } = self.nav.screen {
                    let i = tabs.iter().position(|&x| x == tab).unwrap_or(0);
                    let d = if a == KeyAction::NextTab { 1 } else { 2 };
                    match tabs[(i + d) % 3] {
                        Tab::Changes => self.nav.set_tab(Tab::Changes),
                        Tab::Conversation => self.workspace_key(KeyAction::ConversationTab),
                        Tab::Verdict => self.workspace_key(KeyAction::VerdictTab),
                    }
                }
            }
            // `r` reloads the PR from GitHub, on any tab (T-121).
            KeyAction::Refresh => self.refresh_requested = true,
            KeyAction::ReadDescription => self.nav.read_description(),
            KeyAction::ToggleSidebar => self.toggle_sidebar(),
            KeyAction::ExpandAbove => self.expand_current(Some(20)),
            KeyAction::ExpandGapAlt => self.expand_current(Some(100)),
            KeyAction::LoadFunction => self.expand_current(None),
            KeyAction::ExpandBelow => self.expand_below_current(20),
            KeyAction::CollapseContext => {
                if let Some(id) = self.current_hunk().map(|h| h.id.clone()) {
                    self.expand.remove(&id);
                    self.expand_below.remove(&id);
                }
            }
            KeyAction::NextChange | KeyAction::PrevChange => {
                let blocks: Vec<Vec<usize>> = self
                    .step_hunks()
                    .iter()
                    .map(|&k| diff::change_starts(&self.s.hunks[k].lines))
                    .collect();
                let forward = a == KeyAction::NextChange;
                if let Some((h, l)) = next_change(&blocks, (self.hunk_cur, self.line_cur), forward)
                {
                    self.hunk_cur = h;
                    self.line_cur = l;
                }
            }
            KeyAction::GoTop => {
                self.hunk_cur = 0;
                self.line_cur = 0;
            }
            KeyAction::GoBottom => {
                self.hunk_cur = self.step_hunks().len().saturating_sub(1);
                self.line_cur = self.stops(self.hunk_cur).saturating_sub(1);
            }
            KeyAction::ToggleFold => {
                if let Some(id) = self.current_hunk().map(|h| h.id.clone())
                    && !self.unfolded.remove(&id)
                {
                    self.unfolded.insert(id);
                }
                self.line_cur = self
                    .line_cur
                    .min(self.stops(self.hunk_cur).saturating_sub(1));
            }
            KeyAction::MoveDown => self.move_cursor(1),
            KeyAction::MoveUp => self.move_cursor(-1),
            KeyAction::OtherSide => self.switch_side(),
            KeyAction::HalfPageDown | KeyAction::HalfPageUp => {
                let half = (f32::from(self.scroll.bounds().size.height) / 2. / rows::LINE_H).max(1.)
                    as isize;
                let d = if a == KeyAction::HalfPageDown { 1 } else { -1 };
                for _ in 0..half {
                    self.move_cursor(d);
                }
            }
            KeyAction::Approve => self.approve_current(),
            KeyAction::Comment => self.open_composer(),
            KeyAction::UndoApprove => {
                if let Some(id) = self.current_hunk().map(|h| h.id.clone()) {
                    let step = self.nav.step;
                    let before = self.step_fraction(step);
                    self.s.set_approved(&id, false);
                    if self.approved.remove(&id) {
                        let now = Instant::now();
                        self.fx.collapse.insert(id, (false, now));
                        self.fx.bar_from.insert(step, (before, now));
                    }
                }
            }
            KeyAction::AskAgent => self.open_ask(),
            // esc closes the Ask panel first.
            KeyAction::Cancel if self.ask_open => {
                self.ask_open = false;
                self.fx.ask_dock = Some((false, Instant::now()));
            }
            KeyAction::Cancel | KeyAction::BackToQueue => self.nav.back(),
            _ => {}
        }
        self.follow = true;
    }

    /// esc on the queue filter: everything shows again.
    fn drop_filter(&mut self) {
        self.queue.set_filter("");
        self.clear_filter = true;
        if self.composing == Some(Field::Filter) {
            self.composing = None;
            self.focus_field = Some(None);
        }
    }

    /// Room for the full sidebar beside the diff (and the Ask panel).
    fn sidebar_room(&self) -> bool {
        let ask = self.ask_open || self.fx.ask_dock.is_some();
        !self.narrow && !(ask && self.win_w - self.sidebar_w() - ASK_W < MAIN_MIN_W)
    }

    /// The full sidebar, not the rail: wanted (⌘B) and room for it.
    fn sidebar_shown(&self) -> bool {
        self.sidebar && self.sidebar_room()
    }

    /// ⌘B and the rail's button: show or hide the sidebar beside the diff, or,
    /// with no room for that, open it over the diff and close it again
    /// (T-134: the button used to do nothing in a narrow window).
    fn toggle_sidebar(&mut self) {
        if self.sidebar_room() {
            self.sidebar = !self.sidebar;
        } else {
            self.side_overlay = !self.side_overlay;
        }
    }

    /// The Ask panel lies over the diff: even beside the rail the diff
    /// would be too narrow to read.
    fn ask_overlays(&self) -> bool {
        self.win_w - RAIL_W - ASK_W < MAIN_OVERLAY_W
    }

    fn go_step(&mut self, d: isize) {
        self.side_overlay = false;
        // A step is code: from Comments or Submit, picking one (a click, ⌘J,
        // ⌘K) goes to the Code tab at that step (T-124).
        if let Screen::Workspace { tab, .. } = self.nav.screen
            && tab != Tab::Changes
        {
            self.nav.set_tab(Tab::Changes);
        }
        let before = self.nav.step;
        self.nav.go_step(d);
        if self.nav.step != before {
            self.fx.step_change = Some((before, Instant::now()));
            self.fx.step_enter = Some(Instant::now());
            self.fx.step_exit = Some((before, Instant::now()));
            self.fx.focus = None;
            self.hscroll.set(0.);
        }
        self.s.save_step(self.nav.step);
        self.steps_scroll.scroll_to_item(self.nav.step);
        self.reset_cursor();
    }

    fn step_hunks(&self) -> &[usize] {
        self.s
            .steps
            .get(self.nav.step)
            .map_or(&[], |s| s.hunks.as_slice())
    }

    fn current_hunk(&self) -> Option<&Hunk> {
        self.step_hunks()
            .get(self.hunk_cur)
            .map(|&i| &self.s.hunks[i])
    }

    /// Lines shown above hunk `k`: what the user expanded, else the automatic
    /// function context (a near signature is pulled into view, C.3a).
    fn revealed(&self, k: usize) -> u32 {
        let h = &self.s.hunks[k];
        let max = self.max_above(k);
        let auto = match self.s.context(k) {
            Some(diff::HunkContext::Inline { new_start }) => h.new.start - new_start,
            _ => 0,
        };
        self.expand.get(&h.id).copied().unwrap_or(auto).min(max)
    }

    /// How many lines can be revealed above hunk `k`: up to the end of the
    /// previous hunk of the same file, else to the top of the file.
    fn max_above(&self, k: usize) -> u32 {
        let h = &self.s.hunks[k];
        let floor = self.s.neighbors(k).above.unwrap_or(0);
        h.new.start.saturating_sub(1).saturating_sub(floor)
    }

    /// How many lines can be revealed below hunk `k`: up to the next hunk of
    /// the same file, else to the end of the file.
    fn max_below(&self, k: usize) -> u32 {
        let h = &self.s.hunks[k];
        match self.s.neighbors(k).below {
            Some(start) => start.saturating_sub(h.new.end),
            None => (self.s.file(&h.path).len() as u32 + 1).saturating_sub(h.new.end),
        }
    }

    fn revealed_below(&self, k: usize) -> u32 {
        let h = &self.s.hunks[k];
        self.expand_below
            .get(&h.id)
            .copied()
            .unwrap_or(0)
            .min(self.max_below(k))
    }

    /// `]` reveals `n` more lines below the focused hunk.
    fn expand_below_current(&mut self, n: u32) {
        let Some(&k) = self.step_hunks().get(self.hunk_cur) else {
            return;
        };
        let cur = self.revealed_below(k);
        let target = (cur + n).min(self.max_below(k));
        let id = self.s.hunks[k].id.clone();
        if target > cur {
            self.fx
                .reveal
                .insert(id.clone(), (0, (target - cur) as usize, Instant::now()));
        }
        self.expand_below.insert(id, target);
    }

    /// `[` / `\` reveal `n` more lines above the focused hunk; `{` (None)
    /// reveals up to the enclosing function's signature (or everything).
    fn expand_current(&mut self, n: Option<u32>) {
        let Some(&k) = self.step_hunks().get(self.hunk_cur) else {
            return;
        };
        let h = &self.s.hunks[k];
        let (id, start) = (h.id.clone(), h.new.start);
        let max = self.max_above(k);
        let cur = self.revealed(k);
        let target = match n {
            Some(n) => (cur + n).min(max),
            None => match self.s.context(k) {
                Some(diff::HunkContext::Scope(row)) => (start - row.func_start).min(max),
                _ => max,
            },
        };
        let target = target.max(cur);
        if target > cur {
            let below = self.fx.reveal.get(&id).map_or(0, |r| r.1);
            self.fx
                .reveal
                .insert(id.clone(), ((target - cur) as usize, below, Instant::now()));
        }
        self.expand.insert(id, target);
        // Lines appear above the cursor: keep the cursor line where it is.
        self.smooth
            .anchor(&self.scroll, (target - cur) as f32 * rows::LINE_H);
    }

    /// The sidebar's width for this window (T-120).
    fn sidebar_w(&self) -> f32 {
        (self.win_w * 0.27).clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W)
    }

    fn reset_cursor(&mut self) {
        self.visual = None;
        self.hunk_cur = 0;
        self.line_cur = 0;
        // The very top, not `scroll_to_item(0)`: that puts the first card's
        // top at the viewport's, under the floating step header (T-118).
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
    }

    /// j/k walk lines inside a hunk, then spill into the neighbouring hunk of the step.
    /// Cursor stops in the step's hunk `i`: its lines, or one for a
    /// collapsed hunk (its header row).
    fn stops(&self, i: usize) -> usize {
        self.step_hunks().get(i).map_or(0, |&k| {
            if self.collapsed(k) {
                1
            } else {
                self.s.hunks[k].lines.len()
            }
        })
    }

    fn move_cursor(&mut self, d: isize) {
        if self.current_hunk().is_none() {
            return;
        }
        // Side by side, j/k walk the rows (T-117).
        if crate::settings::split_view() && !self.collapsed(self.step_hunks()[self.hunk_cur]) {
            return self.move_split(d);
        }
        let n = self.stops(self.hunk_cur);
        let next = self.line_cur as isize + d;
        if next >= 0 && (next as usize) < n {
            self.line_cur = next as usize;
        } else if next < 0 && self.hunk_cur > 0 {
            self.hunk_cur -= 1;
            self.line_cur = self.stops(self.hunk_cur).saturating_sub(1);
        } else if next >= n as isize && self.hunk_cur + 1 < self.step_hunks().len() {
            self.hunk_cur += 1;
            self.line_cur = 0;
        }
    }

    /// j/k in split view: one row up or down, the new side when a row has
    /// one, spilling into the next hunk at the ends.
    fn move_split(&mut self, d: isize) {
        let cards = self.card_models(self.nav.step);
        let order = rows::split_order(&cards, self.hunk_cur);
        let here =
            rows::split_place(&cards, self.hunk_cur, self.line_cur).map_or(0, |(stop, _)| stop);
        let next = here as isize + d;
        if next >= 0 && (next as usize) < order.len() {
            self.line_cur = order[next as usize];
            return;
        }
        let n = self.step_hunks().len();
        let to = if next < 0 {
            self.hunk_cur.checked_sub(1)
        } else {
            Some(self.hunk_cur + 1).filter(|&h| h < n)
        };
        let Some(h) = to else {
            return;
        };
        self.hunk_cur = h;
        let k = self.step_hunks()[h];
        if self.collapsed(k) {
            self.line_cur = 0;
            return;
        }
        let order = rows::split_order(&cards, h);
        self.line_cur = if next < 0 {
            order.last().copied().unwrap_or(0)
        } else {
            order.first().copied().unwrap_or(0)
        };
    }

    /// ← / → in split view: the line on the other side of the cursor row.
    fn switch_side(&mut self) {
        if !crate::settings::split_view() {
            return;
        }
        let cards = self.card_models(self.nav.step);
        if let Some((_, Some(other))) = rows::split_place(&cards, self.hunk_cur, self.line_cur) {
            self.line_cur = other;
        }
    }

    fn approve_current(&mut self) {
        let Some(id) = self.current_hunk().map(|h| h.id.clone()) else {
            return;
        };
        // Already "Looks good": no second collapse (it replayed the M6
        // animation, so the card flashed open and shut).
        let step = self.nav.step;
        let before = self.step_fraction(step);
        if self.approved.insert(id.clone()) {
            let now = Instant::now();
            self.unfolded.remove(&id);
            self.s.set_approved(&id, true);
            self.fx.collapse.insert(id.clone(), (true, now));
            self.fx.approved_at.insert(id, now);
            self.fx.bar_from.insert(step, (before, now));
            let (done, total) = self.step_done(step);
            if done == total && total > 0 {
                self.fx.all_good = Some((step, now));
            }
        }
        let next = self
            .step_hunks()
            .iter()
            .position(|&k| !self.approved.contains(&self.s.hunks[k].id));
        if let Some(i) = next {
            self.hunk_cur = i;
            self.line_cur = 0;
        }
    }

    /// Share of step `i`'s hunks approved.
    fn step_fraction(&self, i: usize) -> f32 {
        let (done, total) = self.step_done(i);
        if total == 0 {
            0.
        } else {
            done as f32 / total as f32
        }
    }

    fn total_hunks(&self) -> u64 {
        self.s.hunks.len() as u64
    }

    fn progress(&self) -> Progress {
        Progress::new(self.approved.len() as u64, self.total_hunks())
    }

    fn step_done(&self, i: usize) -> (u32, u32) {
        let hs = self.s.steps.get(i).map_or(&[][..], |s| s.hunks.as_slice());
        let done = hs
            .iter()
            .filter(|&&k| self.approved.contains(&self.s.hunks[k].id))
            .count();
        (done as u32, hs.len() as u32)
    }

    /// Changed lines in approved hunks count as "good"; the rest as unseen.
    /// Changed lines approved, seen on screen (T-041), or not seen yet.
    /// Mark the changed lines now inside the diff viewport as seen (T-041).
    /// Runs when the step, the scroll or the cursor moved since last time.
    /// Returns `true` when it has to wait for layout (ask for another frame).
    fn track_seen(&mut self) -> bool {
        if !matches!(
            self.nav.screen,
            Screen::Workspace {
                tab: Tab::Changes,
                ..
            }
        ) {
            return false;
        }
        let offset = f32::from(self.scroll.offset().y);
        let view_h = f32::from(self.scroll.bounds().size.height);
        let sig = (
            self.nav.step,
            offset.round() as i32,
            view_h.round() as i32,
            self.hunk_cur,
        );
        // Wait for a laid-out, settled step: cards still sliding in (M7) or
        // not laid out yet would be counted in the wrong place, and the
        // signature would keep a still screen from ever being counted.
        if self.seen_sig == Some(sig) {
            return false;
        }
        if view_h <= 0. || self.fx.step_enter.is_some() {
            return true;
        }
        let cards = self.card_models(self.nav.step);
        let tops: Vec<Option<f32>> = (0..cards.len()).map(|c| self.card_top(c)).collect();
        if tops.iter().any(Option::is_none) {
            return true;
        }
        self.seen_sig = Some(sig);
        let ks = self.step_hunks().to_vec();
        let open: Vec<bool> = cards
            .iter()
            .map(|c| !(c.hunks.len() == 1 && self.collapsed(ks[c.hunks[0]])))
            .collect();
        let visible = rows::visible_lines(&cards, &tops, &open, -offset, -offset + view_h);
        if std::env::var_os("REVIEW_PROFILE").is_some() {
            eprintln!(
                "review: seen pass step={} tops={tops:?} open={open:?} visible={}",
                self.nav.step,
                visible.len()
            );
        }
        self.s.mark_seen(visible.iter().map(|&(i, line)| {
            let h = &self.s.hunks[ks[i]];
            (h.path.as_str(), &h.lines[line])
        }));
        false
    }

    fn keycap(&self, s: &str) -> impl IntoElement {
        components::keycap(&self.theme, s.to_string())
    }

    /// The key of `a` as the user has it now (T-138).
    fn kl(&self, a: KeyAction) -> String {
        self.keymap.label(a)
    }

    /// Two keys of a pair, as `j k`.
    fn kl2(&self, a: KeyAction, b: KeyAction) -> String {
        format!("{} {}", self.kl(a), self.kl(b))
    }

    fn hint(&self, cap: &str, label: &str) -> impl IntoElement {
        components::hint(&self.theme, cap, label)
    }

    /// Like [`Self::key_btn`] for code that has no `cx`: the click sends an
    /// action the view handles.
    fn act_btn(
        &self,
        id: &'static str,
        cap: &str,
        label: &'static str,
        act: fn() -> Box<dyn gpui::Action>,
    ) -> impl IntoElement {
        let t = &self.theme;
        div()
            .id(id)
            .cursor_pointer()
            .rounded(px(crate::settings::rr(6.)))
            .hover(|d| d.bg(rgba(t.colors.glass_hover)))
            .child(components::hint(t, cap, label))
            .on_click(move |_, w, cx| w.dispatch_action(act(), cx))
    }

    /// A key hint that is also a button: a click does what the key does
    /// (T-156: whatever shows a key can be clicked).
    fn key_btn(
        &self,
        id: &'static str,
        cap: &str,
        label: &'static str,
        action: KeyAction,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = &self.theme;
        div()
            .id(id)
            .cursor_pointer()
            .rounded(px(crate::settings::rr(6.)))
            .hover(|d| d.bg(rgba(t.colors.glass_hover)))
            .child(components::hint(t, cap, label))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.dispatch(action, cx);
                cx.notify();
            }))
    }

    /// A glass card as in the videos: dark navy, slightly translucent, hairline border.
    fn card(&self) -> gpui::Div {
        div()
            .rounded(px(card_radius()))
            .bg(rgba(self.theme.colors.card))
            .border_1()
            .border_color(rgba(self.theme.colors.hairline_strong))
    }

    /// What the queue body says when it has no rows (T-091): loading,
    /// the error with what to do, or that nothing is waiting.
    fn queue_placeholder(&self) -> Option<gpui::Div> {
        if self.queue.count() > 0 || !self.github {
            return None;
        }
        let t = &self.theme;
        let (title, detail) = match &self.queue.status {
            QueueStatus::Loading => (
                "Loading pull requests…".to_string(),
                "Asking GitHub for your PRs and the ones waiting for your review.".to_string(),
            ),
            QueueStatus::Failed(e) => (
                "Could not load the queue".to_string(),
                format!("{}. Press R to try again.", queue::friendly_error(e)),
            ),
            _ => (
                "Nothing waiting for you".to_string(),
                "No open pull requests are yours or ask for your review.".to_string(),
            ),
        };
        Some(
            div()
                .pt(px(40.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(crate::components::fs(20.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().text_color(rgb(t.colors.muted)).child(detail)),
        )
    }

    /// Review queue (v1-01): a centered column under a glass header card,
    /// sections with counts, PR rows, and the key-hint bar bottom-left.
    fn render_queue(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let (status, status_color) = match &self.queue.status {
            QueueStatus::Loading => ("Loading pull requests…".to_string(), t.colors.muted),
            // The spinner on the right already says it (T-121).
            QueueStatus::Cached(_) if self.refreshing.is_some() && !self.quiet_refresh => {
                (String::new(), t.colors.faint)
            }
            QueueStatus::Cached(_) => ("Refreshing…".to_string(), t.colors.faint),
            QueueStatus::Fresh | QueueStatus::Offline => (String::new(), t.colors.faint),
            QueueStatus::Failed(e) => (queue::friendly_error(e), t.colors.deletion),
        };
        let subtitle = match self.queue.status {
            QueueStatus::Offline => "local review".to_string(),
            _ => format!("{} open pull requests", self.queue.count()),
        };
        let waiting = self
            .queue
            .items
            .iter()
            .filter(|it| it.section == QueueSection::WaitingForYou)
            .count();
        // Translucent like the rest of the queue (it looked solid at 88%).
        let header = self
            .card()
            .bg(rgba(t.colors.glass_surface))
            .shadow_lg()
            .px(px(20.))
            .py(px(12.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(crate::components::fs(30.))
                            .line_height(crate::components::fs(36.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Review queue"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .text_size(crate::components::fs(15.))
                            .child(div().text_color(rgb(t.colors.muted)).child(
                                if self.queue.filter.trim().is_empty() {
                                    subtitle
                                } else {
                                    let n = self
                                        .queue
                                        .rows()
                                        .iter()
                                        .filter(|r| matches!(r, QueueRow::Item(_)))
                                        .count();
                                    format!("{n} matching \"{}\"", self.queue.filter.trim())
                                },
                            ))
                            .when(!status.is_empty(), |d| {
                                d.child(div().text_color(rgb(status_color)).child(status))
                            }),
                    ),
            )
            // The right side balances the title: the spinner while GitHub
            // answers (T-116), then what is waiting for you, or the filter key.
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .when(self.refreshing.is_some() && !self.quiet_refresh, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.muted))
                                .opacity(shimmer(Instant::now()))
                                .child(components::icon(Icon::RefreshCw, 15., t.colors.muted))
                                .child("Refreshing…"),
                        )
                    })
                    .when(waiting > 0, |d| {
                        d.child(
                            div()
                                .px(px(12.))
                                .py(px(5.))
                                .rounded(px(crate::settings::pill()))
                                .bg(rgba(components::with_alpha(t.colors.brand, 0x2e)))
                                .text_color(rgb(t.colors.brand))
                                .text_size(crate::components::fs(14.))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(format!("{waiting} waiting for you")),
                        )
                    })
                    .when(waiting == 0, |d| {
                        d.child(self.key_btn(
                            "queue-filter-top",
                            &self.kl(KeyAction::Filter),
                            "filter",
                            KeyAction::Filter,
                            cx,
                        ))
                    }),
            );
        let rows = self.queue.rows().into_iter().map(|row| match &row {
            QueueRow::Section { section, count } => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .pt(px(20.))
                .pb(px(8.))
                .child(components::section_label(t, queue::section_title(*section)))
                // A small pill with the count: one size, centred, readable
                // (a bare coloured digit sat on its own baseline, T-132).
                .child(
                    div()
                        .min_w(px(20.))
                        .h(px(18.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(crate::settings::pill()))
                        // "Waiting for you" is the one that asks for action: its
                        // count carries the accent (T-135).
                        .when(*section == Some(QueueSection::WaitingForYou), |d| {
                            d.bg(rgba(components::with_alpha(t.colors.brand, 0x2e)))
                                .text_color(rgb(t.colors.brand))
                        })
                        .when(*section != Some(QueueSection::WaitingForYou), |d| {
                            d.bg(rgba(t.colors.glass_hover))
                                .text_color(rgb(t.colors.ink))
                        })
                        .text_size(crate::components::fs(12.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(count.to_string()),
                ),
            QueueRow::Local => {
                let l = self.local_session();
                self.queue_row(
                    "queue-local",
                    self.queue.is_selected(&row),
                    components::avatar(t, &l.repo_name, 30., t.colors.brand),
                    l.branch.clone(),
                    (
                        if l.hunks.is_empty() {
                            "no changes to review".to_string()
                        } else {
                            format!(
                                "{}, {} changes in {} files",
                                l.repo_name,
                                l.hunks.len(),
                                l.steps.len()
                            )
                        },
                        String::new(),
                    ),
                    l.target.clone(),
                    false,
                    cx,
                )
            }
            QueueRow::Item(i) => {
                let it = &self.queue.items[*i];
                let comments = match it.comments {
                    0 => String::new(),
                    1 => ", 1 comment".to_string(),
                    n => format!(", {} comments", queue::count(n.into())),
                };
                self.queue_row(
                    gpui::ElementId::Name(format!("queue-{}", it.pr.key()).into()),
                    self.queue.is_selected(&row),
                    // The author's GitHub picture.
                    self.user_avatar(&it.author, 30.),
                    queue::plain_title(&it.title),
                    (
                        format!("{}/{}", it.pr.owner, it.pr.repo),
                        format!(" #{}, {}{}", it.pr.number, it.author, comments),
                    ),
                    queue::relative_time(&it.updated_at, now),
                    it.is_draft,
                    cx,
                )
            }
            QueueRow::ShowOlder { section, hidden } => {
                let section = *section;
                div().child(
                    div()
                        .id(gpui::ElementId::Name(format!("older-{section:?}").into()))
                        .px(px(26.))
                        .py(px(8.))
                        .text_size(crate::components::fs(16.))
                        .text_color(rgb(t.colors.muted))
                        .cursor_pointer()
                        .hover(|d| d.text_color(rgb(t.colors.ink)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.queue.expand(section);
                            cx.notify();
                        }))
                        .child(format!("Show {hidden} older")),
                )
            }
        });
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            // Same top margin as the description sheet, so the column
            // clears the window buttons and floats evenly (T-146).
            .pt(px(42.))
            .child(
                div()
                    .id("queue-scroll")
                    .track_scroll(&self.queue_scroll)
                    .w_full()
                    .max_w(px(806.))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .pb(px(96.))
                    .child(header)
                    .when(
                        self.composing == Some(Field::Filter) || !self.queue.filter.is_empty(),
                        |d| {
                            d.child(
                                div()
                                    .mt(px(12.))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(components::icon(Icon::Search, 16., t.colors.muted))
                                    .child(
                                        div().flex_1().children(
                                            self.filter_field.as_ref().map(Textarea::new),
                                        ),
                                    )
                                    .child(self.hint("esc", "clear")),
                            )
                        },
                    )
                    .when_some(self.queue_placeholder(), |d, p| d.child(p))
                    // T-119: the rows sit on the same dark glass as the
                    // header, so they read on any wallpaper.
                    .when(self.queue.count() > 0 || !self.github, |d| {
                        d.child(
                            div()
                                .mt(px(12.))
                                .px(px(8.))
                                .pb(px(8.))
                                .rounded(px(card_radius()))
                                .bg(rgba(t.colors.glass_surface))
                                .border_1()
                                .border_color(rgba(t.colors.hairline_strong))
                                .on_children_prepainted({
                                    let rows_at = self.queue_rows.clone();
                                    let scroll = self.queue_scroll.clone();
                                    // Kept in content coordinates, so they stay
                                    // right while the list scrolls.
                                    move |bounds, _, _| {
                                        let dy = scroll.offset().y;
                                        *rows_at.borrow_mut() = bounds
                                            .into_iter()
                                            .map(|mut b| {
                                                b.origin.y -= dy;
                                                b
                                            })
                                            .collect();
                                    }
                                })
                                .children(rows),
                        )
                    }),
            )
            .child(
                div().absolute().left(px(10.)).bottom(px(10.)).child(
                    components::glass_bar(t)
                        .gap(px(16.))
                        .child(self.hint(&self.kl2(KeyAction::MoveDown, KeyAction::MoveUp), "move"))
                        .child(self.key_btn("queue-open", "↵", "review", KeyAction::Confirm, cx))
                        .child(self.key_btn(
                            "queue-filter",
                            &self.kl(KeyAction::Filter),
                            "filter",
                            KeyAction::Filter,
                            cx,
                        ))
                        .when(self.github, |d| {
                            d.child(
                                div()
                                    .id("queue-refresh")
                                    .cursor_pointer()
                                    .child(self.hint(&self.kl(KeyAction::Refresh), "refresh"))
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh_queue(cx))),
                            )
                        })
                        .child(
                            div()
                                .id("queue-settings")
                                .cursor_pointer()
                                .child(self.hint(&self.kl(KeyAction::Settings), "settings"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_settings(cx);
                                    cx.notify();
                                })),
                        )
                        .child(self.key_btn(
                            "queue-keys",
                            &self.kl(KeyAction::Help),
                            "all keys",
                            KeyAction::Help,
                            cx,
                        ))
                        .child(self.key_btn(
                            "queue-quit",
                            &self.kl(KeyAction::BackToQueue),
                            "quit",
                            KeyAction::BackToQueue,
                            cx,
                        )),
                ),
            )
    }

    /// One queue row: avatar, title (+ badges), meta line, time on the right.
    #[allow(clippy::too_many_arguments)]
    fn queue_row(
        &self,
        id: impl Into<gpui::ElementId>,
        selected: bool,
        avatar: gpui::Div,
        title: String,
        meta: (String, String),
        right: String,
        draft: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = &self.theme;
        let whole = format!("{title}\n{}{}", meta.0, meta.1);
        let id: gpui::ElementId = id.into();
        let key = format!("{id:?}");
        let fill = match &self.fx.row_hover {
            Some((k, start)) if *k == key && !selected => {
                let p = eased(*start, motion::dur::MICRO, Instant::now());
                let c = t.colors.glass_subtle;
                (c & !0xff) | (((c & 0xff) as f32 * p) as u32)
            }
            _ => 0,
        };
        div().child(
            components::list_row_with(t, id, false, false)
                .bg(rgba(fill))
                .on_hover(cx.listener(move |this, hov: &bool, _, cx| {
                    if *hov {
                        this.fx.row_hover = Some((key.clone(), Instant::now()));
                    } else if this.fx.row_hover.as_ref().is_some_and(|(k, _)| *k == key) {
                        this.fx.row_hover = None;
                    }
                    cx.notify();
                }))
                .when(can_be_cut(&whole), |d| {
                    d.tooltip(components::tooltip(t, &whole, None))
                })
                .rounded(px(crate::settings::rr(12.)))
                .px(px(12.))
                .py(px(10.))
                .gap(px(14.))
                .border_1()
                .border_color(rgba(0))
                .when(selected, |d| {
                    d.bg(rgba(t.colors.glass_hover))
                        .border_color(rgba(t.colors.hairline_strong))
                })
                .child(avatar)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(crate::components::fs(16.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(title),
                                )
                                .when(draft, |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .px(px(7.))
                                            .rounded(px(crate::settings::rr(6.)))
                                            .bg(rgba(t.colors.glass_hover))
                                            .text_size(crate::components::fs(12.))
                                            .text_color(rgb(t.colors.muted))
                                            .child("Draft"),
                                    )
                                }),
                        )
                        // The repository gives way; the number, author and
                        // comment count stay (T-123).
                        .child(
                            div()
                                .flex()
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.muted))
                                .whitespace_nowrap()
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(meta.0),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .max_w(relative(0.75))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(meta.1),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(crate::components::fs(13.))
                        .text_color(rgb(t.colors.muted))
                        .opacity(0.75)
                        .child(right),
                ),
        )
    }

    /// PR description (v1-02): one tall glass sheet in the middle, with the
    /// floating "planned N steps / Start the review" bar at the bottom.
    fn render_description(&self) -> gpui::Div {
        let t = &self.theme;
        if let Some(Target::Pr(pr)) = &self.open {
            return self.render_pr_description(pr);
        }
        let s = &self.s;
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(42.))
            .child(
                self.card()
                    .w_full()
                    .max_w(px(840.))
                    .flex_1()
                    .min_h_0()
                    .rounded_b(px(0.))
                    .border_b_0()
                    .px(px(28.))
                    .py(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .text_size(crate::components::fs(15.))
                    .line_height(crate::components::fs(22.))
                    .child(
                        div()
                            .relative()
                            .text_size(crate::components::fs(30.))
                            .line_height(crate::components::fs(38.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(s.branch.clone())
                            .child(crate::transitions::probe(&self.desc_title_spot)),
                    )
                    .child(div().text_color(rgb(t.colors.muted)).child(format!(
                        "{}, {}",
                        s.repo.display(),
                        s.target
                    )))
                    .child(div().pt(px(8.)).flex().flex_col().gap(px(6.)).children(
                        s.steps.iter().enumerate().map(|(i, st)| {
                            div()
                                .flex()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(20.))
                                        .text_color(rgb(t.colors.brand))
                                        .child(format!("{}", i + 1)),
                                )
                                .child(step_title(&st.title))
                                .child(
                                    div()
                                        .text_color(rgb(t.colors.faint))
                                        .child(format!("{} changes", st.hunks.len())),
                                )
                        }),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(16. - self.bar_in(Instant::now()).1))
                    .opacity(self.bar_in(Instant::now()).0)
                    .left_0()
                    .w_full()
                    .flex()
                    .justify_center()
                    // T-122: no pill inside a pill (see the PR description).
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                components::glass_bar(t)
                                    .h(px(40.))
                                    .py_0()
                                    .px(px(16.))
                                    .gap(px(8.))
                                    .text_size(crate::components::fs(15.))
                                    .text_color(rgb(t.colors.muted))
                                    .child(self.plan_status(s)),
                            )
                            .child(
                                components::button(
                                    t,
                                    "start-review",
                                    ButtonKind::Primary,
                                    Some(Icon::ArrowRight),
                                    "Start the review",
                                    Some("↵"),
                                )
                                .h(px(40.))
                                .px(px(18.))
                                .rounded(px(crate::settings::pill()))
                                .text_size(crate::components::fs(16.))
                                .shadow_lg(),
                            ),
                    ),
            )
    }

    /// PR description (v1-02) for a GitHub PR: meta, title, the rendered
    /// markdown body in one tall glass sheet, and the floating start bar.
    /// The agent's intro to the PR, from its plan (T-114).
    fn summary_of(&self, pr: &PrRef) -> Option<&str> {
        let session = if self.s.pr.as_ref().is_some_and(|d| d.pr == *pr) {
            &self.s
        } else {
            match &self.prepare {
                Prepare::Ready(p, s) if p == pr => &**s,
                _ => return None,
            }
        };
        Some(session.summary.as_str()).filter(|s| !s.is_empty())
    }

    /// "Summary by omp" over the author's description; for your own PR,
    /// the way to have the agent draft one (`gd`).
    fn render_summary(&self, pr: &PrRef) -> Option<gpui::Div> {
        let t = &self.theme;
        let own = self
            .detail
            .as_ref()
            .is_some_and(|d| d.pr == *pr && d.viewer_is_author);
        let summary = self.summary_of(pr);
        if summary.is_none() && !own {
            return None;
        }
        let agent = agent_name();
        // Its own box, apart from the description it would replace. With a
        // draft open it stays, saying so, so the page below does not jump.
        let drafting = self.desc_draft.as_ref().is_some_and(|d| d.pr == *pr);
        let draft_hint = own.then(|| {
            div()
                .id("draft-desc")
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .h(px(44.))
                .px(px(14.))
                .rounded(px(crate::settings::rr(10.)))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_subtle))
                .text_size(crate::components::fs(15.))
                .when(!drafting, |d| {
                    d.cursor_pointer()
                        .text_color(rgb(t.colors.brand))
                        .child(format!("Draft the description with {agent}"))
                        .child(self.keycap(&self.kl(KeyAction::DraftDescription)))
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(DraftDesc), cx))
                })
                .when(drafting, |d| {
                    d.text_color(rgb(t.colors.muted))
                        .child(format!("{agent} drafted a description for your PR"))
                })
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .when_some(summary, |d, text| {
                    d.child(
                        div()
                            .rounded(px(crate::settings::rr(10.)))
                            .bg(rgba(t.colors.glass_subtle))
                            .border_1()
                            .border_color(rgba(t.colors.hairline))
                            .px(px(14.))
                            .py(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_size(crate::components::fs(13.))
                                    .text_color(rgb(t.colors.faint))
                                    .child(components::agent_icon(t, &agent, 14.))
                                    .child("AI summary"),
                            )
                            .child(
                                div()
                                    .text_size(crate::components::fs(16.))
                                    .line_height(crate::components::fs(23.))
                                    .child(text.to_string()),
                            ),
                    )
                })
                .children(draft_hint),
        )
    }

    /// The draft of your description: Write (the editor) and Preview (the
    /// rendered markdown, streaming in while the agent writes).
    fn render_draft(&self, pr: &PrRef) -> Option<gpui::Div> {
        let t = &self.theme;
        let draft = self.desc_draft.as_ref().filter(|d| d.pr == *pr)?;
        let agent = agent_name();
        let now = Instant::now();
        let status = if draft.writing {
            div()
                .opacity(shimmer(now))
                .child(format!("{agent} is writing…"))
        } else if draft.saving {
            div().child("Saving on GitHub…")
        } else if let Some(e) = &draft.error {
            div().text_color(rgb(t.colors.deletion)).child(e.clone())
        } else {
            div().child("Nothing is sent before you save.")
        };
        let tab = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .px(px(12.))
                .py(px(4.))
                .rounded(px(crate::settings::rr(7.)))
                .cursor_pointer()
                .text_size(crate::components::fs(14.))
                .when(on, |d| {
                    d.bg(rgba(t.colors.glass_hover))
                        .text_color(rgb(t.colors.ink))
                })
                .when(!on, |d| d.text_color(rgb(t.colors.muted)))
                .child(label)
        };
        let tabs = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(crate::settings::rr(9.)))
            .bg(rgba(t.colors.glass_subtle))
            .child(
                tab("desc-write", "Write", draft.write)
                    .on_click(|_, w, cx| w.dispatch_action(Box::new(DescWrite), cx)),
            )
            .child(
                tab("desc-preview", "Preview", !draft.write)
                    .on_click(|_, w, cx| w.dispatch_action(Box::new(DescPreview), cx)),
            )
            .child(
                div()
                    .pl(px(6.))
                    .child(self.keycap(if draft.write { "esc" } else { "⇥" })),
            );
        let body = if draft.write {
            div().children(
                self.desc_field
                    .as_ref()
                    .map(|f| Textarea::new(f).text_size(crate::components::fs(15.))),
            )
        } else if draft.text.trim().is_empty() {
            // Three soft bars while the first words are on their way.
            div().flex().flex_col().gap(px(10.)).py(px(6.)).children(
                [0.9, 0.75, 0.5].into_iter().map(|w| {
                    div()
                        .h(px(12.))
                        .w(gpui::relative(w))
                        .rounded(px(crate::settings::rr(6.)))
                        .bg(rgba(t.colors.glass_hover))
                        .opacity(0.4 + 0.6 * shimmer(now))
                }),
            )
        } else {
            let born = &draft.born;
            self.render_markdown_with(&markdown::parse(&draft.text), |i| {
                born.get(i)
                    .map_or(1., |b| eased(*b, motion::dur::CONTENT, now))
            })
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(34.))
                        .child(components::agent_icon(t, &agent, 16.))
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child("Draft of your description"),
                        )
                        .child(div().flex_1())
                        .child(
                            status
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.muted)),
                        )
                        .when(!draft.writing, |d| d.child(tabs)),
                )
                .child(
                    div()
                        .rounded(px(crate::settings::rr(10.)))
                        .border_1()
                        .border_color(rgba(t.colors.hairline))
                        .when(!draft.write, |d| d.px(px(16.)).py(px(14.)))
                        .min_h(px(120.))
                        .child(body),
                )
                .when(!draft.writing, |d| {
                    d.child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(10.))
                            .child(
                                components::button(
                                    t,
                                    "discard-desc",
                                    ButtonKind::Ghost,
                                    None,
                                    "Discard",
                                    (!draft.write).then_some("esc"),
                                )
                                .on_click(|_, w, cx| w.dispatch_action(Box::new(DiscardDesc), cx)),
                            )
                            .child(
                                components::button(
                                    t,
                                    "save-desc",
                                    ButtonKind::Primary,
                                    None,
                                    "Save to GitHub",
                                    Some("⌘↵"),
                                )
                                .on_click(|_, w, cx| w.dispatch_action(Box::new(SaveDesc), cx)),
                            ),
                    )
                }),
        )
    }

    fn render_pr_description(&self, pr: &PrRef) -> gpui::Div {
        let t = &self.theme;
        let item = self.queue.item(pr);
        let detail = self.detail.as_ref().filter(|d| &d.pr == pr);
        let title = queue::plain_title(
            &detail
                .map(|d| d.title.clone())
                .or_else(|| item.map(|it| it.title.clone()))
                .unwrap_or_else(|| pr.key()),
        );
        let author = detail
            .map(|d| d.author.clone())
            .or_else(|| item.map(|it| it.author.clone()))
            .unwrap_or_default();
        let (state, state_color) = pr_state(t, detail);
        let body: gpui::Div = match (detail, &self.detail_error) {
            (Some(d), _) if d.body.trim().is_empty() => div()
                .text_color(rgb(t.colors.faint))
                .child("No description provided."),
            (Some(d), _) => self.render_markdown(&markdown::parse(&d.body)),
            (None, Some(err)) => div()
                .text_color(rgb(t.colors.deletion))
                .child(format!("Could not load the PR: {err}")),
            (None, None) => div()
                .text_color(rgb(t.colors.faint))
                .child("Loading the description…"),
        };
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(42.))
            .child(
                self.card()
                    .id("pr-description")
                    .track_scroll(&self.desc_scroll)
                    .w_full()
                    .max_w(px(840.))
                    .flex_1()
                    .min_h_0()
                    .rounded_b(px(0.))
                    .border_b_0()
                    .overflow_y_scroll()
                    .px(px(28.))
                    .pt(px(24.))
                    .pb(px(90.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .text_size(crate::components::fs(15.))
                    .line_height(crate::components::fs(22.))
                    // Repo and number, with the way out to GitHub.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .text_size(crate::components::fs(15.))
                                    .text_color(rgb(t.colors.muted))
                                    // The repository gives way, never the number.
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .underline()
                                            .text_color(rgb(t.colors.ink))
                                            .child(pr.repo.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .px(px(7.))
                                            .rounded(px(crate::settings::rr(6.)))
                                            .bg(rgba(t.colors.glass_subtle))
                                            .border_1()
                                            .border_color(rgba(t.colors.hairline))
                                            .text_size(crate::components::fs(13.))
                                            .text_color(rgb(t.colors.muted))
                                            .child(format!("#{}", pr.number)),
                                    ),
                            )
                            .child(chrome::no_drag(
                                components::button(
                                    t,
                                    "open-on-github",
                                    ButtonKind::Secondary,
                                    Some(Icon::Github),
                                    "Open on GitHub",
                                    Some(&self.kl(KeyAction::OpenOnGithub)),
                                )
                                .on_click({
                                    let url = pr_url(pr);
                                    move |_, _, cx| cx.open_url(&url)
                                }),
                            )),
                    )
                    .child(
                        div()
                            .relative()
                            .text_size(crate::components::fs(26.))
                            .line_height(crate::components::fs(33.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(title)
                            .child(crate::transitions::probe(&self.desc_title_spot)),
                    )
                    // State, author, when it was opened, branches, size.
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x(px(12.))
                            .gap_y(px(6.))
                            .text_size(crate::components::fs(15.))
                            .text_color(rgb(t.colors.muted))
                            .child(pill(t, state, state_color))
                            .child(self.user_avatar(&author, 20.))
                            .child(
                                div()
                                    .max_w(px(260.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_color(rgb(t.colors.ink))
                                    .child(author.clone()),
                            )
                            // No "·" separators: one always ended up hanging at
                            // a wrap; groups keep apart by the gap (T-122).
                            .when_some(detail, |row, d| {
                                row.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .min_w_0()
                                        .max_w_full()
                                        .child(branch_chip(t, &d.head_ref))
                                        .child(components::icon(
                                            Icon::ArrowRight,
                                            14.,
                                            t.colors.faint,
                                        ))
                                        .child(branch_chip(t, &d.base_ref)),
                                )
                            })
                            .when_some(detail.filter(|d| d.changed_files > 0), |row, d| {
                                row.child(
                                    // One piece, so a wrap never splits it.
                                    div()
                                        .flex()
                                        .gap(px(6.))
                                        .whitespace_nowrap()
                                        .child(div().text_color(rgb(t.colors.success)).child(
                                            format!("+{}", queue::count(d.additions.into())),
                                        ))
                                        .child(div().text_color(rgb(t.colors.deletion)).child(
                                            format!("−{}", queue::count(d.deletions.into())),
                                        ))
                                        .child(format!(
                                            "in {} file{}",
                                            queue::count(d.changed_files.into()),
                                            if d.changed_files == 1 { "" } else { "s" }
                                        )),
                                )
                            }),
                    )
                    .child(div().h(px(1.)).bg(rgba(t.colors.hairline_strong)))
                    .children(self.render_summary(pr))
                    .child(match self.render_draft(pr) {
                        Some(draft) => draft,
                        None => body,
                    }),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(16. - self.bar_in(Instant::now()).1))
                    .opacity(self.bar_in(Instant::now()).0)
                    .left_0()
                    .w_full()
                    .flex()
                    .justify_center()
                    // T-122: the main action floats on its own (no pill
                    // inside a pill); what is going on sits beside it as a
                    // quiet caption.
                    .child({
                        let caption = |color: u32| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .h(px(40.))
                                .px(px(16.))
                                .rounded(px(crate::settings::pill()))
                                .bg(rgba(t.colors.glass_strong))
                                .border_1()
                                .border_color(rgba(t.colors.glass_border))
                                .shadow_lg()
                                .text_size(crate::components::fs(15.))
                                .text_color(rgb(color))
                        };
                        let main = |id: &'static str, label: &str| {
                            components::button(
                                t,
                                id,
                                ButtonKind::Primary,
                                Some(Icon::ArrowRight),
                                label,
                                Some("↵"),
                            )
                            .h(px(40.))
                            .px(px(18.))
                            .rounded(px(crate::settings::pill()))
                            .text_size(crate::components::fs(16.))
                            .shadow_lg()
                        };
                        let bar = div().flex().items_center().gap(px(10.));
                        match &self.prepare {
                            // Only a plan on its way, or one that failed, is
                            // worth a word here (T-115, T-119).
                            Prepare::Ready(p, session) if p == pr => bar
                                .when(
                                    self.planning
                                        .as_ref()
                                        .is_some_and(|(k, _)| *k == session.key),
                                    |bar| {
                                        bar.child(
                                            caption(t.colors.muted)
                                                .child(self.plan_status(session)),
                                        )
                                    },
                                )
                                .when(
                                    self.plan_error.is_some() && !session.planned_by_agent,
                                    |bar| {
                                        bar.child(
                                            caption(t.colors.deletion)
                                                .child(components::icon(
                                                    Icon::X,
                                                    16.,
                                                    t.colors.deletion,
                                                ))
                                                .child(self.plan_status(session)),
                                        )
                                        .child(
                                            components::button(
                                                t,
                                                "retry-plan",
                                                ButtonKind::Secondary,
                                                None,
                                                "Retry",
                                                Some("R"),
                                            )
                                            .on_click(
                                                |_, w, cx| {
                                                    w.dispatch_action(Box::new(RetryAct), cx)
                                                },
                                            ),
                                        )
                                    },
                                )
                                .child(main("start-review", "Start the review")),
                            _ if self.can_resume() => bar
                                .child(caption(t.colors.muted).child(format!(
                                    "Reviewing, step {} of {}",
                                    self.nav.step + 1,
                                    self.nav.total_steps
                                )))
                                .child(main("resume-review", "Back to the review")),
                            Prepare::Failed(p, err) if p == pr => bar.child(
                                caption(t.colors.deletion).child(
                                    div()
                                        .max_w(px(640.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(format!(
                                            "Checkout failed: {}",
                                            err.lines().next().unwrap_or("")
                                        )),
                                ),
                            ),
                            _ => bar.child(
                                caption(t.colors.muted).child(
                                    div()
                                        .max_w(px(560.))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(format!("Checking out {}…", pr.key())),
                                ),
                            ),
                        }
                    }),
            )
    }

    /// Markdown blocks in the description's style.
    /// M3: the PR title on its way from the description into the sidebar.
    fn render_hero(&self, now: Instant) -> Option<gpui::Div> {
        use crate::transitions as tr;
        let h = self.fx.hero.as_ref()?;
        let to = self.side_title_spot.get().map(|b| gpui::Bounds {
            // The sidebar title's text sits inside 6 px of padding.
            origin: gpui::point(b.origin.x + px(6.), b.origin.y),
            size: gpui::size(b.size.width - px(12.), b.size.height),
        });
        let p = h
            .start
            .map_or(0., |s| eased_after(s, Duration::ZERO, tr::HERO, now));
        let b = to.map_or(h.from, |to| tr::lerp_bounds(h.from, to, p));
        let root = self
            .root_spot
            .get()
            .map_or(gpui::point(px(0.), px(0.)), |r| r.origin);
        Some(
            div()
                .absolute()
                .left(b.origin.x - root.x)
                .top(b.origin.y - root.y)
                .w(b.size.width)
                // A long title is clipped to the box it flies into (T-124).
                .h(b.size.height)
                .overflow_hidden()
                .text_size(px(tr::lerp(tr::FROM_TEXT.0, tr::TO_TEXT.0, p)))
                .line_height(px(tr::lerp(tr::FROM_TEXT.1, tr::TO_TEXT.1, p)))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(self.theme.colors.ink))
                .child(h.text.clone()),
        )
    }

    /// `login`'s GitHub picture, or the letter avatar until it is downloaded.
    fn user_avatar(&self, login: &str, size: f32) -> gpui::Div {
        match self.avatars.path(login) {
            Some(path) => div()
                .flex_none()
                .size(px(size))
                .child(gpui::img(path).size(px(size)).rounded_full()),
            None => components::avatar(&self.theme, login, size, queue::repo_color(login)),
        }
    }

    /// `login` as a rounded square: the GitHub picture, or two letters on a
    /// neutral tile until it is downloaded.
    fn user_tile(&self, login: &str, size: f32) -> gpui::Div {
        let t = &self.theme;
        let radius = crate::settings::rr(10.);
        match self.avatars.path(login) {
            Some(path) => div()
                .flex_none()
                .size(px(size))
                .child(gpui::img(path).size(px(size)).rounded(px(radius))),
            None => div()
                .flex_none()
                .size(px(size))
                .rounded(px(radius))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_hover))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px((size * 0.38).round()))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(t.colors.muted))
                .child(login.chars().take(2).collect::<String>().to_uppercase()),
        }
    }

    /// Download the pictures asked for while rendering, then redraw.
    fn fetch_avatars(&self, cx: &mut Context<Self>) {
        let wanted = self.avatars.take_wanted();
        if wanted.is_empty() {
            return;
        }
        let job = cx.background_executor().spawn(async move {
            wanted
                .into_iter()
                .map(|login| {
                    let path = crate::avatars::fetch(&login);
                    (login, path)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let got = job.await;
            let _ = this.update(cx, |view, cx| {
                for (login, path) in got {
                    view.avatars.loaded(&login, path);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `text` with its highlights, and every `path:line` into a file of the
    /// diff underlined and clickable (T-074); optionally drawn as runs so inline
    /// code can be monospaced (T-122): `look` is the block's base colour and
    /// weight plus the byte ranges set in the code font.
    fn linked_text(
        &self,
        text: String,
        hl: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)>,
        look: Option<TextLook>,
    ) -> gpui::AnyElement {
        let t = &self.theme;
        let links: Vec<crate::refs::Ref> = crate::refs::find(&text)
            .into_iter()
            .filter(|r| {
                self.s
                    .hunks
                    .iter()
                    .any(|h| crate::refs::same_file(&h.path, &r.path))
            })
            .collect();
        let on_ref = self.ref_handler.clone().filter(|_| !links.is_empty());
        if on_ref.is_none() && look.is_none() {
            return gpui::StyledText::new(text)
                .with_highlights(hl)
                .into_any_element();
        }
        let link_style = gpui::HighlightStyle {
            color: Some(rgb(t.colors.brand).into()),
            underline: Some(gpui::UnderlineStyle {
                thickness: px(1.),
                color: Some(rgba(components::with_alpha(t.colors.brand, 0x80)).into()),
                wavy: false,
            }),
            ..Default::default()
        };
        // Cut the text where a run or a link starts or ends, then style
        // each piece with its run and, inside a link, the link on top.
        let mut cuts: Vec<usize> = vec![0, text.len()];
        cuts.extend(hl.iter().flat_map(|(r, _)| [r.start, r.end]));
        cuts.extend(links.iter().flat_map(|l| [l.range.start, l.range.end]));
        cuts.sort_unstable();
        cuts.dedup();
        if let Some(look) = &look {
            cuts.extend(look.mono.iter().flat_map(|r| [r.start, r.end]));
            cuts.sort_unstable();
            cuts.dedup();
        }
        let pieces: Vec<_> = cuts
            .windows(2)
            .filter_map(|w| {
                let piece = w[0]..w[1];
                let run = hl
                    .iter()
                    .find(|(r, _)| r.start <= piece.start && piece.end <= r.end)
                    .map(|(_, st)| *st);
                let linked = links
                    .iter()
                    .any(|l| l.range.start <= piece.start && piece.end <= l.range.end);
                match (run, linked) {
                    // Runs must cover every byte; highlights only the styled.
                    (None, false) if look.is_some() => Some((piece, Default::default())),
                    (None, false) => None,
                    (Some(st), false) => Some((piece, st)),
                    (run, true) => Some((piece, run.unwrap_or_default().highlight(link_style))),
                }
            })
            .collect();
        let id = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            gpui::ElementId::Name(format!("md-links-{:x}", h.finish()).into())
        };
        let styled = match &look {
            Some(look) => {
                let runs = pieces
                    .iter()
                    .filter(|(r, _)| !r.is_empty())
                    .map(|(r, st)| {
                        let mono = look
                            .mono
                            .iter()
                            .any(|m| m.start <= r.start && r.end <= m.end);
                        gpui::TextRun {
                            len: r.len(),
                            font: gpui::Font {
                                weight: st.font_weight.unwrap_or(look.weight),
                                style: st.font_style.unwrap_or_default(),
                                ..gpui::font(if mono {
                                    diffview::mono()
                                } else {
                                    crate::settings::ui_font()
                                        .unwrap_or_else(|| ".SystemUIFont".to_string())
                                        .into()
                                })
                            },
                            color: st.color.unwrap_or_else(|| rgb(look.color).into()),
                            background_color: st.background_color,
                            underline: st.underline,
                            strikethrough: None,
                        }
                    })
                    .collect();
                gpui::StyledText::new(text).with_runs(runs)
            }
            None => gpui::StyledText::new(text).with_highlights(pieces),
        };
        let Some(on_ref) = on_ref else {
            return styled.into_any_element();
        };
        let ranges = links.iter().map(|l| l.range.clone()).collect();
        gpui::InteractiveText::new(id, styled)
            .on_click(ranges, move |i, _window, cx| {
                let l = &links[i];
                on_ref(l.path.clone(), l.line, cx);
            })
            .into_any_element()
    }

    /// Follow a `path:line` reference: its line in the diff, or the nearest
    /// change of that file (T-074).
    fn goto_ref(&mut self, path: &str, line: u32, cx: &mut Context<Self>) {
        let Some(target) = crate::refs::resolve(&self.s.hunks, path, line) else {
            return self.show_toast(format!("{path} is not part of this diff"), cx);
        };
        let Some(step) = self
            .s
            .steps
            .iter()
            .position(|s| s.hunks.contains(&target.hunk))
        else {
            return;
        };
        if !matches!(self.nav.screen, Screen::Workspace { .. }) {
            return;
        }
        self.nav.set_tab(Tab::Changes);
        if step != self.nav.step {
            self.go_step(step as isize - self.nav.step as isize);
        }
        let id = self.s.hunks[target.hunk].id.clone();
        if self.collapsed(target.hunk) {
            self.unfolded.insert(id);
        }
        self.visual = None;
        self.hunk_cur = self
            .step_hunks()
            .iter()
            .position(|&k| k == target.hunk)
            .unwrap_or(0);
        self.line_cur = target.line;
        self.follow = true;
        if !target.exact {
            self.show_toast(
                format!("Line {line} is outside the diff: the nearest change of {path}"),
                cx,
            );
        }
        cx.notify();
    }

    fn render_markdown(&self, blocks: &[markdown::Block]) -> gpui::Div {
        self.render_markdown_with(blocks, |_| 1.)
    }

    /// Markdown whose block `i` shows at `alpha(i)` (fading in from a
    /// little below).
    fn render_markdown_with(
        &self,
        blocks: &[markdown::Block],
        alpha: impl Fn(usize) -> f32,
    ) -> gpui::Div {
        use markdown::Block;
        let t = &self.theme;
        // Inline code is monospaced and brighter than the prose. No tint:
        // GPUI fills a run's whole line height, which read as blocks (T-122).
        let styled = |runs: &[markdown::Run], color: u32, weight: gpui::FontWeight| {
            let mut text = String::new();
            let mut hl = Vec::new();
            let mut mono = Vec::new();
            for r in runs {
                let start = text.len();
                text.push_str(&r.text);
                if r.style.code {
                    mono.push(start..text.len());
                }
                let st = &r.style;
                if st.bold || st.italic || st.code || st.link {
                    hl.push((
                        start..text.len(),
                        gpui::HighlightStyle {
                            font_weight: st.bold.then_some(gpui::FontWeight::BOLD),
                            font_style: st.italic.then_some(gpui::FontStyle::Italic),
                            color: if st.link {
                                Some(rgb(t.colors.brand).into())
                            } else if st.code {
                                Some(rgb(t.colors.ink).into())
                            } else {
                                None
                            },
                            ..Default::default()
                        },
                    ));
                }
            }
            self.linked_text(
                text,
                hl,
                Some(TextLook {
                    color,
                    weight,
                    mono,
                }),
            )
        };
        let body = (t.colors.muted, gpui::FontWeight::NORMAL);
        let block = |b: &Block| -> gpui::Div {
            match b {
                // H1/H2 get a hairline under them, as on GitHub.
                Block::Heading { level, runs } => div()
                    .pt(px(if *level <= 2 { 12. } else { 6. }))
                    .when(*level <= 2, |d| {
                        d.pb(px(6.))
                            .border_b_1()
                            .border_color(rgba(t.colors.hairline_strong))
                    })
                    .text_size(crate::components::fs(match level {
                        1 => 21.,
                        2 => 18.,
                        _ => 16.,
                    }))
                    .line_height(crate::components::fs(match level {
                        1 => 27.,
                        2 => 23.,
                        _ => 21.,
                    }))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(t.colors.ink))
                    .child(styled(runs, t.colors.ink, gpui::FontWeight::BOLD)),
                Block::Paragraph(runs) => div().child(styled(runs, body.0, body.1)),
                Block::Item {
                    depth,
                    ordinal,
                    runs,
                } => {
                    // `- [ ] task` / `- [x] done` (the parser leads with
                    // ☐/☑): the checkbox replaces the bullet.
                    let text = markdown::plain(runs);
                    let task = ["☐ ", "☑ "]
                        .iter()
                        .find(|p| text.starts_with(**p))
                        .map(|p| p.len());
                    let (marker, color, runs) = match task {
                        Some(n) => {
                            let done = text.starts_with('☑');
                            let mut rest = runs.clone();
                            if let Some(first) = rest.first_mut() {
                                first.text = first.text.get(n..).unwrap_or("").to_string();
                            }
                            (
                                if done { "☑" } else { "☐" }.to_string(),
                                if done {
                                    t.colors.success
                                } else {
                                    t.colors.faint
                                },
                                rest,
                            )
                        }
                        None => (
                            ordinal.map_or("•".to_string(), |n| format!("{n}.")),
                            t.colors.faint,
                            runs.clone(),
                        ),
                    };
                    div()
                        .flex()
                        .gap(px(10.))
                        .pl(px(6. + *depth as f32 * 22.))
                        .child(
                            div()
                                .flex_none()
                                .min_w(px(14.))
                                .text_color(rgb(color))
                                .child(marker),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(styled(&runs, body.0, body.1)),
                        )
                }
                Block::Code(code) => div()
                    .rounded(px(crate::settings::rr(10.)))
                    .bg(rgba(t.colors.glass_subtle))
                    .border_1()
                    .border_color(rgba(t.colors.hairline))
                    .px(px(14.))
                    .py(px(10.))
                    .font_family(diffview::mono())
                    .text_size(crate::components::fs(14.))
                    .line_height(crate::components::fs(20.))
                    .text_color(rgb(t.diff.text))
                    .children(code.lines().map(|l| div().child(l.to_string()))),
                Block::Quote(runs) => div()
                    .pl(px(14.))
                    .border_l_2()
                    .border_color(rgba(t.colors.hairline_strong))
                    .text_color(rgb(t.colors.muted))
                    .child(styled(runs, body.0, body.1)),
                Block::Rule => div()
                    .my(px(4.))
                    .h(px(1.))
                    .bg(rgba(t.colors.hairline_strong)),
                // T-124: columns share the width equally; cells wrap.
                Block::Table { header, rows } => {
                    let cell = |runs: &[markdown::Run], head: bool| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(12.))
                            .py(px(7.))
                            .text_size(crate::components::fs(15.))
                            .line_height(crate::components::fs(21.))
                            .child(if head {
                                styled(runs, t.colors.ink, gpui::FontWeight::BOLD)
                            } else {
                                styled(runs, body.0, body.1)
                            })
                    };
                    let line = |cells: &[Vec<markdown::Run>], head: bool| {
                        div()
                            .flex()
                            .when(head, |d| d.bg(rgba(t.colors.glass_subtle)))
                            .children(cells.iter().map(|c| cell(c, head)))
                    };
                    div()
                        .rounded(px(crate::settings::rr(10.)))
                        .border_1()
                        .border_color(rgba(t.colors.hairline_strong))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(line(header, true))
                        .children(rows.iter().map(|r| {
                            line(r, false)
                                .border_t_1()
                                .border_color(rgba(t.colors.hairline))
                        }))
                }
            }
        };
        // Consecutive list items form one tight list.
        let mut groups: Vec<gpui::Div> = Vec::new();
        let mut list: Option<gpui::Div> = None;
        for (i, b) in blocks.iter().enumerate() {
            let a = alpha(i);
            let el = if a < 1. {
                block(b).relative().top(px(6. * (1. - a))).opacity(a)
            } else {
                block(b)
            };
            if matches!(b, Block::Item { .. }) {
                let l = list
                    .take()
                    .unwrap_or_else(|| div().flex().flex_col().gap(px(4.)));
                list = Some(l.child(el));
            } else {
                groups.extend(list.take());
                groups.push(el);
            }
        }
        groups.extend(list);
        // A readable measure (~80 characters) however wide the sheet (T-122).
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .max_w(px(720.))
            .text_color(rgb(t.colors.muted))
            .children(groups)
    }

    /// Workspace sidebar (v1-03): back row, PR meta, title, description card,
    /// tabs, step count, the step list and the "From" footer.
    fn render_sidebar(&self, tab: Tab, step: usize, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let now = Instant::now();
        let prog = self.progress();
        let sliding = self.fx.tab_change.is_some();
        let well = shell::theme::mix(
            t.colors.panel >> 8,
            0x000000,
            if t.appearance == shell::theme::Appearance::Dark {
                0.3
            } else {
                0.06
            },
        );
        let tabs = [Tab::Changes, Tab::Conversation, Tab::Verdict].map(|x| {
            let active = x == tab;
            let spot = &self.tab_spots[tab_index(x)];
            // Sized by content (a long "Conversation 12" squeezed its
            // neighbours when all three were a third wide).
            div()
                .flex_auto()
                .flex()
                .gap(px(6.))
                .justify_center()
                .items_center()
                .px(px(10.))
                .py(px(8.))
                .rounded(px(crate::settings::rr(8.)))
                .border_1()
                .border_color(rgba(0))
                .whitespace_nowrap()
                .text_size(crate::components::fs(14.))
                .text_color(rgb(if active { t.colors.ink } else { t.colors.muted }))
                .when(active && !sliding, |d| {
                    d.bg(rgb(t.colors.surface))
                        .border_color(rgba(t.colors.hairline_strong))
                })
                .relative()
                .child(crate::transitions::probe(spot))
                .child(x.label())
                // Clickable like the key (tab, c, v) that does the same.
                .id(("tab", tab_index(x)))
                .cursor_pointer()
                .when(!active, |d| d.hover(|d| d.text_color(rgb(t.colors.ink))))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_tab(x);
                    cx.notify();
                }))
        });
        let tabs: Vec<_> = tabs.into_iter().collect();
        let steps = self
            .s
            .steps
            .iter()
            .enumerate()
            .map(|(i, st)| {
                let cur = i == step;
                let (done, total) = self.step_done(i);
                let complete = done == total && total > 0;
                let file = step_files(&self.s, i);
                let notes = self.step_notes(i);
                // M7: the highlight cross-fades from the old step to the new one.
                let hl = match self.fx.step_change {
                    Some((prev, start)) => {
                        let p = eased(start, motion::dur::CONTENT, now);
                        if cur {
                            p
                        } else if i == prev {
                            1. - p
                        } else {
                            0.
                        }
                    }
                    None => f32::from(u8::from(cur)),
                };
                let fade =
                    |c: u32, a: f32| (c & 0xffff_ff00) | ((c & 0xff) as f32 * a).round() as u32;
                // M6: the bar fills from where it was.
                let frac = match self.fx.bar_from.get(&i) {
                    Some(&(from, start)) => {
                        motion::lerp(from, self.step_fraction(i), eased(start, BAR_FILL, now))
                    }
                    None => self.step_fraction(i),
                };
                div()
                    .id(("step", i))
                    .cursor_pointer()
                    .when(can_be_cut(&st.title), |d| {
                        d.tooltip(components::tooltip(t, &st.title, None))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.go_step(i as isize - this.nav.step as isize);
                        cx.notify();
                    }))
                    .flex()
                    .gap(px(12.))
                    .px(px(10.))
                    .pt(px(10.))
                    .pb(px(8.))
                    .rounded(px(crate::settings::rr(10.)))
                    .border_1()
                    .bg(rgba(fade(t.colors.glass_subtle, hl)))
                    .border_color(rgba(fade(t.colors.hairline_strong, hl)))
                    .child(
                        div()
                            .mt(px(6.))
                            .size(px(22.))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(crate::components::fs(13.))
                            .bg(rgba(components::with_alpha(
                                t.colors.accent,
                                (255. * hl).round() as u8,
                            )))
                            .text_color(rgba(diffview::mix_rgba(
                                components::with_alpha(
                                    if complete {
                                        t.colors.success
                                    } else {
                                        t.colors.muted
                                    },
                                    0xff,
                                ),
                                0xffffffff,
                                hl,
                            )))
                            .child(if complete {
                                "✓".to_string()
                            } else {
                                (i + 1).to_string()
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(crate::components::fs(16.))
                                            .child(step_title(&st.title)),
                                    )
                                    // ◇ N: the agent's notes in this step (C.1 item 7).
                                    .when(notes > 0, |d| {
                                        d.child(
                                            div()
                                                .flex_none()
                                                .text_size(crate::components::fs(14.))
                                                .text_color(rgb(t.colors.note_fg))
                                                .child(format!(
                                                    "{notes} note{}",
                                                    if notes == 1 { "" } else { "s" }
                                                )),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(crate::components::fs(13.))
                                    .text_color(rgb(t.colors.muted))
                                    .child(format!("{file}, {done}/{total}")),
                            )
                            .child(div().mt(px(6.)).child(components::progress_bar(t, frac))),
                    )
            })
            .collect::<Vec<_>>();
        div()
            .w(px(self.sidebar_w()))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgba(t.colors.panel))
            .border_r_1()
            .border_color(rgba(t.colors.hairline))
            // The row beside the traffic lights: sidebar toggle (⌘B), then
            // back and forward through the screens visited.
            .child({
                let can_back = self.history.target(-1, &self.open).is_some();
                let can_fwd = self.history.target(1, &self.open).is_some();
                div()
                    .h(px(chrome::TITLEBAR_HEIGHT + 6.))
                    .pl(px(86.))
                    .pr(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(chrome::no_drag(
                        div()
                            .id("collapse-sidebar")
                            .cursor_pointer()
                            .p(px(5.))
                            .rounded(px(crate::settings::rr(6.)))
                            .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.side_overlay {
                                    this.side_overlay = false;
                                } else {
                                    this.sidebar = false;
                                }
                                cx.notify();
                            }))
                            .child(components::icon(Icon::PanelLeft, 18., t.colors.muted)),
                    ))
                    .child(div().w(px(8.)))
                    .child(self.history_button("nav-back", Icon::ArrowLeft, can_back, -1, cx))
                    .child(self.history_button("nav-forward", Icon::ArrowRight, can_fwd, 1, cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .px(px(6.))
                    .pt(px(4.))
                    .pb(px(8.))
                    .children(self.sidebar_intro().into_iter().enumerate().map(|(i, d)| {
                        let (o, dy) = self.ws_block(i, now);
                        let d = d.relative().top(px(dy)).opacity(o);
                        // The title: the hero lands here (M3) and stands
                        // in for it until then.
                        if i == 1 {
                            d.when(self.fx.hero.is_some(), |d| d.opacity(0.))
                                .child(crate::transitions::probe(&self.side_title_spot))
                        } else {
                            d
                        }
                    }))
                    .child(
                        div()
                            .relative()
                            .top(px(self.ws_block(3, now).1))
                            .opacity(self.ws_block(3, now).0)
                            .flex()
                            .gap(px(4.))
                            .p(px(4.))
                            .rounded(px(crate::settings::rr(10.)))
                            .border_1()
                            .border_color(rgba(t.colors.hairline))
                            // A well darker than the sidebar, with the active
                            // tab raised in it.
                            .bg(rgb(well))
                            .child(crate::transitions::probe(&self.tabs_spot))
                            .children(self.tab_slider(tab, now))
                            .children(tabs),
                    )
                    .child(
                        div()
                            .relative()
                            .top(px(self.ws_block(4, now).1))
                            .opacity(self.ws_block(4, now).0)
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(crate::components::fs(14.))
                                    .text_color(rgb(t.colors.muted))
                                    .child(prog.counter()),
                            )
                            // The way to every key (T-115: a bare "?" read as
                            // a riddle).
                            .child(
                                div()
                                    .id("keys-help")
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .cursor_pointer()
                                    .text_size(crate::components::fs(13.))
                                    .text_color(rgb(t.colors.faint))
                                    .hover(|d| d.text_color(rgb(t.colors.muted)))
                                    .child("Keys")
                                    .child(self.keycap("?"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.help = true;
                                        cx.notify();
                                    })),
                            ),
                    )
                    // Overall progress under the steps header (C.1 item 6).
                    .child(
                        div()
                            .px(px(6.))
                            .mt(px(-6.))
                            .child(components::progress_bar(t, prog.fraction() as f32)),
                    )
                    .child(
                        div()
                            .id("steps")
                            .relative()
                            .top(px(self.ws_block(5, now).1))
                            .opacity(self.ws_block(5, now).0)
                            .track_scroll(&self.steps_scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(steps),
                    ),
            )
            // Who you are, under a line: a small picture and the name. The name
            // will become a button (account, sign out) later.
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(rgba(t.colors.hairline))
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when_some(self.viewer.clone(), |d, me| {
                        d.child(self.user_tile(&me, 26.)).child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.ink))
                                .child(me),
                        )
                    })
                    .when(self.viewer.is_none() && self.s.pr.is_none(), |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(crate::components::fs(13.))
                                .text_color(rgb(t.colors.faint))
                                .child(format!("From {}", home_relative(&self.s.repo))),
                        )
                    }),
            )
    }

    /// The collapsed sidebar (T-112): back to the queue, one dot per step
    /// (number, ✓ when done, mint when current; click to go there) and the
    /// button that opens the sidebar again.
    fn render_rail(&self, step: usize, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let steps = self.s.steps.iter().enumerate().map(|(i, _)| {
            let (done, total) = self.step_done(i);
            let complete = done == total && total > 0;
            let cur = i == step;
            div()
                .id(("rail-step", i))
                .cursor_pointer()
                .size(px(28.))
                .flex_none()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(crate::components::fs(13.))
                .when(cur, |d| {
                    d.bg(rgb(t.colors.accent))
                        .text_color(rgb(t.colors.brand_fg))
                })
                .when(!cur, |d| {
                    d.text_color(rgb(if complete {
                        t.colors.success
                    } else {
                        t.colors.muted
                    }))
                    .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.go_step(i as isize - this.nav.step as isize);
                    cx.notify();
                }))
                .child(if complete && !cur {
                    "✓".to_string()
                } else {
                    (i + 1).to_string()
                })
        });
        let steps: Vec<_> = steps.collect();
        let icon_button = |id: &'static str, icon: Icon, tip: &'static str, key: Option<String>| {
            div()
                .id(id)
                .tooltip(components::tooltip(t, tip, key.as_deref()))
                .cursor_pointer()
                .p(px(6.))
                .rounded(px(crate::settings::rr(8.)))
                .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                .child(components::icon(icon, 16., t.colors.muted))
        };
        div()
            .w(px(RAIL_W))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .pt(px(chrome::TITLEBAR_HEIGHT + 10.))
            .pb(px(12.))
            .bg(rgba(t.colors.panel))
            .border_r_1()
            .border_color(rgba(t.colors.hairline))
            .child(chrome::no_drag(
                icon_button(
                    "rail-open",
                    Icon::PanelLeft,
                    "Show the sidebar",
                    Some(self.keymap.label(KeyAction::ToggleSidebar)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.sidebar_room() {
                        this.sidebar = true;
                    } else {
                        this.side_overlay = true;
                    }
                    cx.notify();
                })),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(self.history_button(
                        "rail-back",
                        Icon::ArrowLeft,
                        self.history.target(-1, &self.open).is_some(),
                        -1,
                        cx,
                    ))
                    .child(self.history_button(
                        "rail-forward",
                        Icon::ArrowRight,
                        self.history.target(1, &self.open).is_some(),
                        1,
                        cx,
                    )),
            )
            .child(
                div()
                    .w(px(24.))
                    .h(px(1.))
                    .bg(rgba(t.colors.hairline_strong)),
            )
            .child(
                div()
                    .id("rail-steps")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .children(steps),
            )
    }

    /// The agent's intro in the sidebar card, when it wrote one (T-114).
    fn sidebar_summary(&self) -> Option<gpui::Div> {
        let t = &self.theme;
        if self.s.summary.is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(crate::components::fs(12.))
                        .text_color(rgb(t.colors.faint))
                        .child(components::agent_icon(t, &agent_name(), 12.))
                        .child("AI summary"),
                )
                .child(
                    div()
                        .line_height(crate::components::fs(21.))
                        .when(!self.summary_open, |d| d.line_clamp(4).text_ellipsis())
                        .child(self.s.summary.clone()),
                )
                // About four sidebar lines (the narrowest sidebar fits ~100 characters): past that, the rest is behind
                // a click or `gs` (T-124).
                .when(self.s.summary.chars().count() > 100, |d| {
                    d.child(
                        div()
                            .id("summary-toggle")
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .cursor_pointer()
                            .text_size(crate::components::fs(13.))
                            .text_color(rgb(t.colors.muted))
                            .hover(|d| d.text_color(rgb(t.colors.ink)))
                            .child(if self.summary_open {
                                "Show less"
                            } else {
                                "Show the whole summary"
                            })
                            .child(self.keycap(&self.kl(KeyAction::ToggleSummary)))
                            .on_click(|_, w, cx| w.dispatch_action(Box::new(ToggleSummaryAct), cx)),
                    )
                }),
        )
    }

    /// Top of the sidebar (v1-03): PR meta, title and description excerpt;
    /// for a local review the repo, branch and diff target.
    fn sidebar_intro(&self) -> [gpui::Div; 3] {
        let t = &self.theme;
        let title = |text: String| {
            div()
                .px(px(6.))
                .text_size(crate::components::fs(20.))
                .line_height(crate::components::fs(25.))
                .font_weight(gpui::FontWeight::BOLD)
                // A 256-character title would push the step list off the
                // sidebar (T-123); the description page shows it whole.
                .line_clamp(4)
                .text_ellipsis()
                .child(text)
        };
        let card = |summary: gpui::Div| {
            // A plain Div around the clickable card: the intro is a list of Divs.
            div().child(
                div()
                    // The whole card is the button behind `d` (T-156).
                    .id("read-description")
                    .cursor_pointer()
                    .hover(|d| d.bg(rgba(t.colors.glass_hover)))
                    .on_click(|_, w, cx| w.dispatch_action(Box::new(ReadDescriptionAct), cx))
                    .rounded(px(crate::settings::rr(10.)))
                    .bg(rgba(t.colors.glass_subtle))
                    .border_1()
                    .border_color(rgba(t.colors.hairline))
                    .px(px(12.))
                    .py(px(9.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(crate::components::fs(15.))
                    .child(summary.text_color(rgb(t.colors.muted)))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_color(rgb(t.colors.brand))
                                    .child("Read the description"),
                            )
                            // A key that reads as a button: brand outline and tint,
                            // visible on every theme's card colour.
                            .child(
                                components::keycap(
                                    &self.theme,
                                    self.kl(KeyAction::ReadDescription),
                                )
                                .border_color(rgba(components::with_alpha(t.colors.brand, 0xb0)))
                                .bg(rgba(components::with_alpha(t.colors.brand, 0x26)))
                                .text_color(rgb(t.colors.brand)),
                            ),
                    ),
            )
        };
        let meta = div()
            .px(px(6.))
            .flex()
            .gap_2()
            .items_center()
            .text_size(crate::components::fs(15.));
        match &self.s.pr {
            Some(d) => {
                let excerpt = markdown::excerpt(&d.body);
                [
                    // The number, state and author are on the description
                    // page; only the importance mark stays (T-144).
                    meta.map(|d| match self.s.importance() {
                        agent::style::Importance::Normal => d.hidden(),
                        agent::style::Importance::Important => {
                            d.child(pill(t, "Important", t.colors.note_fg))
                        }
                        agent::style::Importance::Critical => {
                            d.child(pill(t, "Critical", t.colors.deletion))
                        }
                    }),
                    title(queue::plain_title(&d.title)),
                    card(if let Some(summary) = self.sidebar_summary() {
                        summary
                    } else if excerpt.is_empty() {
                        div()
                            .text_color(rgb(t.colors.faint))
                            .child("No description provided.")
                    } else {
                        div()
                            .line_height(crate::components::fs(21.))
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(excerpt)
                    }),
                ]
            }
            None => [
                meta.child(
                    div()
                        .text_color(rgb(t.colors.faint))
                        .child(self.s.repo_name.clone()),
                )
                .child(pill(t, "Local", t.colors.success)),
                title(self.s.branch.clone()),
                card(self.sidebar_summary().unwrap_or_else(|| {
                    div().child(format!(
                        "{}, {}",
                        home_relative(&self.s.repo),
                        self.s.target
                    ))
                })),
            ],
        }
    }

    /// The file cards of `step` (T-031): one card per run of hunks of one
    /// file; approved, folded and collapsing hunks stand alone.
    fn card_models(&self, step: usize) -> Rc<Vec<rows::CardModel>> {
        self.frame_cards
            .borrow_mut()
            .entry(step)
            .or_insert_with(|| Rc::new(self.build_cards(step)))
            .clone()
    }

    fn build_cards(&self, step: usize) -> Vec<rows::CardModel> {
        let ks = self
            .s
            .steps
            .get(step)
            .map_or(&[][..], |st| st.hunks.as_slice());
        let files: Vec<_> = ks
            .iter()
            .map(|&k| self.s.file(&self.s.hunks[k].path))
            .collect();
        let sections: Vec<rows::Section> = ks
            .iter()
            .enumerate()
            .map(|(i, &k)| {
                let h = &self.s.hunks[k];
                let near = self.s.neighbors(k);
                rows::Section {
                    step_i: i,
                    hunk: h,
                    file: &files[i],
                    above: self.revealed(k),
                    below: self.revealed_below(k),
                    max_above: self.max_above(k),
                    max_below: self.max_below(k),
                    prev_in_file: near.above.is_some(),
                    next_in_file: near.below.is_some(),
                    scope_row: match self.s.context(k) {
                        Some(diff::HunkContext::Scope(row)) => Some(row),
                        _ => None,
                    },
                    solo: self.approved.contains(&h.id)
                        || self.fx.collapse.contains_key(&h.id)
                        || self.collapsed(k),
                }
            })
            .collect();
        let mut cards = rows::build(&sections);
        // The diff frame's fixed header shows the first card's (T-120).
        if let Some(first) = cards.first_mut() {
            first.header = false;
        }
        // Held comments and the open composer hang under their lines (T-080).
        let local: HashMap<usize, usize> = ks.iter().enumerate().map(|(i, &k)| (k, i)).collect();
        for d in self.s.drafts() {
            if let (Some((k, line)), Some(id)) = (self.s.draft_pos(&d), d.id)
                && let Some(&i) = local.get(&k)
            {
                rows::insert_under(
                    &mut cards,
                    i,
                    line,
                    rows::Row::Draft {
                        hunk: i,
                        body: line,
                        id,
                        text: d.text.clone(),
                    },
                );
            }
        }
        for (idx, n) in self
            .s
            .notes
            .iter()
            .enumerate()
            .filter(|_| crate::settings::ai_notes())
        {
            if let Some((k, line)) = self.s.note_pos(n)
                && let Some(&i) = local.get(&k)
            {
                rows::insert_under(
                    &mut cards,
                    i,
                    line,
                    rows::Row::Note {
                        hunk: i,
                        body: line,
                        idx,
                        tag: n.tag.clone(),
                        text: n.text.clone(),
                    },
                );
            }
        }
        if let Some((s, i, line)) = self.composer_at
            && s == step
        {
            rows::insert_under(
                &mut cards,
                i,
                line,
                rows::Row::Composer {
                    hunk: i,
                    body: line,
                },
            );
        }
        // T-106: old and new side by side.
        if crate::settings::split_view() {
            let cols = diffview::split_cols(f32::from(self.scroll.bounds().size.width));
            rows::split(&mut cards, cols);
        } else if crate::settings::wrap_lines() {
            let cols = diffview::unified_cols(f32::from(self.scroll.bounds().size.width));
            rows::wrap_lines(&mut cards, cols);
        }
        cards
    }

    /// How far the code can scroll sideways: the longest line less the room
    /// for text (T-124). Nothing when lines wrap, or in split view.
    fn max_hscroll(&self, step: usize) -> f32 {
        if crate::settings::wrap_lines() || crate::settings::split_view() {
            return 0.;
        }
        let longest = self
            .card_models(step)
            .iter()
            .flat_map(|c| &c.rows)
            .filter_map(|r| match r {
                rows::Row::Line { line, .. } => Some(
                    line.text
                        .chars()
                        .map(|c| if c == '\t' { 4 } else { 1 })
                        .sum::<usize>(),
                ),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let char_w = f32::from(diffview::code_px()) * 0.6;
        let room = diffview::unified_cols(f32::from(self.scroll.bounds().size.width)) as f32;
        ((longest as f32 - room + 2.) * char_w).max(0.)
    }

    /// Scroll the code sideways by `dx` px, within the lines' width.
    fn scroll_code_x(&self, dx: f32) {
        let max = self.max_hscroll(self.nav.step);
        self.hscroll.set((self.hscroll.get() + dx).clamp(0., max));
    }

    /// A hunk shown as its one-line header: approved, or filed under a
    /// category by the agent, and not unfolded with `space` (T-033).
    fn collapsed(&self, k: usize) -> bool {
        let id = &self.s.hunks[k].id;
        (self.approved.contains(id) || self.s.category(k).is_some()) && !self.unfolded.contains(id)
    }

    /// The file cards of `step`; `cur` is the focused hunk (None while the
    /// step is leaving), `enter` the M7 entry progress.
    fn step_cards(&self, step: usize, cur: Option<usize>, enter: f32, now: Instant) -> StepCards {
        let t = &self.theme;
        let ks = self
            .s
            .steps
            .get(step)
            .map_or(&[][..], |st| st.hunks.as_slice());
        let cur_i = cur.unwrap_or(usize::MAX);
        let agent = agent_name();
        let states: Vec<diffview::HunkState> = ks
            .iter()
            .enumerate()
            .map(|(i, &k)| {
                let h = &self.s.hunks[k];
                let (above_new, below_new, reveal_p) = match self.fx.reveal.get(&h.id) {
                    Some(&(a, b, start)) => (a, b, eased(start, motion::dur::CONTENT, now)),
                    None => (0, 0, 1.),
                };
                diffview::HunkState {
                    k,
                    new_since: self.is_new_since(&h.id),
                    approved: self.approved.contains(&h.id),
                    category: self.s.category(k),
                    collapsed: self.collapsed(k),
                    focus_mix: match self.fx.focus {
                        Some((prev, start)) => {
                            let p = eased(start, motion::dur::MICRO, now);
                            if i == cur_i {
                                p
                            } else if i == prev {
                                1. - p
                            } else {
                                0.
                            }
                        }
                        None => f32::from(u8::from(i == cur_i)),
                    },
                    above_new,
                    below_new,
                    reveal_p,
                    body: self.fx.collapse.get(&h.id).map(|&(approving, start)| {
                        let p = eased(start, COLLAPSE, now);
                        if approving { 1. - p } else { p }
                    }),
                }
            })
            .collect();
        let cx = diffview::Ctx {
            s: &self.s,
            hunks: &states,
            cursor: cur.map(|h| (h, self.line_cur)),
            selection: self
                .visual
                .filter(|_| cur.is_some())
                .map(|a| (a, (self.hunk_cur, self.line_cur))),
            composer: self.comment_field.as_ref(),
            hscroll: self.hscroll.get().min(self.max_hscroll(step)),
            agent: &agent,
            on_note: self.note_handler.clone(),
            on_row: self.row_handler.clone(),
            typing: self.composing.is_some(),
            // Closing plays the opening backwards (T-116: `1 - eased`
            // dropped fast first and felt abrupt).
            composer_open: match (self.fx.composer_in, self.fx.composer_out) {
                (_, Some(s)) => {
                    let t = (now.saturating_duration_since(s).as_secs_f32()
                        / motion::dur::CONTENT.as_secs_f32())
                    .clamp(0., 1.);
                    motion::ease_out_quint(1. - t)
                }
                (Some(s), _) => eased(s, motion::dur::CONTENT, now),
                _ => 1.,
            },
        };
        let cards = self.card_models(step);
        // Only the rows near the viewport are built (T-092): the current
        // step scrolls, a leaving one is pinned at the top.
        let scrolling = cur.is_some();
        let (view_top, view_h) = if scrolling {
            (
                -f32::from(self.scroll.offset().y),
                f32::from(self.scroll.bounds().size.height),
            )
        } else {
            (0., 0.)
        };
        // Not laid out yet: assume a tall window.
        // A frame that fitted its short content reports a small viewport: rows
        // must still be drawn for the frame that grows back (T-125).
        let view_h = view_h.max(1600.);
        let margin = view_h;
        let mut model_top = 0.;
        let windows: Vec<std::ops::Range<f32>> = cards
            .iter()
            .enumerate()
            .map(|(c, card)| {
                let top = scrolling
                    .then(|| self.card_top(c))
                    .flatten()
                    .unwrap_or(model_top);
                model_top = top + card.header_h() + card.body_height();
                let body_top = top + card.header_h();
                (view_top - margin - body_top)..(view_top + view_h + margin - body_top)
            })
            .collect();
        // How bright a card is depends on its status and on whether it is
        // selected, never on where the cursor is (T-130): an approved, folded
        // row is grey until selected; everything else is bright.
        let status_dim = |card: &rows::CardModel| -> f32 {
            let Some(h) = (card.hunks.len() == 1)
                .then(|| states.get(card.hunks[0]))
                .flatten()
            else {
                return 1.;
            };
            if h.approved && h.collapsed {
                motion::lerp(APPROVED_DIM, 1., h.focus_mix)
            } else {
                1.
            }
        };
        // The frame's fixed header names the file at the top of the view:
        // the last one whose own header has scrolled out of sight (T-120).
        let top_card = if scrolling {
            (1..cards.len())
                .rev()
                .find(|&c| {
                    self.card_top(c)
                        .is_some_and(|y| y + cards[c].header_h() <= view_top + 0.5)
                })
                .unwrap_or(0)
        } else {
            0
        };
        let head = cards
            .get(top_card)
            .map(|card| diffview::header(t, card, &cx).opacity(enter * status_dim(card)));
        // A folded row outlines itself (T-124); the frame around the table
        // must not outline too, or the two borders overlap (T-129).
        let focus = cards.get(top_card).map_or(0., |card| {
            if card.hunks.len() == 1
                && states
                    .get(card.hunks[0])
                    .is_some_and(|h| h.collapsed && h.body.is_none())
            {
                return 0.;
            }
            card.hunks
                .iter()
                .filter_map(|&i| cx.hunks.get(i))
                .map(|h| h.focus_mix)
                .fold(0., f32::max)
        });
        let height = cards
            .iter()
            .map(|card| diffview::card_height(card, &states))
            .sum();
        let cards = cards
            .iter()
            .enumerate()
            .map(|(c, card)| {
                let dim = status_dim(card);
                div()
                    .relative()
                    .top(px((1. - enter) * 48.))
                    .opacity(enter * dim)
                    .child(diffview::file_card(t, card, &cx, windows[c].clone()))
            })
            .collect();
        StepCards {
            cards,
            head,
            focus,
            height,
        }
    }

    fn render_changes(&self, step: usize, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let now = Instant::now();
        // M7: the step's content rises and fades in after a short beat.
        let enter = self.fx.step_enter.map_or(1., |start| {
            let since = now.saturating_duration_since(start);
            if since < STEP_ENTER_DELAY {
                0.
            } else {
                eased(start + STEP_ENTER_DELAY, STEP_ENTER, now)
            }
        });
        let header_in = self
            .fx
            .step_enter
            .map_or(1., |start| eased(start, motion::dur::MICRO, now));
        let focus_p = self
            .fx
            .focus
            .map(|(prev, start)| (prev, eased(start, motion::dur::MICRO, now)));
        let Some(st) = self.s.steps.get(step) else {
            return self
                .card()
                .p_4()
                .child("Nothing to review — the diff is empty.");
        };
        let (done, total) = self.step_done(step);
        let cards = self.step_cards(step, Some(self.hunk_cur), enter, now);
        // M7: the previous step's cards fade out over the new ones.
        let leaving = self.fx.step_exit.and_then(|(prev, start)| {
            let p = eased(start, STEP_ENTER_DELAY, now);
            (p < 1.).then_some((prev, 1. - p))
        });
        let dots = self.step_hunks().iter().enumerate().map(|(i, &k)| {
            let approved = self.approved.contains(&self.s.hunks[k].id);
            let cur = i == self.hunk_cur;
            // M4: the focused dot grows, the previous one shrinks back.
            let wide = match focus_p {
                Some((_, p)) if cur => motion::lerp(6., 9., p),
                Some((prev, p)) if i == prev => motion::lerp(9., 6., p),
                _ if cur => 9.,
                _ => 6.,
            };
            // M6: a newly approved dot turns green (cross-fade).
            let id = &self.s.hunks[k].id;
            let green = match self.fx.approved_at.get(id) {
                Some(&start) if approved => eased(start, motion::dur::MICRO, now),
                _ => f32::from(u8::from(approved)),
            };
            let base = if cur {
                (t.colors.ink << 8) | 0xff
            } else {
                (t.colors.faint << 8) | 0x80
            };
            div()
                .h(px(wide))
                .w(px(wide))
                .rounded_full()
                .bg(rgba(diffview::mix_rgba(
                    base,
                    (t.colors.success << 8) | 0xff,
                    green,
                )))
        });
        let all_good = done == total && total > 0;
        // M6: "all good" slides in from the right, then "Next step".
        let (_, next_in) = match self.fx.all_good {
            Some((s, start)) if s == step => (
                eased(start, motion::dur::CONTENT, now),
                eased_after(start, NEXT_STEP_DELAY, motion::dur::CONTENT, now),
            ),
            _ => (1., 1.),
        };
        let StepCards {
            cards,
            head,
            focus,
            height: content_h,
        } = cards;
        // T-128: the frame is as tall as its code, up to the window (flex
        // basis auto, may shrink): the layout alone decides, nothing is
        // measured. T-124 measured last frame's viewport to decide, and that
        // feedback loop flickered. Only the bottom edge's *style* depends on
        // the size, and only roughly: short code gets a closed, rounded frame.
        let fit = leaving.is_none() && content_h < 520.;
        // T-120: one fixed frame under the step header. Its top row names
        // the file at the top of the view; only the code below it scrolls,
        // so nothing shows through the frame's rounded corners.
        let frame_border = diffview::mix_rgba(
            t.colors.hairline_strong,
            components::with_alpha(t.colors.accent_border, 0xff),
            focus,
        );
        let root = div().relative().flex().flex_col().size_full().min_w_0();
        root
            // T-120: the step header sits above the diff frame; nothing
            // scrolls under it any more.
            .child(
                self.card()
                    .flex_none()
                    .w_full()
                    .overflow_hidden()
                    .bg(rgba(t.colors.glass_strong | 0xff))
                    .px(px(16.))
                    .py(px(8.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_4()
                                    .h(px(32.))
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_size(crate::components::fs(12.))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(t.colors.brand))
                                            .child(format!(
                                                "Step {} of {}",
                                                step + 1,
                                                self.nav.total_steps
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(12.))
                                            // T-156: with the Ask panel open the header is
                                            // narrow: the count gives way (it is cut with an
                                            // ellipsis), the Next step button never leaves its card.
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.))
                                                    .min_w_0()
                                                    .children(dots)
                                                    .child(
                                                        div()
                                                            .ml(px(6.))
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_size(crate::components::fs(14.))
                                                            .text_color(rgb(t.colors.muted))
                                                            // T-119: say what is counted. No "all good"
                                                            // label: the green dots and the Next step
                                                            // button already say it.
                                                            .child(format!(
                                                                "{done} of {total} changes reviewed"
                                                            )),
                                                    ),
                                            )
                                            .when(
                                                all_good && step + 1 < self.nav.total_steps,
                                                |d| {
                                                    d.child(
                                                        div()
                                                            .flex_none()
                                                            .relative()
                                                            .left(px(12. * (1. - next_in)))
                                                            .opacity(next_in)
                                                            .child(
                                                                components::button(
                                                                    t,
                                                                    "next-step",
                                                                    ButtonKind::Primary,
                                                                    Some(Icon::ArrowRight),
                                                                    "Next step",
                                                                    Some(
                                                                        &self.kl(
                                                                            KeyAction::NextStep,
                                                                        ),
                                                                    ),
                                                                )
                                                                .on_click(cx.listener(
                                                                    |this, _, _, cx| {
                                                                        this.go_step(1);
                                                                        cx.notify();
                                                                    },
                                                                )),
                                                            ),
                                                    )
                                                },
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(crate::components::fs(19.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .opacity(header_in)
                                    .child(step_title(&st.title)),
                            )
                            .child(
                                // Four lines; the whole text on hover (T-126). The
                                // fallback plan's sentence says nothing new: hidden.
                                div()
                                    .id("step-instruction")
                                    .when(is_fallback_instruction(&st.instruction), |d| {
                                        d.h_0().overflow_hidden()
                                    })
                                    .when(st.instruction.chars().count() > 200, |d| {
                                        d.tooltip(components::tooltip(
                                            t,
                                            &queue::plain_title(&st.instruction),
                                            None,
                                        ))
                                    })
                                    .pt(px(3.))
                                    .text_size(crate::components::fs(16.))
                                    .line_height(crate::components::fs(23.))
                                    // About four lines (tall enough for a
                                    // paragraph), the rest on hover.
                                    .max_h(px(23. * 4. + 2.))
                                    .overflow_hidden()
                                    .text_color(rgb(t.colors.muted))
                                    .opacity(header_in)
                                    // The agent writes Markdown: code spans,
                                    // bold, lists (T-132).
                                    .child(self.render_markdown(&markdown::parse(&st.instruction))),
                            ),
                    ),
            )
            .child(div().h(px(CARD_GAP)).flex_none())
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_initial()
                            .when(fit, |d| {
                                d.rounded_b(px(crate::settings::rr(scale::RADIUS_2XL)))
                            })
                            .min_h_0()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .rounded_t(px(crate::settings::rr(scale::RADIUS_2XL)))
                            .border_1()
                            .when(!fit, |d| d.border_b_0())
                            .border_color(rgba(frame_border))
                            .bg(rgba(t.colors.card))
                            .children(head)
                            .child(
                                div()
                                    .relative()
                                    .flex_initial()
                                    .min_h_0()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .id("diff")
                                            .track_scroll(&self.scroll)
                                            // A sideways swipe scrolls the code (T-124).
                                            .on_scroll(cx.listener(
                                                |this, ev: &gpui::ScrollEvent, _, cx| {
                                                    let d = ev.delta.pixel_delta(px(20.));
                                                    if f32::from(d.x).abs() > f32::from(d.y).abs() {
                                                        this.scroll_code_x(-f32::from(d.x));
                                                        cx.notify();
                                                    }
                                                },
                                            ))
                                            .flex_initial()
                                            // Without this a flex child grows to its content and never scrolls.
                                            .min_h_0()
                                            .min_w_0()
                                            .overflow_y_scroll()
                                            .flex()
                                            .flex_col()
                                            .children(cards),
                                    )
                                    .when_some(leaving, |d, (prev, alpha)| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .left_0()
                                                .size_full()
                                                .overflow_hidden()
                                                .flex()
                                                .flex_col()
                                                .opacity(alpha)
                                                .children(
                                                    self.step_cards(prev, None, 1., now).cards,
                                                ),
                                        )
                                    }),
                            ),
                    )
                    // The keys the diff answers to, as they are bound now (T-136).
                    .when(self.win_w >= 1100. && self.visual.is_none(), |d| {
                        let k = |a: KeyAction| self.keymap.label(a);
                        d.child(
                            div().absolute().bottom(px(16.)).left(px(16.)).child(
                                components::glass_bar(t)
                                    .gap(px(14.))
                                    .py(px(6.))
                                    .text_size(crate::components::fs(14.))
                                    .child(self.hint(
                                        &format!(
                                            "{} {}",
                                            k(KeyAction::MoveDown),
                                            k(KeyAction::MoveUp)
                                        ),
                                        "move",
                                    ))
                                    .child(self.key_btn(
                                        "bar-approve",
                                        &k(KeyAction::Approve),
                                        "reviewed",
                                        KeyAction::Approve,
                                        cx,
                                    ))
                                    .child(self.key_btn(
                                        "bar-comment",
                                        &k(KeyAction::Comment),
                                        "comment",
                                        KeyAction::Comment,
                                        cx,
                                    ))
                                    .child(self.key_btn(
                                        "bar-ask",
                                        &k(KeyAction::AskAgent),
                                        "ask",
                                        KeyAction::AskAgent,
                                        cx,
                                    ))
                                    .child(self.key_btn(
                                        "bar-next-step",
                                        &k(KeyAction::NextStep),
                                        "next step",
                                        KeyAction::NextStep,
                                        cx,
                                    ))
                                    .child(self.key_btn(
                                        "bar-keys",
                                        &k(KeyAction::Help),
                                        "all keys",
                                        KeyAction::Help,
                                        cx,
                                    )),
                            ),
                        )
                    })
                    .when(!self.ask_open && self.fx.ask_dock.is_none(), |d| {
                        d.child(
                            div().absolute().bottom(px(16.)).right(px(16.)).child(
                                components::glass_bar(t)
                                    .relative()
                                    .child(crate::transitions::probe(&self.pill_spot))
                                    .id("ask-pill")
                                    .cursor_pointer()
                                    .py(px(6.))
                                    .text_size(crate::components::fs(15.))
                                    .child(components::agent_icon(t, &agent_name(), 18.))
                                    .child(format!("Ask {}", agent_name()))
                                    .child(components::keycap(
                                        t,
                                        self.keymap.label(KeyAction::AskAgent),
                                    ))
                                    .on_click(|_, w, cx| w.dispatch_action(Box::new(OpenAsk), cx)),
                            ),
                        )
                    })
                    .when_some(self.bottom_pill(now), |d, pill| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(16.))
                                .left_0()
                                .w_full()
                                .flex()
                                .justify_center()
                                .child(pill),
                        )
                    }),
            )
    }

    /// "VISUAL LINE · y copies · esc" (v1-12) or a fresh toast.
    fn bottom_pill(&self, now: Instant) -> Option<gpui::Div> {
        let t = &self.theme;
        let bar = || {
            components::glass_bar(t)
                .py(px(6.))
                .text_size(crate::components::fs(15.))
        };
        if self.visual.is_some() {
            // M11: the pill fades and rises in.
            let p = self
                .fx
                .visual_in
                .map_or(1., |s| eased(s, motion::dur::MICRO, now));
            return Some(
                bar()
                    .relative()
                    .top(px(6. * (1. - p)))
                    .opacity(p)
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(t.colors.brand))
                            .child("VISUAL LINE"),
                    )
                    .child(
                        self.act_btn("visual-copy", &self.kl(KeyAction::Yank), "copies", || {
                            Box::new(VisualYankAct)
                        }),
                    )
                    .child(self.act_btn("visual-esc", "esc", "", || Box::new(VisualEscAct))),
            );
        }
        let (text, at) = self.toast.as_ref()?;
        let (icon, color, up) = if self.toast_error {
            (Icon::X, t.colors.deletion, TOAST_ERROR)
        } else {
            (Icon::Check, t.colors.success, TOAST)
        };
        let since = now.saturating_duration_since(*at);
        // In: 140 ms rise and fade. Out: the last 150 ms fade (T-127).
        let enter = eased(*at, motion::dur::MICRO, now);
        let left = up.saturating_sub(since);
        let exit = if motion::reduced_motion() {
            1.
        } else {
            (left.as_secs_f32() / 0.15).min(1.)
        };
        (since < up).then(|| {
            bar()
                .relative()
                .top(px(6. * (1. - enter)))
                .opacity(enter * exit)
                .max_w(px(720.))
                .child(components::icon(icon, 15., color))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(text.clone()),
                )
        })
    }

    /// The Conversation tab (T-062): the PR's comments and reviews, oldest
    /// first, and a reply composer at the bottom.
    /// One timeline item of the Comments tab (T-115): a comment bubble, a
    /// review event, or a thread of inline comments on one line.
    fn timeline_item(&self, item: &crate::timeline::Item, now: i64, selected: bool) -> gpui::Div {
        use crate::timeline::Item;
        let t = &self.theme;
        let when = |e: &git::Entry| {
            div()
                .text_size(crate::components::fs(13.))
                .text_color(rgb(t.colors.faint))
                .child(queue::relative_time(&e.created_at, now))
        };
        let body = |e: &git::Entry| {
            div()
                .min_w_0()
                .child(self.render_markdown(&markdown::parse(&e.body)))
        };
        // The left column: a 32 px marker over the timeline's thread.
        let marker = |inner: gpui::Div| {
            div()
                .flex_none()
                .w(px(32.))
                .flex()
                .justify_center()
                .child(inner)
        };
        let dot = |icon: Icon, color: u32| {
            div()
                .size(px(28.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(t.colors.surface))
                .border_1()
                .border_color(rgba(components::with_alpha(color, 0x66)))
                .child(components::icon(icon, 14., color))
        };
        let bubble = || {
            div()
                .flex_1()
                .min_w_0()
                .rounded(px(crate::settings::rr(10.)))
                .border_1()
                .border_color(rgba(t.colors.hairline_strong))
                .bg(rgba(t.colors.glass_subtle))
                .overflow_hidden()
        };
        let bubble_head = || {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(7.))
                .bg(rgba(t.colors.glass_hover))
                .border_b_1()
                .border_color(rgba(t.colors.hairline))
                .text_size(crate::components::fs(14.))
        };
        let name = |who: &str| {
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(t.colors.ink))
                .child(who.to_string())
        };
        // Each item draws its piece of the timeline's thread behind the
        // markers, so the items stay direct children of the scroll view
        // (T-117: `]t` scrolls to a thread by index).
        let row = || {
            div().relative().flex().items_start().gap(px(12.)).child(
                div()
                    .absolute()
                    .top(px(14.))
                    .bottom(px(-18.))
                    .left(px(15.))
                    .w(px(2.))
                    .bg(rgba(t.colors.hairline)),
            )
        };
        match item {
            Item::Comment(e) => row().child(marker(self.user_avatar(&e.author, 28.))).child(
                bubble()
                    .child(
                        bubble_head()
                            .child(name(&e.author))
                            .child(div().text_color(rgb(t.colors.faint)).child("commented"))
                            .child(div().flex_1())
                            .child(when(e)),
                    )
                    .child(div().px(px(14.)).py(px(10.)).child(body(e))),
            ),
            Item::Review(e) => {
                let state = match &e.kind {
                    git::EntryKind::Review { state } => state.as_str(),
                    _ => "",
                };
                let (icon, color, what) = match state {
                    "APPROVED" => (Icon::Check, t.colors.success, "approved these changes"),
                    "CHANGES_REQUESTED" => (Icon::X, t.colors.deletion, "requested changes"),
                    "DISMISSED" => (Icon::Undo2, t.colors.faint, "had a review dismissed"),
                    _ => (Icon::MessageSquare, t.colors.muted, "reviewed"),
                };
                row().child(marker(dot(icon, color))).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .h(px(28.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(crate::components::fs(14.))
                                .child(self.user_avatar(&e.author, 18.))
                                .child(name(&e.author))
                                .child(div().text_color(rgb(color)).child(what))
                                .child(when(e)),
                        )
                        .when(!e.body.trim().is_empty(), |d| {
                            d.child(bubble().child(div().px(px(14.)).py(px(10.)).child(body(e))))
                        }),
                )
            }
            Item::Thread {
                path,
                line,
                entries,
            } => {
                // Paths differ at both ends: cut in the middle (T-123).
                let place = match line {
                    Some(l) => format!("{}:{l}", queue::middle(path, 64)),
                    None => queue::middle(path, 64),
                };
                row()
                    .child(marker(dot(Icon::MessageSquare, t.colors.brand)))
                    .child(
                        bubble()
                            .when(selected, |d| {
                                d.border_color(rgba(components::with_alpha(t.colors.brand, 0xcc)))
                            })
                            .child(
                                bubble_head()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .font_family(diffview::mono())
                                            .text_size(crate::components::fs(13.))
                                            .text_color(rgb(t.colors.ink))
                                            .child(place),
                                    )
                                    .when(line.is_none(), |d| {
                                        d.child(components::badge(t, "Outdated"))
                                    })
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .text_size(crate::components::fs(13.))
                                            .text_color(rgb(t.colors.faint))
                                            .child(match entries.len() {
                                                1 => "1 comment".to_string(),
                                                n => format!("{n} comments"),
                                            }),
                                    ),
                            )
                            // T-116: the lines the thread is about, from the
                            // PR's head, the commented one marked.
                            .children(line.and_then(|l| self.thread_snippet(path, l)))
                            .children(entries.iter().enumerate().map(|(i, e)| {
                                div()
                                    .px(px(14.))
                                    .py(px(10.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .when(i > 0, |d| {
                                        d.border_t_1().border_color(rgba(t.colors.hairline))
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .text_size(crate::components::fs(14.))
                                            .child(self.user_avatar(&e.author, 20.))
                                            .child(name(&e.author))
                                            .child(when(e)),
                                    )
                                    .child(body(e))
                            })),
                    )
            }
        }
    }

    /// Up to three lines of `path` ending at `line`, for a comment thread.
    fn thread_snippet(&self, path: &str, line: u32) -> Option<gpui::Div> {
        let t = &self.theme;
        let file = self.s.file(path);
        let l = line as usize;
        if l == 0 || l > file.len() {
            return None;
        }
        let from = l.saturating_sub(2).max(1);
        Some(
            div()
                .py(px(6.))
                .bg(rgba(t.colors.sunken))
                .border_b_1()
                .border_color(rgba(t.colors.hairline))
                .font_family(diffview::mono())
                .text_size(diffview::code_px())
                .line_height(crate::components::fs(20.))
                .children((from..=l).map(|n| {
                    let here = n == l;
                    div()
                        .flex()
                        .px(px(14.))
                        .when(here, |d| {
                            d.bg(rgba(components::with_alpha(t.colors.brand, 0x1c)))
                        })
                        .child(
                            div()
                                .w(px(40.))
                                .flex_none()
                                .text_color(rgb(if here { t.colors.brand } else { t.colors.faint }))
                                .child(n.to_string()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_color(rgb(if here { t.colors.ink } else { t.colors.muted }))
                                .child(file[n - 1].replace('\t', "    ")),
                        )
                })),
        )
    }

    fn render_conversation(&self) -> gpui::Div {
        let t = &self.theme;
        let Some(detail) = &self.s.pr else {
            return self
                .card()
                .p_4()
                .text_color(rgb(t.colors.muted))
                .child("A local review has no conversation. Open a GitHub PR to see one.");
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let entries = self
            .conversation
            .as_ref()
            .filter(|(p, _)| *p == detail.pr)
            .map(|(_, e)| e.as_slice());
        let list: Vec<gpui::Div> = match entries {
            None if self.conversation_error.is_none() => vec![
                div()
                    .text_color(rgb(t.colors.faint))
                    .child("Loading the conversation…"),
            ],
            None => Vec::new(),
            Some([]) => vec![
                div()
                    .text_color(rgb(t.colors.faint))
                    .child("No comments yet."),
            ],
            Some(entries) => {
                let mut thread = 0;
                crate::timeline::timeline(entries)
                    .into_iter()
                    .map(|item| {
                        let selected = matches!(item, crate::timeline::Item::Thread { .. })
                            && self.thread_sel == Some(thread);
                        if matches!(item, crate::timeline::Item::Thread { .. }) {
                            thread += 1;
                        }
                        self.timeline_item(&item, now, selected)
                    })
                    .collect()
            }
        };
        self.card()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(20.))
                    .py(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(rgba(t.colors.hairline))
                    .child(
                        div()
                            .text_size(crate::components::fs(19.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Conversation"),
                    ),
            )
            .child(
                div()
                    .id("conversation")
                    .track_scroll(&self.conv_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .py(px(18.))
                    .text_size(crate::components::fs(15.))
                    .line_height(crate::components::fs(22.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .when_some(self.conversation_error.clone(), |d, err| {
                        d.child(div().text_color(rgb(t.colors.deletion)).child(err))
                    })
                    .children(list),
            )
            .child(
                div()
                    .px(px(16.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(rgba(t.colors.hairline))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .when_some(self.reply.as_ref(), |d, reply| {
                        d.child(Textarea::new(reply))
                    })
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(14.))
                            .text_size(crate::components::fs(14.))
                            .text_color(rgb(t.colors.muted))
                            .map(|d| {
                                if self.posting {
                                    d.child("Posting…")
                                } else {
                                    // T-117: replies go into a picked thread.
                                    let place = self.thread_sel.and_then(|i| {
                                        self.thread_places().get(i).map(|(_, _, p)| p.clone())
                                    });
                                    let target = match &place {
                                        Some(p) => format!("reply on {p}"),
                                        None => "comment on GitHub".to_string(),
                                    };
                                    if self.composing == Some(Field::Reply) {
                                        d.child(self.hint("esc", "stop writing")).child(
                                            components::button(
                                                t,
                                                "reply-send",
                                                ButtonKind::Primary,
                                                None,
                                                &format!("Send {target}"),
                                                Some("⌘↵"),
                                            )
                                            .on_click(
                                                |_, w, cx| {
                                                    w.dispatch_action(Box::new(SendReply), cx)
                                                },
                                            ),
                                        )
                                    } else {
                                        d.child(self.hint(
                                            "↵",
                                            if place.is_some() {
                                                "reply in thread"
                                            } else {
                                                "reply"
                                            },
                                        ))
                                        .child(self.hint(
                                            &self.kl2(KeyAction::NextThread, KeyAction::PrevThread),
                                            "threads",
                                        ))
                                        .when(place.is_some(), |d| {
                                            d.child(self.hint("esc", "whole conversation"))
                                        })
                                        .child(self.hint(
                                            &self.kl2(KeyAction::MoveDown, KeyAction::MoveUp),
                                            "scroll",
                                        ))
                                    }
                                }
                            }),
                    ),
            )
    }

    /// The Verdict tab (T-081, v1-15/v1-16): hunks to go, what you went
    /// through (donut + Looks good / Read / Not seen), CI checks, and the
    /// verdict text with "Copy as AI prompt".
    /// The Submit tab after the review went out (T-116): what was sent,
    /// and where to go next.
    fn render_sent(&self, x: &Submitted) -> gpui::Div {
        let t = &self.theme;
        let author = self
            .s
            .pr
            .as_ref()
            .map_or(String::new(), |d| d.author.clone());
        let (icon, color, title) = match x.event.as_str() {
            "APPROVE" => (
                Icon::Check,
                t.colors.success,
                "You approved this pull request",
            ),
            "REQUEST_CHANGES" => (Icon::X, t.colors.deletion, "You requested changes"),
            _ => (Icon::MessageSquare, t.colors.brand, "You commented"),
        };
        let with = match x.comments {
            None | Some(0) => String::new(),
            Some(1) => " with 1 line comment".to_string(),
            Some(n) => format!(" with {n} line comments"),
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let sent_line = match &x.at {
            Some(at) => format!("Sent {}{with}.", queue::relative_time(at, now)),
            None => format!("Sent{with}. GitHub lets {author} know."),
        };
        // T-117: the author pushed after your review.
        let news = (x.commits > 0).then(|| {
            let commits = match x.commits {
                1 => "1 commit".to_string(),
                n => format!("{n} commits"),
            };
            let changes = match x.new {
                0 => "none of the changes you saw".to_string(),
                1 => "1 change".to_string(),
                n => format!("{n} changes"),
            };
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(crate::settings::rr(10.)))
                .bg(rgba(components::with_alpha(t.colors.brand, 0x1a)))
                .border_1()
                .border_color(rgba(components::with_alpha(t.colors.brand, 0x55)))
                .text_size(crate::components::fs(15.))
                .child(components::icon(Icon::RefreshCw, 16., t.colors.brand))
                .child(format!(
                    "{author} pushed {commits} since your review, touching {changes}."
                ))
        });
        self.card()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .size(px(44.))
                            .flex_none()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgba(components::with_alpha(color, 0x26)))
                            .child(components::icon(icon, 22., color)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(crate::components::fs(22.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(crate::components::fs(15.))
                                    .text_color(rgb(t.colors.muted))
                                    .child(sent_line),
                            )
                            .children(x.notice.as_ref().map(|n| {
                                div()
                                    .text_size(crate::components::fs(14.))
                                    .text_color(rgb(t.colors.faint))
                                    .child(n.clone())
                            })),
                    ),
            )
            .children(news)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    // With new changes, reviewing them is the next thing.
                    .when(x.new > 0, |d| {
                        d.child(
                            components::button(
                                t,
                                "sent-new",
                                ButtonKind::Primary,
                                Some(Icon::ArrowRight),
                                "Review the new changes",
                                Some("↵"),
                            )
                            .on_click(|_, w, cx| w.dispatch_action(Box::new(ReviewAgainBtn), cx)),
                        )
                    })
                    .child(
                        components::button(
                            t,
                            "sent-queue",
                            if x.new > 0 {
                                ButtonKind::Secondary
                            } else {
                                ButtonKind::Primary
                            },
                            Some(Icon::Inbox),
                            "Back to the queue",
                            Some(&self.kl(KeyAction::BackToQueue)),
                        )
                        .on_click(chrome::back_to_queue),
                    )
                    .child(
                        components::button(
                            t,
                            "sent-github",
                            ButtonKind::Secondary,
                            Some(Icon::Github),
                            "Open on GitHub",
                            Some(&self.kl(KeyAction::OpenOnGithub)),
                        )
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(OpenGithubBtn), cx)),
                    )
                    .when(x.new == 0, |d| {
                        d.child(
                            components::button(
                                t,
                                "sent-again",
                                ButtonKind::Ghost,
                                None,
                                "Write another review",
                                Some("↵"),
                            )
                            .on_click(|_, w, cx| w.dispatch_action(Box::new(ReviewAgainBtn), cx)),
                        )
                    }),
            )
    }

    fn render_verdict(&self) -> gpui::Div {
        let t = &self.theme;
        let p = self.progress();
        let held = self.s.drafts().len();
        let label = |text: &str| {
            div()
                .text_size(crate::components::fs(13.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(t.colors.faint))
                .child(text.to_uppercase())
        };
        let section = || self.card().p(px(20.)).flex().flex_col().gap(px(14.));
        let (number, heading) = match &self.s.pr {
            Some(d) => (
                Some(format!("#{}", d.pr.number)),
                queue::plain_title(&d.title),
            ),
            None => (None, self.s.branch.clone()),
        };
        // No card while loading or when the repo has no CI at all (T-144).
        let checks = self.s.pr.as_ref().and_then(|d| {
            let body = match self.checks.as_ref().filter(|(p, _)| *p == d.pr) {
                None => return None,
                Some((_, Err(err))) => div()
                    .text_color(rgb(t.colors.deletion))
                    .child(format!("Could not load the checks: {err}")),
                Some((_, Ok(runs))) if runs.is_empty() => return None,
                Some((_, Ok(runs))) => self.render_checks(runs),
            };
            Some(section().child(body))
        });
        let own = self.s.pr.as_ref().is_some_and(|d| d.viewer_is_author);
        let notes = match held {
            0 => "no line comments".to_string(),
            1 => "your 1 line comment".to_string(),
            n => format!("your {n} line comments"),
        };
        let (verdict_title, verdict_about) = if own {
            (
                "Your own pull request",
                format!(
                    "GitHub does not let you approve your own pull request. Post {notes} as a \
                     comment, or copy them as a prompt and let your coding agent fix them."
                ),
            )
        } else if self.s.pr.is_none() {
            (
                "Local review",
                "There is no pull request here, so nothing is sent to GitHub.".to_string(),
            )
        } else {
            (
                "Finish your review",
                format!("Pick a verdict. It goes to GitHub together with {notes}."),
            )
        };
        let submit = |id: &'static str, kind, text: &str, key: Option<&str>| {
            components::button(t, id, kind, None, text, key)
        };
        let actions = self.s.pr.as_ref().map(|_| {
            div()
                .flex()
                .justify_end()
                .gap(px(10.))
                .when(self.submitting, |d| {
                    d.child(div().text_color(rgb(t.colors.muted)).child("Submitting…"))
                })
                .child(
                    submit(
                        "submit-comment",
                        ButtonKind::Secondary,
                        "Comment",
                        Some(if own { "⌘↵" } else { "⌥⌘↵" }),
                    )
                    .on_click(|_, w, cx| w.dispatch_action(Box::new(SubmitComment), cx)),
                )
                .when(!own, |d| {
                    d.child(
                        submit(
                            "submit-changes",
                            ButtonKind::Danger,
                            "Request changes",
                            Some("⇧⌘↵"),
                        )
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(SubmitRequestChanges), cx)),
                    )
                    .child(
                        submit("submit-approve", ButtonKind::Primary, "Approve", Some("⌘↵"))
                            .on_click(|_, w, cx| w.dispatch_action(Box::new(SubmitApprove), cx)),
                    )
                })
        });
        let verdict_form = section()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(crate::components::fs(17.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(verdict_title),
                    )
                    .child(
                        div()
                            .text_size(crate::components::fs(14.))
                            .text_color(rgb(t.colors.muted))
                            .child(verdict_about),
                    ),
            )
            .child(label("Message (optional)"))
            .when_some(self.verdict_text.as_ref(), |d, v| d.child(Textarea::new(v)))
            // T-115: one row — the way out to an agent and the writing hint
            // on the left, the verdicts on the right.
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    // Your own PR: hand what reviewers asked for to a coding
                    // agent. On someone else's PR it has no use (T-116).
                    .when(own, |d| {
                        d.child(
                            components::button(
                                t,
                                "copy-for-agent",
                                ButtonKind::Ghost,
                                Some(Icon::Bot),
                                "Copy as AI prompt",
                                Some("Y"),
                            )
                            .on_click(|_, w, cx| w.dispatch_action(Box::new(CopyForAgentBtn), cx)),
                        )
                    })
                    .child(
                        div()
                            .text_size(crate::components::fs(14.))
                            .text_color(rgb(t.colors.muted))
                            .child(if self.composing == Some(Field::Verdict) {
                                self.hint("esc", "stop writing").into_any_element()
                            } else {
                                self.hint("↵", "write").into_any_element()
                            }),
                    )
                    .child(div().flex_1())
                    .children(actions),
            );
        let sent = self.sent_view();
        let verdict = match &sent {
            Some(x) => self.render_sent(x),
            None => verdict_form,
        };
        // A scroll container in a flex column needs `min_h_0`, and its cards
        // must not shrink, or nothing overflows and nothing scrolls.
        div().size_full().flex().flex_col().child(
            div()
                .id("verdict")
                .track_scroll(&self.verdict_scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(16.))
                .pb(px(24.))
                .child(
                    div()
                        .pt(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(12.))
                                .children(number.map(|n| {
                                    div()
                                        .flex_none()
                                        .mt(px(5.))
                                        .px(px(8.))
                                        .rounded(px(crate::settings::rr(6.)))
                                        .border_1()
                                        .border_color(rgba(t.colors.hairline))
                                        .bg(rgba(t.colors.glass_subtle))
                                        .font_family(diffview::mono())
                                        .text_size(crate::components::fs(15.))
                                        .text_color(rgb(t.colors.muted))
                                        .child(n)
                                }))
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_size(crate::components::fs(26.))
                                        .line_height(crate::components::fs(33.))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(heading),
                                ),
                        )
                        // Only what is still open, and only when the sidebar
                        // (which carries the same counter) is not on screen;
                        // a sent or finished review needs no sentence (T-145).
                        .when(
                            sent.is_none() && !p.is_complete() && !self.sidebar_shown(),
                            |d| {
                                d.child(
                                    div()
                                        .text_size(crate::components::fs(16.))
                                        .text_color(rgb(t.colors.muted))
                                        .child(p.headline_remaining()),
                                )
                            },
                        ),
                )
                .children(checks.map(|c| c.flex_none()))
                .child(verdict.flex_none()),
        )
    }

    /// The CI card's content (v1-16): summary, bar, then each run with
    /// failures first.
    fn render_checks(&self, runs: &[git::CheckRun]) -> gpui::Div {
        let t = &self.theme;
        let sum = git::ChecksSummary::of(runs);
        let (icon, color, headline) = if sum.failed > 0 {
            (
                Icon::X,
                t.colors.deletion,
                format!("{} failing", sum.failed),
            )
        } else if sum.pending > 0 {
            (
                Icon::RefreshCw,
                t.colors.note_fg,
                format!("{} running", sum.pending),
            )
        } else {
            (
                Icon::Check,
                t.colors.success,
                "All checks passed".to_string(),
            )
        };
        let count = |n: u64, what: &str, c: u32| {
            (n > 0).then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(div().size(px(7.)).rounded_full().bg(rgb(c)))
                    .child(format!("{n} {what}"))
            })
        };
        let n = runs.len().max(1) as f32;
        let segment =
            |k: u64, c: u32| (k > 0).then(|| div().h_full().w(relative(k as f32 / n)).bg(rgb(c)));
        let mut ordered: Vec<&git::CheckRun> = runs.iter().collect();
        ordered.sort_by_key(|r| match r.status {
            git::CheckStatus::Failed => 0,
            git::CheckStatus::Pending => 1,
            git::CheckStatus::Passed => 2,
            git::CheckStatus::Skipped => 3,
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(34.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgba(components::with_alpha(color, 0x2e)))
                            .child(components::icon(icon, 18., color)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_size(crate::components::fs(17.)).child(headline))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(12.))
                                    .text_size(crate::components::fs(14.))
                                    .text_color(rgb(t.colors.muted))
                                    .children(count(sum.failed, "failed", t.colors.deletion))
                                    .children(count(sum.pending, "running", t.colors.note_fg))
                                    .children(count(sum.passed, "passed", t.colors.success))
                                    .children(count(sum.skipped, "skipped", t.colors.faint)),
                            ),
                    ),
            )
            .child(
                div()
                    .h(px(6.))
                    .rounded(px(crate::settings::pill()))
                    .overflow_hidden()
                    .flex()
                    .gap(px(3.))
                    .children(segment(sum.failed, t.colors.deletion))
                    .children(segment(sum.pending, t.colors.note_fg))
                    .children(segment(sum.passed, t.colors.success))
                    .children(segment(sum.skipped, t.colors.faint)),
            )
            .children(ordered.into_iter().map(|r| {
                let (icon, c) = match r.status {
                    git::CheckStatus::Failed => (Icon::X, t.colors.deletion),
                    git::CheckStatus::Pending => (Icon::RefreshCw, t.colors.note_fg),
                    git::CheckStatus::Passed => (Icon::Check, t.colors.success),
                    git::CheckStatus::Skipped => (Icon::ChevronRight, t.colors.faint),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(crate::components::fs(15.))
                    .child(components::icon(icon, 15., c))
                    .child(div().child(r.name.clone()))
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(t.colors.faint))
                            .child(r.source.clone()),
                    )
            }))
    }

    fn render_workspace(&self, tab: Tab, cx: &mut Context<Self>) -> gpui::Div {
        let step = self.nav.step;
        let main = match tab {
            Tab::Changes => self.render_changes(step, cx),
            Tab::Conversation => self.render_conversation(),
            Tab::Verdict => self.render_verdict(),
        };
        // M12: the new tab's column fades in.
        // It starts at 40 % and 8 px low, not from nothing: Tab is pressed
        // often, and a blank column between two tabs read as a blink (T-127).
        let main = match self.fx.tab_change {
            Some((_, start)) => {
                let p = eased(start, motion::dur::CONTENT, Instant::now());
                div()
                    .relative()
                    .top(px(8. * (1. - p)))
                    .opacity(0.4 + 0.6 * p)
                    .size_full()
                    .child(main)
            }
            None => main,
        };
        div()
            .relative()
            .flex()
            .size_full()
            .map(|d| {
                let shown = self.sidebar_shown();
                match self.fx.side_slide {
                    // Width and the two faces change together: the sidebar
                    // fades out as the rail fades in, or the other way round.
                    Some(start) => {
                        let p = eased(start, side_slide_dur(shown), Instant::now());
                        let (from, to) = if shown {
                            (RAIL_W, self.sidebar_w())
                        } else {
                            (self.sidebar_w(), RAIL_W)
                        };
                        let side_alpha = if shown { p } else { 1. - p };
                        d.child(
                            div()
                                .relative()
                                .flex_none()
                                .h_full()
                                .w(px(from + (to - from) * p))
                                .overflow_hidden()
                                .child(
                                    self.render_sidebar(tab, step, cx)
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .opacity(side_alpha),
                                )
                                .child(
                                    self.render_rail(step, cx)
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .opacity(1. - side_alpha),
                                ),
                        )
                    }
                    None if shown => d.child(self.render_sidebar(tab, step, cx)),
                    None => d.child(self.render_rail(step, cx)),
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px(px(12.))
                    .pt(px(12.))
                    .child(main),
            )
            // No room beside the diff: the sidebar opens over it, from the
            // rail; a click outside, esc or picking a step closes it (T-134).
            .when(self.side_overlay && !self.sidebar_shown(), |d| {
                d.child(
                    div()
                        .id("side-backdrop")
                        .absolute()
                        .top_0()
                        .left(px(RAIL_W))
                        .right_0()
                        .h_full()
                        .bg(rgba(components::with_alpha(self.theme.colors.sunken, 0x66)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.side_overlay = false;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(RAIL_W))
                        .h_full()
                        .bg(rgb(self.theme.colors.surface))
                        .border_r_1()
                        .border_color(rgba(self.theme.colors.hairline_strong))
                        .shadow_lg()
                        .child(self.render_sidebar(tab, step, cx)),
                )
            })
            // The Ask panel docks on the right; the diff narrows (D). With
            // no room for both, it lies over the diff instead (T-116).
            .map(|d| {
                let over = self.ask_overlays();
                match self.ask_morph(Instant::now()) {
                    // M8: the column makes room while the pill grows into
                    // the panel above it.
                    Some(p) if !over => d.child(div().flex_none().w(px(ASK_W * p))),
                    Some(_) => d,
                    None if over => d.when(self.ask_open, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .h_full()
                                .w(px(ASK_W))
                                // The panel is glass; over the diff it needs a
                                // solid layer or the text underneath shows
                                // through (T-126).
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(12.))
                                        .bottom(px(12.))
                                        .left_0()
                                        .right(px(12.))
                                        .rounded(px(card_radius()))
                                        .bg(rgb(self.theme.colors.surface)),
                                )
                                .child(self.render_ask()),
                        )
                    }),
                    None => d.when(self.ask_open, |d| d.child(self.render_ask())),
                }
            })
            .relative()
            .child(crate::transitions::probe(&self.ws_spot))
            .children(self.render_ask_morph(Instant::now()))
    }

    /// M12: the tab highlight sliding from the old tab to the new one.
    fn tab_slider(&self, tab: Tab, now: Instant) -> Option<gpui::Div> {
        let (prev, start) = self.fx.tab_change?;
        let from = self.tab_spots[tab_index(prev)].get()?;
        let to = self.tab_spots[tab_index(tab)].get()?;
        let strip = self.tabs_spot.get()?;
        let b = crate::transitions::lerp_bounds(from, to, eased(start, motion::dur::CONTENT, now));
        Some(
            div()
                .absolute()
                .left(b.origin.x - strip.origin.x)
                .top(b.origin.y - strip.origin.y)
                .w(b.size.width)
                .h(b.size.height)
                .rounded(px(crate::settings::rr(8.)))
                .border_1()
                .border_color(rgba(self.theme.colors.hairline_strong))
                .bg(rgb(self.theme.colors.surface)),
        )
    }

    /// M8 progress, 0 = the pill, 1 = the docked panel; `None` when still.
    fn ask_morph(&self, now: Instant) -> Option<f32> {
        let (opening, start) = self.fx.ask_dock?;
        let p = eased(start, motion::dur::LAYOUT, now);
        if p >= 1. {
            return None;
        }
        Some(if opening { p } else { 1. - p })
    }

    /// M8: the glass box between the pill and the panel, and the panel's
    /// contents fading in over the last 40 %.
    fn render_ask_morph(&self, now: Instant) -> Option<gpui::Div> {
        let p = self.ask_morph(now)?;
        let ws = self.ws_spot.get()?;
        let t = &self.theme;
        let pill = self.pill_spot.get().unwrap_or(gpui::Bounds {
            origin: gpui::point(ws.right() - px(166.), ws.bottom() - px(60.)),
            size: gpui::size(px(150.), px(44.)),
        });
        // The docked card sits inside 12 px of padding (top, right, bottom).
        let card = gpui::Bounds {
            origin: gpui::point(ws.right() - px(ASK_W), ws.top() + px(12.)),
            size: gpui::size(px(ASK_W - 12.), ws.size.height - px(24.)),
        };
        let b = crate::transitions::lerp_bounds(pill, card, p);
        let content = ((p - 0.6) / 0.4).clamp(0., 1.);
        Some(
            div()
                .absolute()
                .left(b.origin.x - ws.origin.x)
                .top(b.origin.y - ws.origin.y)
                .w(b.size.width)
                .h(b.size.height)
                .overflow_hidden()
                .rounded(px(motion::lerp(crate::settings::pill(), card_radius(), p)))
                .border_1()
                .border_color(rgba(t.colors.glass_border))
                .bg(rgba(t.colors.glass_strong))
                .shadow_lg()
                .child(
                    // The resting pill's own contents, fading out as the box
                    // opens (and back in at the end of a close), so the last
                    // frame equals the real pill.
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(pill.size.width)
                        .h(pill.size.height)
                        .flex()
                        .items_center()
                        .gap(px(scale::spacing(3.)))
                        .px(px(scale::spacing(3.)))
                        .text_size(crate::components::fs(15.))
                        .opacity(1. - (p / 0.4).clamp(0., 1.))
                        .child(components::agent_icon(t, &agent_name(), 18.))
                        .child(format!("Ask {}", agent_name()))
                        .child(components::keycap(
                            t,
                            self.keymap.label(KeyAction::AskAgent),
                        )),
                )
                .child(
                    // The panel as it will be, pinned to the box's top right.
                    div()
                        .absolute()
                        .top(px(-12.))
                        .right(px(-12.))
                        .h(ws.size.height)
                        .opacity(content)
                        .child(self.render_ask()),
                ),
        )
    }

    /// The Ask panel (T-073, v1-10…13).
    fn render_ask(&self) -> gpui::Div {
        let t = &self.theme;
        let now = Instant::now();
        let name = agent_name();
        let running = self.ask_running();
        let writing = self.composing == Some(Field::Ask);
        let msgs: Vec<gpui::Div> = self
            .ask_msgs
            .iter()
            .map(|m| match m {
                ask::Msg::User { anchor, text } => div().flex().justify_end().child(
                    div()
                        .max_w(px(360.))
                        .rounded(px(crate::settings::rr(12.)))
                        .bg(rgba(components::with_alpha(t.colors.brand, 0x24)))
                        .px(px(12.))
                        .py(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .font_family(diffview::mono())
                                .text_size(crate::components::fs(13.))
                                .text_color(rgb(t.colors.brand))
                                .child(anchor.clone()),
                        )
                        .child(
                            div()
                                .text_size(crate::components::fs(15.))
                                .child(text.clone()),
                        ),
                ),
                ask::Msg::Agent { parts, error, .. } => div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(parts.iter().map(|p| {
                        match p {
                            ask::Part::Text(text) => self
                                .render_markdown(&markdown::parse(text))
                                .text_size(crate::components::fs(15.)),
                            ask::Part::Tool(tool) => {
                                let (icon, color) = match tool.done {
                                    Some(true) => ("✓", t.colors.success),
                                    Some(false) => ("✕", t.colors.deletion),
                                    None => ("…", t.colors.muted),
                                };
                                // M9: a new tool line fades in and rises.
                                let appeared = *self
                                    .fx
                                    .tool_in
                                    .borrow_mut()
                                    .entry(tool.id.clone())
                                    .or_insert(now);
                                let p = eased(appeared, motion::dur::MICRO, now);
                                div().child(
                                    div()
                                        .id(gpui::ElementId::Name(
                                            format!("tool-{}", tool.id).into(),
                                        ))
                                        .when(can_be_cut(&tool.title), |d| {
                                            d.tooltip(components::tooltip(t, &tool.title, None))
                                        })
                                        .relative()
                                        .top(px(4. * (1. - p)))
                                        .opacity(p)
                                        .flex()
                                        .gap(px(8.))
                                        .px(px(10.))
                                        .py(px(4.))
                                        .rounded(px(crate::settings::rr(8.)))
                                        .bg(rgba(t.colors.glass_subtle))
                                        .font_family(diffview::mono())
                                        .text_size(crate::components::fs(13.))
                                        .child(div().text_color(rgb(color)).child(icon))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .text_color(rgb(t.colors.muted))
                                                .child(tool.title.clone()),
                                        ),
                                )
                            }
                        }
                    }))
                    .when_some(ask::status(m), |d, s| {
                        d.child(
                            div()
                                .text_size(crate::components::fs(14.))
                                .text_color(rgb(t.colors.muted))
                                // M9: a soft shimmer while it works (GPUI
                                // has no text gradient: a slow pulse).
                                .opacity(shimmer(now))
                                .child(format!("◌ {s}")),
                        )
                    })
                    .when_some(error.clone(), |d, e| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(crate::components::fs(14.))
                                        .text_color(rgb(t.colors.deletion))
                                        .child(ask::tidy_error(&e)),
                                )
                                // A way out: ask the same question again (T-136).
                                .child(
                                    div()
                                        .id("ask-retry")
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .cursor_pointer()
                                        .text_size(crate::components::fs(13.))
                                        .text_color(rgb(t.colors.muted))
                                        .hover(|d| d.text_color(rgb(t.colors.ink)))
                                        .on_click(|_, w, cx| {
                                            w.dispatch_action(Box::new(RetryAct), cx)
                                        })
                                        .child("Try again")
                                        .child(
                                            self.keycap(&self.keymap.label(KeyAction::RetryAgent)),
                                        ),
                                ),
                        )
                    }),
            })
            .collect();
        let context = self.ask_context();
        div()
            .w(px(440.))
            .flex_none()
            .h_full()
            .pt(px(12.))
            .pr(px(12.))
            .pb(px(12.))
            .child(
                self.card()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(16.))
                            .py(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(components::agent_icon(t, &name, 22.))
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(name.clone()),
                            )
                            .child(if writing {
                                self.act_btn("ask-back", "esc", "Close", || Box::new(AskBackAct))
                                    .into_any_element()
                            } else {
                                self.act_btn("ask-focus", &self.kl(KeyAction::AskAgent), "Ask", || {
                                    Box::new(OpenAsk)
                                })
                                .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .id("ask-messages")
                            .track_scroll(&self.ask_scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(16.))
                            .py(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .when(self.ask_msgs.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(crate::components::fs(15.))
                                        .text_color(rgb(t.colors.muted))
                                        .child(
                                            "Ask what a line does, why it changed, who calls it, or anything else about this pull request.",
                                        ),
                                )
                            })
                            .children(msgs.into_iter().map(|m| m.flex_none())),
                    )
                    .child(
                        div()
                            .px(px(12.))
                            .pb(px(12.))
                            .pt(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .when_some(context, |d, (label, _)| {
                                d.child(
                                    div()
                                        .px(px(10.))
                                        .py(px(5.))
                                        .rounded(px(crate::settings::rr(8.)))
                                        .bg(rgba(t.colors.glass_subtle))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .font_family(diffview::mono())
                                        .text_size(crate::components::fs(13.))
                                        .text_color(rgb(t.colors.brand))
                                        .child(label),
                                )
                            })
                            .when_some(self.ask_field.as_ref(), |d, f| d.child(Textarea::new(f)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(crate::components::fs(13.))
                                    .text_color(rgb(t.colors.faint))
                                    .child("⇧↵ for a new line")
                                    .child(if running {
                                        components::button(
                                            t,
                                            "ask-stop",
                                            ButtonKind::Secondary,
                                            Some(Icon::X),
                                            "Stop",
                                            None,
                                        )
                                        .on_click(|_, w, cx| w.dispatch_action(Box::new(StopAsk), cx))
                                    } else {
                                        components::button(
                                            t,
                                            "ask-send",
                                            ButtonKind::Secondary,
                                            None,
                                            "Ask",
                                            Some("↵"),
                                        )
                                        .on_click(|_, w, cx| w.dispatch_action(Box::new(SubmitAsk), cx))
                                    }),
                            ),
                    ),
            )
    }

    /// Content-space top of the cursor line inside the focused card.
    /// Top of the cursor line in the diff column's content (unscrolled) px.
    fn cursor_line_top(&self) -> Option<f32> {
        let cards = self.card_models(self.nav.step);
        let (c, y) = rows::cursor_offset(&cards, self.hunk_cur, self.line_cur)?;
        // A collapsed hunk is drawn as its header only: the cursor is the card.
        let collapsed = self.step_hunks().get(self.hunk_cur).is_some_and(|&k| {
            self.collapsed(k) && !self.fx.collapse.contains_key(&self.s.hunks[k].id)
        });
        Some(self.card_top(c)? + if collapsed { 0. } else { y })
    }

    /// A card's top in content px. GPUI records child bounds before the
    /// scroll offset is applied, so they must not be shifted by it again
    /// (doing so ran the view ahead of a held `j`, FIX-002).
    fn card_top(&self, c: usize) -> Option<f32> {
        let card = self.scroll.bounds_for_item(c)?;
        Some(f32::from(card.top() - self.scroll.bounds().top()))
    }

    /// Per frame: start a cursor-follow scroll if asked, then advance it.
    fn tick_motion(&mut self, window: &mut Window) {
        let now = std::time::Instant::now();
        self.history.observe(&self.nav.screen, &self.open);
        if self.desc_draft.as_ref().is_some_and(|d| {
            d.born
                .iter()
                .any(|b| now.duration_since(*b) < motion::dur::CONTENT)
        }) {
            window.request_animation_frame();
        }
        if self
            .fx
            .composer_out
            .is_some_and(|s| now.duration_since(s) >= motion::dur::CONTENT)
        {
            self.close_composer();
        }
        if self.follow {
            self.follow = false;
            if let Some(line_top) = self.cursor_line_top() {
                // Keep an open composer under the line in view too (T-118).
                let composer =
                    self.composer_at == Some((self.nav.step, self.hunk_cur, self.line_cur));
                let target = motion::follow_offset(
                    self.smooth.heading(&self.scroll),
                    line_top,
                    rows::LINE_H + if composer { rows::COMPOSER_H } else { 0. },
                    f32::from(self.scroll.bounds().size.height),
                    f32::from(self.scroll.max_offset().y),
                    0.25,
                );
                self.smooth.to(&self.scroll, target, now);
            }
        }
        // A toast fades in and out: keep frames coming for both ends (T-127).
        if let Some((_, at)) = self.toast.as_ref() {
            let up = if self.toast_error { TOAST_ERROR } else { TOAST };
            let since = now.saturating_duration_since(*at);
            if since < motion::dur::MICRO + Duration::from_millis(30)
                || (since < up && up - since < Duration::from_millis(200))
            {
                window.request_animation_frame();
            }
        }
        let scrolling = self.smooth.tick(&self.scroll, now);
        // M9: the "Thinking…" pulse keeps frames coming while the agent works.
        let moving = scrolling || self.fx.active(now) || (self.ask_open && self.ask_running());
        let seen_pending = self.track_seen();
        if std::env::var_os("REVIEW_PROFILE").is_some()
            && let Some(line_top) = self.cursor_line_top()
        {
            let offset = f32::from(self.scroll.offset().y);
            let cards = self.card_models(self.nav.step);
            let viewport = self.scroll.bounds();
            let layout: Vec<String> = (0..cards.len())
                .filter_map(|c| {
                    let b = self.scroll.bounds_for_item(c)?;
                    Some(format!(
                        "{}:{:.0}+{:.0}/{:.0}",
                        c,
                        f32::from(b.top() - viewport.top()),
                        f32::from(b.size.height),
                        cards[c].header_h() + cards[c].body_height()
                    ))
                })
                .collect();
            eprintln!("review: cards {}", layout.join(" "));
            eprintln!(
                "review: follow line={} cursor_y={:.0} offset={:.0} heading={:.0} view_h={:.0} max={:.0}",
                self.line_cur,
                line_top + offset,
                offset,
                self.smooth.heading(&self.scroll),
                f32::from(self.scroll.bounds().size.height),
                f32::from(self.scroll.max_offset().y)
            );
        }
        if moving || seen_pending {
            window.request_animation_frame();
        }
    }

    /// `?`: every key by group, what it does, and how to change it (T-133).
    fn render_help(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let groups = self.keymap.sheet_rows();
        let mut idx = 0usize;
        let mut children: Vec<gpui::AnyElement> = Vec::new();
        for (group, rows) in groups {
            children.push(
                div()
                    .pt(px(12.))
                    .pb(px(4.))
                    .px(px(10.))
                    .child(components::section_label(t, group))
                    .into_any_element(),
            );
            for (action, label, cap, custom) in rows {
                let sel = idx == self.help_sel;
                let capturing = sel && self.help_capture;
                let i = idx;
                idx += 1;
                children.push(
                    div()
                        .id(("key-row", i))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(10.))
                        .h(px(34.))
                        .rounded(px(crate::settings::rr(8.)))
                        .cursor_pointer()
                        .when(sel, |d| {
                            d.bg(rgba(t.colors.glass_hover))
                                .border_1()
                                .border_color(rgba(t.colors.hairline_strong))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.help_sel = i;
                            this.help_msg = None;
                            this.start_capture(action);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(crate::components::fs(15.))
                                .text_color(rgb(if sel { t.colors.ink } else { t.colors.muted }))
                                .child(label),
                        )
                        .when(custom && !capturing, |d| {
                            d.child(
                                div()
                                    .text_size(crate::components::fs(12.))
                                    .text_color(rgb(t.colors.faint))
                                    .child("changed"),
                            )
                        })
                        .child(if capturing {
                            div()
                                .px(px(8.))
                                .h(px(24.))
                                .flex()
                                .items_center()
                                .rounded(px(crate::settings::rr(6.)))
                                .border_1()
                                .border_color(rgb(t.colors.brand))
                                .text_size(crate::components::fs(13.))
                                .text_color(rgb(t.colors.brand))
                                .child("press a key…")
                        } else {
                            div()
                                .min_w(px(40.))
                                .flex()
                                .justify_end()
                                .child(self.keycap(&cap))
                        })
                        .into_any_element(),
                );
            }
        }
        div()
            // Without an inset the overlay sits at its static position, below
            // the chrome and out of the window.
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(components::with_alpha(t.colors.sunken, 0xb3)))
            // Clicks do not reach the screen behind the panel.
            .occlude()
            .child(
                div()
                    .w(px(640.))
                    .max_h(gpui::relative(0.84))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(20.))
                    .rounded(px(crate::settings::rr(14.)))
                    .border_1()
                    .border_color(rgba(t.colors.hairline_strong))
                    .bg(rgb(t.colors.surface))
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(crate::components::fs(22.))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child("Keyboard"),
                            )
                            .child(self.hint("esc", "close")),
                    )
                    .child(
                        div()
                            .id("help-rows")
                            .track_scroll(&self.help_scroll)
                            .flex_initial()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .children(children),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .text_size(crate::components::fs(13.))
                            .text_color(rgb(t.colors.faint))
                            .child(match &self.help_msg {
                                Some(m) => {
                                    div().text_color(rgb(t.colors.deletion)).child(m.clone())
                                }
                                None if self.help_capture => {
                                    div().child("Press the new key, esc cancels")
                                }
                                None => div().child("Click a row, or ↵, to change its key"),
                            })
                            .child(
                                div()
                                    .flex()
                                    .gap(px(14.))
                                    .child(self.hint("j k", "pick"))
                                    .child(self.hint("↵", "change"))
                                    .child(self.hint("r", "reset")),
                            ),
                    ),
            )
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

/// `~/dev/repo` instead of `/Users/me/dev/repo`.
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

fn home_relative(path: &std::path::Path) -> String {
    let shown = path.display().to_string();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && shown.starts_with(&home) => {
            format!("~{}", &shown[home.len()..])
        }
        _ => shown,
    }
}

impl Focusable for AppView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_start = Instant::now();
        diffview::load_fonts();
        // text_xs / text_sm follow the interface size too (T-156).
        window.set_rem_size(px(16. * crate::settings::ui_scale()));
        // A palette picked in Settings applies at once (T-131).
        let wanted = crate::settings::palette_id();
        if wanted != self.palette {
            self.palette = wanted;
            self.theme = crate::settings::theme();
            chrome::apply_appearance(self.theme.appearance, cx);
        }
        // State only changes between frames: the cards are rebuilt once per frame.
        self.frame_cards.get_mut().clear();
        self.tick_motion(window);
        if std::mem::take(&mut self.round_refresh) {
            self.load_round(cx);
        }
        // T-115: a narrow window shows the step rail instead of the sidebar.
        self.win_w = f32::from(window.viewport_size().width);
        self.narrow = self.win_w < NARROW_W;
        if self.sidebar_room() || !matches!(self.nav.screen, Screen::Workspace { .. }) {
            self.side_overlay = false;
        }
        if self.refreshing.is_some() {
            window.request_animation_frame();
        }
        self.sync_reply(window, cx);
        let t = &self.theme;
        let now = Instant::now();
        // M12: a tab switch, however it happened (keys, clicks, esc).
        let shown = match self.nav.screen {
            Screen::Workspace { tab, .. } => Some(tab),
            _ => None,
        };
        if shown != self.last_tab {
            if let (Some(prev), Some(tab)) = (self.last_tab, shown) {
                self.fx.tab_change = Some((prev, now));
                // Noticed after this frame's tick: ask for the next frames.
                window.request_animation_frame();
                if tab == Tab::Verdict {
                    self.fx.verdict_in = Some(now);
                }
            }
            self.last_tab = shown;
        }
        // T-127: an overlay opening fades and rises in; closing stays instant
        // (a close should get out of the way).
        let overlay = self.help || self.setup.is_some() || self.settings.is_some();
        if overlay && !self.last_overlay {
            self.fx.overlay_in = Some(now);
            window.request_animation_frame();
        }
        self.last_overlay = overlay;
        // T-124: the sidebar folds into the rail (and back) over a moment.
        let side =
            matches!(self.nav.screen, Screen::Workspace { .. }).then(|| self.sidebar_shown());
        if let (Some(prev), Some(now_shown)) = (self.last_side, side)
            && prev != now_shown
        {
            self.fx.side_slide = Some(now);
            window.request_animation_frame();
        }
        self.last_side = side;
        // M3: the hero takes off once its landing spot has been laid out.
        // With no sidebar to land in (collapsed), or no spot after a moment,
        // there is no flight.
        let waited_long = self
            .fx
            .ws_enter
            .is_none_or(|s| now.saturating_duration_since(s) > Duration::from_millis(400));
        if let Some(h) = self.fx.hero.as_mut()
            && h.start.is_none()
        {
            if !(self.sidebar && !self.narrow)
                || (waited_long && self.side_title_spot.get().is_none())
            {
                self.fx.hero = None;
            } else if self.side_title_spot.get().is_some() {
                h.start = Some(now);
            }
        }
        let body = match self.nav.screen.clone() {
            Screen::Queue => self.render_queue(cx),
            Screen::Description { .. } => match self.fx.sheet {
                // M2: the queue fades out under the sheet dropping in.
                Some(start) => {
                    use crate::transitions as tr;
                    let queue_out = eased_after(start, Duration::ZERO, tr::QUEUE_OUT, now);
                    let drop = eased_after(start, Duration::ZERO, tr::SHEET_IN, now);
                    let fade = if motion::reduced_motion() {
                        1.
                    } else {
                        (tr::progress(start, Duration::ZERO, tr::SHEET_IN, now) * 2.).min(1.)
                    };
                    div()
                        .size_full()
                        .relative()
                        .when(queue_out < 1., |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full()
                                    .opacity(1. - queue_out)
                                    .child(self.render_queue(cx)),
                            )
                        })
                        .child(
                            self.render_description()
                                .top(px(-tr::SHEET_DROP * (1. - drop)))
                                .opacity(fade),
                        )
                }
                None => self.render_description(),
            },
            Screen::Workspace { tab, .. } => self.render_workspace(tab, cx),
        };
        let hero = self.render_hero(now);
        // ... and dropped after it, so code between frames never sees stale ones.
        self.frame_cards.get_mut().clear();
        self.fetch_avatars(cx);
        // REVIEW_PROFILE=1 logs slow frames (building the element tree).
        if std::env::var_os("REVIEW_PROFILE").is_some() {
            let ms = frame_start.elapsed().as_secs_f32() * 1000.;
            let gap = self
                .last_frame
                .replace(frame_start)
                .map_or(0., |l| (frame_start - l).as_secs_f32() * 1000.);
            eprintln!("review: frame built in {ms:.1} ms, {gap:.1} ms since the last");
        }
        div()
            .id("root")
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &NextTabKey, _w, cx| {
                if this.composing.is_none() && !this.overlay_open() {
                    this.dispatch(KeyAction::NextTab, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PrevTabKey, _w, cx| {
                if this.composing.is_none() && !this.overlay_open() {
                    this.dispatch(KeyAction::PrevTab, cx);
                }
            }))
            .when_some(crate::settings::ui_font(), |d, f| d.font_family(f))
            .track_focus(&self.focus)
            // The composer's text field handles keys itself, so ⌘↵ and esc
            // are taken in the capture phase, before it sees them.
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // Typing goes to the field whenever it has focus, also after
                // a mouse click into it (keymap `Insert` mode then).
                this.composing = [
                    Field::Reply,
                    Field::Verdict,
                    Field::Comment,
                    Field::Ask,
                    Field::Description,
                    Field::Filter,
                ]
                .into_iter()
                .find(|&f| {
                    this.field(f)
                        .is_some_and(|r| r.focus_handle(cx).is_focused(window))
                });
                if this.composing.is_some() && this.composer_key(ev, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|this, ev, _w, cx| this.on_key(ev, cx)))
            .on_action(cx.listener(|this, _: &chrome::BackToQueue, _w, cx| this.go_to_queue(cx)))
            .on_action(
                cx.listener(|this, _: &diffview::AddToReview, _w, cx| this.add_to_review(cx)),
            )
            .on_action(cx.listener(|this, _: &diffview::CommentNow, _w, cx| this.comment_now(cx)))
            .on_action(cx.listener(|this, _: &diffview::CancelComment, _w, cx| {
                this.cancel_composer();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &RetryAct, _w, cx| {
                this.retry_agent(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &AskBackAct, _w, cx| {
                this.dispatch(KeyAction::Cancel, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &VisualYankAct, _w, cx| {
                this.dispatch(KeyAction::Yank, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &VisualEscAct, _w, cx| {
                this.dispatch(KeyAction::Cancel, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ReadDescriptionAct, _w, cx| {
                this.dispatch(KeyAction::ReadDescription, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSummaryAct, _w, cx| {
                this.summary_open = !this.summary_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenAsk, _w, cx| {
                this.open_ask();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SubmitAsk, _w, cx| this.submit_ask(cx)))
            .on_action(cx.listener(|this, _: &SendReply, _w, cx| this.post_reply(cx)))
            .on_action(cx.listener(|this, _: &StopAsk, _w, _cx| this.stop_ask()))
            .on_action(cx.listener(|this, _: &DraftDesc, _w, cx| {
                this.draft_description(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SaveDesc, _w, cx| {
                this.save_description(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DescWrite, _w, cx| {
                this.desc_to_write();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DescPreview, _w, cx| {
                this.desc_to_preview(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &DiscardDesc, _w, cx| {
                this.discard_description();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SubmitApprove, _w, cx| {
                this.submit_review(git::Verdict::Approve, cx)
            }))
            .on_action(cx.listener(|this, _: &SubmitRequestChanges, _w, cx| {
                this.submit_review(git::Verdict::RequestChanges, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenGithubBtn, _w, cx| {
                this.dispatch(KeyAction::OpenOnGithub, cx);
            }))
            .on_action(cx.listener(|this, _: &ReviewAgainBtn, _w, cx| {
                if this.sent_view().is_some_and(|x| x.new > 0) {
                    this.go_first_new();
                } else {
                    this.review_again();
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CopyForAgentBtn, _w, cx| {
                this.dispatch(KeyAction::CopyForAgent, cx);
            }))
            .on_action(cx.listener(|this, _: &SubmitComment, _w, cx| {
                this.submit_review(git::Verdict::Comment, cx)
            }))
            .size_full()
            .relative()
            .text_color(rgb(t.colors.ink))
            .child(chrome::chrome(t, body.into_any_element()))
            .child(crate::transitions::probe(&self.root_spot))
            .children(hero)
            .when(self.help, |d| {
                d.child(self.overlay_in(self.render_help(cx)))
            })
            .when_some(self.setup.as_ref(), |d, st| {
                d.child(self.overlay_in(crate::setup::render(
                    t,
                    st,
                    self.setup_handler.as_ref().expect("set in new"),
                )))
            })
            .when_some(self.settings.as_ref(), |d, panel| {
                let field = self
                    .agent_field
                    .as_ref()
                    .filter(|_| self.composing == Some(Field::Agent))
                    .map(|f| Textarea::new(f).into_any_element());
                d.child(self.overlay_in(crate::settings_panel::render(
                    t,
                    panel,
                    &crate::settings::get(),
                    field,
                    &self.settings_scroll,
                    self.settings_handler.as_ref().expect("set in new"),
                )))
            })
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
