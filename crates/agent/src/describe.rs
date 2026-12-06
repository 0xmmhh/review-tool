//! The author's PR description, drafted by the agent on request (T-114).
//! Pure: the prompt and cleaning up the answer; the app runs it over
//! [`crate::acp`] and the author edits the draft before it is saved.

use crate::PlanRequest;
use crate::planning::hunks_section;

/// How long and how structured the description is (a setting, T-115).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DescStyle {
    /// A paragraph and a few bullets.
    Short,
    #[default]
    Standard,
    /// Motivation, changes by area, risks, testing.
    Detailed,
}

impl DescStyle {
    pub const ALL: [DescStyle; 3] = [DescStyle::Short, DescStyle::Standard, DescStyle::Detailed];

    pub fn label(self) -> &'static str {
        match self {
            DescStyle::Short => "Short",
            DescStyle::Standard => "Standard",
            DescStyle::Detailed => "Detailed",
        }
    }

    pub fn parse(s: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|v| v.label().eq_ignore_ascii_case(s.trim()))
            .unwrap_or_default()
    }

    /// The shape the agent is asked for.
    fn shape(self) -> &'static str {
        match self {
            DescStyle::Short => {
                "- one short paragraph: what changes and why;\n- then at most 5 bullets of the notable changes, naming files or modules in backticks. No headings."
            }
            DescStyle::Standard => {
                "- one short paragraph: what changes and why;\n- \"## Changes\": a bullet list of the notable changes, naming files or modules in backticks;\n- \"## How to test\": the steps or commands a reviewer can run."
            }
            DescStyle::Detailed => {
                "- a paragraph on the motivation: the problem and why this approach;\n- \"## Changes\": bullets grouped by area, naming files or modules in backticks;\n- \"## Risks\": what could break, migrations, compatibility, rollback;\n- \"## How to test\": the steps or commands a reviewer can run."
            }
        }
    }
}

/// The prompt for a description of `req`'s change. `current` is the body
/// the PR has now (its facts are kept); `rules` are the user's own words.
pub fn description_prompt(
    req: &PlanRequest,
    current: &str,
    style: DescStyle,
    rules: &str,
) -> String {
    let current = match current.trim() {
        "" => "(empty)".to_string(),
        body => body.to_string(),
    };
    let rules: String = rules
        .lines()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| format!("- {r}\n"))
        .collect();
    format!(
        r###"You are writing the description of a pull request for its author. You may read files in this repository to understand the change, but never modify, create or delete anything and never run commands that change state. {rule}

{data}

Reply with ONLY the new description in GitHub markdown, no preamble and no code fence around it:
{shape}
- Plain, specific sentences. No marketing words, no emoji, nothing you cannot see in the change.
{rules}"###,
        rule = crate::planning::DATA_RULE,
        data = crate::planning::pr_data(&format!(
            "Title: {}\n\nThe current description (keep every fact, link and issue reference it has):\n{current}\n\nThe diff, as hunks:\n{}",
            req.pr_title,
            hunks_section(req)
        )),
        shape = style.shape(),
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
        let p = description_prompt(
            &req,
            "Fixes #12",
            DescStyle::Standard,
            "Write in Polish.\n\nUse our template.",
        );
        assert!(p.contains("Drop axios") && p.contains("Fixes #12"));
        assert!(p.contains("### hunk h1 in package.json"));
        assert!(p.contains("- Write in Polish.\n- Use our template.\n"));
        assert!(p.contains("## How to test"));
        let short = description_prompt(&req, " ", DescStyle::Short, "");
        assert!(short.contains("(empty)") && short.contains("No headings"));
        assert!(description_prompt(&req, "", DescStyle::Detailed, "").contains("## Risks"));
        assert_eq!(DescStyle::parse("detailed"), DescStyle::Detailed);
        assert_eq!(DescStyle::parse("?"), DescStyle::Standard);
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
