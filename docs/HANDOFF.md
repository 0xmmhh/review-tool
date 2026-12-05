# HANDOFF: review tool (Rust + GPUI)

Last updated: 2026-11-30 (after T-178). **Read this first in every new session.** Then read `tasks/INDEX.md` for statuses and the task file of the task you pick up. **Start with §0 (what to do next).**

> **Warning:** this file was emptied once by accident (commit T-144, 0 bytes) and restored from git on 2026-11-29. Edit it with targeted replacements; never redirect output into it (`> docs/HANDOFF.md`) or write it from a short buffer.

## Next steps after the desktop tab redesign

1. **Distribute without Rust.** Validate the existing binary installers on clean Windows and macOS systems. Check that installation, first launch, and upgrades work without Rust, that temporary files are cleaned up, and that drafts and settings survive upgrades. On Windows, build and test the planned signed, timestamped per-user setup wizard. Detect Git and `gh`, offer to install missing prerequisites, and keep `gh auth login` interactive. See [RELEASING.md](RELEASING.md).
2. **Review Conversation separately.** Assess readability, thread navigation, and replies in the new folder-tab layout before changing the workflow.
3. **Prototype multi-range AI questions.** Try sending one question about several non-contiguous diff selections, with links back to each range. Use Zed as a reference and verify that links land on the correct file and diff side.
4. **Explore optional relative line numbers.** Use Zed as a reference. Keep absolute file line numbers for comments and links; relative numbering should affect display only.

**State 2026-12-03 (T-181):** this checkout is `~/review-tool` (remote `0xmmhh/review-tool`, **public**). T-181 holds the work done here after T-178: "Finish review" opened with `v` from Code (CI moved to Description; T-179/T-180 from `~/Desktop/code-review-tool-spec/app` were never pushed and are not in this history), `Shift+L` marks reviewed, `]f`/`[f`, reviews pinned to the reviewed head, and the AI notes rework: a one-line-per-note list under the AI summary (`Note.title`, plan key `review-plan-v3`), dot counts on step rows, `x` hides one note (a mark left of the line number shows it again, saved in the plan), `N` hides all for the session, "Show more" on long notes, a jump to a note centres it. Line endings are LF, enforced by `.gitattributes`. **T-183 (2026-12-05):** notes draw markdown (folded: one styled paragraph clamped to two lines; "Show more": full blocks, height from `rows::note_md_lines`), "Comment with this" and `⇧M` removed, note buttons use `ButtonKind::Card` (brighter label and key hint) and drop their key hints when the diff is narrower than 400 px. Dev hook `REVIEW_EXPAND_NOTES=1` opens every note in full. The step header shows the whole instruction (a third of the window at most, then it scrolls) with no tooltip; the step rows in the sidebar have no tooltips; a note's "Hide all" (`N`) sits in its header and "Hide" (`x`) in its footer; note key hints come from the keymap, as `?` shows them. New keys so that every button has one: `e` (note Show more/less), `⌘.` (Stop in Ask, also while the field has the focus), `O` (queue: open a local repository); "Open PR from link…" shows `/`. **Conversation (T-183):** the three lists (PR comments, reviews, inline comments) are read with `gh api --paginate`, so nothing stops at 100; inline entries carry `reply_to` (replies join the thread of the comment they answer, so two threads on one line or two outdated comments in one file stay apart) and `diff_hunk`, whose last four lines are drawn under the thread coloured like the diff (`timeline::hunk_tail`). Your own pending review is still not shown. Not read: resolved state, commits/labels/merge events. **Installers (T-184):** `install.sh` / `install.ps1` check git and gh, find the package manager (brew/port, winget/scoop/choco), show the exact command and ask before running it, offer `gh auth login`, then install Review; `--yes` / `REVIEW_YES=1` skips questions. All system access is behind `sys_*` / `Sys-*` functions, which `scripts/install-demo.sh` / `install-demo.ps1` replace to play 10-11 situations (errors, retry, decline) against a pretend machine; `scripts/test-install.sh` (in `check.sh`) runs them headless, and Windows CI runs the PowerShell demo in 7 and 5.1. The `.ps1` files were written without a PowerShell on the dev Mac: the first real run is that CI step. The release workflow now attests the zips, SHA256SUMS and install scripts (`gh attestation verify`). The open AI summary has a slim scroll thumb (`components::scroll_thumb`); dev hook `REVIEW_SUMMARY_OPEN=1` opens it. Next: CI on Windows/Linux (Arch) as a gate, then a beta release (`docs/RELEASING.md`).

## 0. Start here: what to do next (2026-11-29)
State: `main` is at T-177, `./scripts/check.sh` passes, `main` is in sync with `origin/main`. **The installed `~/Applications/Review.app` may be older than `main`: run `scripts/bundle.sh --install` before asking the user to test.** `website/` was deleted in T-156 (user's call).

**Decisions the user made on 2026-11-29 (T-154):** keyboard actions are instant, with a Settings switch "Animate key presses"; Solid is the default look (Glass stays as an opt-in); the four ported themes bring their own fonts; Cute Cupcake's accent text is darkened; the footer name stays plain text until there is an account feature. **Skipped on purpose:** Impeccable `critique` and more VS Code themes (the user will say when). Feedback items 1-5 of the T-156 batch are all done (T-157, T-158); a terminal inside the Ask panel was dropped.

**The plan (agreed with the user, 2026-11-29, after a general review). Functionality first, looks last. One task per line, in this order:**
1. ~~T-165~~ docs brought up to date (this file, `ARCHITECTURE.md`, INDEX).
2. ~~T-166~~ done: `view.rs` (9.8k lines) is now `view/` with 17 files, see ARCHITECTURE. The biggest are `mod.rs` (1.3k) and `changes.rs` (1.2k).
3. ~~T-167~~ done: step rows read "N of M reviewed" without repeating the file, room under the last card, no Ask pill/hint when the agent is not installed (`a` then toasts).
3b. ~~T-168~~ done (user feedback): no empty band under a short step, and the cursor reaches the lines revealed by `[` `]` (`rows::Stop`, `AppView::stop_list`).
4. ~~T-169~~ done: two live tests (write paths as `0xjjdd`, second round on PR #3), no bugs found. Approve/request changes as a reviewer (`0xmmhh`) and typing in the composer were not covered; see `tasks/T-169.md`. Run them with the commands in the test docs; PR #3 of the playground now has a commit after `0xmmhh`'s review on purpose.
5. ~~T-170~~ done, **nothing is public yet (user, 2026-11-29)**: the public repo will hold only the project (no screenshots, docs, task cards, CLAUDE.md, dev scripts). `scripts/export-public.sh <dir>` builds that tree from an allowlist; `release/README.public.md` is its README (keep it in sync with `README.md`); `scripts/install.sh` + `.github/workflows/release.yml` publish and install `Review.app` (arm64 + x86_64). Still to do after the next push: run `gh workflow run release.yml --ref main` to test the Intel build, then a Homebrew tap. Publishing steps are at the end of `tasks/T-170.md`.
6. ~~T-171~~ done: a finished step shows a "Step N done" card (changes, functions, +/-, Next step / Go to Submit), `view/step_done.rs`.
6b. ~~T-172~~ done (user feedback): Submit tab without the repeated PR title and the subtitle, "cancel writing", placeholder "Add a note".
6c. ~~T-173~~ done (user feedback): minimum window width 560 pt (a tiled half of a 1280 pt screen sticks out of the screen at 760), the description card fits its text, dev hook `REVIEW_WINDOW=WxH`.
6d. ~~T-175…T-177~~ done (user, 2026-11-30: "zrób port teraz bo to do testów", before T-174): **Windows port.** `shell::platform` (paths `%APPDATA%\review`, `cmd /C`, PATHEXT, no console windows), Ctrl stands for ⌘ off a Mac (`Keymap::ctrl_means_cmd`, `AppView::pc_keys`, `platform::key_text` in keycaps), own caption buttons + `Drag` band + Mica (`chrome.rs`, dev hook `REVIEW_PC_CHROME=1` shows them on a Mac), `review.exe` with icon, `Review-windows-x86_64.zip` in `release.yml`, `scripts/install.ps1`. Windows CI: all tests pass, app starts (`tasks/T-177-windows-smoke.png`). **Open:** the user tests on a real Windows machine (keys, drag/snap, buttons, agent, install.ps1); build from source there with `cargo build --release -p ui`, or take `review.exe` from the release workflow's artifact (`gh workflow run release.yml --ref main`).
7. **T-174 (looks): README and screenshots.** `docs/img/*` still show the old words ("approve", "0 of 8 changes approved") and the README calls the tab "Conversation" (the app says "Comments"). Retake with `shot.sh`; read `?`, Ask and the setup screens in all four themes; title bar in Solid.
7b. ~~T-178~~ (docs only) recorded the review-in-Conversation prototype and the TUI mock below.
8. **T-179: make "review lives in the Conversation tab" real** (user, 2026-11-30, after trying the prototype). **Prototype: branch `proto/review-in-conversation` (commit `b2d9be6`, cut from `db5ab98` = T-173; `main` has moved on with T-175…T-177, so rebase and expect conflicts in `view/keys.rs`, `view/sidebar.rs`, `view/comments.rs`, `view/submit.rs`).** It is installed once as `Review.app`; to go back build from `main`.
   - **What it does:** the tab strip is Code / Conversation (no Submit). The Conversation ends with a decision block: the CI card (if the repo has CI), then "Finish your review" (note field, Comment / Request changes / Approve) or, after a review was sent, the "You requested changes · Sent…" card. `v` and the "Finish review" button at the end of the last step (`view/step_done.rs`) open the Conversation scrolled to that block; ↵ then writes the verdict (`AppView.conv_at_verdict`, `conv_to_verdict`); "Write another review" scrolls back to the form. A local review gets the same block in its Conversation tab. `view/submit.rs::verdict_blocks` is the old Submit page split into parts.
   - **User's verdict on it:** layout is OK as it is now (CI above the verdict at the end, like GitHub's merge box); remove the sentence "A local review has no conversation. Open a GitHub PR to see one." from the local-review block (only the card stays).
   - **Tested (2026-11-30), all fine:** `Y` copies the review for an agent (clipboard checked, then restored); `q` on the sent card goes back to the queue; 40 mock comments (`REVIEW_MOCK_COMMENTS=40`) still end at the block; the wide window shows a sidebar with two tabs. **Not tested:** an own PR (the block with "Copy as AI prompt"), split view, narrow window (AeroSpace keeps test windows at 720 pt; use `REVIEW_WINDOW` on a floating window), typing a real review.
   - **Open design question (explain it to the user, they did not follow it):** the Conversation has two text fields on screen at once: the verdict note inside the block and the pinned "Reply to the conversation…" field under it. Both look alike but do different things (a note goes into the review you send with the verdict, a reply is posted at once as a comment on the PR). Options: (a) the pinned reply field collapses to a one-line "Reply ↵" bar while the decision block is on screen; (b) the verdict block starts folded as three buttons and only opens its note field on ↵ or a click; (c) keep both and label them ("Reply now" / "Note with your verdict"). Decide with the user before cleaning up.
   - **Cleanup to do (user: "do it"):** remove the dead `Tab::Verdict` (`shell::Tab`, `Navigator` tests, `tab_index`, `tab_spots`, `fx.verdict_in`, `verdict_scroll`, `render_verdict`, `verdict_key` scroll branches); rename the key label "Submit" in `shell/src/keymap.rs` (the `?` sheet) to "Finish review"; README table and text ("tab: next tab (Code, Conversation, Submit)"), `release/README.public.md`, HANDOFF §1 (`v` shows the verdict); the placeholder under the pinned reply field ("↵ reply" hints) so they make sense next to the verdict; tests for the new key paths; update `tasks/` and the screenshots in T-174.
9. **T-180: mock of the app as a terminal TUI** (user, 2026-11-30). A mock only (a design, no implementation), kept in `docs/tui-mock/` (private; not part of the public export). Show how the same review would look and work in a terminal: the queue, the description, the Code tab (steps on the left, diff with the function context and the keys bar), a finished step, the Conversation with the verdict block, the Ask panel, the `?` sheet. At least an 80×24 and a 120×40 variant of the Code tab. Plain text frames with ANSI colours taken from the Solid theme (`shell::ported`, default Fili dark), plus one page (an Artifact or a static HTML) that shows them in a terminal-like box. Say what a TUI loses (avatars, animation, mouse-only things, proportional fonts) and what it keeps (every key is already a key). Note for the decision afterwards: the logic crates (`diff`, `git`, `store`, `agent`, `shell`) have no GPUI, so a TUI (for example with `ratatui`) could reuse them as they are; the user runs the Rex terminal. Ask the user whether to build it after they have seen the mock.

**Later, no date:** GitHub account and login (user: discuss security first: keep `gh`, or an OAuth device flow with the token in the Keychain; the footer name then becomes an account menu with sign out), README GIFs, Windows/Linux (findings in `tasks/T-163.md` and `tasks/T-164.md`), theme colours in settings, motion tuning (`improve-animations` / `transitions-polish` on the shortened motion of T-148), more themes (recipe in §5), button proposals 5-11 in `tasks/T-118.md`.

**Rules from the user that still apply:** anything that can be clicked must be clickable, anything with a key can be clicked (`key_btn` / `act_btn` / `RowAction`); keep new UI text plain (no "gap", "hunk", "backdrop", "involved"); a change is "Reviewed", only the PR verdict on Submit is "Approve".

## 1. What we are building
A native macOS app for reviewing GitHub pull requests, driven by the keyboard. It is a **1:1 replica of two screen recordings** of an existing tool (look, layout, keys, and above all the *motion*).
- `j/k` move, `l` approves a hunk ("Looks good"), `m` comments, `a` asks an agent, `⌘J`/`⌘K` go to the next/previous step (the video has `^J`; the user chose ⌘ on 2026-11-27), `v` shows the verdict.
- The three pillars named in the video: **structural diff · function context · instant file loads**. Never show raw `@@` headers.

Source documents (in `../review-tool-handoff/`):
- `PROMPT.md`: full functional spec (screens §3, keys, C.3a function context, §7 acceptance checklist). Its §1A ("match 1git") is **superseded**.
- `MOTION.md`: **binding** look + motion catalog M1–M13, measured frame by frame from the videos (durations, easing, sequences).
- `CONTRACT.md`: canonical types/seams (HunkId etc.).
- `screenshots/v1-*`, `v2-*`: reference frames from the videos (the `1git-*` ones are obsolete).
- Source videos: `~/Downloads/Dmitriy_Kovalenko_-_imagine_vim_but_for_code_review_*.mp4` (v1, 52 s) and `~/Downloads/x-downloader.com_ctkoHq.mp4` (v2, 140 s).

## 2. The user (important)
- Writes in **Polish**; answer in Polish. Code, docs, commits and task files are in English.
- **Look since T-112 (user's choice):** tabs Code / Comments / Submit, ⌘B collapses the sidebar to a rail. MOTION.md still holds for motion, no longer for colours and names.
- **Look since T-147…T-153 (user's choice, 2026-11-28/29): Solid, VS Code-like.**
  - Themes (Settings → Theme): four ported **1:1** from VS Code themes (`shell/src/ported.rs`: Fili.VSCode2026 Dark = default, Omarchy, Cursor Dark, Cute Cupcake) then the 20 full themes of T-145 (`shell/src/themes.rs`: colours + syntax + fonts). Only the colour-only Indigo palette was removed (T-151 wrongly removed the 20 too; T-152 restored them).
  - A ported theme is always Solid and keeps the author's colours exactly (no contrast nudging).
  - Settings → Glass tint / Backdrop (glass, solid, aurora) apply to the 20 full themes only.
  - Sidebar (T-153, after Mistral Vibe): toggle, back and forward arrows (screen history, no search icon), a darker well with the active tab raised, a footer with a rounded tile + name + "GitHub".
  - The user wants the look **checked on screen by me** (`scripts/shot.sh`) before I say it is done.
- **User decisions that override the videos (2026-11-27):** no keycaps inside words ("Queue", not "[Q]ueue"); `tab` cycles the sidebar tabs; "Low risk" instead of "Plumbing"; "Approved" instead of "Looks good"; "expand" instead of "unfold"; ⌘J/⌘K for steps; GitHub avatars of PR authors; fonts Helvetica Neue + JetBrains Mono 13 (settings). 2026-11-28: the queue lists "Waiting for you" first.
- **Wants it 1:1 like the videos.** The 1git look was dropped on 2026-11-26 (D16).
- **The feel (animations, transitions, smoothness) is the selling point.** Every UI change should eventually get its motion from MOTION.md.
- **Current priority (2026-11-27): functionality first, look and motion later** (user: "Na razie najważniejsza jest funkcjonalność, potem skupimy się na wyglądzie"). Go task by task, in the order of §6.
- **Liked the translucent "liquid glass" window. Disliked the painted purple gradient.** (2026-11-29: the default look is now Solid; the user wants Glass back later as an optional feature, so keep that code.)
  - Default = blurred window + neutral tint. `REVIEW_GLASS_TINT=00..ff` tunes it; `REVIEW_BACKDROP=aurora` paints the video gradient.
  - Resolved 2026-11-27 (T-023): the desktop never showed through. gpui-component's `Root` painted an opaque theme background. It is now transparent (`main.rs`), so the blur shows. **The user likes the real glass** (2026-11-27). Keep it.
- **Agent model (2026-11-27): `opencode-go/muse-spark-1.3-contributor`**, set in the user's `settings.json` `agent_cmd` (`omp --mode acp --model …`). omp's own default would be kimi-k3.1-pro.
- **Agent: omp** (`omp --mode acp`, user's choice 2026-11-27; opencode is installed but fails here). Override with `REVIEW_AGENT_CMD`. Planning runs automatically on PR open (user's choice); cache it per commit.
- Uses **AeroSpace** (tiling WM): windows are resized/moved, often off-screen on another workspace. GitHub account: `0xmmhh` (PRs graftui#72, lazypihole#18).
- **Never send synthetic keystrokes (osascript) while the user is using the Mac.** Keys go to the frontmost app (it happened once with YouTube in front). Prefer dev hooks + stderr logs (§5).
- **Rules the user added in this session (also in `CLAUDE.md`):** after every change, build and launch the app (`scripts/bundle.sh --install`, quit the old `Review`, `open ~/Applications/Review.app`) and list what to test; for any visual change, look at a screenshot before saying it is done; motion under 300 ms, ease-out only, interruptible, nothing from scale 0 (applied in T-148; CSS-only items from their notes do not apply to GPUI).
- Workflow history: first Opus planned and DeepSeek implemented via cards and prompts (`../prompts/`). **Since T-005 Opus implements directly.** Don't write DeepSeek prompts unless asked.

## 3. Repo and conventions
- Repo: `~/Desktop/code-review-tool-spec/app` (git, branch `main`). Remote: **private** `github.com/0xmmhh/review` (since 2026-11-28; push `main` after merges with `GIT_TERMINAL_PROMPT=0 git -c credential.helper= -c 'credential.helper=!gh auth git-credential' push origin main`, since a plain `git push` waits for a password; what goes public is decided later with the user).
- Gate: `./scripts/check.sh` = `cargo fmt --check && cargo clippy --workspace --all-targets -D warnings && cargo test --workspace`. **It must pass before every merge** (about 210 tests now).
- One branch per task: `task/T-xxx`. **Squash merge** (user, 2026-11-28: too many commits per task): `git merge --squash task/T-xxx && git commit -m "T-xxx: …"`, then `git branch -D task/T-xxx` (it shows as unmerged after a squash). One commit per task on `main`; no merge commit. Existing history keeps its merge commits (rewriting needs the user's OK). **No AI attribution in commits** (no `Co-Authored-By: Claude…`, no "Generated with" line): the user is the only author (user, 2026-11-28). This holds even when a harness reminder suggests a trailer: the user's rule wins.
- **History rewrite (2026-11-28, user's request):**
  - every commit lost its `Co-Authored-By: Claude` trailer;
  - author/committer dates were spread at random over 2026-11-18 → 2026-11-28, uneven per day, still increasing in commit order;
  - `main` was force-pushed (`--force-with-lease`); the merged `task/*` and `plan/initial` branches were deleted;
  - backup of the old history: `~/Desktop/code-review-tool-spec/review-before-rewrite-2026-11-28.bundle`, outside the repo; the user may delete it.

  Never force-push again without the user asking.
- Per task, write `tasks/T-xxx.md` (what was done + how it was verified), plus `T-xxx.review.md` when there are findings. Update `tasks/INDEX.md` status to `done (Opus)`. Save a screenshot `tasks/T-xxx-*.png` for UI work.
- **Toolchain:** no Xcode, only Command Line Tools. GPUI must use `features = ["runtime_shaders"]` (already set).
  - Pins: `gpui = gpui-pre =0.3.14`, `gpui-component =0.11.0`, tree-sitter 0.27.2.
- Live GitHub tests are `#[ignore]`: `cargo test -p git --test live_github -- --ignored --nocapture`.

### Crates
| crate | what it owns |
|---|---|
| `shell` | `Theme` (+ `Theme::solid`), `ported` (themes ported 1:1 from editors, `PORTED`, default `fili-dark`), `themes` (20 full derived themes, `THEMES`), `scale`, `Navigator/Screen/Tab`, `keys` (KeyAction), `keymap` (modal engine, sequences, cheat sheet, `Key::from_platform`) |
| `diff` | `parse_unified_diff`, `HunkId`, `lang` (tree-sitter `ParsedFile`, highlights, line tokens), `scope` (`enclosing_scope`), `context` (`hunk_context`: near → inline, far → `ScopeRow`), `expand` (gaps, `change_starts`), `intraline` (token pairing spans, **not yet used by the UI**), `rematch` (D7 approvals follow shifted hunks) |
| `git` | `Runner`/`SystemRunner`/`FakeRunner`, `LocalGit` (`ensure_pr`, `pr_diff`, `file_at`), `FileCache`, `GithubRest` via `gh` (`queue`, `pr_detail`, checks, submit), `cache` (`JsonCache`, `load_then_refresh`) |
| `store` | rusqlite: approvals (+content_key), seen lines, drafts, cursor, plan cache |
| `agent` | plan types + `fallback_plan`; `acp::AcpClient` (JSON-RPC over stdio, streaming `Update`s, permission policy, `login_path`) |
| `ui` | the `review` binary (see below) |

### `ui` modules
- `main.rs`: args, window (blurred, transparent titlebar, min 1100×700, VibrantDark). `--demo`, `--offline`, `--sandbox`, `--gallery`, `REPO [BASE]`.
- `view/` (T-166, was one 9.8k-line `view.rs`): `mod.rs` has `AppView`, `Fx` and shared helpers; the screens are in sibling files (table in `docs/ARCHITECTURE.md`). `AppView` (also `History` for the sidebar arrows, `card_radius()`, `user_tile`). Key dispatch, screens (queue, description, sidebar, step header, changes, verdict, help), PR open/prepare, motion state `Fx`.
- `session.rs`: `Session` (one review: hunks, steps, files from disk, tree-sitter cache, store). Constructors: `load` (local git diff), `from_pr` (GitHub PR worktree), `demo`, `empty`.
- `queue.rs`: `QueueModel` (sections, selection, show older, relative time).
- `markdown.rs`: PR body → blocks.
- `rows.rs`: pure row model (`build` → file cards of fixed-height rows, `cursor_offset`, `runs`).
- `diffview.rs`: draws a `CardModel` (`file_card`), with syntax from `Session::line_syntax` and spans from `Session::word_spans`.
- `motion.rs`: easing, `Tween`, `Smooth`, `SmoothScroll`, `follow_offset`, `reduced_motion`.
- `chrome.rs`: backdrop (`Glass`, `Aurora`, `Solid`) + top drag band (`no_drag` for controls in it).
- `settings.rs`: also `solid()`, `rr(v)` (corner radius, 2–4 px in Solid) and `pill()` (999 in Glass, 4 in Solid).
- `components.rs`: keycap, mnemonic, buttons, rows, glass bar, avatar, tooltip.
- `assets.rs`: embedded Lucide icons.
- `gallery.rs`, `sandbox.rs`, `demo.rs`.

### Runtime paths
`~/Library/Application Support/review/`:
- `cache/` (queue + PR detail JSON); `avatars/` (GitHub pictures, 7-day refresh);
- `workspace/<owner>-<repo>` (blobless clones) + `<owner>-<repo>-pr<N>` (worktrees);
- `review.db` (PR progress).

`$REVIEW_HOME` overrides the base; `$REVIEW_CACHE_DIR` overrides the cache.
- `settings.json` (T-040, panel T-090): agent_cmd, glass_tint, backdrop, reduced_motion, workspace, ui_font, code_font, code_size, diff_view. Precedence: env var > file > default. Local reviews store progress in `<repo>/.git/review.sqlite`.

## 4. Done (see INDEX.md for all)
**Engine:**
- T-001/002/007/010/011/012/013/014/015: diff, tree-sitter, scope, function context, gaps, re-match.
- T-020/021/022: GitHub, checkout, cache.

**UI:**
- T-003/004/005/006: GPUI, components, keymap, `?`.
- T-100: video look. T-101/102: motion engine + focus/expand/approve/step-change motions.
- T-050: real queue. T-051: description + markdown. T-030: open a PR → checkout → diff → review. T-060: sidebar with real PR meta/title/excerpt, `d` → `Enter` round trip. T-031: file cards + gap rows (`rows.rs` model), tree-sitter syntax on both sides, token spans. T-032: block cursor, `V` visual line + `y` yank (`yank.rs`), `^D/^U`. T-033: collapsed hunks as one cursor stop, approved/category rows, `space` unfolds approved, dim after focus. T-061: clickable steps + Next step, overall bar, `file +N`, step list follows. T-023/T-062: Conversation tab (GitHub timeline, reply composer ⌘↵). T-041/T-081: seen lines + Verdict (donut, CI checks, verdict text, Copy for an agent). T-080/T-082: `m` composer under the line, held comments, Comment now, submit as one review.

Verified end to end on graftui#72: 24 hunks, 9 steps.

## 5. How to verify UI work (lessons learned)
- **Run:** `cargo run -p ui --bin review` (GitHub queue), `-- --demo`, `-- <repo>`. The app bundle comes from `./scripts/bundle.sh` (`--install` puts it in `~/Applications`). **For the user to test, run `./scripts/bundle.sh --install`:** the user opens Review.app from `~/Applications`, so a bare `target/release/review` left them on an old build (2026-11-28). Debug is noticeably slower.
- `REVIEW_PROFILE=1` logs frame build times and intervals, plus per frame the cursor's screen y, scroll offset/target and card layout vs. model heights.
- `REVIEW_ASK="question"` opens the Ask panel and asks the real agent about the cursor line after autostart (spends tokens).
- `REVIEW_DRAFT="text"` holds a comment on the cursor line after autostart (local DB only). **Delete test drafts afterwards** (`sqlite3 …/review.db "delete from drafts where …"`), or they would go into the user's real review.
- `REVIEW_HOLD="j:90"` presses a key N times at key-repeat pace (33 ms) after autostart: tests held keys without touching the user's keyboard (FIX-002).
- GPUI pitfall: `ScrollHandle::bounds_for_item` is **unscrolled** (content) position + container origin. Don't subtract the offset.
- Git network calls use `gh`'s token (`git::GIT_AUTH_ARGS`) and never prompt. A credential-manager prompt once hung checkouts (FIX-001).
- **Never address windows by process name** (`first process whose name is "review"`): it hits the user's installed Review.app. Use the debug build's PID (`pgrep -f target/debug/review`, `unix id`). It once resized the user's window.
- **Never test `zw` (or anything that saves settings) against the real settings file:** set `REVIEW_HOME=/tmp/x` first (it once wrote `diff_wrap` into the user's file; restored).
- **Dev hooks:**
  - `REVIEW_WORST=1|2`: GitHub data replaced by worst-case values (long logins/titles/branches/comments, non-Latin text, huge counts); never cached or sent. `2` puts the odd rows first. `REVIEW_KEYS_LATE="jj"` replays keys one by one 9 s after launch. With `REVIEW_AGENT_CMD=false` the UI shows "false" as the agent name; ignore it.
  - `REVIEW_START=workspace`: skip to the local review.
  - `REVIEW_KEYS="jjl?"`: replay keys at start.
  - `REVIEW_OPEN=owner/repo#N` + `REVIEW_AUTOSTART=1`: open a PR and start its review. Add `REVIEW_DELAY_MS=2500` to record the M2/M3 transitions (opens after the delay, waits 1.5 s on the description).
  - `REVIEW_KEYS_AFTER_START='⌘J⌘Jd\n'`: replay keys once the autostarted review began (`^d` = ctrl-d, `⌘j` = cmd-j, `\n` = Enter); logs `review: after keys screen=… step=…`. With `REVIEW_DELAY_MS`, `|`-separated groups play 700 ms apart (for recordings). `\t` = Tab.
  - stderr logs `review: prepared …` / `review: reviewing …`.
  - **`./scripts/check.sh` does not rebuild `target/debug/review`.** Run `cargo build -p ui` before launching the binary.
- **Screenshot of the window (use this, T-153):** `scripts/shot.sh <out.png> [theme-id] [repo]` runs `target/release/review` for ~12 s on a local review of `<repo>` (default `~/.review-sandbox`) and captures the app's own window by id (`scripts/winid.swift`), with no keystrokes and nothing else on screen. Run `cargo build --release -p ui` first, then read the PNG. A scratch repo with ~300 lines and an uncommitted change is enough for the Code tab.
- **No `timeout` on macOS:** use `perl -e 'alarm 20; exec @ARGV' cmd …`. The binary has no `--help`: any argument it does not know opens a window and never exits.
- **Reproducing a scroll/follow bug:** `REVIEW_PROFILE=1 REVIEW_HOLD=j:80 REVIEW_START=workspace REVIEW_AGENT_CMD=false target/release/review <repo>`; the `review: follow …` lines show cursor y, offset and `max`. This found T-149 (the view did not follow the cursor with `reduced_motion: true`, which is the user's setting; `SmoothScroll::to` now writes the jump itself). **Test visual and motion changes with the user's settings in mind** (`~/Library/Application Support/review/settings.json`: `reduced_motion: true`).
- **Importing a VS Code theme (T-150/T-151):** `curl -sL -H "Accept-Encoding: gzip" "https://marketplace.visualstudio.com/_apis/public/gallery/publishers/<publisher>/vsextensions/<extension>/latest/vspackage" -o ext.bin`, `gunzip` it to a zip, unzip into its own empty directory, read `themes/*.json` (strip `//` comments and trailing commas; `include` chains exist). Map colours into a `Ported` entry in `shell/src/ported.rs`: editor / sideBar / panel backgrounds, line highlight, hover, selection, borders, widget, focus, button, text, description, line number, ANSI green/red, warning, gutter added/deleted, diff backgrounds (flatten `#RRGGBBAA` over the editor background), and 12 syntax colours from the token rules (comment, keyword, string, number, type, function, property, tag, attribute, operator, plain, invalid). Check the licence in `package.json`. Then look at it with `scripts/shot.sh`.
- **Screenshot of the window (older recipe):**
  ```sh
  B=$(osascript -e 'tell application "System Events" to tell (first process whose name is "review") to get {position, size} of window 1' | tr -d ' '); screencapture -x -R"$B" out.png
  ```
  Under AeroSpace the window may be off-screen; then a region capture shows whatever covers that area. **Check the image before trusting it.** Better: capture the window by id, which works off-screen and moves nothing: `W=$(aerospace list-windows --all | awk -F'|' '$2 ~ /review/ {gsub(/ /,"",$1); print $1}'); screencapture -x -o -l$W out.png`.
- **Motion recordings without keys:** `REVIEW_AGENT_CMD=false REVIEW_START=workspace REVIEW_DELAY_MS=1 REVIEW_KEYS_AFTER_START='l|⌘j|\t|a|\e\e' target/release/review --sandbox` plays each `|` group 700 ms apart. Record with `screencapture -v`. A state change noticed in `render` must call `window.request_animation_frame()` itself (T-105).
- **Motion:** record the window with `screencapture -v -V 4 -R"$B" rec.mov` while sending keys. Tile the frames with
  ```sh
  ffmpeg -i rec.mov -vf "select='between(n,A,B)',scale=480:-1,tile=6x3" -fps_mode passthrough -frames:v 1 out.png
  ```
  and compare with the video strips (`MOTION.md` §2 lists the timestamps).
- **The bash sandbox cannot open windows.** Launch the app with the sandbox disabled. When the Mac is locked or the display is off, the window gets no frames (`ioreg -n Root -d1 -a | grep -A1 ScreenIsLocked`).
- **Real keys** via `osascript -e 'tell application "System Events" to keystroke "j"'` only work when the app is frontmost. **Ask the user first or check they're idle.**
- macOS reports `?` as key `"?"` with no shift; `Key::from_platform` normalizes it. Keep using it.
- GPUI pitfalls hit so far:
  - an `absolute()` element needs `top_0().left_0()`;
  - scroll containers in flex columns need `min_h_0()`;
  - there is no element blur.

## 6. The plan (do in this order; each line = one task/branch)

### A. Real data (current priority)
1. ~~T-060~~ done. (Items 1–33 below are history; the live plan is §0.)
2. ~~T-031~~ done (virtualization deferred to T-092).
3. ~~T-032~~ done.
4. ~~T-033~~ done.
5. ~~T-061~~ done (`◇ N` badges wait for T-072).
6. ~~T-023 + T-062~~ done (composer typing/⌘↵ untested by me: real keys + outward-facing).
7. ~~T-041 + T-081~~ done.
8. ~~T-080 + T-082~~ done (typing/posting/submitting untested by me: outward-facing).
9. ~~T-070–T-073~~ done: ACP client (omp), planning on open, inline notes, Ask panel. Open: clickable path:line in answers, "Ask" from the composer.
10. ~~T-040, T-091, T-092~~ done. T-092: rows are virtualized per card, cards are built once per frame, neighbour hunks are precomputed. Steady frames take 2 ms on 1500 hunks (was 226 ms). **On-screen check still open:** the Mac was locked. Run the command in `tasks/T-092.md` and look for blank rows when scrolling fast.
11. ~~T-093~~ done: `scripts/bundle.sh [--install]` → `target/Review.app` (icon, ad-hoc signature, login-shell PATH inside the bundle).
12. ~~FIX-003~~ user feedback: ⌘J/⌘K, `P` fallback, `O` opens on GitHub, translucent queue header, tabs spacing, richer PR description. Later items are in `tasks/FIX-003-user-feedback.md`.
13. ~~FIX-004~~: `P` only when someone waits for you, escaped backticks read as code, GitHub avatars (`avatars.rs`), agent model muse-spark. Open question from the user: keep the "[Q]ueue" mnemonic labels?
14. ~~T-090~~ done: settings panel (`⌘,`, gear in the queue), live settings, UI/code font and code size.
15. ~~T-074~~ done: `path:line` in any markdown text (Ask, comments, description) is a link into the diff (`refs.rs`).
16. ~~FIX-005~~ the user's label decisions (see §2).
17. ~~T-103~~ done: M2 sheet drop, M3 hero title + sidebar stagger (`transitions.rs`); fine-tuning notes in `tasks/T-103.md`.
18. ~~FIX-006~~ tab (Root's binding swallowed it; now bound in the view's `ReviewApp` key context). ~~T-102b~~ motion polish (dots, all good/Next step, bar fill, sidebar highlight, key chips).
19. ~~T-104~~ M8 Ask morph (pill ↔ panel, the diff narrows live).
20. ~~T-105~~ M9–M12 (thinking pulse, tool lines, composer push-down, visual pill, tab slide + fade, donut grows).
21. ~~FIX-007~~ comment/composer look, agent logos, Ask ↵ fix; ~~T-106~~ unified/split view (`s`, settings).
22. ~~T-110~~ agent/model/strictness/answers/instructions in settings; `i` marks a PR Important/Critical (stricter plan).
23. ~~T-111~~ first-run checklist (gh, sign-in via `gh auth login --web`, agent), auto-opens when something is missing; `W` in settings.
24. **Backlog from the user (2026-11-27), not started:**
    - **AI summary card:** a short agent-written intro to the PR in the sidebar card under the title (today it is the PR body's excerpt). The user liked the idea; later.
    - **Accent colour:** the user dislikes the mint (2026-11-28): pick a new accent in the design pass (try Impeccable `colorize`), ask with options.
    - **Redesign away from the video:** first step done in T-112 (graphite + mint, Code/Comments/Submit, rail). Further look changes: ask the user.
    - Distribution: a signed/notarized .app or Homebrew cask (needs a Developer ID).
25. ~~T-112~~ graphite + mint palette, outlined pills, Code / Comments / Submit, ⌘B collapses to a rail.
27. ~~T-113~~ keyboard-only pass + vim keys: `]n`/`[n`/`⇧M`/`x` for notes, `⇧⌘↵`/`⌥⌘↵` verdicts, setup checklist keys, `^N/^P/^F/^B/gt/gT/za`, j/k on the description; note card no longer clipped. **Rule from the user: everything must be doable from the keyboard from launch on; new UI gets a key and a keycap.**
28. ~~T-114~~ agent summary from the plan (sidebar card + description page), `gd` drafts your own PR's description (edit, ⌘↵ saves on GitHub), the composer folds away on esc like it opens.
30. ~~T-115~~ feedback batch: draft Write/Preview with live markdown + auto-scroll + description style settings, Comments timeline (`REVIEW_MOCK_COMMENTS=N`), floating step header (no square cuts), min window 760×520 with auto rail, Submit row, "changes" instead of "hunks".
31. **Test setup:**
    - test account **0xjjdd** is logged in to `gh` next to 0xmmhh. The active account must stay 0xmmhh; act as the test account with `GH_TOKEN=$(gh auth token -u 0xjjdd)`;
    - test repo **0xjjdd/review-playground** (public; main needs 1 approval; 0xmmhh is a collaborator);
    - PRs #1–#3 by 0xjjdd ask 0xmmhh for review.
32. ~~T-116~~ narrow layout (lights inset, Ask folds the sidebar or overlays), sent-review card, reviewer stats with time spent, thread code snippets, queue bottom bar with refresh feedback, composer drawer close.
33. ~~T-117~~ functional finish: review state and second round from GitHub (New since your review, Review what's new), open review switches to the latest head, split view wrap/divider/row cursor (← → other side), `]t` thread replies, `/` queue filter, quiet 5-min queue refresh. Merge from the app: dropped (user: reviewers don't merge). **Next: item 29 below (design skills in the agreed order).**
29. **Road to release (user, 2026-11-27), in this order:**
    1. **Button review:** done as a proposal (T-118); fixes 1–4 merged. Proposals 5–11 in `tasks/T-118.md` await the user's decision.
    2. **Design polish with the design skills.** Installed:
       - `emil-design-eng`, `break-ui`, `improve-animations`, `animate`;
       - since 2026-11-28 also `impeccable` (no hooks), `design-taste-frontend` and `transitions-dev`/`transitions-polish`. These are web-oriented, so use their principles, not their code.

       Done so far:
       - T-119: Impeccable critique 26/40 → fixes;
       - T-120: fixed diff frame;
       - T-121: live PR updates, `R`, the pointer stays visible;
       - T-122: description formatting, standalone start button;
       - T-123: `break-ui` with worst-case external data (see below), 8 fixes;
       - T-135/T-136: Impeccable colorize and the second critique's fixes (29/40); the diff has a keys bar that reads the keymap. **Next, in order (user):** hints that follow changed keys (the rest of the sites), Settings search, palette preview, full themes, then themes from files; C# highlighting; release. T-137 settled the T-118 buttons and T-127 motion. Open: rename 'New since your review', Impeccable telemetry;
       - T-134: the rail/⌘B button opens the sidebar over the diff when the window is too narrow;
       - T-133: `?` is a keybinding editor (`Keymap::with_overrides`, `keys` in settings). **Open:** make the hint sites follow changed keys (they are literal text today);
       - T-132: after the palettes: settings own the keys, solid panel, tinted palettes, Markdown step instructions, keycaps show the real key (lower case; upper only with Shift);
       - T-131: palettes (`Theme::palette`, `PALETTES`, Settings → Colours, `REVIEW_PALETTE`), mint removed, light kept, more fonts. **Next in the user's theme plan:** full themes (palette + fonts + style + icons, built-in first, then from files). New colours go through `shell::theme` tokens, never hex in `ui`;
       - T-128: the flicker was a layout feedback loop (a view sized from last frame's measurement of itself). **Never decide layout from `scroll.bounds()` of the thing being laid out.** Verify with byte-compared burst screenshots, not one screenshot;
       - T-127: motion audit; overlays, tab switch and toasts fixed, six proposals (step change 250 ms, asymmetric sidebar fold, …) waiting for the user's feel check in `tasks/T-127.md`;
       - T-126: the rest of break-ui: tooltips for cut text, plan / Ask / settings / setup / narrow window tried with worst-case data (`REVIEW_WORST_ASK`);
       - T-124: the user's feedback on T-123 (queue scroll, folded cursor, frame fits, sideways scroll `zh zl` / wrap `zw`, tables, sidebar fold, summary `gs`). T-125 fixed what the first test found (frame blink / empty frame, `gs` link).

       **Next, in this order (agreed with the user, 2026-11-28):**
       1. ~~`break-ui`~~ done (T-123, T-126). Open decisions in `tasks/T-123.md`: long code lines in unified view (wrap or scroll?), tooltips for truncated text. Not yet tried with worst-case data: agent plan, Ask panel, settings, setup, narrow window.
       2. ~~`improve-animations` + `transitions-polish`~~ audit done (T-127), proposals open; was: audit the motion against MOTION.md and the transitions.dev token scale, then tune.
       3. ~~New accent colour~~ done as palettes (T-131).
       4. Re-run Impeccable `critique` and compare with 26/40.

       Open questions for the user (ask when relevant):
       - button proposals 5–11 in `tasks/T-118.md`;
       - rename "New since your review" (e.g. "Changed since you reviewed")?
       - a live test of the activity toasts: post a comment as 0xjjdd on review-playground (outward-facing, needs an OK);
       - Impeccable telemetry is on (`impeccable telemetry off`)?
    3. **More languages:** syntax highlighting beyond today's grammars (C# first: the user asked for it before).
    4. **Release.** No Developer ID needed: Gatekeeper only blocks files with the quarantine flag (set by browsers, Homebrew casks), and `curl` and source builds do not set it. Plan:
       - a public GitHub repo with Releases holding an ad-hoc signed `Review.app` (arm64 + x86_64);
       - `curl -fsSL …/install.sh | sh`, which puts `Review.app` in `~/Applications` and a `review` command on PATH;
       - a Homebrew tap (`brew install 0xmmhh/tap/review`) as a *formula*, not a cask;
       - later and optionally, a notarized cask (Developer ID, $99/yr) for double-click downloads.
       - **Windows / Linux** (discussed 2026-11-28, not started): GPUI has both backends. To do:
         - window glass: Mica/Acrylic on Windows 11, an opaque dark fallback on Linux;
         - ⌘ → Ctrl in all shortcuts;
         - platform paths instead of `~/Library/Application Support`, no login-shell PATH lookup, no `runtime_shaders`;
         - CI builds per OS (GitHub Actions); packages: AppImage/tar.gz, zip via Scoop/winget (unsigned → SmartScreen warning).

         About 2–3 tasks, plus tests on real machines.
       - **What goes into the public repo:** decide with the user before release (today it is private: `0xmmhh/review`).
    4b. **Settings search** (user, 2026-11-28, later, not now): type in Settings to filter the rows ("mod" shows Model and anything containing it).
    5. **Theme colour settings** (user, 2026-11-28): choosing theme colours in settings, at the very end.
26. **Next:** the leftovers listed in T-102b/T-103/T-104/T-105 "Not done", C# highlighting (later), Ask from the composer. The user wants batches of tasks without asking in between (2026-11-27). **C# highlighting: later.**

### B. Motion backlog (resume when the user says so; spec in MOTION.md)
- **T-102 polish:**
  - header dots turning green one by one;
  - "all good · Next step" sliding in;
  - sidebar step highlight cross-fade + progress bar fill;
  - gap-icon rotation when the cursor passes;
  - fade + drift "blur" approximation.
- **T-103:** M2 queue → description (fade out, the sheet slides down from above) and M3 description → workspace (**hero transition**: the PR title flies into the sidebar; the sidebar and cards build in).
- **T-104:** M8 agent panel dock (the "Ask Codex" pill morphs into the panel, the diff narrows); with T-073.
- M9–M12 alongside their features (streaming shimmer, composer push-down, visual pill, donut arcs).
- Real blur would need a custom GPUI shader. Only if the user asks.

### C. Known gaps / tech debt
- No grammar for C#/others: plain text.
- The first frame of a huge file waits for the one-time tree-sitter highlight (~200 ms for 2×12k lines). It could move to a background thread.
- `view.rs` is ~1900 lines. Split per screen (queue / description / workspace / verdict) when touching it heavily.
- Steps come from the agent's plan (T-071), cached per diff. Fallback: one step per file.
- `docs/ARCHITECTURE.md` is partly stale: it still names `ensure_checkout` and 1git chrome. The code and this file win.
- Glass tint default awaits the user's feedback (§2). Real glass shows since T-023.
- Markdown tables render as plain text.
