//! How the agent reviews (T-110): how strict it is, how it writes, and the
//! reviewer's own instructions. Rendered into the planning prompt and the
//! first Ask message.

use serde::{Deserialize, Serialize};

/// How hard the agent looks. A PR's importance can raise it (never lower).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strictness {
    /// Only real problems; trivia stays out of the way.
    Gentle,
    #[default]
    Balanced,
    /// Skeptical: edge cases, error handling, tests.
    Strict,
    /// Nothing ships unexamined: security, data loss, concurrency, rollback.
    Critical,
}

impl Strictness {
    pub const ALL: [Strictness; 4] = [
        Strictness::Gentle,
        Strictness::Balanced,
        Strictness::Strict,
        Strictness::Critical,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Strictness::Gentle => "Gentle",
            Strictness::Balanced => "Balanced",
            Strictness::Strict => "Strict",
            Strictness::Critical => "Critical",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|v| v.label().eq_ignore_ascii_case(s.trim()))
    }
}

/// For whom the AI summary and the step instructions are written (user,
/// 2026-12-06): the content stays the same, only the explaining changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Explain {
    /// Someone new to the code or the language: every term explained.
    Plain,
    /// A junior engineer: the default, as the prompt has always written.
    #[default]
    Junior,
    /// A senior engineer who knows the stack: dense and precise.
    Expert,
}

impl Explain {
    pub const ALL: [Explain; 3] = [Explain::Plain, Explain::Junior, Explain::Expert];

    pub fn label(self) -> &'static str {
        match self {
            Explain::Plain => "Plain",
            Explain::Junior => "Junior",
            Explain::Expert => "Expert",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|v| v.label().eq_ignore_ascii_case(s.trim()))
    }

    /// The planning rule for this level; `None` for the default.
    fn rule(self) -> Option<&'static str> {
        match self {
            Explain::Plain => Some(
                "Write the summary and every step instruction for someone new to this codebase and this language: plain words and short sentences; the first time a technical term, API or pattern appears, say in a few words what it is or does; say why the change matters. Stay accurate and professional, and keep every fact, risk and check: simpler words, not less content.",
            ),
            Explain::Junior => None,
            Explain::Expert => Some(
                "Write the summary and every step instruction for a senior engineer who knows this stack: dense and precise, exact technical terms, no explanation of basics; lead with invariants, edge cases and consequences. Keep every fact, risk and check: fewer words, not less content.",
            ),
        }
    }
}

/// A PR's importance, set per PR by the reviewer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Importance {
    #[default]
    Normal,
    Important,
    Critical,
}

impl Importance {
    pub fn label(self) -> &'static str {
        match self {
            Importance::Normal => "Normal",
            Importance::Important => "Important",
            Importance::Critical => "Critical",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "important" => Importance::Important,
            "critical" => Importance::Critical,
            _ => Importance::Normal,
        }
    }

    /// Normal → Important → Critical → Normal.
    pub fn next(self) -> Self {
        match self {
            Importance::Normal => Importance::Important,
            Importance::Important => Importance::Critical,
            Importance::Critical => Importance::Normal,
        }
    }

    /// The least strictness this importance asks for.
    fn floor(self) -> Strictness {
        match self {
            Importance::Normal => Strictness::Gentle,
            Importance::Important => Strictness::Strict,
            Importance::Critical => Strictness::Critical,
        }
    }
}

/// Everything about how the agent reviews.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewStyle {
    pub strictness: Strictness,
    /// Longer answers with reasoning, instead of the short default.
    pub detailed: bool,
    /// The reviewer's own words, passed on as they are.
    pub instructions: String,
    /// For whom the summary and the steps are written.
    pub explain: Explain,
}

impl ReviewStyle {
    /// This style for a PR of `importance`: at least as strict as it asks.
    pub fn for_pr(&self, importance: Importance) -> Self {
        Self {
            strictness: self.strictness.max(importance.floor()),
            ..self.clone()
        }
    }

    /// Extra rules for the planning prompt (empty for the default style).
    pub fn plan_rules(&self) -> String {
        let mut rules = Vec::new();
        match self.strictness {
            Strictness::Gentle => rules.push(
                "Review gently: only point out real bugs. Collapse anything routine generously. At most 3 notes.",
            ),
            Strictness::Balanced => {}
            Strictness::Strict => rules.push(
                "Review strictly and skeptically: look for edge cases, error handling, missing tests and behaviour changes. Collapse only pure formatting, lockfiles and generated code. Up to 8 notes; prefer Risk and Question.",
            ),
            Strictness::Critical => rules.push(
                "This change is critical: assume nothing is safe until shown. Check security, data loss, concurrency, migrations, rollback and every error path. Collapse nothing except lockfiles and generated code. Up to 12 notes; prefer Risk and Question, and name the exact failure.",
            ),
        }
        if let Some(rule) = self.explain.rule() {
            rules.push(rule);
        }
        if !self.instructions.trim().is_empty() {
            rules.push(self.instructions.trim());
        }
        rules.iter().map(|r| format!("- {r}\n")).collect()
    }

    /// How to answer questions in the Ask panel.
    pub fn answer_rules(&self) -> String {
        let mut s = String::from(if self.detailed {
            "Answer in markdown with your reasoning and the relevant code."
        } else {
            "Answer in concise markdown: a few sentences, no preamble."
        });
        s.push_str(match self.strictness {
            Strictness::Gentle => " Be encouraging; mention only real problems.",
            Strictness::Balanced => "",
            Strictness::Strict => " Be skeptical and point out risks and missing tests.",
            Strictness::Critical => {
                " Treat this change as critical: be blunt about every risk, including security, data loss and concurrency."
            }
        });
        if !self.instructions.trim().is_empty() {
            s.push(' ');
            s.push_str(self.instructions.trim());
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn importance_only_raises_strictness() {
        let gentle = ReviewStyle {
            strictness: Strictness::Gentle,
            ..Default::default()
        };
        assert_eq!(
            gentle.for_pr(Importance::Normal).strictness,
            Strictness::Gentle
        );
        assert_eq!(
            gentle.for_pr(Importance::Important).strictness,
            Strictness::Strict
        );
        assert_eq!(
            gentle.for_pr(Importance::Critical).strictness,
            Strictness::Critical
        );
        let critical = ReviewStyle {
            strictness: Strictness::Critical,
            ..Default::default()
        };
        assert_eq!(
            critical.for_pr(Importance::Normal).strictness,
            Strictness::Critical
        );
    }

    #[test]
    fn default_style_adds_nothing_to_the_plan() {
        assert_eq!(ReviewStyle::default().plan_rules(), "");
        let s = ReviewStyle {
            strictness: Strictness::Critical,
            detailed: true,
            instructions: "Write notes in Polish.".into(),
            explain: Explain::Junior,
        };
        let rules = s.plan_rules();
        assert!(rules.contains("critical") && rules.contains("- Write notes in Polish.\n"));
        assert!(s.answer_rules().contains("reasoning"));
    }

    #[test]
    fn the_explain_level_changes_the_plan_rules_only_off_the_default() {
        assert_eq!(Explain::default(), Explain::Junior);
        let at = |explain| {
            ReviewStyle {
                explain,
                ..Default::default()
            }
            .plan_rules()
        };
        assert_eq!(at(Explain::Junior), "");
        assert!(at(Explain::Plain).contains("new to this codebase"));
        assert!(at(Explain::Expert).contains("senior engineer"));
        for e in Explain::ALL {
            assert_eq!(Explain::parse(e.label()), Some(e));
        }
    }

    #[test]
    fn labels_round_trip() {
        for v in Strictness::ALL {
            assert_eq!(Strictness::parse(v.label()), Some(v));
        }
        assert_eq!(Importance::parse("CRITICAL"), Importance::Critical);
        assert_eq!(Importance::parse("whatever"), Importance::Normal);
        assert_eq!(Importance::Critical.next(), Importance::Normal);
    }
}
