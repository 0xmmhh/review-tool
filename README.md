# Review — vim for code review

[![CI](https://github.com/0xmmhh/review/actions/workflows/ci.yml/badge.svg)](https://github.com/0xmmhh/review/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](#license)

A native macOS desktop app for reviewing GitHub pull requests — **keyboard-driven, AI-guided, and instant**. Instead of a flat list of files, an agent first reads the PR and plans the review as ordered steps; you walk the steps with vim keys, approve hunks with one key, comment inline, ask the agent about any line, and finish on a verdict screen that submits the review to GitHub.

Built with **Rust + GPUI** (the GPU UI framework from Zed), tree-sitter for structure, SQLite for local state, and ACP for pluggable AI agents.

> Imagine vim, but for code review: a fast & native review tool.

![Review queue](website/assets/v1-01-review-queue.jpg)

## The three pillars

1. **Structural diff** — hunks are parsed with tree-sitter; changed *tokens* are highlighted inside lines, never raw `@@` "bingo number" headers. The enclosing function signature is shown as real code.
2. **Function context** — each hunk automatically starts at the enclosing function's signature; gaps between hunks expand in place, and you can load the whole enclosing function with one key.
3. **Instant file loads** — files at base/head come from a local checkout held in memory, so every expansion is instant. No spinners, no network round-trips.

## Features

- **Review queue** — your PRs, PRs waiting for your review, and more, straight from GitHub (`gh`), with an on-disk cache that renders instantly.
- **AI-planned review steps** — the agent splits all hunks into an ordered list of steps ("Step 1 of 12: Understand cache initialization and eviction"), each with a title, an instruction, and inline notes (`Interesting` / `Risk` / `Question` / `Nit`) attached to specific hunks.
- **One-key approvals** — `l` marks a hunk "Looks good", `u` undoes it; approvals survive re-fetches via stable hunk IDs and persist in SQLite.
- **Keyboard everything** — vim-style motions, visual-line mode with yank, gap expansion, step navigation; every button shows its keycap, `?` opens the cheat sheet.
- **Agent Q&A** — dockable chat panel over the Agent Client Protocol (Codex CLI, Claude Code, …): ask about any line or selection; the agent can read the whole repository.
- **Verdict screen** — coverage (lines seen/approved of total), CI check runs, your comments, then submit (approve / request changes / comment) to GitHub or copy the review for another agent.
- **Local checkouts** — each PR's repo is cloned/fetched into a workspace dir and checked out per PR, so diffs and context are computed locally.
- **Native look** — macOS traffic lights, title-bar tabs, per-repository color tint, light/dark themes, 60fps virtualized diff.

![Workspace with steps](website/assets/v1-03-step-header-collapsed-plumbing-hunk-and-hunk-card.jpg)
![Agent panel](website/assets/v1-10-ask-agent-panel-composing-with-line-context.jpg)
![Verdict](website/assets/v1-15-verdict-coverage-summary.jpg)

## Keyboard map

| Key | Action |
|---|---|
| `j` / `k` | cursor down / up (crosses hunks) |
| `^D` / `^U` | half-page down / up |
| `[` / `]` | expand context above / below the hunk |
| `\` | expand the current gap |
| `{` | load the whole enclosing function |
| `space` | fold / unfold |
| `l` / `u` | "Looks good" / undo approval |
| `m` | comment on the current line |
| `V` … `y` … `esc` | visual-line mode, yank selection |
| `^J` / `^K` | next / previous step |
| `a` | toggle the agent panel |
| `d` / `c` / `v` | description / conversation / verdict |
| `⌘B` | toggle sidebar |
| `⌘↵` / `⌥↵` | add to review / ask agent |
| `Y` | copy `path:line` |
| `]c` / `[c` | next / previous changed block |
| `?` / `q` | cheat sheet / back to queue |

## Architecture

Pure-logic crates never touch GPUI; only `ui` does. Anything testable without a window lives outside `ui`.

```
shell ─┬────────────┐
diff  ─┼─> model ─┐ │   (diff depends on shell for SyntaxRole)
agent ─┘          ├─> ui (binary "review")
git  ─────────────┤
store ────────────┘
```

| Crate | Role | GPUI? |
|---|---|---|
| `shell` | Theme tokens, keymap engine, key actions, navigation | no |
| `diff` | Unified-diff parsing, stable `HunkId`, tree-sitter highlighting, scopes, word/structural spans, gap expansion | no |
| `git` | `Runner` trait, `LocalGit` checkouts/worktrees, `GithubRest` via the `gh` CLI, file cache | no |
| `agent` | Plan/note types, validation, fallback plan, ACP client on a dedicated thread | no |
| `store` | SQLite: approvals, seen lines, drafts, plan cache, chat, cursor | no |
| `ui` | GPUI app: window, screens (queue / description / workspace / verdict), diff view, agent panel, composer | yes |

Data flow: the queue loads from cache, then refreshes from GitHub in the background → opening a PR fetches detail + diff, loads both file versions into memory, re-matches persisted approvals → every key goes `Keymap::feed` → `KeyAction` → `ReviewModel::apply` → `Vec<Effect>`, which the UI executes (persist, clipboard, ask agent, open URL) → verdict submits through `GithubRest::submit_review`.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the full interface contract and [docs/DECISIONS.md](docs/DECISIONS.md) for the rationale.

## Getting started

Prerequisites: macOS 13+, Rust (stable), and the [GitHub CLI](https://cli.github.com) authenticated (`gh auth login`). No Xcode required.

```sh
# build Review.app and install it to ~/Applications
./scripts/bundle.sh --install

# or run from source
cargo run -p ui
```

On first launch the setup checklist walks you through GitHub sign-in and picking an agent. Then press `p` on a PR in the queue to start reviewing.

## Development

```sh
./scripts/check.sh     # the merge gate: cargo fmt --check + clippy -D warnings + tests
./scripts/bundle.sh    # release build into target/Review.app
./scripts/shot.sh out.png [theme-id] [repo]   # capture the app window for visual checks
```

Work happens in task cards (`tasks/T-xxx.md`, see [tasks/INDEX.md](tasks/INDEX.md)) on `task/T-xxx` branches — one commit per task, squash-merged to `main` only when `scripts/check.sh` passes. The product spec, motion catalog, and reference frames live in `../review-tool-handoff/` relative to this file's parent — i.e. outside this repo, in the project root.

CI (`.github/workflows/ci.yml`) runs `check.sh` and a release bundle on every push and pull request to `main`.

## Project layout

```
app/                  ← this repository
├── crates/           ← shell, diff, git, agent, store, ui
├── docs/             ← ARCHITECTURE.md, DECISIONS.md, agents/
├── scripts/          ← check.sh, bundle.sh, shot.sh
├── tasks/            ← task cards T-xxx + INDEX.md + per-task screenshots
└── website/          ← landing page mock (static, no build)
```

## License

MIT — see the `license` field in [Cargo.toml](Cargo.toml).
