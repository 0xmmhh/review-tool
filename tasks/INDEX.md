# Task index

> **Handoff:** read `docs/HANDOFF.md` first (state, rules, §0 = what to do next). Last done: T-178.

Status: **ready** = card is fully written and can go to DeepSeek now · **todo** = listed but its card is written later (by Opus, after the cards it depends on are reviewed, so it can use the real merged code) · **in progress / review / done**.

Implementer prompt: `../review-tool-handoff/roles/deepseek-implement.md`. Reviewer prompt: `../review-tool-handoff/roles/opus-review.md`.

## Wave 1: ready now

| ID | Title | Milestone | Depends on | Risk | Size | Status |
|---|---|---|---|---|---|---|
| T-001 | Workspace hygiene + `scripts/check.sh` | M0 | — | low | S | done |
| T-002 | 1git theme tokens in `shell::theme` | M0 | T-001 | low | M | done |
| T-007 | Modal keymap engine with sequences | M0 | T-001 | medium | M | done |
| T-020 | GitHub queue + PR detail via `gh` | M1 | T-001 | medium | M | done |
| T-003 | Migrate UI to gpui-pre + gpui-component | M0 | T-001, T-002 | high | M | done |
| T-010 | Tree-sitter languages, highlighting, line tokens | M2 | T-002 | high | M | done |

**Order and parallelism:**
1. Run **T-001 alone first**. Every card's gate script comes from it.
2. Then **T-002, T-007, T-020 in parallel**, each in its own git worktree. They touch disjoint files: `shell/theme.rs` + `ui`, `shell/keys.rs` + `shell/keymap.rs`, and `git/github.rs`. The only shared file is `shell/src/lib.rs`: T-002 and T-007 each add one line there. Merge T-002 first; T-007 then resolves a trivial conflict.
3. After T-002 is merged: **T-003 and T-010 in parallel** (`ui` vs. `diff`).

## Wave 2: ready now (all four can run in parallel)

| ID | Title | Milestone | Depends on | Risk | Size | Status |
|---|---|---|---|---|---|---|
| T-004 | App chrome in 1git style + min window size | M0 | T-003 | medium | M | done |
| T-011 | Enclosing scope detection | M2 | T-010 | high | M | done |
| T-012 | Intra-line highlighting (pairing + syntax tokens) | M2 | T-010 | medium | M | done |
| T-021 | Local PR checkout, PR diff, file cache | M1 | T-020 | medium | M | done |

Files touched: T-004 is `ui` only. T-011 adds `diff/scope.rs` and T-012 adds `diff/intraline.rs`; both add one line to `diff/src/lib.rs`, which is a trivial conflict. T-021 is `git` only.

## Video look and motion (D16, MOTION.md)

| ID | Title | Status |
|---|---|---|
| T-100 | Look of the reference videos (theme, chrome, queue, description, workspace) | done (Opus) |
| T-101 | Motion engine: eased values, cross-fades, animated anchored scroll | done (Opus) |
| T-102 | Cursor/scroll, expand, approve, step-change motions (M4–M7) | done (Opus), polish items listed in T-102.md |
| T-103 | Screen transitions incl. hero title (M2, M3) | done (Opus) |
| T-104 | Agent panel morph (M8) with the agent panel | done (Opus) |
| T-102b | Motion polish (dots, all good, bars, highlight, key chips) | done (Opus) |
| T-105 | Motions M9–M12 (streaming, composer, visual pill, tabs/verdict) | done (Opus) |
| T-106 | Unified / split diff view | done (Opus) |
| T-110 | Agent, model and review-style settings; PR importance | done (Opus) |
| T-111 | First-run setup checklist (GitHub sign-in, agent) | done (Opus) |
| T-112 | Redesign step: graphite + mint, new tab names, sidebar rail | done (Opus) |
| T-113 | Keyboard-only pass, vim keys, note card fix | done (Opus) |
| T-114 | Agent summary, description draft (gd), composer close motion | done (Opus) |
| T-115 | Feedback batch: draft editor, Comments timeline, layout fixes | done (Opus) |
| T-116 | Narrow layout, sent review, reviewer stats, thread snippets | done (Opus) |
| T-117 | Second round, review state from GitHub, split view, thread replies, queue filter | done (Opus) |
| T-118 | Button review: proposal + first fixes (Approved label, header hides cursor, Comment now) | done (Opus) |
| T-142 | Description page tidy-up, draft box, sidebar footer shows you | done (Opus) |
| T-143 | PR description and step header, second pass | done |
| T-144 | Agent notes switch, quieter sidebar and Submit | done |
| T-178 | Handoff: review-in-Conversation prototype findings, TUI mock task (docs only) | done (Opus) |
| T-177 | Windows package: exe icon, release zip, install.ps1; Windows CI green | done (Opus) |
| T-176 | Ctrl for ⌘ off a Mac, Windows caption buttons and drag area, Mica | done (Opus) |
| T-175 | Platform layer: paths, shell, PATHEXT, no console windows | done (Opus) |
| T-173 | Minimum window width 560 pt, description card fits its text | done (Opus) |
| T-172 | Submit tab: no repeated title or subtitle, "cancel writing", "Add a note" | done (Opus) |
| T-171 | Finished step shows a summary card and the way on | done (Opus) |
| T-170 | Public export script, install.sh, release workflow (nothing made public) | done (Opus) |
| T-169 | Live tests against the playground: write paths as 0xjjdd, second round | done (Opus) |
| T-168 | Cursor reaches revealed lines; no empty band under a short step | done (Opus) |
| T-167 | Step rows without repeated file, room under the last card, no Ask without an agent | done (Opus) |
| T-166 | Split view.rs into 17 files under view/, no behaviour change | done (Opus) |
| T-165 | Docs up to date: HANDOFF §0 plan, ARCHITECTURE rewritten | done (Opus) |
| T-159 | Wider sidebar, Submit card explains what it does | done |
| T-160 | More vertical room between sidebar steps | done (Opus) |
| T-161 | Review queue: "Reviewed by you" section | done (Opus) |
| T-162 | CI: motion tests independent of system Reduce motion | done (Opus) |
| T-163 | CI: compile-only checks for Linux and Windows | done (Opus) |
| T-164 | Windows CI: tests and smoke run, findings | done (Opus) |
| T-158 | Esc closes Ask for real, Reviewed wording, Tab blocked under overlays, visible `d` key | done |
| T-157 | Ask esc closes at once, closing morph ends on the pill, no check durations | done |
| T-156 | Feedback batch: interface size, Conversation tab, clickable keys, header overflow, licence, website removed | done |
| T-155 | Plain words, small footer, Keys button overflow, README with screenshots | done |
| T-154 | Solid finish: key motion off (setting), Solid default, theme fonts, darker Cupcake accent, rail arrows | done |
| T-153 | Sidebar toolbar (toggle, back, forward), raised tabs, user footer | done |
| T-152 | Full themes restored; only the Indigo colour palette removed | done |
| T-151 | Only ported themes (Fili, Omarchy, Cursor Dark, Cute Cupcake); derived themes and glass rows removed | done |
| T-150 | Cute Cupcake theme 1:1, pills follow the Solid radius | done |
| T-149 | Cursor arrow, follow under reduced motion, one corner curve, no all-good label | done |
| T-148 | Solid corners, Submit without duplicate counter, motion under 300 ms | done |
| T-147 | Single progress dot, Solid (VS Code) backdrop option, queue header right side, expand hint only when focused | done |
| T-146 | Review queue: even top margin instead of glued to the top | done |
| T-145 | Nerd Fonts, full themes, calmer Submit | done |
| T-141 | AI-slop audit, simpler Submit, Settings footer, sidebar from 860 px | done (Opus) |
| T-140 | C# syntax highlighting | done (Opus) |
| T-139 | Settings search (`/`) | done (Opus) |
| T-138 | Hints follow changed keys everywhere | done (Opus) |
| T-137 | Decisions: Ask key, tooltips, Send reply, Request changes colour, faster step/sidebar motion, hover fade | done (Opus) |
| T-136 | Critique fixes: retry the agent (⇧R), failed-plan state, compact step header, contrast, units, keys bar in the diff | done (Opus) |
| T-135 | Impeccable colorize: status badges, Low risk pill, waiting count, contrast-tested | done (Opus) |
| T-134 | Sidebar button in a narrow window: opens the sidebar over the diff (was a no-op) | done (Opus) |
| T-133 | Keys screen (?) as a keybinding editor: smaller, grouped, change a key, conflicts, reset, saved in settings | done (Opus) |
| T-132 | Feedback after palettes: Settings blocks keys and is solid, tinted palettes, Low risk label, Markdown steps, count pills, real-key keycaps | done (Opus) |
| T-131 | Colour palettes (6 dark, 2 light, no mint), Settings picker applied live, contrast tests, more fonts | done (Opus) |
| T-130 | Row brightness from status + selection, not cursor position (no dim-after-focus) | done (Opus) |
| T-129 | One outline for a focused folded row (no frame border over the row's own) | done (Opus) |
| T-128 | Flicker fix: the diff frame no longer measures itself (feedback loop), layout alone sizes it | done (Opus) |
| T-127 | Motion audit + fixes: overlay entrance, tab switch without blink, toast fades; proposals in the task file | done (Opus) |
| T-126 | break-ui, rest: tooltips for cut text, worst-case plan / Ask / settings / setup / narrow window, solid Ask overlay, clamped step instruction | done (Opus) |
| T-125 | Fixes after testing T-124: frame fit flipped every frame (blink, empty window), row window, `gs` link threshold | done (Opus) |
| T-124 | Feedback batch: queue scroll, folded cursor, frame fits content, sideways scroll / wrap, tables, sidebar fold, summary preview | done (Opus; part not yet seen on screen) |
| T-123 | break-ui: worst-case external data (`REVIEW_WORST`), queue meta, branch chips, counts, titles, long paths | done (Opus) |
| T-122 | PR description formatting (mono inline code, measure, meta row), start button without nested pill | done (Opus) |
| T-121 | Live PR updates (60 s + R), activity toasts, pointer stays visible | done (Opus) |
| T-120 | Fixed diff frame with a pinned file header; sidebar narrows with the window | done (Opus) |
| T-119 | Design pass 1 (Impeccable critique): queue order + contrast, agent status, wording, Submit/Comments | done (Opus) |

## Later waves: cards written after the previous wave is reviewed

| ID | Title | Milestone | Depends on | Risk | Status |
|---|---|---|---|---|---|
| T-005 | Base components: keycap chip, mnemonic label, section label, buttons, list row, floating glass bar, tooltip | M0 | T-003 | low | done (Opus) |
| T-006 | Wire keymap engine into UI (modes, timer tick, `?` cheat sheet overlay) | M0 | T-003, T-007 | medium | done (Opus) |
| T-013 | HunkId re-match after PR update (D7) | M2 | T-001 | medium | done (Opus) |
| T-014 | Function-context rule on real files (`hunk_context`) + `fffExtension` fixture | M2 | T-011 | high | done (Opus) |
| T-015 | Gap model completion: read-above, partial expand, re-collapse, next/prev change | M2 | T-001 | medium | done (Opus) |
| T-022 | Disk cache for queue/detail JSON + background refresh contract | M1 | T-020 | low | done (Opus) |
| T-023 | Conversation timeline + reply | M1 | T-020 | medium | done (Opus, with T-062) |
| T-030 | Open a GitHub PR for review (checkout, diff, PR session) | M3 | T-012, T-014, T-015 | high | done (Opus) |
| T-031 | Diff row renderer over `model::Row` with `list()` virtualization | M3 | T-030, T-004, T-005 | high | done (Opus; virtualization moved to T-092) |
| T-032 | Cursor, visual line mode, yank in UI | M3 | T-031, T-006 | medium | done (Opus) |
| T-033 | Hunk states: collapsed category, approved row, focus border, dim after focus | M3 | T-031 | medium | done (Opus) |
| T-040 | Store: settings file, DB location, approvals re-match persistence | M4 | T-013 | low | done (Opus) |
| T-041 | Seen-line tracking + coverage | M4 | T-031 | medium | done (Opus, with T-081) |
| T-050 | Review queue screen with real GitHub PRs | M5 | T-005, T-020, T-022 | low | done (Opus) |
| T-051 | PR description screen + markdown + "Start the review" bar | M5 | T-005, T-021 | medium | done (Opus; bar wired in T-030) |
| T-060 | Workspace sidebar: meta, tabs, step list, progress | M6 | T-030, T-005 | low | done (Opus) |
| T-061 | Step header card + step navigation | M6 | T-060 | low | done (Opus) |
| T-062 | Conversation tab UI | M6 | T-023, T-060 | medium | done (Opus, see T-023.md) |
| T-070 | ACP client thread (`spawn_agent`) | M7 | T-001 | high | done (Opus) |
| T-071 | Plan prompt, validation, repair, cache | M7 | T-070 | high | done (Opus) |
| T-072 | Inline agent notes | M7 | T-033, T-071 | low | done (Opus) |
| T-073 | Ask panel: dock, context chip, streaming answer, tool log | M7 | T-070, T-032 | medium | done (Opus) |
| T-074 | Clickable path:line references (Ask, comments, description) | M7 | T-073 | low | done (Opus) |
| T-080 | Inline comment composer + pending review | M8 | T-032 | medium | done (Opus, with T-082) |
| T-081 | Verdict screen (coverage donut, CI card, verdict text) | M8 | T-041, T-061 | medium | done (Opus, see T-041.md) |
| T-082 | Submit review + "Copy for an agent" | M8 | T-080, T-081 | medium | done (Opus, see T-080.md) |
| T-090 | Settings UI | M9 | T-040, T-005 | low | done (Opus) |
| T-091 | Error toasts, empty and loading states | M9 | T-050 | low | done (Opus) |
| T-092 | Performance pass on a 10k-line diff | M9 | T-031 | medium | done (Opus; on-screen check open) |
| T-093 | Release build + app bundle | M9 | all | medium | done (Opus) |

## Coverage of `PROMPT.md` §7 acceptance checklist

| §7 item | Cards |
|---|---|
| Queue screen | T-020, T-022, T-050 |
| Description screen + Start bar | T-051 |
| Workspace sidebar, step header | T-060, T-061 |
| Hunk cards, dual numbers, intra-line, syntax + scope label, `[`/`]`, collapsed category, dim | T-010, T-011, T-012, T-015, T-031, T-033 |
| Vim cursor, j/k, ⌃D/⌃U, visual line + yank | T-007, T-006, T-032 |
| `l` / `u`, progress everywhere | T-030, T-033, T-060 |
| Inline comment composer | T-080 |
| Inline agent notes | T-072 |
| Agent chat panel | T-070, T-073 |
| Verdict screen | T-081, T-082 |
| Persistence, plan cache, PR updates | T-013, T-040, T-071 |
| Per-file cards, gap separators, dimmed expansion | T-015, T-031 |
| Function context / scope row | T-011, T-014 |
| Jump back to changes, re-collapse | T-007, T-015 |
| Token diff, no `@@` | T-012, T-031 |
| 1git look | T-002, T-004, T-005 |
