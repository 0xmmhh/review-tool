# FIX-006: tab did not switch tabs

Cause: gpui-base's `Root` binds `tab`/`shift-tab` to focus cycling in its key context. A matched binding consumes the key, so the view's `on_key_down` never saw it (FIX-005 only went through the keymap).

Fix:
- The view's root div has its own key context `ReviewApp` (deeper than Root's), and `main.rs` binds `tab`/`shift-tab` to `NextTabKey`/`PrevTabKey` there. The deeper context wins.
- The handlers dispatch `KeyAction::NextTab`/`PrevTab` unless a text field is being typed in. A text field's own bindings, deeper still, keep their tab.

Dev:
- `REVIEW_KEYS_AFTER_START` understands `\t`.
- `REVIEW_PROFILE` logs every key that reaches the view (key, char, mode).

Verification:
- `./scripts/check.sh` passes (keymap test for tab/shift-tab).
- `REVIEW_KEYS_AFTER_START='\t'` lands on the Conversation tab.
- A real Tab press could not be sent from here (synthetic keys are off limits). The user should confirm it.
