//! Enclosing scope detection: the innermost function, method, class, impl or
//! similar item that contains a given line.

use tree_sitter::{Node, Point};

use crate::lang::ParsedFile;

/// Kind of an enclosing scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    Function,
    Method,
    Impl,
    Class,
    Trait,
    Module,
    Other,
}

/// The innermost scope containing a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub kind: ScopeKind,
    /// 1-based line of the scope node's first line.
    pub start_line: u32,
    /// 1-based line of the scope node's last line (inclusive).
    pub end_line: u32,
    /// Full text of `start_line`, with leading and trailing whitespace trimmed.
    pub signature: String,
}

impl Scope {
    /// Number of lines, inclusive: end_line - start_line + 1.
    pub fn len(&self) -> u32 {
        self.end_line - self.start_line + 1
    }

    /// Always `false`: a scope always spans at least one line.
    pub fn is_empty(&self) -> bool {
        false
    }
}

/// Innermost scope containing 1-based `line`. `None` if the line is at top level,
/// out of range, or the language has no scopes (JSON, TOML).
pub fn enclosing_scope(file: &ParsedFile, line: u32) -> Option<Scope> {
    if line == 0 || line as usize > file.line_count() {
        return None;
    }
    let row = (line - 1) as usize;
    let text = file.line(row);
    let first = text.len() - text.trim_start().len();
    let last = text
        .trim_end()
        .char_indices()
        .last()
        .map_or(0, |(index, _)| index);
    // Anchor at both ends of the line's code and keep the innermost result:
    // the first token of `export function f() {` belongs to the export
    // statement, not the function, while the last token (`{`) is inside it.
    let at_first = scope_at(file, row, first);
    let at_last = scope_at(file, row, last);
    match (at_first, at_last) {
        (Some(a), Some(b)) => Some(if b.start_line > a.start_line { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// Innermost scope node on the parent chain of the node at `(row, column)`.
fn scope_at(file: &ParsedFile, row: usize, column: usize) -> Option<Scope> {
    let point = Point { row, column };
    let mut node = file.root().descendant_for_point_range(point, point);
    while let Some(current) = node {
        if current.start_position().row <= row
            && row <= current.end_position().row
            && let Some(kind) = scope_kind(current)
        {
            let start_row = current.start_position().row;
            let end_row = current.end_position().row;
            return Some(Scope {
                kind,
                start_line: start_row as u32 + 1,
                end_line: end_row as u32 + 1,
                signature: file.line(start_row).trim().to_owned(),
            });
        }
        node = current.parent();
    }
    None
}

/// Kind of `node` when it is a scope node for its grammar, else `None`.
///
/// Node kinds are distinct across the bundled grammars, so one match covers
/// every language; kinds not listed here never count.
fn scope_kind(node: Node<'_>) -> Option<ScopeKind> {
    // Anonymous keyword tokens share their text as kind (`class`, `module`, …)
    // and must not be mistaken for the named nodes of the same kind.
    if !node.is_named() {
        return None;
    }
    Some(match node.kind() {
        "function_item" => {
            if has_ancestor(node, &["impl_item", "trait_item"]) {
                ScopeKind::Method
            } else {
                ScopeKind::Function
            }
        }
        "impl_item" => ScopeKind::Impl,
        "trait_item" => ScopeKind::Trait,
        "mod_item" => ScopeKind::Module,
        "struct_item" | "enum_item" => ScopeKind::Class,
        "macro_definition" => ScopeKind::Other,
        // TypeScript and JavaScript.
        "function_declaration" | "generator_function_declaration" => ScopeKind::Function,
        "method_definition" => ScopeKind::Method,
        "class_declaration" | "abstract_class_declaration" | "class" => ScopeKind::Class,
        "interface_declaration" | "enum_declaration" => ScopeKind::Other,
        "internal_module" | "module" => ScopeKind::Module,
        // Anonymous callbacks such as `xs.map((x) => { ... })` must not count,
        // only named values (`const f = ...`, `{ f: ... }`, `f = ...`).
        "arrow_function" | "function_expression" => {
            let parent_kind = node.parent().map(|parent| parent.kind());
            match parent_kind {
                Some("variable_declarator" | "pair" | "public_field_definition") => {
                    ScopeKind::Function
                }
                _ => return None,
            }
        }
        // Python.
        "function_definition" => {
            if has_ancestor(node, &["class_definition"]) {
                ScopeKind::Method
            } else {
                ScopeKind::Function
            }
        }
        "class_definition" => ScopeKind::Class,
        // Go. `func_literal` is deliberately absent.
        "method_declaration" | "constructor_declaration" => ScopeKind::Method,
        // C#.
        "local_function_statement" => ScopeKind::Function,
        "struct_declaration" | "record_declaration" => ScopeKind::Class,
        "namespace_declaration" => ScopeKind::Module,
        "type_declaration" => ScopeKind::Class,
        _ => return None,
    })
}

/// Whether any strict ancestor of `node` has one of `kinds`.
fn has_ancestor(node: Node<'_>, kinds: &[&str]) -> bool {
    let mut current = node.parent();
    while let Some(ancestor) = current {
        if kinds.contains(&ancestor.kind()) {
            return true;
        }
        current = ancestor.parent();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;

    fn parse(lang: Lang, source: &str) -> ParsedFile {
        ParsedFile::parse(lang, source).unwrap_or_else(|| panic!("{lang:?} failed to parse"))
    }

    fn assert_scope(
        file: &ParsedFile,
        line: u32,
        kind: ScopeKind,
        start_line: u32,
        end_line: u32,
        signature: &str,
    ) -> Scope {
        let scope =
            enclosing_scope(file, line).unwrap_or_else(|| panic!("line {line}: expected a scope"));
        assert_eq!(
            (
                scope.kind,
                scope.start_line,
                scope.end_line,
                scope.signature.as_str()
            ),
            (kind, start_line, end_line, signature),
            "line {line}"
        );
        scope
    }

    const RUST: &str = concat!(
        "const SIZE: usize = 8;\n",
        "impl PathCache {\n",
        "    fn insert(&mut self) {\n",
        "        let x = 1;\n",
        "\n",
        "        self.go();\n",
        "    }\n",
        "    const N: u8 = 1;\n",
        "}\n",
        "fn free() {}\n",
    );

    const TYPESCRIPT: &str = concat!(
        "// header\n",
        "export default function fffExtension(pi: ExtensionAPI) {\n",
        "  let mainFinder: FileFinderApi | null = null;\n",
        "  function getConfigValue<T>(name: string): T {\n",
        "    return read(name);\n",
        "  }\n",
        "  const onStart = async (ctx) => {\n",
        "    items.map((x) => {\n",
        "      use(x);\n",
        "    });\n",
        "  };\n",
        "}\n",
    );

    #[test]
    fn rust_scopes() {
        let file = parse(Lang::Rust, RUST);
        assert_eq!(enclosing_scope(&file, 1), None);

        let method = assert_scope(&file, 4, ScopeKind::Method, 3, 7, "fn insert(&mut self) {");
        assert_eq!(method.len(), 5);
        assert!(!method.is_empty());

        // A blank line inside the function still belongs to it.
        assert_scope(&file, 5, ScopeKind::Method, 3, 7, "fn insert(&mut self) {");
        // So does the signature line itself.
        assert_scope(&file, 3, ScopeKind::Method, 3, 7, "fn insert(&mut self) {");

        assert_scope(&file, 8, ScopeKind::Impl, 2, 9, "impl PathCache {");

        let free = assert_scope(&file, 10, ScopeKind::Function, 10, 10, "fn free() {}");
        assert_eq!(free.len(), 1);
    }

    #[test]
    fn typescript_scopes() {
        let file = parse(Lang::TypeScript, TYPESCRIPT);
        assert_eq!(enclosing_scope(&file, 1), None);
        assert_scope(
            &file,
            3,
            ScopeKind::Function,
            2,
            12,
            "export default function fffExtension(pi: ExtensionAPI) {",
        );
        assert_scope(
            &file,
            5,
            ScopeKind::Function,
            4,
            6,
            "function getConfigValue<T>(name: string): T {",
        );
        // The `.map` callback is anonymous and is skipped in favour of the
        // enclosing named arrow function.
        assert_scope(
            &file,
            9,
            ScopeKind::Function,
            7,
            11,
            "const onStart = async (ctx) => {",
        );
    }

    #[test]
    fn signature_lines_belong_to_their_own_scope() {
        let file = parse(Lang::TypeScript, TYPESCRIPT);
        // `export` starts the line but the function is what the line declares.
        assert_scope(
            &file,
            2,
            ScopeKind::Function,
            2,
            12,
            "export default function fffExtension(pi: ExtensionAPI) {",
        );
        // A named arrow function's own first line, not the outer function.
        assert_scope(
            &file,
            7,
            ScopeKind::Function,
            7,
            11,
            "const onStart = async (ctx) => {",
        );
        let big = parse(Lang::TypeScript, &big_function());
        assert_scope(
            &big,
            1,
            ScopeKind::Function,
            1,
            528,
            "export default function big(pi: ExtensionAPI) {",
        );
    }

    #[test]
    fn typescript_class() {
        let file = parse(
            Lang::TypeScript,
            "class A {\n  run() {\n    go();\n  }\n}\n",
        );
        assert_scope(&file, 3, ScopeKind::Method, 2, 4, "run() {");
        assert_scope(&file, 1, ScopeKind::Class, 1, 5, "class A {");
    }

    #[test]
    fn python_scopes() {
        let file = parse(
            Lang::Python,
            "class A:\n    def f(self):\n        return 1\n\ndef g():\n    pass\n",
        );
        assert_scope(&file, 3, ScopeKind::Method, 2, 3, "def f(self):");
        assert_scope(&file, 6, ScopeKind::Function, 5, 6, "def g():");
    }

    #[test]
    fn csharp_scopes() {
        let file = parse(
            Lang::CSharp,
            "class A {\n  void Run() {\n    Go();\n  }\n}\n",
        );
        assert_scope(&file, 3, ScopeKind::Method, 2, 4, "void Run() {");
        assert_scope(&file, 1, ScopeKind::Class, 1, 5, "class A {");
    }

    #[test]
    fn go_scopes() {
        let file = parse(
            Lang::Go,
            concat!(
                "package p\n",
                "\n",
                "func (s *S) Run() {\n",
                "\tgo()\n",
                "}\n",
                "\n",
                "func F() {\n",
                "\tx := func() {}\n",
                "\t_ = x\n",
                "}\n",
            ),
        );
        assert_scope(&file, 4, ScopeKind::Method, 3, 5, "func (s *S) Run() {");
        // The func literal does not count.
        assert_scope(&file, 8, ScopeKind::Function, 7, 10, "func F() {");
    }

    #[test]
    fn other_scope_node_kinds() {
        let rust = parse(
            Lang::Rust,
            concat!(
                "trait T {\n",
                "    fn m(&self) {}\n",
                "}\n",
                "mod m {\n",
                "    struct S;\n",
                "}\n",
                "macro_rules! mac { () => {}; }\n",
            ),
        );
        assert_scope(&rust, 1, ScopeKind::Trait, 1, 3, "trait T {");
        assert_scope(&rust, 2, ScopeKind::Method, 2, 2, "fn m(&self) {}");
        assert_scope(&rust, 4, ScopeKind::Module, 4, 6, "mod m {");
        assert_scope(&rust, 5, ScopeKind::Class, 5, 5, "struct S;");
        assert_scope(
            &rust,
            7,
            ScopeKind::Other,
            7,
            7,
            "macro_rules! mac { () => {}; }",
        );

        let typescript = parse(
            Lang::TypeScript,
            concat!(
                "interface I {\n",
                "  x: number;\n",
                "}\n",
                "enum E {\n",
                "  A,\n",
                "}\n",
                "const g = function () {\n",
                "  return 1;\n",
                "};\n",
                "const C = class {\n",
                "  m() {\n",
                "    go();\n",
                "  }\n",
                "};\n",
                "namespace N {\n",
                "  export const x = 1;\n",
                "}\n",
            ),
        );
        assert_scope(&typescript, 2, ScopeKind::Other, 1, 3, "interface I {");
        assert_scope(&typescript, 5, ScopeKind::Other, 4, 6, "enum E {");
        assert_scope(
            &typescript,
            8,
            ScopeKind::Function,
            7,
            9,
            "const g = function () {",
        );
        assert_scope(&typescript, 12, ScopeKind::Method, 11, 13, "m() {");
        assert_scope(
            &typescript,
            14,
            ScopeKind::Class,
            10,
            14,
            "const C = class {",
        );
        assert_scope(&typescript, 16, ScopeKind::Module, 15, 17, "namespace N {");

        let generator = parse(Lang::TypeScript, "function* gen() {\n  yield 1;\n}\n");
        assert_scope(
            &generator,
            2,
            ScopeKind::Function,
            1,
            3,
            "function* gen() {",
        );

        let bash = parse(Lang::Bash, "f() {\n  echo hi\n}\n");
        assert_scope(&bash, 2, ScopeKind::Function, 1, 3, "f() {");

        let go = parse(Lang::Go, "package p\n\ntype S struct {\n\tX int\n}\n");
        assert_scope(&go, 4, ScopeKind::Class, 3, 5, "type S struct {");
    }

    fn big_function() -> String {
        let mut source = String::from("export default function big(pi: ExtensionAPI) {\n");
        for _ in 0..526 {
            source.push_str("  doStep();\n");
        }
        source.push_str("}\n");
        source
    }

    #[test]
    fn big_function_spans_every_line() {
        let source = big_function();
        let file = parse(Lang::TypeScript, &source);
        assert_eq!(file.line_count(), 528);
        let scope = assert_scope(
            &file,
            400,
            ScopeKind::Function,
            1,
            528,
            "export default function big(pi: ExtensionAPI) {",
        );
        assert_eq!(scope.len(), 528);
    }

    #[test]
    fn scope_lookup_for_every_line_is_fast() {
        let source = big_function();
        let file = parse(Lang::TypeScript, &source);
        let started = std::time::Instant::now();
        for line in 1..=file.line_count() as u32 {
            let _ = enclosing_scope(&file, line);
        }
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(50),
            "528 lookups took {elapsed:?}"
        );
    }

    #[test]
    fn json_has_no_scopes() {
        let file = parse(Lang::Json, "{\"a\": 1}");
        assert_eq!(enclosing_scope(&file, 1), None);
    }

    #[test]
    fn out_of_range_lines_have_no_scope() {
        for (lang, source) in [
            (Lang::Rust, RUST),
            (Lang::TypeScript, TYPESCRIPT),
            (Lang::Go, "package p\n\nfunc F() {}\n"),
        ] {
            let file = parse(lang, source);
            assert_eq!(enclosing_scope(&file, 0), None, "{lang:?}");
            assert_eq!(enclosing_scope(&file, 999), None, "{lang:?}");
        }
    }
}
