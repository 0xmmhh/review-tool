//! PR descriptions as simple blocks (v1-02): paragraphs, headings, bullet
//! lists, code blocks, rules and quotes, with bold/italic/code/link runs.
//! Pure parsing (pulldown-cmark); `view.rs` draws the blocks.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// Inline style of one run of text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
}

/// A run of text with one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

/// The cells of one table row.
type Cells = Vec<Vec<Run>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        runs: Vec<Run>,
    },
    Paragraph(Vec<Run>),
    /// One list item; `depth` 0 is top level. `ordinal` for numbered lists.
    Item {
        depth: usize,
        ordinal: Option<u64>,
        runs: Vec<Run>,
    },
    Code(String),
    Quote(Vec<Run>),
    Rule,
    /// A GFM table: the header cells and the body rows (T-124).
    Table {
        header: Vec<Vec<Run>>,
        rows: Vec<Vec<Vec<Run>>>,
    },
}

/// Plain text of runs.
pub fn plain(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

/// The body's prose as one line of plain text, for the sidebar's
/// description excerpt (v1-03). Code blocks and rules are skipped.
pub fn excerpt(src: &str) -> String {
    let text: Vec<String> = parse(src)
        .iter()
        .filter_map(|b| match b {
            Block::Heading { runs, .. }
            | Block::Paragraph(runs)
            | Block::Item { runs, .. }
            | Block::Quote(runs) => Some(plain(runs)),
            Block::Code(_) | Block::Rule | Block::Table { .. } => None,
        })
        .collect();
    text.join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse GitHub-flavored markdown into blocks. HTML is dropped (GitHub PR
/// bodies often carry `<!-- -->` comments and bot `<details>` tags).
pub fn parse(src: &str) -> Vec<Block> {
    // Bodies written through a shell (`gh pr create --body "…"`) often carry
    // escaped backticks; GitHub shows them literally, but they were meant as
    // code, so read them as code.
    let src = &src.replace("\\`", "`");
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_TABLES);
    let mut blocks = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut style = Style::default();
    // Stack of open lists: next ordinal (None = bullets).
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut item_ordinal: Option<u64> = None;
    let mut in_item = false;
    let mut heading: Option<u8> = None;
    let mut quote = 0usize;
    let mut code: Option<String> = None;
    // The open table: header cells, body rows, and the row being read.
    let mut table: Option<(Cells, Vec<Cells>)> = None;
    let mut row: Cells = Vec::new();

    let flush = |runs: &mut Vec<Run>,
                 blocks: &mut Vec<Block>,
                 heading: Option<u8>,
                 in_item: bool,
                 depth: usize,
                 ordinal: Option<u64>,
                 quote: bool| {
        // Trim the edges of the paragraph, keep inner spacing.
        while runs.first().is_some_and(|r| r.text.trim().is_empty()) {
            runs.remove(0);
        }
        while runs.last().is_some_and(|r| r.text.trim().is_empty()) {
            runs.pop();
        }
        if runs.is_empty() {
            return;
        }
        let taken = std::mem::take(runs);
        blocks.push(if let Some(level) = heading {
            Block::Heading { level, runs: taken }
        } else if in_item {
            Block::Item {
                depth,
                ordinal,
                runs: taken,
            }
        } else if quote {
            Block::Quote(taken)
        } else {
            Block::Paragraph(taken)
        });
    };

    for event in Parser::new_ext(src, opts) {
        let depth = lists.len().saturating_sub(1);
        match event {
            Event::Start(Tag::Heading { level, .. }) => heading = Some(level as u8),
            Event::End(TagEnd::Heading(_)) => {
                flush(&mut runs, &mut blocks, heading, false, 0, None, false);
                heading = None;
            }
            Event::Start(Tag::List(first)) => {
                // A sub-list starts: emit the parent item's text first.
                if in_item {
                    flush(
                        &mut runs,
                        &mut blocks,
                        None,
                        true,
                        depth,
                        item_ordinal,
                        false,
                    );
                }
                lists.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                in_item = !lists.is_empty();
            }
            Event::Start(Tag::Item) => {
                in_item = true;
                item_ordinal = lists.last().copied().flatten();
                if let Some(Some(n)) = lists.last_mut() {
                    *n += 1;
                }
            }
            Event::End(TagEnd::Item) => {
                flush(
                    &mut runs,
                    &mut blocks,
                    None,
                    true,
                    depth,
                    item_ordinal,
                    false,
                );
            }
            Event::End(TagEnd::Paragraph) => {
                if !in_item {
                    flush(&mut runs, &mut blocks, None, false, 0, None, quote > 0);
                } else {
                    // Separate paragraphs inside one item.
                    runs.push(Run {
                        text: " ".into(),
                        style: Style::default(),
                    });
                }
            }
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote = quote.saturating_sub(1),
            Event::Start(Tag::CodeBlock(_)) => code = Some(String::new()),
            Event::End(TagEnd::CodeBlock) => {
                if let Some(c) = code.take() {
                    blocks.push(Block::Code(c.trim_end().to_string()));
                }
            }
            Event::Start(Tag::Strong) => style.bold = true,
            Event::End(TagEnd::Strong) => style.bold = false,
            Event::Start(Tag::Emphasis) => style.italic = true,
            Event::End(TagEnd::Emphasis) => style.italic = false,
            Event::Start(Tag::Link { .. }) => style.link = true,
            Event::End(TagEnd::Link) => style.link = false,
            Event::Text(t) => match &mut code {
                Some(c) => c.push_str(&t),
                None => runs.push(Run {
                    text: t.to_string(),
                    style,
                }),
            },
            Event::Code(t) => runs.push(Run {
                text: t.to_string(),
                style: Style {
                    code: true,
                    ..style
                },
            }),
            Event::SoftBreak | Event::HardBreak => runs.push(Run {
                text: " ".into(),
                style,
            }),
            Event::TaskListMarker(done) => runs.push(Run {
                text: if done { "☑ " } else { "☐ " }.into(),
                style,
            }),
            Event::Rule => blocks.push(Block::Rule),
            Event::Start(Tag::Table(_)) => table = Some((Vec::new(), Vec::new())),
            Event::Start(Tag::TableCell) => runs.clear(),
            Event::End(TagEnd::TableCell) => row.push(std::mem::take(&mut runs)),
            Event::End(TagEnd::TableHead) => {
                if let Some((header, _)) = table.as_mut() {
                    *header = std::mem::take(&mut row);
                }
            }
            Event::End(TagEnd::TableRow) => {
                if let Some((_, rows)) = table.as_mut() {
                    rows.push(std::mem::take(&mut row));
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some((header, rows)) = table.take() {
                    blocks.push(Block::Table { header, rows });
                }
            }
            _ => {}
        }
    }
    flush(&mut runs, &mut blocks, heading, in_item, 0, None, false);
    blocks
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_table_becomes_header_and_rows() {
        let b = parse("| a | b |\n|---|---|\n| 1 | `x` |\n| 2 | y |\n");
        let Block::Table { header, rows } = &b[0] else {
            panic!("expected a table, got {b:?}");
        };
        assert_eq!(plain(&header[0]), "a");
        assert_eq!(plain(&header[1]), "b");
        assert_eq!(rows.len(), 2);
        assert_eq!(plain(&rows[0][1]), "x");
        assert!(rows[0][1][0].style.code);
        assert_eq!(plain(&rows[1][0]), "2");
        // A table is not prose: the sidebar excerpt skips it.
        assert_eq!(excerpt("intro\n\n| a |\n|---|\n| 1 |\n"), "intro");
    }

    use super::*;

    #[test]
    fn paragraphs_headings_and_inline_styles() {
        let b = parse(
            "# Summary\n\nUse `LazyLock` for **speed**, see [docs](x).\n\nSecond line\ncontinues.\n",
        );
        assert_eq!(b.len(), 3);
        assert!(matches!(&b[0], Block::Heading { level: 1, runs } if plain(runs) == "Summary"));
        let Block::Paragraph(runs) = &b[1] else {
            panic!("{b:?}")
        };
        assert_eq!(plain(runs), "Use LazyLock for speed, see docs.");
        assert!(runs.iter().any(|r| r.style.code && r.text == "LazyLock"));
        assert!(runs.iter().any(|r| r.style.bold && r.text == "speed"));
        assert!(runs.iter().any(|r| r.style.link && r.text == "docs"));
        assert!(matches!(&b[2], Block::Paragraph(r) if plain(r) == "Second line continues."));
    }

    #[test]
    fn nested_and_numbered_lists() {
        let b = parse("Validation:\n\n- one\n- two\n  - nested\n\n1. first\n2. second\n");
        let items: Vec<(usize, Option<u64>, String)> = b
            .iter()
            .filter_map(|x| match x {
                Block::Item {
                    depth,
                    ordinal,
                    runs,
                } => Some((*depth, *ordinal, plain(runs))),
                _ => None,
            })
            .collect();
        assert_eq!(
            items,
            vec![
                (0, None, "one".into()),
                (0, None, "two".into()),
                (1, None, "nested".into()),
                (0, Some(1), "first".into()),
                (0, Some(2), "second".into()),
            ]
        );
    }

    #[test]
    fn excerpt_is_the_prose_on_one_line() {
        let src = "<!-- bot -->\n## Summary\n\nUpdate the **pinned**\ncompiler.\n\n```sh\nmake\n```\n\n- keep `x`\n";
        assert_eq!(excerpt(src), "Summary Update the pinned compiler. keep x");
        assert_eq!(excerpt("   "), "");
    }

    #[test]
    fn escaped_backticks_are_code() {
        let blocks = parse("In the new look (\\`--new-ui\\`) it plays.");
        let Block::Paragraph(runs) = &blocks[0] else {
            panic!("{blocks:?}")
        };
        assert!(runs.iter().any(|r| r.style.code && r.text == "--new-ui"));
        assert!(!plain(runs).contains('`'));
    }

    #[test]
    fn code_blocks_rules_quotes_and_html_comments() {
        let b = parse("<!-- bot -->\n```rust\nfn a() {}\n```\n\n---\n\n> quoted\n");
        assert_eq!(b[0], Block::Code("fn a() {}".into()));
        assert_eq!(b[1], Block::Rule);
        assert!(matches!(&b[2], Block::Quote(r) if plain(r) == "quoted"));
        assert!(parse("").is_empty());
    }
}
