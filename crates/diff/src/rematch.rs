//! D7: keep approvals when a PR update shifts a hunk without changing it.
//!
//! The canonical [`HunkId`] includes the hunk's start lines, so an edit higher
//! up in the same file gives an unchanged hunk a new id. Each approval also
//! stores the hunk's *content key* (path + normalized lines, no positions).
//! After a re-fetch, an approval whose id is gone moves to the one current
//! hunk with the same content key, if there is exactly one candidate.

use std::collections::{HashMap, HashSet};

use crate::hunk::{Hunk, HunkId, LineKind, sha1_hex};

/// Position-free identity of a hunk: `sha1("{path}|{norm_lines}")`, with the
/// same line normalization as [`crate::hunk_id`].
pub fn content_key(hunk: &Hunk) -> String {
    let mut norm = String::new();
    norm.push_str(&hunk.path);
    norm.push('|');
    let mut first = true;
    for line in hunk.lines.iter().filter(|l| !l.dim) {
        if !first {
            norm.push('\n');
        }
        first = false;
        norm.push(match line.kind {
            LineKind::Context => ' ',
            LineKind::Add => '+',
            LineKind::Del => '-',
        });
        norm.push_str(line.text.trim_end());
    }
    sha1_hex(norm.as_bytes())
}

/// What happens to each stored approval after a re-fetch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rematch {
    /// The id still exists.
    pub kept: Vec<HunkId>,
    /// `(old id, new id)`: the hunk moved but its content is unchanged.
    pub moved: Vec<(HunkId, HunkId)>,
    /// The hunk changed or the match is ambiguous: the approval is reset.
    pub dropped: Vec<HunkId>,
}

/// Decide the fate of `previous` approvals (`(id, content key if stored)`)
/// against the `current` hunks (`(id, content key)`).
///
/// A move needs exactly one current hunk with the key, that hunk must not be
/// approved already (exactly or by another move), and no other orphaned
/// approval may claim the same key. Anything ambiguous is dropped.
pub fn rematch(previous: &[(HunkId, Option<String>)], current: &[(HunkId, String)]) -> Rematch {
    let current_ids: HashSet<&HunkId> = current.iter().map(|(id, _)| id).collect();
    let mut by_key: HashMap<&str, Vec<&HunkId>> = HashMap::new();
    for (id, key) in current {
        by_key.entry(key.as_str()).or_default().push(id);
    }

    let mut out = Rematch::default();
    let mut orphans = Vec::new();
    for (id, key) in previous {
        if current_ids.contains(id) {
            out.kept.push(id.clone());
        } else {
            orphans.push((id, key.as_deref()));
        }
    }

    let mut claims: HashMap<&str, usize> = HashMap::new();
    for (_, key) in &orphans {
        if let Some(key) = key {
            *claims.entry(key).or_default() += 1;
        }
    }
    let mut taken: HashSet<HunkId> = out.kept.iter().cloned().collect();
    for (id, key) in orphans {
        let target = key.and_then(|key| {
            let candidates = by_key.get(key)?;
            (candidates.len() == 1 && claims[key] == 1).then(|| candidates[0])
        });
        match target {
            Some(new) if !taken.contains(new) => {
                taken.insert(new.clone());
                out.moved.push((id.clone(), new.clone()));
            }
            _ => out.dropped.push(id.clone()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_unified_diff;

    fn diff(start: u32) -> String {
        format!(
            "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n\
             @@ -{start},3 +{start},3 @@\n fn a() {{\n-    old();\n+    new();\n }}\n"
        )
    }

    fn pairs(hunks: &[Hunk]) -> Vec<(HunkId, String)> {
        hunks
            .iter()
            .map(|h| (h.id.clone(), content_key(h)))
            .collect()
    }

    #[test]
    fn shifted_hunk_keeps_content_key_but_not_id() {
        let before = parse_unified_diff(&diff(10));
        let after = parse_unified_diff(&diff(14));
        assert_ne!(before[0].id, after[0].id);
        assert_eq!(content_key(&before[0]), content_key(&after[0]));
    }

    #[test]
    fn approval_moves_to_the_shifted_hunk() {
        let before = parse_unified_diff(&diff(10));
        let after = parse_unified_diff(&diff(14));
        let previous = vec![(before[0].id.clone(), Some(content_key(&before[0])))];
        let r = rematch(&previous, &pairs(&after));
        assert_eq!(r.moved, vec![(before[0].id.clone(), after[0].id.clone())]);
        assert!(r.kept.is_empty() && r.dropped.is_empty());
    }

    #[test]
    fn exact_ids_are_kept_and_changed_hunks_dropped() {
        let h = |id: &str| HunkId(id.to_string());
        let previous = vec![
            (h("same"), Some("k1".to_string())),
            (h("changed"), Some("old-content".to_string())),
            (h("legacy"), None),
        ];
        let current = vec![(h("same"), "k1".to_string()), (h("x"), "k2".to_string())];
        let r = rematch(&previous, &current);
        assert_eq!(r.kept, vec![h("same")]);
        assert!(r.moved.is_empty());
        assert_eq!(r.dropped, vec![h("changed"), h("legacy")]);
    }

    #[test]
    fn ambiguous_matches_are_dropped() {
        let h = |id: &str| HunkId(id.to_string());
        // Two current hunks share the key: which one was approved is unknown.
        let r = rematch(
            &[(h("a"), Some("k".into()))],
            &[(h("x"), "k".into()), (h("y"), "k".into())],
        );
        assert_eq!(r.dropped, vec![h("a")]);
        // Two orphans claim one key.
        let r = rematch(
            &[(h("a"), Some("k".into())), (h("b"), Some("k".into()))],
            &[(h("x"), "k".into())],
        );
        assert_eq!(r.dropped, vec![h("a"), h("b")]);
        // The target is already approved by its exact id.
        let r = rematch(
            &[(h("x"), Some("k".into())), (h("a"), Some("k".into()))],
            &[(h("x"), "k".into())],
        );
        assert_eq!(r.kept, vec![h("x")]);
        assert_eq!(r.dropped, vec![h("a")]);
    }
}
