//! The Comments tab as a timeline (T-115): PR comments and reviews in
//! order, a review's inline comments gathered into one thread per line, and
//! a generated conversation for trying the tab with many comments
//! (`REVIEW_MOCK_COMMENTS=N`, never sent anywhere).

use git::{Entry, EntryKind};

/// One thing on the timeline.
#[derive(Debug, PartialEq)]
pub enum Item<'a> {
    /// A comment on the PR itself.
    Comment(&'a Entry),
    /// A submitted review (its own body may be empty).
    Review(&'a Entry),
    /// Inline comments on one line, oldest first, where the first was.
    Thread {
        path: &'a str,
        line: Option<u32>,
        entries: Vec<&'a Entry>,
    },
}

/// `entries` (oldest first) as timeline items: inline comments on the
/// same `path:line` join the thread their first comment opened.
pub fn timeline(entries: &[Entry]) -> Vec<Item<'_>> {
    let mut items: Vec<Item> = Vec::new();
    for e in entries {
        match &e.kind {
            EntryKind::Comment => items.push(Item::Comment(e)),
            EntryKind::Review { .. } => items.push(Item::Review(e)),
            EntryKind::Inline { path, line, .. } => {
                let open = items.iter_mut().find_map(|it| match it {
                    Item::Thread {
                        path: p,
                        line: l,
                        entries,
                    } if *p == path.as_str() && l == line => Some(entries),
                    _ => None,
                });
                match open {
                    Some(thread) => thread.push(e),
                    None => items.push(Item::Thread {
                        path,
                        line: *line,
                        entries: vec![e],
                    }),
                }
            }
        }
    }
    items
}

/// A made-up conversation of `n` entries: comments, reviews and threads
/// with long markdown, to see the tab under load.
pub fn mock(n: usize) -> Vec<Entry> {
    const PEOPLE: [&str; 4] = ["octocat", "hubot", "monalisa", "defunkt"];
    const BODIES: [&str; 6] = [
        "Looks good overall. One question: why does `evict` run **before** the insert now?",
        "I tried this locally:\n\n```sh\ncargo test -p cache\n```\n\nAll green, but the benchmark got ~4% slower.",
        "Nit: `LazyLock` needs Rust 1.80. Do we pin the toolchain anywhere?\n\n- `rust-toolchain.toml`? \n- CI image?",
        "Agreed with @monalisa. Let's keep the old path behind a flag until the next release, then drop it.",
        "> the eviction order is the part to check\n\nChecked: it removes the oldest entries first, same as before.",
        "",
    ];
    let paths = ["src/cache.rs", "src/clip.rs", "src/legacy.rs"];
    (0..n)
        .map(|i| {
            let kind = match i % 7 {
                3 => EntryKind::Review {
                    state: ["COMMENTED", "CHANGES_REQUESTED", "APPROVED"][i / 7 % 3].into(),
                },
                1 | 2 | 5 => EntryKind::Inline {
                    path: paths[i / 5 % paths.len()].into(),
                    line: Some(10 + (i / 9 % 4) as u32 * 7),
                    id: None,
                },
                _ => EntryKind::Comment,
            };
            let body = match (&kind, BODIES[i % BODIES.len()]) {
                (EntryKind::Comment | EntryKind::Inline { .. }, "") => BODIES[0],
                (_, b) => b,
            };
            Entry {
                author: PEOPLE[i % PEOPLE.len()].into(),
                body: body.into(),
                created_at: format!(
                    "2026-11-{:02}T{:02}:{:02}:00Z",
                    1 + i / 48,
                    i / 2 % 24,
                    i % 60
                ),
                kind,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(kind: EntryKind, body: &str) -> Entry {
        Entry {
            author: "a".into(),
            body: body.into(),
            created_at: String::new(),
            kind,
        }
    }

    fn inline(path: &str, line: u32, body: &str) -> Entry {
        e(
            EntryKind::Inline {
                path: path.into(),
                line: Some(line),
                id: None,
            },
            body,
        )
    }

    #[test]
    fn inline_comments_on_one_line_form_one_thread() {
        let entries = vec![
            e(EntryKind::Comment, "hi"),
            inline("a.rs", 3, "first"),
            e(
                EntryKind::Review {
                    state: "COMMENTED".into(),
                },
                "",
            ),
            inline("b.rs", 3, "other file"),
            inline("a.rs", 3, "reply"),
        ];
        let items = timeline(&entries);
        assert_eq!(items.len(), 4);
        match &items[1] {
            Item::Thread { path, entries, .. } => {
                assert_eq!(*path, "a.rs");
                let bodies: Vec<&str> = entries.iter().map(|e| e.body.as_str()).collect();
                assert_eq!(bodies, ["first", "reply"]);
            }
            other => panic!("expected a thread, got {other:?}"),
        }
        assert!(matches!(items[2], Item::Review(_)));
    }

    #[test]
    fn the_mock_has_every_kind_and_no_empty_comment() {
        let m = mock(60);
        assert_eq!(m.len(), 60);
        assert!(m.iter().any(|e| matches!(e.kind, EntryKind::Review { .. })));
        assert!(m.iter().any(|e| matches!(e.kind, EntryKind::Inline { .. })));
        assert!(
            m.iter()
                .filter(|e| !matches!(e.kind, EntryKind::Review { .. }))
                .all(|e| !e.body.is_empty())
        );
        assert!(timeline(&m).len() < 60);
    }
}
