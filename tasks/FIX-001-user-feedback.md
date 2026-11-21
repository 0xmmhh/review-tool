# FIX-001: user test feedback after T-023 (2026-11-27)

## Reported
1. "Checking out lazypihole" never finished.
2. Holding `j` (or pressing it fast): the view scrolls and the cursor lags.
3. The reply composer: typing worked, but it could not be sent.
4. (Not a bug) `m` on a line opens nothing. The inline composer is T-080.
5. The user likes the real glass (desktop showing through) from T-023.

## Causes and fixes
1. `git fetch` (after `gh repo clone`) used the system credential helper, Git Credential Manager. Its login prompt has no terminal in a GUI app, so the fetch hung forever.
   - `SystemRunner` now runs every `git` with `GIT_AUTH_ARGS`: `-c credential.https://github.com.helper= -c credential.https://github.com.helper=!gh auth git-credential`, plus `GIT_TERMINAL_PROMPT=0` and `GCM_INTERACTIVE=never`.
   - The fetch with the gh token took 1.4 s. lazypihole#18 now prepares in a few seconds: 22 hunks, 3 steps.
2. Cursor-follow measured the comfort band from the scroll's current, mid-animation offset. A key pressed mid-scroll could compute "stay here" and stop the scroll halfway.
   - `SmoothScroll::heading()` now gives the animation's target, and follow uses it.
   - A retarget mid-scroll now glides over `MICRO` (140 ms) instead of restarting a 250 ms ease.
   - Frame timing was ruled out: `REVIEW_PROFILE=1` showed 16.7 ms frames even in debug.
3. ⌘↵ never reached our handler: the text field consumed it. Also, a mouse click into the field left `composing` false.
   - The root now takes ⌘↵ and esc in the **capture** phase (`composer_key`), and `composing` comes from the field's real focus.

## Also
- `REVIEW_PROFILE=1` logs each frame's build time and the interval since the previous frame.
- **For the user, run the release build** (`target/release/review`): debug is slower.

## Verification
- `./scripts/check.sh` passes.
- lazypihole#18 opened with `REVIEW_OPEN … REVIEW_AUTOSTART=1` in the release build. Screenshot: `FIX-001-lazypihole.png`.
- Held-key motion and the composer keys need real keystrokes: left for the user.
