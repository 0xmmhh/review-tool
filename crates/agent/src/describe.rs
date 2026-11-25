//! The author's PR description, drafted by the agent on request (T-114).
//! Pure: the prompt and cleaning up the answer; the app runs it over
//! [`crate::acp`] and the author edits the draft before it is saved.

use crate::PlanRequest;
use crate::planning::hunks_section;

/// The prompt for a description of `req`'s change. `current` is the body
/// the PR has now (its facts are kept); `rules` are the user's own words.
pub fn description_prompt(req: &PlanRequest, current: &str, rules: &str) -> String {
    let current = match current.trim() {
        "" => "(empty)".to_string(),
        body => body.to_string(),
    };
    let rules = match rules.trim() {
        "" => String::new(),
        r => format!("- {r}\n"),
    };
    format!(
        r###"You are writing the description of a pull request for its author. You may read files in this repository to understand the change, but never modify, create or delete anything and never run commands that change state.

Title: {title}

The current description (keep every fact, link and issue reference it has):
{current}

The diff, as hunks:
{hunks}
Reply with ONLY the new description in GitHub markdown, no preamble and no code fence around it:
- one short paragraph: what changes and why;
- "## Changes": a bullet list of the notable changes, naming files or modules in backticks;
- "## How to test": the steps or commands a reviewer can run.
- Plain, specific sentences. No marketing words, no emoji, nothing you cannot see in the change.
{rules}"###,
        title = req.pr_title,
        hunks = hunks_section(req),
    )
}

/// The answer without a code fence the agent wrapped it in anyway.
pub fn clean(answer: &str) -> String {
    let t = answer.trim();
    let Some(rest) = t.strip_prefix("```") else {
        return t.to_string();
    };
    // Drop the fence line (with its language tag) and the closing fence.
    let inner = rest.split_once('\n').map_or("", |(_, r)| r);
    inner.trim_end().trim_end_matches("```").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HunkRef;

    #[test]
    fn the_prompt_carries_the_change_and_the_current_body() {
        let req = PlanRequest {
            pr_title: "Drop axios".into(),
            pr_body: String::new(),
            hunks: vec![HunkRef {
                id: "h1".into(),
                path: "package.json".into(),
                diff: "-\"axios\": \"1\"".into(),
            }],
            guidance: String::new(),
        };
        let p = description_prompt(&req, "Fixes #12", "Write in Polish.");
        assert!(p.contains("Drop axios") && p.contains("Fixes #12"));
        assert!(p.contains("### hunk h1 in package.json"));
        assert!(p.contains("- Write in Polish.\n"));
        assert!(description_prompt(&req, " ", "").contains("(empty)"));
    }

    #[test]
    fn fences_are_removed() {
        assert_eq!(
            clean("```markdown\nHello\n\n## Changes\n```\n"),
            "Hello\n\n## Changes"
        );
        assert_eq!(clean("  Plain text \n"), "Plain text");
    }
}
