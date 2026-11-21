# HANDOFF: review tool (Rust + GPUI)

Last updated: 2026-11-27 (after T-030). **Read this first in every new session.** Then read `tasks/INDEX.md` for statuses and the task file of the task you pick up.

## 1. What we are building
A native macOS app for reviewing GitHub pull requests, driven by the keyboard. It is a **1:1 replica of two screen recordings** of an existing tool (look, layout, keys, and above all the *motion*).
- `j/k` move, `l` approves a hunk ("Looks good"), `m` comments, `a` asks an agent, `^J` goes to the next step, `v` shows the verdict.
- The three pillars named in the video: **structural diff · function context · instant file loads**. Never show raw `@@` headers.

Source documents (in `../review-tool-handoff/`):
- `PROMPT.md`: full functional spec (screens §3, keys, C.3a function context, §7 acceptance checklist). Its §1A ("match 1git") is **superseded**.
- `MOTION.md`: **binding** look + motion catalog M1–M13, measured frame by frame from the videos (durations, easing, sequences).
- `CONTRACT.md`: canonical types/seams (HunkId etc.).
- `screenshots/v1-*`, `v2-*`: reference frames from the videos (the `1git-*` ones are obsolete).
- Source videos: `~/Downloads/Dmitriy_Kovalenko_-_imagine_vim_but_for_code_review_*.mp4` (v1, 52 s) and `~/Downloads/x-downloader.com_ctkoHq.mp4` (v2, 140 s).

## 2. The user (important)
- Writes in **Polish**; answer in Polish. Code, docs, commits and task files are in English.
- **Wants it 1:1 like the videos.** The 1git look was dropped on 2026-11-26 (D16).
- **The feel (animations, transitions, smoothness) is the selling point.** Every UI change should eventually get its motion from MOTION.md.
- **Current priority (2026-11-27): real data first, motion later.** Go task by task, in the order of §6.
- **Liked the translucent "liquid glass" window. Disliked the painted purple gradient.**
  - Default = blurred window + neutral tint. `REVIEW_GLASS_TINT=00..ff` tunes it; `REVIEW_BACKDROP=aurora` paints the video gradient.
  - **Open question to the user:** whether the desktop actually shows through on their screen, and which tint they want. If nothing shows through, GPUI's NSVisualEffectView setup needs a fix.
- Uses **AeroSpace** (tiling WM): windows are resized/moved, often off-screen on another workspace. GitHub account: `0xmmhh` (PRs graftui#72, lazypihole#18).
- **Never send synthetic keystrokes (osascript) while the user is using the Mac.** Keys go to the frontmost app (it happened once with YouTube in front). Prefer dev hooks + stderr logs (§5).
- Workflow history: first Opus planned and DeepSeek implemented via cards and prompts (`../prompts/`). **Since T-005 Opus implements directly.** Don't write DeepSeek prompts unless asked.

## 3. Repo and conventions
- Repo: `~/Desktop/code-review-tool-spec/app` (git, branch `main`).
- Gate: `./scripts/check.sh` = `cargo fmt --check && cargo clippy --workspace --all-targets -D warnings && cargo test --workspace`. **It must pass before every merge** (173 tests now).
- One branch per task: `task/T-xxx`. Merge with `git merge --no-ff -m "Merge task/T-xxx: …"`, then delete the branch. Every commit ends with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Per task, write `tasks/T-xxx.md` (what was done + how it was verified), plus `T-xxx.review.md` when there are findings. Update `tasks/INDEX.md` status to `done (Opus)`. Save a screenshot `tasks/T-xxx-*.png` for UI work.
- **Toolchain:** no Xcode, only Command Line Tools. GPUI must use `features = ["runtime_shaders"]` (already set).
  - Pins: `gpui = gpui-pre =0.3.14`, `gpui-component =0.11.0`, tree-sitter 0.27.2.
- Live GitHub tests are `#[ignore]`: `cargo test -p git --test live_github -- --ignored --nocapture`.

### Crates
| crate | what it owns |
|---|---|
| `shell` | `Theme` (video palette, Tokyo Night syntax), `scale`, `Navigator/Screen/Tab`, `keys` (KeyAction), `keymap` (modal engine, sequences, cheat sheet, `Key::from_platform`) |
| `diff` | `parse_unified_diff`, `HunkId`, `lang` (tree-sitter `ParsedFile`, highlights, line tokens), `scope` (`enclosing_scope`), `context` (`hunk_context`: near → inline, far → `ScopeRow`), `expand` (gaps, `change_starts`), `intraline` (token pairing spans, **not yet used by the UI**), `rematch` (D7 approvals follow shifted hunks) |
| `git` | `Runner`/`SystemRunner`/`FakeRunner`, `LocalGit` (`ensure_pr`, `pr_diff`, `file_at`), `FileCache`, `GithubRest` via `gh` (`queue`, `pr_detail`, checks, submit), `cache` (`JsonCache`, `load_then_refresh`) |
| `store` | rusqlite: approvals (+content_key), seen lines, drafts, cursor, plan cache |
| `agent` | plan types + `fallback_plan` (one step per file); ACP is a stub |
| `ui` | the `review` binary (see below) |

### `ui` modules
- `main.rs`: args, window (blurred, transparent titlebar, min 1100×700, VibrantDark). `--demo`, `--offline`, `--sandbox`, `--gallery`, `REPO [BASE]`.
- `view.rs`: `AppView`, the big one. Key dispatch, screens (queue, description, sidebar, step header, changes, verdict, help), PR open/prepare, motion state `Fx`.
- `session.rs`: `Session` (one review: hunks, steps, files from disk, tree-sitter cache, store). Constructors: `load` (local git diff), `from_pr` (GitHub PR worktree), `demo`, `empty`.
- `queue.rs`: `QueueModel` (sections, selection, show older, relative time).
- `markdown.rs`: PR body → blocks.
- `diffview.rs`: hunk card renderer. **Old: one card per hunk, simple `syntax.rs` tokenizer, position-based word spans.**
- `motion.rs`: easing, `Tween`, `Smooth`, `SmoothScroll`, `follow_offset`, `reduced_motion`.
- `chrome.rs`: backdrop + top drag band (`no_drag` for controls in it).
- `components.rs`: keycap, mnemonic, buttons, rows, glass bar, avatar, tooltip.
- `assets.rs`: embedded Lucide icons.
- `gallery.rs`, `sandbox.rs`, `demo.rs`.

### Runtime paths
`~/Library/Application Support/review/`:
- `cache/` (queue + PR detail JSON);
- `workspace/<owner>-<repo>` (blobless clones) + `<owner>-<repo>-pr<N>` (worktrees);
- `review.db` (PR progress).

`$REVIEW_HOME` overrides the base; `$REVIEW_CACHE_DIR` overrides the cache. Local reviews store progress in `<repo>/.git/review.sqlite`.

## 4. Done (see INDEX.md for all)
**Engine:**
- T-001/002/007/010/011/012/013/014/015: diff, tree-sitter, scope, function context, gaps, re-match.
- T-020/021/022: GitHub, checkout, cache.

**UI:**
- T-003/004/005/006: GPUI, components, keymap, `?`.
- T-100: video look. T-101/102: motion engine + focus/expand/approve/step-change motions.
- T-050: real queue. T-051: description + markdown. T-030: open a PR → checkout → diff → review.

Verified end to end on graftui#72: 24 hunks, 9 steps.

## 5. How to verify UI work (lessons learned)
- **Run:** `cargo run -p ui --bin review` (GitHub queue), `-- --demo`, `-- <repo>`.
- **Dev hooks:**
  - `REVIEW_START=workspace`: skip to the local review.
  - `REVIEW_KEYS="jjl?"`: replay keys at start.
  - `REVIEW_OPEN=owner/repo#N` + `REVIEW_AUTOSTART=1`: open a PR and start its review.
  - stderr logs `review: prepared …` / `review: reviewing …`.
- **Screenshot of the window:**
  ```sh
  B=$(osascript -e 'tell application "System Events" to tell (first process whose name is "review") to get {position, size} of window 1' | tr -d ' '); screencapture -x -R"$B" out.png
  ```
  Under AeroSpace the window may be off-screen. Then the capture shows whatever covers that area. **Check the image before trusting it.**
- **Motion:** record the window with `screencapture -v -V 4 -R"$B" rec.mov` while sending keys. Tile the frames with
  ```sh
  ffmpeg -i rec.mov -vf "select='between(n,A,B)',scale=480:-1,tile=6x3" -fps_mode passthrough -frames:v 1 out.png
  ```
  and compare with the video strips (`MOTION.md` §2 lists the timestamps).
- **Real keys** via `osascript -e 'tell application "System Events" to keystroke "j"'` only work when the app is frontmost. **Ask the user first or check they're idle.**
- macOS reports `?` as key `"?"` with no shift; `Key::from_platform` normalizes it. Keep using it.
- GPUI pitfalls hit so far:
  - an `absolute()` element needs `top_0().left_0()`;
  - scroll containers in flex columns need `min_h_0()`;
  - there is no element blur.

## 6. The plan (do in this order; each line = one task/branch)

### A. Real data (current priority)
1. **T-060: sidebar with real PR data** (v1-03, PROMPT §3.C items 1–7).
   - Meta row `#72 · Open · (avatar) author`. The description card shows a 2-line excerpt of the body + "Read the description `D`". `d` returns to the description screen; `Enter` there goes back to the workspace at the same step.
   - `Conversation N` count from `PrDetail.comments`. `Queue · N` = real count.
   - Local reviews keep the current "Local" badge.
   - Accept: screenshot of graftui#72 in the workspace; `d` → description → `Enter` → same step.
2. **T-031: new diff renderer** (the core of the product; PROMPT C.3a, v2-02…v2-07).
   - **One card per file** with all the step's hunks of that file stacked, separated by gap rows `⇕ N lines collapsed ]`. Top row `↑ [ read file above`, bottom row `the file below`.
   - Syntax via tree-sitter `ParsedFile::highlights` + `Theme::syntax(role)`, replacing `syntax.rs`.
   - Word-level spans via `diff::intra_line_spans`, replacing `word_spans`.
   - Rows virtualized with GPUI `list()`/`uniform_list` over a flat row model (D11). Keep `HEADER_H/GAP_H/LINE_H` so cursor-follow and anchoring keep working.
   - Keep: dual line numbers, ±bars, dimmed revealed lines, the scope row, the focus border, the cursor line.
   - Accept: graftui#72 renders all files smoothly; 10k-line diff scrolls at 60 fps (T-092 later); screenshots vs v2-02/v2-06.
3. **T-032: cursor + visual line mode** (PROMPT C.3, v1-12).
   - Block cursor on the line; `V` extends a selection; `y` copies `path:L1-L2` + text; a bottom pill "VISUAL LINE · y copies · esc".
   - Keymap mode `VisualLine` already exists in `shell::keymap`.
4. **T-033: hunk states** (v1-03, v1-07).
   - Collapsed category row ("Plumbing" `space unfold`).
   - The approved row: ✓ · `M` · path · scope · "Looks good" · ↶ `U`.
   - Key chips (`💬 M`, `✓ L`) only on the focused hunk.
   - Dim/blur of hunks after the focused one (opacity approximation).
5. **T-061: step header + navigation polish.**
   - Hunk dots (current = elongated pill, approved = green).
   - "N of M · all good" + "→ Next step ^J" button (clickable).
   - Sidebar step list: green ✓ + full bar when done, `◇ N` note counts.
6. **T-023 + T-062: Conversation tab.**
   - GitHub timeline (issue comments, review comments, reviews) via `gh api graphql`.
   - Reply composer. **Posting is outward-facing: ask the user before sending anything to GitHub, every time.**
7. **T-041 + T-081: seen-line tracking + Verdict screen** (v1-15, v1-16).
   - Coverage donut (Looks good / Read / Not seen), "N of M hunks to go".
   - CI checks card via `GithubRest` checks.
   - Verdict textarea, own-PR rule, "Copy for an agent `Y`".
8. **T-080 + T-082: inline comment composer `m`** (v1-05) + submit review.
   - Pending review held until the verdict; submit Approve / Request changes / Comment as one GitHub review.
   - **Ask the user before the first real submission.**
9. **T-070–T-073: agent.** ACP client (`spawn_agent`), plan prompt + validation + cache (replaces `fallback_plan`), inline agent notes (v1-06), Ask panel `a` with context chip and streaming (v1-10…v1-13).
10. **T-040, T-090, T-091, T-092, T-093:**
    - settings file + UI (fonts, tint, agent command);
    - error toasts and empty/loading states;
    - performance pass on a 10k-line diff;
    - release `.app` bundle.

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
- `diffview.rs` and `syntax.rs` are legacy (replaced in T-031).
- `view.rs` is ~1900 lines. Split per screen (queue / description / workspace / verdict) when touching it heavily.
- Function context uses only the head file. For deleted code, wire `FileCache` + `file_at(base)` (T-031/T-030 follow-up).
- Steps are one per file (`agent::fallback_plan`) until T-071.
- `git::retain_approvals` and `store::retain_approvals` are unused since T-013. Remove them in T-040.
- `docs/ARCHITECTURE.md` is partly stale: it still names `ensure_checkout` and 1git chrome. The code and this file win.
- Glass tint default awaits the user's feedback (§2).
