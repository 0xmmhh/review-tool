# FIX-007: user feedback (2026-11-27)

- **Held comment row** (was a blue bar with rounded ends, one line, "in your review"): now a card like the agent notes.
  - It has a header "💬 Pending comment … sent with your verdict" and two lines of the text, with no side bar.
  - `DRAFT_H` is now 90.
- **Comment composer:** "Held until you give the verdict" and "Comment now" are removed. Only "Cancel esc" and "Add to review ⌘↵" are left (`Ctx::can_post` dropped).
- **Agent logos** (`components::agent_icon`): `claude…` shows the Claude mark (Simple Icons, CC0, orange) and `omp` shows oh-my-pi's π icon (MIT, from its repo). Other agents keep the robot outline. Used on the pill, the Ask panel header and note cards. Files are in `assets/logos/` (README there).
- **Ask panel:**
  - "reads the whole repository" is removed;
  - ↵ now asks and ⇧↵ adds a line. The field's own ↵ binding used to win; the field now uses gpui-component's `submit_on_enter`, and the view acts on `InputEvent::PressEnter`.
  - The agent command field in settings saves on ↵ the same way.
- Answered, no change: the small card under the PR title in the sidebar is the start of the PR's own description (`markdown::excerpt`), not an AI summary, so `D` shows the same text in full.
