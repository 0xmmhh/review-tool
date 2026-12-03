//! M-agent: review planning + Q&A chat over ACP.
//!
//! Pure logic + types, no GPUI. The [`AgentTransport`] trait is the seam;
//! [`AcpTransport`] is the ACP-backed implementation (spawns `agent_cmd`).

pub mod acp;
pub mod describe;
pub mod planning;
pub mod style;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Plan JSON (§4): steps[].{title,instruction,hunks[{id,category,collapsed}]}
// ---------------------------------------------------------------------------

/// One hunk reference inside a plan step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedHunk {
    pub id: String,
    /// Classification, e.g. "Plumbing" | "Core" | "Test". `None` = unclassified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default)]
    pub collapsed: bool,
}

/// One ordered review step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub title: String,
    pub instruction: String,
    #[serde(default)]
    pub hunks: Vec<PlannedHunk>,
}

/// Line anchor for a note: `{"side": "new", "number": 60}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteLine {
    pub side: String,
    pub number: u32,
}

/// Inline agent note attached to a hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub hunk_id: String,
    pub line: NoteLine,
    /// "Interesting" | "Risk" | "Question" | "Nit" (open string; unknown tags pass through).
    pub tag: String,
    /// A few words naming what the note is about, for the overview list;
    /// empty in plans cached before it existed.
    #[serde(default)]
    pub title: String,
    pub text: String,
    /// Hidden by the reviewer (`x`); a mark beside its line shows it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// Structured review plan returned by the agent (or the fallback).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    #[serde(default)]
    pub steps: Vec<Step>,
    #[serde(default)]
    pub notes: Vec<Note>,
    /// A short intro to the PR for the reviewer, written while planning
    /// (T-114). Empty in older cached plans and the fallback.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
}

impl Plan {
    /// Every hunk appears in exactly one step (§4 constraint).
    pub fn hunk_ids(&self) -> Vec<&str> {
        self.steps
            .iter()
            .flat_map(|s| s.hunks.iter().map(|h| h.id.as_str()))
            .collect()
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    pub fn note_count(&self) -> usize {
        self.notes.len()
    }
}

// ---------------------------------------------------------------------------
// Draft comments
// ---------------------------------------------------------------------------

/// How a draft comment leaves the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DraftVia {
    AddToReview,
    CommentNow,
    AskAgent,
}

/// Pending review comment anchored to a hunk line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub hunk_id: String,
    pub line: NoteLine,
    pub text: String,
    pub via: DraftVia,
}

// ---------------------------------------------------------------------------
// Planning input + fallback
// ---------------------------------------------------------------------------

/// Minimal hunk descriptor the planner needs (full `Hunk` type lives in M-diff).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HunkRef {
    pub id: String,
    pub path: String,
    /// The hunk's lines with `+`/`-`/` ` markers, for the planning prompt.
    #[serde(default)]
    pub diff: String,
}

/// What is sent to the agent to produce a [`Plan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanRequest {
    pub pr_title: String,
    #[serde(default)]
    pub pr_body: String,
    #[serde(default)]
    pub hunks: Vec<HunkRef>,
    /// Extra planning rules from the review style (T-110); part of the
    /// plan's cache key, so a new style plans again.
    #[serde(default)]
    pub guidance: String,
}

/// Fallback plan (§4.4): one step per file, in first-seen file order.
///
/// Groups hunks so every hunk appears in exactly one step. Steps have no
/// notes and nothing collapsed — the reviewer sees everything.
pub fn fallback_plan(req: &PlanRequest) -> Plan {
    // Preserve first-seen file order.
    let mut order: Vec<&str> = Vec::new();
    for h in &req.hunks {
        if !order.contains(&h.path.as_str()) {
            order.push(h.path.as_str());
        }
    }
    let steps = order
        .into_iter()
        .map(|path| {
            let hunks = req
                .hunks
                .iter()
                .filter(|h| h.path == path)
                .map(|h| PlannedHunk {
                    id: h.id.clone(),
                    category: None,
                    collapsed: false,
                })
                .collect();
            Step {
                title: format!("Review {path}"),
                instruction: format!(
                    "Read the changes in {path} and check they do what the description says."
                ),
                hunks,
            }
        })
        .collect();
    Plan {
        steps,
        notes: Vec::new(),
        summary: String::new(),
    }
}

// ---------------------------------------------------------------------------
// Chat: anchors, messages, tool calls, streamed chunks
// ---------------------------------------------------------------------------

/// What the question is anchored to. Live-updates as the diff cursor moves
/// (D panel context chip): `output.rs:121 fn floor_char_boundary(s:…` for a
/// line, `output.rs · hunk at 114` for a hunk header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub file: String,
    /// 1-based new-side line number, if anchored to a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Hunk id when anchored to a hunk header / between lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hunk: Option<String>,
    /// Short code preview after `file:line`, e.g. `fn floor_char_boundary(s:…`.
    #[serde(default)]
    pub preview: String,
}

impl Anchor {
    pub fn for_line(file: impl Into<String>, line: u32, preview: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            line: Some(line),
            hunk: None,
            preview: preview.into(),
        }
    }

    pub fn for_hunk(
        file: impl Into<String>,
        hunk: impl Into<String>,
        hunk_start_line: u32,
    ) -> Self {
        Self {
            file: file.into(),
            line: None,
            hunk: Some(hunk.into()),
            preview: format!("hunk at {hunk_start_line}"),
        }
    }
}

impl std::fmt::Display for Anchor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.line, self.hunk.as_deref()) {
            (Some(n), _) if self.preview.is_empty() => write!(f, "{}:{n}", self.file),
            (Some(n), _) => write!(f, "{}:{n} {}", self.file, self.preview),
            (None, Some(_)) => write!(f, "{} · {}", self.file, self.preview),
            (None, None) => write!(f, "{}", self.file),
        }
    }
}

/// Kind of tool use the agent reports while answering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolKind {
    ReadFile,
    OpenPage,
    FindInPage,
}

/// One entry of the agent's tool-call log (`✓ Read file '…'`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub kind: ToolKind,
    pub target: String,
    /// Whether the call succeeded (green check vs. error row).
    pub ok: bool,
}

/// A single chat message in the per-PR conversation timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMsg {
    pub anchor: Anchor,
    pub body: String,
    pub from_agent: bool,
    #[serde(default)]
    pub tools: Vec<ToolCall>,
}

impl ChatMsg {
    pub fn user(anchor: Anchor, body: impl Into<String>) -> Self {
        Self {
            anchor,
            body: body.into(),
            from_agent: false,
            tools: Vec::new(),
        }
    }

    pub fn agent(anchor: Anchor, body: impl Into<String>, tools: Vec<ToolCall>) -> Self {
        Self {
            anchor,
            body: body.into(),
            from_agent: true,
            tools,
        }
    }
}

/// One streamed unit of an in-progress answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chunk {
    Text(String),
    Tool(ToolCall),
    Done,
}

// ---------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentError(pub String);

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "agent error: {}", self.0)
    }
}

impl std::error::Error for AgentError {}

/// Seam M-agent: plan a review, ask about an anchor (streaming), cancel.
pub trait AgentTransport: Send + Sync {
    fn plan(&self, req: &PlanRequest) -> Result<Plan, AgentError>;
    /// Non-blocking answer stream; caller keeps navigating the diff while
    /// chunks arrive. Dropping the iterator stops polling, not the agent —
    /// use [`AgentTransport::stop`] to cancel.
    fn ask(&self, anchor: &Anchor, question: &str) -> Box<dyn Iterator<Item = Chunk> + Send + '_>;
    fn stop(&self);
}

/// ACP transport: shells out to `agent_cmd` (pluggable: Codex CLI,
/// Claude Code, Gemini CLI, …). `model_label` is the configurable display
/// label shown under the agent name ("6 Astra" placeholder).
#[derive(Debug)]
pub struct AcpTransport {
    agent_cmd: String,
    model_label: String,
    stopped: Arc<AtomicBool>,
}

impl AcpTransport {
    pub fn new(agent_cmd: impl Into<String>, model_label: impl Into<String>) -> Self {
        Self {
            agent_cmd: agent_cmd.into(),
            model_label: model_label.into(),
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Display label under the agent name, e.g. "6 Astra · reads the whole repository".
    pub fn model_label(&self) -> &str {
        &self.model_label
    }

    pub fn set_model_label(&mut self, label: impl Into<String>) {
        self.model_label = label.into();
    }

    pub fn agent_cmd(&self) -> &str {
        &self.agent_cmd
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

impl AgentTransport for AcpTransport {
    /// Run the planner via ACP; on any failure return [`fallback_plan`]
    /// (§4.4) wrapped as success so opening a PR never blocks on the agent.
    /// A hard failure (no hunks at all) is still an error.
    fn plan(&self, req: &PlanRequest) -> Result<Plan, AgentError> {
        if req.hunks.is_empty() {
            return Err(AgentError("no hunks to plan".to_string()));
        }
        // ACP subprocess call happens here once wired to the real CLI
        // (see `agent_cmd`); until then the file-grouped fallback keeps
        // review usable offline.
        Ok(fallback_plan(req))
    }

    fn ask(
        &self,
        _anchor: &Anchor,
        _question: &str,
    ) -> Box<dyn Iterator<Item = Chunk> + Send + '_> {
        self.stopped.store(false, Ordering::SeqCst);
        // Streams ACP stdout chunks once the subprocess is wired up;
        // today there is nothing to stream yet, so terminate immediately.
        Box::new(std::iter::once(Chunk::Done))
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

/// Placeholder model label shown when no profile is configured.
pub const DEFAULT_MODEL_LABEL: &str = "6 Astra";

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_hunks() -> Vec<HunkRef> {
        vec![
            HunkRef {
                id: "h1".into(),
                path: "src/cache.rs".into(),
                diff: String::new(),
            },
            HunkRef {
                id: "h2".into(),
                path: "src/cache.rs".into(),
                diff: String::new(),
            },
            HunkRef {
                id: "h3".into(),
                path: "src/output.rs".into(),
                diff: String::new(),
            },
        ]
    }

    #[test]
    fn deserializes_section4_plan_json() {
        let json = serde_json::json!({
          "steps": [
            {
              "title": "Understand cache initialization and eviction",
              "instruction": "Review the private cache's move to standard-library APIs.",
              "hunks": [
                {"id": "abc123", "category": "Plumbing", "collapsed": true},
                {"id": "def456", "category": "Core", "collapsed": false}
              ]
            }
          ],
          "notes": [
            {"hunk_id": "abc123",
             "line": {"side": "new", "number": 60},
             "tag": "Interesting",
             "text": "Eviction now happens as the iterator is consumed."}
          ]
        });
        let plan: Plan = serde_json::from_value(json).expect("§4 plan JSON parses");
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            plan.steps[0].title,
            "Understand cache initialization and eviction"
        );
        assert_eq!(plan.steps[0].hunks.len(), 2);
        assert_eq!(
            plan.steps[0].hunks[0],
            PlannedHunk {
                id: "abc123".into(),
                category: Some("Plumbing".into()),
                collapsed: true,
            }
        );
        assert!(!plan.steps[0].hunks[1].collapsed);
        assert_eq!(plan.notes.len(), 1);
        assert_eq!(plan.notes[0].tag, "Interesting");
        assert_eq!(plan.notes[0].line.number, 60);
        assert_eq!(plan.notes[0].line.side, "new");
        // Round-trips back to the same §4 shape.
        let v = serde_json::to_value(&plan).unwrap();
        assert_eq!(v["steps"][0]["hunks"][0]["category"], "Plumbing");
        assert_eq!(v["steps"][0]["hunks"][0]["collapsed"], true);
    }

    #[test]
    fn plan_json_defaults_for_missing_fields() {
        let plan: Plan = serde_json::from_str(r#"{"steps": [{"title": "T", "instruction": "I"}]}"#)
            .expect("missing hunks/notes default to empty");
        assert!(plan.steps[0].hunks.is_empty());
        assert!(plan.notes.is_empty());
        let h: PlannedHunk =
            serde_json::from_str(r#"{"id": "x"}"#).expect("collapsed defaults to false");
        assert!(!h.collapsed);
        assert_eq!(h.category, None);
    }

    #[test]
    fn fallback_groups_hunks_per_file() {
        let req = PlanRequest {
            pr_title: "chore: update".into(),
            pr_body: String::new(),
            hunks: sample_hunks(),
            guidance: String::new(),
        };
        let plan = fallback_plan(&req);
        assert_eq!(plan.steps.len(), 2, "one step per file");
        assert_eq!(plan.steps[0].hunks.len(), 2);
        assert_eq!(plan.steps[1].hunks.len(), 1);
        assert!(plan.notes.is_empty());
        // Every hunk in exactly one step, file order preserved.
        let ids = plan.hunk_ids();
        assert_eq!(ids, vec!["h1", "h2", "h3"]);
        assert!(plan.steps[0].title.contains("src/cache.rs"));
    }

    #[test]
    fn transport_plan_never_blocks_on_empty_ok() {
        let t = AcpTransport::new("codex-acp", DEFAULT_MODEL_LABEL);
        assert_eq!(t.model_label(), "6 Astra");
        let req = PlanRequest {
            pr_title: "t".into(),
            pr_body: String::new(),
            hunks: sample_hunks(),
            guidance: String::new(),
        };
        let plan = t.plan(&req).expect("falls back, not errors");
        assert_eq!(plan.step_count(), 2);
        // stop() flips the cancel flag; ask() clears it and ends cleanly.
        t.stop();
        assert!(t.is_stopped());
        let anchor = Anchor::for_line("src/output.rs", 121, "fn floor_char_boundary(s:…");
        let chunks: Vec<Chunk> = t.ask(&anchor, "what does this do?").collect();
        assert_eq!(chunks, vec![Chunk::Done]);
        assert!(!t.is_stopped());
    }

    #[test]
    fn anchor_display_matches_panel_chip() {
        let line = Anchor::for_line("output.rs", 121, "fn floor_char_boundary(s:…");
        assert_eq!(
            format!("{line}"),
            "output.rs:121 fn floor_char_boundary(s:…"
        );
        let hunk = Anchor::for_hunk("regex.rs", "h9", 74);
        assert_eq!(format!("{hunk}"), "regex.rs · hunk at 74");
    }
}
