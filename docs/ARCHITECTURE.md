# Architecture

How the code is laid out today (rewritten in T-165; the old version described a plan that was never built, with a `model` crate and 1git chrome). `DECISIONS.md` has the why of the early choices. For state, rules and the plan read `HANDOFF.md`. When this file and the code disagree, the code wins: fix this file.

## Crate graph

```
shell   themes, keymap engine, navigation      (no GPUI, no I/O)
diff    parsing, tree-sitter, scopes, context  (depends on shell for SyntaxRole)
git     GitHub through `gh`, local checkouts, caches
store   SQLite: approvals, seen lines, drafts, plan cache
agent   plan types, ACP client, prompts
ui      the `review` binary (GPUI)             (depends on all of the above)
```

Only `ui` depends on GPUI. The other five are tested without a window (`cargo test --workspace`). Live tests that need the network, `gh` auth or an agent are `#[ignore]`.

## Data flow of one review

1. **Queue.** `ui` loads the cached queue JSON (`git::cache`), draws it at once, then refreshes in the background through `GithubRest::queue` (`gh api`). A quiet refresh runs every 5 minutes; `r` forces it.
2. **Open a PR.** `GithubRest::pr_detail` gives the head and base. `LocalGit::ensure_pr` keeps a blobless clone in `workspace/<owner>-<repo>` and a worktree per PR. `pr_diff` returns the unified diff and `diff::parse_unified_diff` turns it into hunks with stable `HunkId`s.
3. **Session.** `ui::session::Session` owns one review: hunks, the steps, both versions of every touched file (read from disk, `git::FileCache`), the tree-sitter parse of each file (`diff::lang::ParsedFile`), and the `store`. Constructors: `load` (local repo diff), `from_pr`, `demo`, `empty`.
4. **Plan.** On open the agent is asked for a plan (`agent::planning`, over `agent::acp::AcpClient`, one JSON-RPC process per agent). It is validated and repaired, cached per diff in `store`, and until it arrives `agent::fallback_plan` gives one step per file.
5. **Rows.** `ui::rows::build` turns hunks + context + state into a pure model of file cards made of fixed-height rows (`diff::context::hunk_context` decides inline context vs. a scope row; `diff::expand` owns gaps). `ui::diffview` only draws that model.
6. **Keys.** A platform key goes `shell::keymap::Key::from_platform` → `Keymap::feed` (modes, sequences like `]c`, user overrides from settings) → `KeyAction` → `AppView::dispatch`, which changes state and calls `Session` / `store` / `git`.
7. **Submit.** The Submit tab reads coverage and CI (`GithubRest::checks`) and sends one review with `submit_review` (comments held as drafts in `store` go with it). "Copy for an agent" builds a prompt instead.

PR updates: the PR is polled every 60 s; when the head moves, `diff::rematch` carries approvals over to shifted hunks (D7) and `git::rounds` computes "new since your review".

## Crates

| crate | modules and what they own |
|---|---|
| `shell` | `theme` (`Theme`, colours as `u32`), `ported` (themes ported 1:1 from editors, default `fili-dark`), `themes` (20 derived full themes), `keys` (`KeyAction`), `keymap` (modal engine, sequences, cheat sheet, overrides), `Navigator`/`Screen`/`Tab`, `scale` |
| `diff` | `hunk` (`Hunk`, `HunkId`, `parse_unified_diff`), `lang` (grammars, highlights, line tokens), `scope` (`enclosing_scope`), `context` (`hunk_context`), `expand` (gaps, `change_starts`), `intraline` (token pairing, word spans), `rematch` |
| `git` | `lib` (`Runner`/`SystemRunner`/`FakeRunner`, `LocalGit`, `GithubRest`, checks), `github` (queue, PR detail), `conversation` (timeline, replies), `rounds` (review state, second round), `files` (`FileCache`), `cache` (`JsonCache`, `load_then_refresh`) |
| `store` | one SQLite file: approvals (+content key), seen lines, drafts, cursor, plan cache. Local reviews keep it in `<repo>/.git/review.sqlite`, PRs in `review.db` |
| `agent` | `lib` (plan types, `fallback_plan`, validate/repair), `acp` (`AcpClient`, streaming `Update`s, permission policy, `login_path`), `planning`, `describe` (draft a PR description), `style` (strictness, answer length) |
| `ui` | see below |

All external processes go through `git::Runner`, so tests use `FakeRunner` and never touch the network.

## ui modules

| file | what it owns |
|---|---|
| `main.rs` | args, window (blurred, transparent title bar, min 1100×700), `--demo`, `--offline`, `--sandbox`, `--gallery`, `REPO [BASE]` |
| `view/mod.rs` | `AppView` (the state of the whole UI), `Options`, the motion state `Fx`, shared small types and helpers, `new`, toasts and the tests |
| `view/render.rs` | `impl Render for AppView`: picks the screen and draws overlays |
| `view/keys.rs`, `view/devhooks.rs` | key input: `on_key`, `dispatch` and the per-screen key handlers; the `REVIEW_KEYS*` replay hooks |
| `view/queue_screen.rs`, `view/open.rs` | the queue screen; opening a PR (prepare, planning, round, checks, refresh) |
| `view/description.rs`, `view/markdown_view.rs` | description page, summary, draft box, hero title; markdown blocks and `path:line` links |
| `view/sidebar.rs`, `view/workspace.rs`, `view/widgets.rs` | sidebar and rail, history arrows, avatars; the workspace frame, tab switch, motion tick; small key/button widgets |
| `view/changes.rs`, `view/composer.rs` | the Code tab: step cards, cursor, expand, approve, notes; the comment composer |
| `view/comments.rs`, `view/submit.rs` | the Comments tab (timeline, replies); Submit (verdict, checks, sent review) |
| `view/ask_panel.rs`, `view/settings_setup.rs` | the Ask panel and its morph; settings and setup entry, the `?` sheet |

All of `view/*` are extra `impl AppView` blocks (T-166). Fields and helpers are private to `view` and visible to its children; a method used from another file is `pub(super)`. Add new screen code to the file of its screen, not to `mod.rs`.
| `session.rs` | `Session` (see above) |
| `rows.rs`, `diffview.rs` | row model and its drawing (`file_card`) |
| `queue.rs` | `QueueModel` (sections, selection, filter, relative time) |
| `ask.rs`, `refs.rs` | Ask panel messages; `path:line` links in any markdown |
| `timeline.rs`, `markdown.rs` | Comments tab model; PR body and comments to blocks |
| `settings.rs`, `settings_panel.rs`, `fonts.rs`, `setup.rs` | settings file and its panel, font lists, first-run checklist |
| `motion.rs`, `transitions.rs` | easing, `Tween`, `Smooth`, `SmoothScroll`, `reduced_motion`; screen transitions (M2, M3) |
| `chrome.rs`, `components.rs`, `assets.rs`, `avatars.rs` | backdrop and drag band; keycaps, buttons, rows, tooltip; Lucide icons; GitHub avatars |
| `yank.rs`, `worst.rs`, `gallery.rs`, `sandbox.rs`, `demo.rs` | visual-line copy; worst-case data (`REVIEW_WORST`); component gallery; scratch repo; sample data |

Runtime paths and every dev hook (`REVIEW_*` variables, `scripts/shot.sh`) are in `HANDOFF.md` §3 and §5.

## Rules that hold across the code

- New colours go through `shell::theme` tokens, never hex in `ui`.
- Anything clickable has a key and anything with a key can be clicked (`key_btn`, `act_btn`, `RowAction`).
- Never decide layout from the measured size of the thing being laid out (feedback loop, T-128).
- Hints show the real key from the keymap, not literal text (T-138).
- No GPUI in `shell`, `diff`, `git`, `store`, `agent`.

## Known gaps

- Windows and Linux: the app compiles and starts on Windows (T-164), but the agent cannot start there (`/bin/sh -c`), paths and `$HOME` are macOS-shaped, shortcuts are ⌘. Details in `tasks/T-163.md`, `tasks/T-164.md`.
- Grammars exist for Rust, TypeScript/TSX, JavaScript, Python, Go, Bash, JSON, TOML and C#; other files are plain text.
- Markdown tables render as plain text.
