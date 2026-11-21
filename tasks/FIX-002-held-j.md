# FIX-002: holding `j` scrolled the view ahead of the cursor (2026-11-27)

## Reported
After FIX-001 the user still saw it: holding `j`, "the cursor and the screen go too fast". The view ran ahead of the cursor.

## How it was found without real keystrokes
- New dev hook `REVIEW_HOLD="j:90"` presses a key 90 times at key-repeat pace (33 ms) inside the app after `REVIEW_AUTOSTART`.
- With `REVIEW_PROFILE=1` every frame logs the cursor's screen y, the scroll offset and target, and each card's layout vs. model height (`review: follow …`, `review: cards …`).

## Cause
- `ScrollHandle::bounds_for_item` in gpui-pre 0.3.14 returns child bounds **before** the scroll offset is applied (`div.rs`, `layout_bounds` of the children).
- `cursor_line_top` subtracted the offset again. Once scrolled by N px, it placed the cursor N px lower than it is, so every follow scrolled further. The view raced to the end (offset stuck at max while the logged cursor y grew to 1296 in a 644 px viewport).
- Second, smaller error: for a collapsed (approved) card the model counted body rows that are not drawn (layout 42 px vs. model 392 px).

## Fix
- `AppView::card_top(c)` takes the content position straight from the bounds, without the offset.
- A collapsed hunk's cursor is its card's top.

## Verification
- Same simulation on graftui#72 step 6: while scrolling, the cursor stays at y ≈ 477–491. The comfort band edge is 0.75 × 644 = 483. At the end of the content the cursor walks on to the last line (y 596 < 644).
- `./scripts/check.sh` passes.
