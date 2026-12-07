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
            EntryKind::Inline {
                path,
                line,
                id,
                reply_to,
                ..
            } => {
                // A reply joins the thread of the comment it answers. A
                // comment with an id of its own, not a reply, opens a thread.
                // Without ids (old caches, the mock): the same path and line.
                let open = items.iter_mut().find_map(|it| match it {
                    Item::Thread {
                        path: p,
                        line: l,
                        entries,
                    } if match (reply_to, id) {
                        (Some(parent), _) => entries.iter().any(
                            |x| matches!(&x.kind, EntryKind::Inline { id: Some(i), .. } if i == parent),
                        ),
                        (None, Some(_)) => false,
                        (None, None) => *p == path.as_str() && l == line,
                    } =>
                    {
                        Some(entries)
                    }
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

/// One line of a diff hunk, as shown under a review comment.
#[derive(Debug, PartialEq, Eq)]
pub struct HunkLine {
    pub old: Option<u32>,
    pub new: Option<u32>,
    /// `' '` context, `'+'` added, `'-'` removed.
    pub sign: char,
    pub text: String,
}

/// The last `n` lines of `hunk` (GitHub's `diff_hunk`), numbered from its
/// `@@ -old,len +new,len @@` header. GitHub shows the end of the hunk, where
/// the comment is. `None` when the hunk has no header.
pub fn hunk_tail(hunk: &str, n: usize) -> Option<Vec<HunkLine>> {
    let mut lines = hunk.lines();
    let header = lines.next()?.strip_prefix("@@ -")?;
    let (old, rest) = header.split_once(" +")?;
    let start = |s: &str| s.split([',', ' ']).next()?.parse::<u32>().ok();
    let (mut o, mut w) = (start(old)?, start(rest)?);
    let mut out = Vec::new();
    for l in lines {
        let (sign, text) = match l.chars().next() {
            Some(c @ ('+' | '-' | ' ')) => (c, &l[1..]),
            // `\ No newline at end of file`, or a blank context line.
            Some('\\') => continue,
            _ => (' ', l),
        };
        let line = match sign {
            '+' => HunkLine {
                old: None,
                new: Some(w),
                sign,
                text: text.into(),
            },
            '-' => HunkLine {
                old: Some(o),
                new: None,
                sign,
                text: text.into(),
            },
            _ => HunkLine {
                old: Some(o),
                new: Some(w),
                sign,
                text: text.into(),
            },
        };
        match sign {
            '+' => w += 1,
            '-' => o += 1,
            _ => {
                o += 1;
                w += 1;
            }
        }
        out.push(line);
    }
    let from = out.len().saturating_sub(n);
    Some(out.split_off(from))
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
                    // No ids: the mock's comments on one line make one
                    // thread (matched by path and line).
                    id: None,
                    reply_to: None,
                    side: Some("RIGHT".into()),
                    diff_hunk: Some(
                        "@@ -8,4 +8,5 @@ impl Cache\n     fn evict(&mut self) {\n-        self.map.clear();\n+        self.map.retain(|_, v| v.fresh());\n+        self.len = self.map.len();\n     }"
                            .into(),
                    ),
                },
                _ => EntryKind::Comment,
            };
            let body = match (&kind, BODIES[i % BODIES.len()]) {
                (EntryKind::Comment | EntryKind::Inline { .. }, "") => BODIES[0],
                (_, b) => b,
            };
            Entry {
                id: Some(9000 + i as u64),
                // `hubot` plays a bot, so bot threads show up in the mock.
                bot: PEOPLE[i % PEOPLE.len()] == "hubot",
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
            id: None,
            bot: false,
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
                reply_to: None,
                diff_hunk: None,
                side: None,
            },
            body,
        )
    }

    fn api(id: u64, reply_to: Option<u64>, line: Option<u32>) -> Entry {
        e(
            EntryKind::Inline {
                path: "a.rs".into(),
                line,
                id: Some(id),
                reply_to,
                diff_hunk: None,
                side: None,
            },
            "x",
        )
    }

    #[test]
    fn replies_join_their_thread_and_other_comments_start_their_own() {
        // Two threads on one line, and two unrelated outdated comments in a file.
        let entries = vec![
            api(1, None, Some(3)),
            api(2, None, Some(3)),
            api(3, Some(1), Some(3)),
            api(4, None, None),
            api(5, None, None),
        ];
        let sizes: Vec<usize> = timeline(&entries)
            .iter()
            .map(|i| match i {
                Item::Thread { entries, .. } => entries.len(),
                _ => 0,
            })
            .collect();
        assert_eq!(sizes, [2, 1, 1, 1]);
    }

    #[test]
    fn the_tail_of_a_hunk_is_numbered_from_its_header() {
        let hunk = "@@ -10,3 +20,4 @@ fn f()\n a\n-b\n+c\n+d\n\\ No newline at end of file";
        let tail = hunk_tail(hunk, 3).unwrap();
        let shown: Vec<(Option<u32>, Option<u32>, char, &str)> = tail
            .iter()
            .map(|l| (l.old, l.new, l.sign, l.text.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (Some(11), None, '-', "b"),
                (None, Some(21), '+', "c"),
                (None, Some(22), '+', "d"),
            ]
        );
        assert_eq!(hunk_tail("no header", 3), None);
        assert_eq!(hunk_tail("@@ -1 +1 @@\n x", 4).unwrap().len(), 1);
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
