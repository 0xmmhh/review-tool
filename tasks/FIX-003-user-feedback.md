# FIX-003: user feedback after T-092/T-093 (2026-11-27)

## Done
- **Steps: ⌘J / ⌘K** instead of ⌃J / ⌃K (user's choice; the video uses ^J). Keymap, keycaps, cheat sheet. Dev replay: `⌘j` in `REVIEW_KEYS*`.
- **`P` did nothing** with no PR waiting for you. It now opens the first PR of the queue as a fallback (tested).
- **`O` / "Open on GitHub"** opens the PR page in the browser (queue: the selected PR; description and workspace: the open PR). A local review shows a toast.
- **Queue:** the header was 88% opaque ("solid") under a transparent list. It now uses `glass_surface`. The time on the right was nearly invisible (`faint`); it is now `muted` at 75%.
- **Sidebar tabs** were a third wide each, so "Conversation 3" ran into its neighbours. They are now sized by content, with a 4 px gap.
- **PR description:**
  - header: repo avatar · owner/repo · #N + "Open on GitHub [O]";
  - the title;
  - state · author · "opened 4d ago · 22 Nov 2026" · `head → base` chips · +A −D in N files;
  - a hairline before the body.
  - `PrDetail` gained `created_at`, `additions`, `deletions`, `changed_files` (GraphQL; `serde(default)` for old caches; tested).
- **Markdown:**
  - H1/H2 have a hairline under them;
  - list items form one tight list;
  - task items show ☐/☑ in place of the bullet;
  - quotes have an accent border;
  - body text is `muted`, headings `ink`.

## Answers given (not code)
- "Local changes" shows only when the app starts inside a git repo with changes. That was the test repo from T-092.
- "Ask false": the app was launched with `REVIEW_AGENT_CMD=false` (agent off for the perf test). The label comes from the agent command.
- omp uses its own default model: `opencode-go/kimi-k3.1-pro` (`~/.omp/agent/config.yml`, `modelRoles.default`). The app passes no `--model`.
- Backticks in graftui#72's body are escaped in the PR text itself (`\``), so GitHub shows them too.

## Later (look and motion stage)
- Experiment with fonts (T-090 settings could expose them).
- Explain or rename the "Plumbing", "unfold" and "Looks good" labels.

## Verification
- `./scripts/check.sh` passes.
- Screenshots: `FIX-003-description.png` (description header), `FIX-003-tabs.png` (sidebar tabs). The queue header was checked by screenshot as well.
