# FIX-004: second round of user feedback (2026-11-27)

## Done
- **`P` review first** appears only when a PR is waiting for your review. With only your own PRs it did the same as `↵`. The FIX-003 fallback is reverted, and `QueueModel::has_waiting` is tested.
- **Escaped backticks** (`` \` `` in bodies written through a shell) are read as inline code: `markdown::parse` unescapes them first (tested). This also covers the sidebar excerpt and conversation comments.
- **Author avatars:**
  - `avatars.rs` downloads `github.com/<login>.png?size=96` with curl in the background into `<app support>/avatars/<login>.png`. It refetches after 7 days. Only valid logins are fetched (tested), so a name cannot escape the directory.
  - The letter avatar shows until the picture arrives.
  - Used for queue rows (the PR author instead of the repo letter), the description's author, the sidebar's author and conversation entries.
- **Agent model:** `settings.json` → `"agent_cmd": "omp --mode acp --model opencode-go/muse-spark-1.3-contributor"` (user's request). Plans cached under the old model stay until the PR's head changes.

## To think about (user, later)
- The underlined-key labels like "[Q]ueue": the user is not sure they like them.

## Verification
- `./scripts/check.sh` passes.
- Screenshot `FIX-004-avatars.png`: the queue shows the author's picture, and `P` is hidden.
