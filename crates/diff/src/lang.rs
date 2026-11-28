//! Language detection, tree-sitter parsing, syntax highlights and leaf tokens.
//!
//! Each [`ParsedFile`] owns the source text and one tree-sitter tree. Highlight
//! spans are computed lazily on first use and cached; [`ParsedFile::line_tokens`]
//! walks the tree directly.

use std::ops::Range;
use std::sync::OnceLock;

use shell::SyntaxRole;
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

/// Languages with a bundled tree-sitter grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    Python,
    Go,
    Bash,
    Json,
    Toml,
    CSharp,
}

impl Lang {
    /// Language of a path by its file extension (case-insensitive).
    ///
    /// Only the last path segment is considered and no extension means no
    /// language, so `Cargo.lock` and `README` are both `None`.
    pub fn from_path(path: &str) -> Option<Lang> {
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let (_, extension) = file.rsplit_once('.')?;
        Some(match extension.to_ascii_lowercase().as_str() {
            "rs" => Lang::Rust,
            "ts" | "mts" | "cts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "py" | "pyi" => Lang::Python,
            "go" => Lang::Go,
            "sh" | "bash" | "zsh" => Lang::Bash,
            "json" => Lang::Json,
            "toml" => Lang::Toml,
            "cs" => Lang::CSharp,
            _ => return None,
        })
    }

    /// Stable lowercase name, also used as the highlight configuration name.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "rust",
            Lang::TypeScript => "typescript",
            Lang::Tsx => "tsx",
            Lang::JavaScript => "javascript",
            Lang::Python => "python",
            Lang::Go => "go",
            Lang::Bash => "bash",
            Lang::Json => "json",
            Lang::Toml => "toml",
            Lang::CSharp => "csharp",
        }
    }
}

/// A highlighted byte range within one line, `end` exclusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledSpan {
    pub start: usize,
    pub end: usize,
    pub role: SyntaxRole,
}

/// One parsed source file: source text, tree, and lazily computed highlights.
pub struct ParsedFile {
    lang: Lang,
    source: String,
    line_starts: Vec<usize>,
    tree: tree_sitter::Tree,
    highlights: OnceLock<Vec<Vec<StyledSpan>>>,
}

impl ParsedFile {
    /// Parse `source` with the grammar for `lang`.
    ///
    /// Returns `None` only when a tree cannot be produced at all; syntax errors
    /// still yield a tree with error nodes.
    pub fn parse(lang: Lang, source: &str) -> Option<ParsedFile> {
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&language(lang)).ok()?;
        let tree = parser.parse(source, None)?;
        Some(ParsedFile {
            lang,
            line_starts: line_starts(source),
            source: source.to_owned(),
            tree,
            highlights: OnceLock::new(),
        })
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// Number of lines. A trailing newline does not add an empty line.
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Text of 0-based `line` without the trailing `\n` and `\r`.
    ///
    /// An out-of-range line yields an empty string.
    pub fn line(&self, line: usize) -> &str {
        let Some(&start) = self.line_starts.get(line) else {
            return "";
        };
        &self.source[start..self.line_end(line)]
    }

    /// Per-line highlight spans, computed once and cached.
    ///
    /// Spans are sorted and non-overlapping. Unstyled text has no span (callers
    /// treat it as [`SyntaxRole::Plain`]).
    pub fn highlights(&self) -> &[Vec<StyledSpan>] {
        self.highlights.get_or_init(|| self.compute_highlights())
    }

    /// Byte ranges (line-relative) of leaf tokens intersecting 0-based `line`,
    /// clipped to the line, sorted, without whitespace-only ranges.
    ///
    /// A token is a node that has no named children. Hidden grammar rules are
    /// inlined and therefore not nodes, so this also covers the body of a Rust
    /// block comment (whose only children are its `/*` and `*/` delimiters).
    pub fn line_tokens(&self, line: usize) -> Vec<Range<usize>> {
        let Some(&line_start) = self.line_starts.get(line) else {
            return Vec::new();
        };
        let line_end = self.line_end(line);
        if line_start == line_end {
            return Vec::new();
        }

        let mut tokens = Vec::new();
        self.collect_tokens(self.tree.root_node(), line_start, line_end, &mut tokens);
        tokens
    }

    /// Visits only the children that overlap `[line_start, line_end)`: it jumps to the
    /// first overlapping child by byte offset and stops at the first child past the line,
    /// so cost is O(depth × log siblings + tokens on the line), not O(file).
    fn collect_tokens(
        &self,
        node: tree_sitter::Node<'_>,
        line_start: usize,
        line_end: usize,
        tokens: &mut Vec<Range<usize>>,
    ) {
        if node.named_child_count() == 0 {
            let start = node.start_byte().max(line_start);
            let end = node.end_byte().min(line_end);
            if start < end && !self.source[start..end].trim().is_empty() {
                tokens.push(start - line_start..end - line_start);
            }
            return;
        }
        let mut cursor = node.walk();
        if cursor.goto_first_child_for_byte(line_start).is_none() {
            return;
        }
        loop {
            let child = cursor.node();
            if child.start_byte() >= line_end {
                break;
            }
            if child.end_byte() > line_start {
                self.collect_tokens(child, line_start, line_end, tokens);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }

    /// Root node, for scope detection.
    pub fn root(&self) -> tree_sitter::Node<'_> {
        self.tree.root_node()
    }

    /// Byte offset one past the last content byte of `line`, excluding the
    /// trailing `\r\n`/`\n`.
    fn line_end(&self, line: usize) -> usize {
        let start = self.line_starts[line];
        let mut end = self
            .line_starts
            .get(line + 1)
            .copied()
            .unwrap_or(self.source.len());
        while end > start && matches!(self.source.as_bytes()[end - 1], b'\n' | b'\r') {
            end -= 1;
        }
        end
    }

    /// Index of the line containing `byte` (`byte < source.len()`).
    fn line_index(&self, byte: usize) -> usize {
        self.line_starts
            .partition_point(|&start| start <= byte)
            .saturating_sub(1)
    }

    fn compute_highlights(&self) -> Vec<Vec<StyledSpan>> {
        let mut lines = vec![Vec::new(); self.line_count()];
        let Some(config) = config(self.lang) else {
            return lines;
        };
        let mut highlighter = Highlighter::new();
        let events =
            match highlighter.highlight(config, self.source.as_bytes(), None, None, |_| None) {
                Ok(events) => events,
                Err(_) => return lines,
            };

        let mut stack: Vec<SyntaxRole> = Vec::new();
        for event in events {
            match event {
                Ok(HighlightEvent::HighlightStart(highlight)) => {
                    let role = CAPTURES
                        .get(highlight.0)
                        .map_or(SyntaxRole::Plain, |(_, role)| *role);
                    stack.push(role);
                }
                Ok(HighlightEvent::HighlightEnd) => {
                    stack.pop();
                }
                Ok(HighlightEvent::Source { start, end }) => {
                    let Some(&role) = stack.last() else {
                        continue;
                    };
                    if role == SyntaxRole::Plain || start >= end {
                        continue;
                    }
                    self.push_spans(&mut lines, start, end, role);
                }
                Err(_) => return vec![Vec::new(); self.line_count()],
            }
        }
        lines
    }

    /// Split the source range `start..end` at line boundaries and append one
    /// line-relative span per touched line.
    fn push_spans(
        &self,
        lines: &mut [Vec<StyledSpan>],
        start: usize,
        end: usize,
        role: SyntaxRole,
    ) {
        let first = self.line_index(start);
        let last = self.line_index(end - 1);
        for (line, line_spans) in lines.iter_mut().enumerate().take(last + 1).skip(first) {
            let line_start = self.line_starts[line];
            let span_start = start.max(line_start);
            let span_end = end.min(self.line_end(line));
            if span_start >= span_end {
                continue;
            }
            push_span(
                line_spans,
                StyledSpan {
                    start: span_start - line_start,
                    end: span_end - line_start,
                    role,
                },
            );
        }
    }
}

/// Append `span`, merging it into the previous span when they are adjacent and
/// share the same role. Zero-length spans are dropped.
fn push_span(spans: &mut Vec<StyledSpan>, span: StyledSpan) {
    if span.start >= span.end {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.end == span.start
        && last.role == span.role
    {
        last.end = span.end;
        return;
    }
    spans.push(span);
}

/// Byte offset of the start of every line. A trailing newline does not start an
/// extra line; an empty source has one empty line.
fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (i, byte) in source.bytes().enumerate() {
        if byte == b'\n' && i + 1 < source.len() {
            starts.push(i + 1);
        }
    }
    starts
}

fn language(lang: Lang) -> tree_sitter::Language {
    match lang {
        Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
        Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
        Lang::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
        Lang::Python => tree_sitter_python::LANGUAGE.into(),
        Lang::Go => tree_sitter_go::LANGUAGE.into(),
        Lang::Bash => tree_sitter_bash::LANGUAGE.into(),
        Lang::Json => tree_sitter_json::LANGUAGE.into(),
        Lang::Toml => tree_sitter_toml_ng::LANGUAGE.into(),
        Lang::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
    }
}

/// Capture names, in the order passed to [`HighlightConfiguration::configure`].
/// The index into this list is the [`tree_sitter_highlight::Highlight`] value.
const CAPTURES: [(&str, SyntaxRole); 29] = [
    ("comment", SyntaxRole::Comment),
    ("keyword", SyntaxRole::Keyword),
    ("string.special", SyntaxRole::String),
    ("string", SyntaxRole::String),
    ("escape", SyntaxRole::Escape),
    ("number", SyntaxRole::Number),
    ("boolean", SyntaxRole::Boolean),
    ("constant.builtin", SyntaxRole::Boolean),
    ("type.builtin", SyntaxRole::TypeBuiltin),
    ("type", SyntaxRole::TypeName),
    ("constructor", SyntaxRole::Constructor),
    ("function.builtin", SyntaxRole::FunctionBuiltin),
    ("function.macro", SyntaxRole::Macro),
    ("function.method", SyntaxRole::Function),
    ("function", SyntaxRole::Function),
    ("property", SyntaxRole::Property),
    ("constant", SyntaxRole::Constant),
    ("variable.builtin", SyntaxRole::VariableSpecial),
    ("variable.parameter", SyntaxRole::Parameter),
    ("variable", SyntaxRole::Variable),
    ("operator", SyntaxRole::Operator),
    ("punctuation.bracket", SyntaxRole::Punctuation),
    ("punctuation.delimiter", SyntaxRole::Punctuation),
    ("punctuation.special", SyntaxRole::Punctuation),
    ("punctuation", SyntaxRole::Punctuation),
    ("tag", SyntaxRole::Tag),
    ("attribute", SyntaxRole::Attribute),
    ("label", SyntaxRole::Label),
    ("embedded", SyntaxRole::Plain),
];

/// Initially `None`, then either `Some(config)` or `None` when the grammar's
/// query could not be compiled.
type ConfigCell = OnceLock<Option<HighlightConfiguration>>;

/// Highlight configuration for `lang`, built once per language.
fn config(lang: Lang) -> Option<&'static HighlightConfiguration> {
    static RUST: ConfigCell = OnceLock::new();
    static TYPESCRIPT: ConfigCell = OnceLock::new();
    static TSX: ConfigCell = OnceLock::new();
    static JAVASCRIPT: ConfigCell = OnceLock::new();
    static PYTHON: ConfigCell = OnceLock::new();
    static GO: ConfigCell = OnceLock::new();
    static BASH: ConfigCell = OnceLock::new();
    static JSON: ConfigCell = OnceLock::new();
    static TOML: ConfigCell = OnceLock::new();
    static CSHARP: ConfigCell = OnceLock::new();

    let cell = match lang {
        Lang::Rust => &RUST,
        Lang::TypeScript => &TYPESCRIPT,
        Lang::Tsx => &TSX,
        Lang::JavaScript => &JAVASCRIPT,
        Lang::Python => &PYTHON,
        Lang::Go => &GO,
        Lang::Bash => &BASH,
        Lang::Json => &JSON,
        Lang::Toml => &TOML,
        Lang::CSharp => &CSHARP,
    };
    cell.get_or_init(|| build_config(lang)).as_ref()
}

fn build_config(lang: Lang) -> Option<HighlightConfiguration> {
    let javascript = tree_sitter_javascript::HIGHLIGHT_QUERY;
    let highlights = match lang {
        // The TypeScript query only adds TS-specific patterns, so the
        // JavaScript query has to come first.
        Lang::TypeScript | Lang::Tsx => {
            format!("{javascript}\n{}", tree_sitter_typescript::HIGHLIGHTS_QUERY)
        }
        Lang::Rust => tree_sitter_rust::HIGHLIGHTS_QUERY.to_owned(),
        Lang::JavaScript => javascript.to_owned(),
        Lang::Python => tree_sitter_python::HIGHLIGHTS_QUERY.to_owned(),
        Lang::Go => tree_sitter_go::HIGHLIGHTS_QUERY.to_owned(),
        Lang::Bash => tree_sitter_bash::HIGHLIGHT_QUERY.to_owned(),
        Lang::Json => tree_sitter_json::HIGHLIGHTS_QUERY.to_owned(),
        Lang::Toml => tree_sitter_toml_ng::HIGHLIGHTS_QUERY.to_owned(),
        Lang::CSharp => tree_sitter_c_sharp::HIGHLIGHTS_QUERY.to_owned(),
    };
    let mut config =
        HighlightConfiguration::new(language(lang), lang.name(), &highlights, "", "").ok()?;
    config.configure(&CAPTURES.map(|(name, _)| name));
    Some(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(file: &ParsedFile, line: usize) -> Vec<&str> {
        file.line_tokens(line)
            .into_iter()
            .map(|range| &file.line(line)[range])
            .collect()
    }

    fn roles_of(file: &ParsedFile, line: usize, text: &str) -> Vec<SyntaxRole> {
        file.highlights()[line]
            .iter()
            .filter(|span| &file.line(line)[span.start..span.end] == text)
            .map(|span| span.role)
            .collect()
    }

    fn assert_role(file: &ParsedFile, line: usize, text: &str, role: SyntaxRole) {
        let roles = roles_of(file, line, text);
        assert!(
            roles.contains(&role),
            "expected {text:?} on line {line} to be {role:?}, got {roles:?} \
             (spans: {:?})",
            file.highlights()[line]
        );
    }

    #[test]
    fn from_path_uses_last_segment_extension() {
        assert_eq!(Lang::from_path("src/a/Foo.RS"), Some(Lang::Rust));
        assert_eq!(Lang::from_path("x.tsx"), Some(Lang::Tsx));
        assert_eq!(Lang::from_path("README"), None);
        assert_eq!(Lang::from_path("a.lock"), None);
        assert_eq!(Lang::from_path("Cargo.lock"), None);
        assert_eq!(Lang::from_path("dir.with.dots/file"), None);
        assert_eq!(
            Lang::from_path("C:\\work\\lib\\main.py"),
            Some(Lang::Python)
        );
    }

    #[test]
    fn csharp_is_highlighted() {
        let src = "using System;\n\nnamespace App {\n  public class Foo {\n    // note\n    public int Run(string s) { return 42; }\n  }\n}\n";
        let file = ParsedFile::parse(Lang::CSharp, src).expect("parses");
        assert_role(&file, 0, "using", SyntaxRole::Keyword);
        assert_role(&file, 3, "class", SyntaxRole::Keyword);
        assert_role(&file, 4, "// note", SyntaxRole::Comment);
        assert_role(&file, 5, "42", SyntaxRole::Number);
    }

    #[test]
    fn every_extension_maps_to_its_language() {
        let cases = [
            ("a.rs", Lang::Rust),
            ("a.ts", Lang::TypeScript),
            ("a.mts", Lang::TypeScript),
            ("a.cts", Lang::TypeScript),
            ("a.tsx", Lang::Tsx),
            ("a.js", Lang::JavaScript),
            ("a.mjs", Lang::JavaScript),
            ("a.cjs", Lang::JavaScript),
            ("a.jsx", Lang::JavaScript),
            ("a.py", Lang::Python),
            ("a.pyi", Lang::Python),
            ("a.go", Lang::Go),
            ("a.sh", Lang::Bash),
            ("a.bash", Lang::Bash),
            ("a.zsh", Lang::Bash),
            ("a.json", Lang::Json),
            ("a.toml", Lang::Toml),
            ("A.CS", Lang::CSharp),
        ];
        for (path, lang) in cases {
            assert_eq!(Lang::from_path(path), Some(lang), "{path}");
        }
    }

    #[test]
    fn names_match_variants() {
        let cases = [
            (Lang::Rust, "rust"),
            (Lang::TypeScript, "typescript"),
            (Lang::Tsx, "tsx"),
            (Lang::JavaScript, "javascript"),
            (Lang::Python, "python"),
            (Lang::Go, "go"),
            (Lang::Bash, "bash"),
            (Lang::Json, "json"),
            (Lang::Toml, "toml"),
            (Lang::CSharp, "csharp"),
        ];
        for (lang, name) in cases {
            assert_eq!(lang.name(), name);
        }
    }

    #[test]
    fn rust_highlights_keywords_functions_strings_comments() {
        let file =
            ParsedFile::parse(Lang::Rust, "fn main() {\n    let x = \"hi\"; // c\n}\n").unwrap();
        assert_role(&file, 0, "fn", SyntaxRole::Keyword);
        assert_role(&file, 0, "main", SyntaxRole::Function);
        assert_role(&file, 1, "\"hi\"", SyntaxRole::String);
        assert_role(&file, 1, "// c", SyntaxRole::Comment);
    }

    #[test]
    fn typescript_highlights_keywords_types_and_builtins() {
        let file = ParsedFile::parse(
            Lang::TypeScript,
            "export default function f(pi: ExtensionAPI) {\n  let a: string | null = null;\n}\n",
        )
        .unwrap();
        assert_role(&file, 0, "function", SyntaxRole::Keyword);
        assert_role(&file, 0, "ExtensionAPI", SyntaxRole::TypeName);
        // In the TypeScript grammar `string` in type position is a
        // `predefined_type`, which the bundled query marks `@type.builtin`, so
        // TypeBuiltin is the role yielded here (TypeName would also be allowed
        // by the card if the query said `@type`).
        assert_role(&file, 1, "string", SyntaxRole::TypeBuiltin);
    }

    #[test]
    fn rust_line_tokens_cover_each_leaf() {
        let file = ParsedFile::parse(Lang::Rust, "let total = a+b;").unwrap();
        assert_eq!(texts(&file, 0), ["let", "total", "=", "a", "+", "b", ";"]);
    }

    #[test]
    fn multi_line_leaf_is_clipped_per_line() {
        let file = ParsedFile::parse(Lang::Rust, "/* a\nb */ x").unwrap();
        assert!(texts(&file, 0).contains(&"/* a"));
        assert_eq!(texts(&file, 1), ["b */", "x"]);
        assert!(file.line_tokens(7).is_empty());
    }

    #[test]
    fn every_language_parses_and_highlights() {
        let snippets = [
            (Lang::Rust, "fn main() {}\n"),
            (Lang::TypeScript, "const a: number = 1;\n"),
            (Lang::Tsx, "const a = <div />;\n"),
            (Lang::JavaScript, "const a = 1;\n"),
            (Lang::Python, "x = 1\n"),
            (Lang::Go, "package main\n"),
            (Lang::Bash, "echo hi\n"),
            (Lang::Json, "{\"a\": 1}\n"),
            (Lang::Toml, "a = 1\n"),
        ];
        for (lang, source) in snippets {
            let file = ParsedFile::parse(lang, source)
                .unwrap_or_else(|| panic!("{lang:?} failed to parse"));
            assert_eq!(file.lang(), lang);
            assert_eq!(file.source(), source);
            let highlights = file.highlights();
            assert_eq!(highlights.len(), file.line_count(), "{lang:?}");
            for (line, spans) in highlights.iter().enumerate() {
                let text = file.line(line);
                for span in spans {
                    assert!(
                        span.start < span.end,
                        "{lang:?} line {line}: empty span {span:?}"
                    );
                    assert!(
                        span.end <= text.len(),
                        "{lang:?} line {line}: span {span:?} past line end"
                    );
                    assert!(
                        !text[span.start..span.end].contains('\n'),
                        "{lang:?} line {line}: span {span:?} includes a newline"
                    );
                }
                for pair in spans.windows(2) {
                    assert!(
                        pair[0].end <= pair[1].start,
                        "{lang:?} line {line}: spans overlap: {pair:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn line_strips_carriage_return_and_newline() {
        let file = ParsedFile::parse(Lang::Rust, "a\r\nb\r\n").unwrap();
        assert_eq!(file.line_count(), 2);
        assert_eq!(file.line(0), "a");
        assert_eq!(file.line(1), "b");
        assert_eq!(file.line(2), "");
    }

    #[test]
    fn empty_source_is_one_empty_line() {
        let file = ParsedFile::parse(Lang::Rust, "").unwrap();
        assert_eq!(file.line_count(), 1);
        assert_eq!(file.line(0), "");
        assert_eq!(file.highlights().len(), 1);
        assert!(file.highlights()[0].is_empty());
        assert!(file.line_tokens(0).is_empty());
    }
}
