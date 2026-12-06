//! The Ask panel's conversation (T-073, PROMPT D, v1-10…13): messages, the
//! question prompt, and folding streamed agent updates into the answer.
//! Pure; `view.rs` runs the agent and draws the panel.

use agent::acp::Update;

/// One tool call in an answer's log: its title and whether it finished
/// (`None` while running, `Some(ok)` after).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolLine {
    pub id: String,
    pub title: String,
    pub done: Option<bool>,
}

/// A piece of an answer, in the order it arrived: the agent says what it
/// will do, calls tools, then answers (v1-12/13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Tool(ToolLine),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// The reviewer's question and what it was anchored to (`a.rs:12`).
    User { anchor: String, text: String },
    /// The agent's answer as it streams.
    Agent {
        parts: Vec<Part>,
        /// Still answering.
        running: bool,
        /// Why it stopped early (cancelled, failed), if it did.
        error: Option<String>,
    },
}

impl Msg {
    pub fn answer() -> Self {
        Msg::Agent {
            parts: Vec::new(),
            running: true,
            error: None,
        }
    }
}

/// An agent error without its repeats: providers send the same sentence
/// several times (`…retry later; …retry later;`), and a long raw message
/// hides what to do. Whole `;`-separated sentences that repeat are kept once,
/// and the result is cut at 240 characters (T-136).
pub fn tidy_error(raw: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    for part in raw.split(';') {
        let p = part.trim();
        if !p.is_empty() && !seen.iter().any(|s| s == p) {
            seen.push(p.to_string());
        }
    }
    let joined = seen.join("; ");
    if joined.chars().count() > 240 {
        let cut: String = joined.chars().take(239).collect();
        format!("{cut}…")
    } else {
        joined
    }
}

/// Fold one streamed update into the answer being written.
pub fn apply(msg: &mut Msg, update: Update) {
    let Msg::Agent { parts, .. } = msg else {
        return;
    };
    match update {
        Update::Text(t) => match parts.last_mut() {
            Some(Part::Text(s)) => s.push_str(&t),
            _ => parts.push(Part::Text(t)),
        },
        Update::Thought(_) => {}
        Update::Tool { id, title, .. } => {
            let known = parts
                .iter()
                .any(|p| matches!(p, Part::Tool(t) if t.id == id));
            if !known {
                parts.push(Part::Tool(ToolLine {
                    id,
                    title,
                    done: None,
                }));
            }
        }
        Update::ToolDone { id, ok } => {
            for p in parts.iter_mut() {
                if let Part::Tool(t) = p
                    && t.id == id
                {
                    t.done = Some(ok);
                }
            }
        }
    }
}

/// "Thinking" until the first words arrive, then "Writing" (v1-11/12).
pub fn status(msg: &Msg) -> Option<&'static str> {
    match msg {
        Msg::Agent {
            running: true,
            parts,
            ..
        } => Some(if parts.iter().any(|p| matches!(p, Part::Text(_))) {
            "Writing"
        } else {
            "Thinking"
        }),
        _ => None,
    }
}

/// The context chip: `output.rs:121 fn floor_char_boundary(s:…`. The file
/// name only, the line, and the start of the code.
pub fn anchor_label(path: &str, line: Option<u32>, code: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let full = code.trim();
    let mut code: String = full.chars().take(40).collect();
    if code.len() < full.len() {
        code.push('…');
    }
    match line {
        Some(n) if code.is_empty() => format!("{name}:{n}"),
        Some(n) => format!("{name}:{n} {code}"),
        None => name.to_string(),
    }
}

/// The prompt for a question. The first question of a session carries the
/// pull request; every question carries its anchor and the code around it.
/// `rules` is how to answer (T-110: length, strictness, the reviewer's
/// own instructions); it goes with the first question of a chat.
pub fn question_prompt(
    first: bool,
    pr: &str,
    rules: &str,
    anchor: &str,
    code: &str,
    question: &str,
) -> String {
    let mut p = String::new();
    if first {
        p.push_str(&format!(
            "You are helping me review the pull request {pr}. The repository is checked out here; read any file you need, search the web if it helps, but never modify, create or delete anything and never run commands that change state. {} {rules} Refer to code as path:line.\n\n",
            agent::planning::DATA_RULE
        ));
    }
    p.push_str(&format!(
        "I am looking at {anchor}:\n{}\n\n{question}",
        agent::planning::pr_data(code)
    ));
    p
}

#[cfg(test)]
mod tests {
    #[test]
    fn repeated_error_sentences_are_kept_once() {
        let raw = "acp failed: provider returned 529 overloaded_error, retry later; ".repeat(5);
        let t = tidy_error(&raw);
        assert_eq!(
            t,
            "acp failed: provider returned 529 overloaded_error, retry later"
        );
        assert_eq!(tidy_error("one; two; one"), "one; two");
        let long = "x".repeat(400);
        assert_eq!(tidy_error(&long).chars().count(), 240);
    }

    use super::*;

    #[test]
    fn updates_build_the_answer_and_its_tool_log() {
        let mut m = Msg::answer();
        assert_eq!(status(&m), Some("Thinking"));
        apply(&mut m, Update::Text("I'll read it. ".into()));
        apply(
            &mut m,
            Update::Tool {
                id: "t".into(),
                title: "read: a.rs".into(),
                kind: "read".into(),
            },
        );
        apply(
            &mut m,
            Update::ToolDone {
                id: "t".into(),
                ok: true,
            },
        );
        apply(&mut m, Update::Text("Yes, ".into()));
        apply(&mut m, Update::Text("it does.".into()));
        assert_eq!(status(&m), Some("Writing"));
        let Msg::Agent { parts, .. } = &m else {
            unreachable!()
        };
        assert_eq!(
            parts,
            &[
                Part::Text("I'll read it. ".into()),
                Part::Tool(ToolLine {
                    id: "t".into(),
                    title: "read: a.rs".into(),
                    done: Some(true)
                }),
                Part::Text("Yes, it does.".into()),
            ]
        );
    }

    #[test]
    fn anchors_read_like_the_video() {
        assert_eq!(
            anchor_label(
                "crates/fff-mcp/src/output.rs",
                Some(121),
                "  fn floor_char_boundary(s: &str, index: usize) -> usize {"
            ),
            "output.rs:121 fn floor_char_boundary(s: &str, index: u…"
        );
        assert_eq!(anchor_label("a/b.rs", Some(7), "   "), "b.rs:7");
    }

    #[test]
    fn only_the_first_question_introduces_the_pr() {
        let rules = "Be blunt.";
        let first = question_prompt(true, "o/r#1", rules, "a.rs:3", "let x = 1;", "why?");
        assert!(
            first.contains("o/r#1")
                && first.contains("never modify")
                && first.contains("Be blunt.")
                && first.ends_with("why?")
        );
        let next = question_prompt(false, "o/r#1", rules, "a.rs:3", "let x = 1;", "and?");
        assert!(!next.contains("Be blunt."));
        assert!(!next.contains("o/r#1") && next.contains("a.rs:3"));
    }
}
