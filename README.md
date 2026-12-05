# Review

**Review GitHub pull requests with the keyboard, in a native Mac app.** An AI agent first reads the PR and splits it into a short list of steps. You walk the steps with vim keys, mark each change as reviewed with one key, comment on any line, ask the agent about the code, and send the review to GitHub when you are done.

[![CI](https://github.com/0xmmhh/review-tool/actions/workflows/ci.yml/badge.svg)](https://github.com/0xmmhh/review-tool/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](#license)
![Platform: macOS](https://img.shields.io/badge/platform-macOS-lightgrey)

![The Code tab: steps on the left, the changes of one step on the right](docs/img/code.png)

> **Status: early (0.1).** macOS; Windows is in testing, Linux is planned.

## Why

A pull request page shows every file at once and leaves you to find the order, the risky parts and the context yourself. Review does three things differently:

1. **Structural diff.** Changes are parsed with tree-sitter. Changed words are marked inside a line, and you never see `@@ -12,7 +12,9 @@` headers; each change shows the function it belongs to.
2. **Function context.** Lines between changes open in place, and one key loads the whole enclosing function.
3. **Instant file loads.** The PR is checked out locally and both versions of every file are held in memory, so expanding context never waits for the network.

## How a review goes

1. **Queue.** Your pull requests, the ones waiting for your review, and the ones where you commented or were mentioned. It renders from a cache at once and refreshes in the background.
2. **Description.** Read the PR text, then start the review.
3. **Steps.** The agent groups related changes and suggests concrete checks. The expanded **AI summary** includes a compact list of risks, questions and observations with links to the diff. Without an agent you get one step per file.
4. **Code.** Move with `j` / `k`, jump between files with `[f` / `]f`, mark a change as reviewed with `Shift+L`, comment with `m`, and ask the agent with `a`.
5. **Conversation.** The PR conversation from GitHub, with replies.
6. **Finish review.** Use `v` in Code to open the review form. Approve, request changes or comment to send one review to GitHub. CI checks are in Description. Local reviews do not submit anything.

Approvals are saved per change and survive when the PR is updated, so the second round starts with what changed since your review.

![Settings](docs/img/settings.png)

## Keys

Everything can be done from the keyboard. Press `?` in the app for the full list; it is also where you change a key.

| Key | Does |
|---|---|
| `j` / `k` | line down / up, across changes |
| `^D` / `^U` | half a page down / up |
| `gg` / `G` | first / last line |
| `]c` / `[c` | next / previous change |
| `]f` / `[f` | next / previous file |
| `⌘J` / `⌘K` | next / previous step |
| `Shift+L` / `u` | mark a change as reviewed / undo |
| `space` | fold or expand a change |
| `[` `]` `\` `{` | show 20 lines above / more below / the hidden lines here / the whole function |
| `m` | comment on the line (`⌘↵` adds it to the review) |
| `V` then `y` | select lines, copy |
| `a` | ask the agent about the cursor line (`⌘.` stops its answer) |
| `]n` / `[n` | next / previous agent note (`x` hides it or shows it again, `e` shows more or less of it, `N` hides all) |
| `]t` / `[t` | next / previous comment thread |
| `s` | unified or split |
| `tab` | switch between the Code and Conversation folder tabs on GitHub PRs |
| `d` | expand or collapse AI summary; open Description if there is no summary |
| `v` | open Finish review for a GitHub PR |
| `gd` | have the agent draft the description of your own PR |
| `Y` | copy the review as a prompt for an AI agent |
| `⌘B` | hide or show the sidebar |
| `⌘,` | settings |
| `?` | all keys |
| `q` | back to the queue, or quit |

In the queue: `j` / `k` move, `↵` opens, `p` starts with the first PR waiting for you, `/` filters, `r` refreshes, `o` opens the PR on GitHub.

## Look

Solid, like an editor. Four themes ported one to one from VS Code (Fili.VSCode2026 Dark, Omarchy, Cursor Dark, Cute Cupcake) and twenty more with their own fonts. Each theme brings colours, syntax colours and a font; you can change the fonts and the code size afterwards. Animations are smooth for the mouse; key presses act instantly unless you turn on **Animate key presses** in Settings.

| | |
|---|---|
| ![Omarchy](docs/img/code-nord.png) | ![Cute Cupcake](docs/img/code-light.png) |

## Install

### Beta builds (no Rust needed)

Prebuilt builds are on the [releases page](https://github.com/0xmmhh/review-tool/releases). Replace `TAG` with the release tag, e.g. `v0.1.0-beta.1`. Each script checks the download against `SHA256SUMS`.

macOS (Apple silicon or Intel) installs `~/Applications/Review.app`:

```sh
curl -fsSL https://github.com/0xmmhh/review-tool/releases/download/TAG/install.sh | sh
```

Windows 10 or 11 (x64) puts `review.exe` in `%LOCALAPPDATA%\Programs\Review`, with no shortcut and no PATH change:

```powershell
irm https://github.com/0xmmhh/review-tool/releases/download/TAG/install.ps1 | iex
```

The installer first checks for Git and the [GitHub CLI](https://cli.github.com) without a sound. If one is missing it finds your package manager (Homebrew or MacPorts on macOS; winget, Scoop or Chocolatey on Windows), **shows the exact command it would run and asks before running it**, then offers `gh auth login`. Nothing changes before you answer `y`. To skip the questions pass `--yes` (macOS: `... | sh -s -- --yes`) or set `$env:REVIEW_YES = '1'` (Windows). To see every screen, error and choice without installing anything: `sh scripts/install-demo.sh` or `.\scripts\install-demo.ps1`.

Every release file carries a build attestation: `gh attestation verify Review-arm64.zip --repo 0xmmhh/review-tool` proves it was built by this repository's workflow from the tagged commit. The builds are not code-signed yet:

- **macOS:** the script needs no extra step. A zip opened from the browser says the app "is damaged"; run `xattr -dr com.apple.quarantine Review.app` once.
- **Windows:** SmartScreen may warn on first start; choose **More info**, then **Run anyway**.

### From source

You need macOS 13 or newer, the [GitHub CLI](https://cli.github.com) and, for the AI parts, an agent that speaks the [Agent Client Protocol](https://agentclientprotocol.com) (omp, Claude Code, Gemini CLI, Codex or OpenCode). The agent is optional; without it you review file by file.

```sh
brew install gh && gh auth login        # once

git clone https://github.com/0xmmhh/review-tool.git && cd review-tool
./scripts/bundle.sh --install            # builds Review.app into ~/Applications
open ~/Applications/Review.app
```

Building needs Rust (stable) and the Xcode command line tools; full Xcode is not needed. On first start a checklist checks GitHub sign-in and the agent for you.

Run from source with `cargo run -p ui --bin review` (queue), `-- --demo` (sample data) or `-- /path/to/repo` (local steps, no GitHub submission). Local steps cover the net changes in tracked files: branch commits relative to `main` or `master`, plus staged and unstaged edits. Pass `-- /path/to/repo BASE` to review only committed changes against a specific base.


### Windows (in testing)

Windows 10 or 11 (x64), the GitHub CLI (`winget install --id GitHub.cli`, then `gh auth login`) and Git. Shortcuts written with ⌘ on a Mac use Ctrl. Build from source with Rust stable and the MSVC build tools:

```powershell
git clone https://github.com/0xmmhh/review-tool.git; cd review-tool
cargo build --release -p ui
.\target\release\review.exe
```

Data lives in `%APPDATA%\review\`.

## Privacy and security

- **GitHub:** Review does not store a token. It calls the `gh` CLI, which keeps your credentials in the macOS Keychain. Nothing is sent to GitHub that you did not ask for: comments and reviews are posted only when you submit them.
- **The agent:** when you use one, the code you ask about and the diff it plans from are sent to that agent's provider, exactly as if you used the agent in a terminal. Without an agent nothing leaves your machine except the GitHub calls.
- **On disk:** PR checkouts, a response cache, your approvals and drafts live in `~/Library/Application Support/review/`. Settings are in `settings.json` there.
- No analytics and no telemetry.

## Settings

`⌘,` opens them; they are saved in `settings.json`. Agent and model, review strictness, answer length, your own instructions to the agent, how PR descriptions are drafted, the diff view (unified or split), wrapping, agent notes, theme, fonts, code size, window style (solid, glass, aurora), and motion.

## Built with

Rust and [GPUI](https://www.gpui.rs) (the UI framework of Zed), tree-sitter, SQLite, and the `gh` CLI. The pure-logic crates never touch the UI, so they are tested without a window.

| Crate | Role |
|---|---|
| `shell` | themes, keymap engine, navigation |
| `diff` | diff parsing, stable change ids, tree-sitter highlighting, scopes, context |
| `git` | local checkouts, GitHub through `gh`, file and response cache |
| `agent` | review plan types, fallback plan, the ACP client |
| `store` | SQLite: approvals, seen lines, drafts, plan cache |
| `ui` | the `review` app |

More in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) (parts are out of date) and [docs/DECISIONS.md](docs/DECISIONS.md).

## Development

```sh
./scripts/check.sh                       # the merge gate: fmt, clippy -D warnings, tests
./scripts/bundle.sh                      # release build into target/Review.app
./scripts/shot.sh out.png [theme] [repo] # screenshot of the app's own window
```

Work is tracked in `tasks/` (one card per task, see [tasks/INDEX.md](tasks/INDEX.md)) and lands on `main` as one squashed commit per task, only when `check.sh` passes. [docs/HANDOFF.md](docs/HANDOFF.md) holds the current state and conventions.

**UI and shortcuts:** When changing a button, label, or keyboard action, update its on-screen hint, the in-app `?` sheet ([keymap](crates/shell/src/keymap.rs)), and the relevant Keys/workflow entries in this README and [the public release README](release/README.public.md) in the same change. Put deferred UX work in [the handoff backlog](docs/HANDOFF.md#next-steps-after-the-desktop-tab-redesign), not in the current shortcut reference.

## License

MIT, see [LICENSE](LICENSE).
