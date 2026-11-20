# Decisions

Planner: Opus 5.5, 2026-11-26. These build on `../review-tool-handoff/CONTRACT.md`, which is binding. The full product spec is `../review-tool-handoff/PROMPT.md`. Implementers never read either; cards inline what they need.

## Starting point (audit of the existing prototype)

The workspace in this repo came from a session on 2026-11-25 and was committed as the baseline (`e074ede`).
- Crates: `shell`, `diff`, `git`, `store`, `agent` (pure logic) and `ui` (GPUI binary). The root package `review-app` is an empty placeholder.
- `cargo test --workspace`: **51 passed, 0 failed**. `cargo clippy --workspace`: 5 lint warnings.
- **Works**:
  - local-repo review (`ui REPO [BASE]`): diff → hunks → one step per file;
  - approvals and step position persisted in SQLite;
  - keycaps, a basic diff card, a heuristic scope label;
  - GitHub through the `gh` CLI for head SHA, checks, submitting a review and inline comments (`git::GithubRest`, `Runner` trait + `FakeRunner`);
  - plan JSON types and `fallback_plan`.
- **Stubbed or missing**:
  - the ACP transport (`AcpTransport::plan` returns the fallback, `ask` returns `Done`);
  - the review queue from GitHub, PR detail and conversation;
  - tree-sitter scope detection and syntax-aware tokens (the prototype uses a regex-like heuristic and a plain tokenizer);
  - text inputs, markdown rendering, the 1git look (the prototype uses the old "aurora" palette), virtualization.

**Decision: evolve the prototype, do not restart.** The pure crates are sound and tested. The UI crate gets restructured over the course of the cards.

## D1. GUI stack: `gpui-pre` + `gpui-component`, pinned exactly
- Use `gpui = { package = "gpui-pre", version = "=0.3.14" }` (a published snapshot of Zed's GPUI, zed@f126950) and `gpui_platform = { package = "gpui-pre-platform", version = "=0.3.14", default-features = false, features = ["font-kit", "runtime_shaders"] }`, plus `gpui-component = "=0.11.0"` (longbridge GPUI Kit).
- Why not plain `gpui 0.2.2`, which the prototype uses: it has no text input, markdown view, scrollbar or tooltip. We need multi-line inputs (comment composer, Ask panel, verdict, search) and markdown (PR description, agent answers). Hand-writing a text input in GPUI is ~1–2k lines of tricky IME/selection code and is the single worst task to give a weak implementer model. `gpui-component` ships `Input`/`InputState` (single and multi-line), markdown/text views, scrollbars, tooltips and notifications. 1git's own roadmap names the same ecosystem (gpui-fast from longbridge) for its Rust port.
- Verified on this Mac on 2026-11-26: a spike with `gpui-pre-platform` + `runtime_shaders` + `gpui-component` builds and runs. Spike source: `docs/spikes/kit_spike.rs`.
- **Exact pins (`=`)**. These crates move fast and break APIs between snapshots. Upgrades happen only through a dedicated card.
- Fallback, if the migration card (T-003) fails twice: stay on `gpui 0.2.2` and port Zed's `examples/input.rs` as our own input component. Opus decides at review.

## D2. No Xcode required
This machine has only Command Line Tools (no `metal` compiler). The `runtime_shaders` feature is **mandatory** and must never be removed. Shaders compile at app start; we measured no visible delay.

## D3. Crate layout
| Crate | Role | Depends on | GPUI? |
|---|---|---|---|
| `shell` | Theme tokens (pure data), key actions + keymap engine, navigation state, text formatting helpers | — | no |
| `diff` | Unified-diff parsing, `HunkId`, gaps, token spans; **new**: `lang` (tree-sitter languages + highlight), `scope` (enclosing scope), `context` (function-context rule) | tree-sitter | no |
| `git` | `Runner` trait, `LocalGit` (checkouts, worktrees, file contents), `GithubRest` via `gh` (queue, PR detail, conversation, checks, submit) | serde | no |
| `store` | SQLite review state | rusqlite | no |
| `agent` | Plan/notes types, validation, fallback, prompts; **new**: ACP client on its own thread | agent-client-protocol | no |
| `model` (**new**) | View-model: turns hunks + plan + state into a flat row list; cursor, steps, approvals, coverage, expansions. All review logic lives here and is unit-testable without GPUI | shell, diff, agent | no |
| `ui` | GPUI app (binary `review`): window, views, rendering, input routing, background tasks | all + gpui | yes |

- The root becomes a **virtual workspace**: delete the empty `review-app` package and `src/main.rs`.
- Rule: anything testable without a window goes into a pure crate. `ui` only maps model state to elements and events to model calls. This keeps most cards GPUI-free, which is where a weaker model is reliable.

## D4. Concurrency
- No tokio. Long work (git, `gh`, tree-sitter parsing of big files, SQLite writes) runs on GPUI's background executor (`cx.background_spawn`) and results come back to the entity with `cx.update`/`this.update`.
- ACP runs on **one dedicated OS thread** inside `agent` with a `smol` executor (`agent-client-protocol` with features `process`, `stdio`). The UI talks to it through `async-channel` (commands in, events out). The UI polls nothing; an entity task awaits the event receiver.

## D5. GitHub access through the `gh` CLI only
- Keep the existing approach: all GitHub calls go through `gh api` (REST) and `gh api graphql` via the `Runner` trait. Auth is the user's existing `gh` login (confirmed present: GitHub CLI account `0xmmhh` in 1git's config). No tokens in our app, no octocrab.
- Cache: JSON responses are written to `~/Library/Application Support/review/cache/` and shown instantly on the next start, then refreshed in the background.

## D6. Local checkouts and instant file loads
- `LocalGit` (exists) manages `~/Library/Application Support/review/workspace/<owner>/<repo>` clones and one worktree per PR.
- Files at base and head come from `git show <sha>:<path>`. They are read once per PR open on the background executor and kept in an in-memory `FileCache` (`Arc<Vec<String>>` per (sha, path)). Gap expansion and "all N lines" then read from memory, which makes them instant (pillar 3).

## D7. HunkId stays as CONTRACT defines it, plus a re-match step
- `HunkId = sha1(path | old_start,count | new_start,count | norm_lines)` is binding.
- Known gap: an edit higher up in the same file shifts the start lines, so the ID changes and the approval would be lost. Fix (card T-013): when a PR's head changes, previously approved hunks without an exact ID match are matched by `(path, sha1(norm_lines))`. If exactly one current hunk matches, the approval moves to it. This is stored as a mapping, and the canonical ID is unchanged.

## D8. Tree-sitter
- `tree-sitter = "0.27.2"` and `tree-sitter-highlight = "0.27.2"`, plus grammars:
  - v1: `tree-sitter-rust 0.24.2`, `tree-sitter-typescript 0.23.2` (ts + tsx), `tree-sitter-javascript 0.25.0`, `tree-sitter-python 0.25.0`, `tree-sitter-go 0.25.0`, `tree-sitter-bash 0.25.1`, `tree-sitter-json 0.24.8`, `tree-sitter-toml-ng 0.7.0`;
  - later: `tree-sitter-md 0.5.4`, `tree-sitter-nix 0.3.0`.
- Highlighting uses each grammar's bundled `HIGHLIGHTS_QUERY`. Capture names are mapped to 1git's syntax roles (table in T-010).
- Unknown extension → plain text, no scope detection, token diff falls back to the plain tokenizer.
- Do **not** enable `gpui-component`'s own `tree-sitter*` features. They pull tree-sitter 0.26; ours is 0.27.

## D9. Structural diff in v1 = token LCS on tree-sitter leaf tokens
- `diff_spans` already does LCS over a plain tokenizer. v1 upgrade: when both line versions are in a parsed file, tokenize by tree-sitter leaf nodes, so identifiers, strings and operators count as whole tokens.
- Relocation detection ("this block only moved") and difftastic-style tree diffing are **stretch** (CONTRACT: "syndiff = stretch za flagą") and go behind a setting, after v1.

## D10. Scope detection
- Use tree-sitter per-language node-kind tables (e.g. Rust: `function_item`, `impl_item`, `trait_item`, `mod_item`; TS/JS: `function_declaration`, `method_definition`, `class_declaration`, `arrow_function` and `function_expression` when bound by a `variable_declarator`, `export_statement` wrapping them).
- The enclosing scope of a hunk is the innermost such node containing the hunk's first changed line in the **new** file (the **old** file for pure deletions).
- Its signature line is the node's first line; its length is `end_row - start_row + 1`.
- This replaces the heuristic `is_scope_header` in `ui/session.rs`.

## D11. Rendering
- The diff is one **flat row list** produced by `model` (file header, scope row, gap row, code line, agent note, composer, collapsed/approved hunk row, step header spacer). The UI renders it with GPUI `list()` + `ListState`, which supports variable row heights and virtualization.
- Code rows are fixed at 20px (Menlo 11px / 20px line height, 1git `codeTypography`).
- "Blur" of hunks after the focused one is a **dim**: an opacity overlay at 0.35 rather than a gaussian blur. It is cheaper and matches 1git's flat look. A real blur is a stretch.

## D12. Keyboard
- One keymap table in `shell` maps key sequences per mode to `KeyAction`. Modes: Normal, VisualLine, Insert (a text input has focus), Overlay (help/menus).
- Sequences time out after 600ms (`]c`, `[c`, `zc`, `gg`).
- Keycaps shown in the UI come from the same table, so they can never disagree with behavior.
- `ui` forwards raw key events to the engine only when no `Input` is focused. Text inputs get keys natively, and `esc` / `⌘↵` / `⌥↵` are bound on the composer itself.

## D13. Persistence and settings
- Keep `store` (rusqlite 0.31 bundled). DB path: `~/Library/Application Support/review/review.db`.
- Settings: `~/Library/Application Support/review/settings.json` (agent command and label, workspace root, UI/code font and size, appearance System/Light/Dark, grain on/off and strength, per-repo colors). Serde with defaults; unknown keys are ignored.

## D14. Testing and verification
- Pure crates: unit tests are required in every card. Fixtures (real diffs and files) go in `fixtures/` at the workspace root.
- `ui`: every behavior lives in `model` and is tested there. UI cards are verified by building, by `model` tests, and by a screenshot when the environment allows it (`screencapture` needs Screen Recording permission for the terminal; the planner's sandbox does not have it). Each milestone ends with a manual run checked against the reference screenshots by Opus and the user.
- Gate for every card: `scripts/check.sh` = `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.

## D15. Naming
Working name: **review** (binary `review`, app data dir `review`). The user can rename it later; it is only a string constant in `shell::APP_NAME` plus the bundle id.

## §8 open questions (closed by CONTRACT, restated)
- `p` opens the top PR in "WAITING FOR YOU".
- No side-by-side diff in v1.
- Structural relocation highlighting: stretch, behind a flag.
- The model label under the agent name ("6 Astra") is configurable.
- Conversation tab: GitHub timeline plus reply.
- Default layout: one card per file, with gap separators between hunks.

## D16. Look and motion follow the videos 1:1 (supersedes the 1git look)
- The user's decision on 2026-11-26: the app must match the two recordings 1:1, and the feel (smooth transitions, animations) is the main selling point. The 1git styling is dropped.
- Binding spec: `review-tool-handoff/MOTION.md` (look + motion catalog M1–M13 with measured durations).
- Consequences:
  - window chrome without title-bar tabs or icon rail (traffic lights + `‹ Queue · N` + `⌘B`);
  - dark glass panels over a translucent, blurred window;
  - a motion layer (eased animations, cross-fades, animated anchored scrolling, hero transition, panel morph).
- GPUI has no element blur. Blur is approximated by fade + drift (optionally a multi-sample "ghost blur"); a custom shader is a later option.
