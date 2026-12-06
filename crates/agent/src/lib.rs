//! M-agent: review planning + Q&A chat over ACP.
//!
//! Pure logic + types, no GPUI. [`acp::AcpClient`] talks to the agent;
//! [`planning`] and [`describe`] build the prompts and read the answers.

pub mod acp;
pub mod describe;
pub mod planning;
pub mod style;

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
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentError(pub String);

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "agent error: {}", self.0)
    }
}

impl std::error::Error for AgentError {}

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
}
