# FIX-005: labels and tab key (user decisions, 2026-11-27)

The user chose these, deliberately departing from the videos:
- **No keycaps inside words:** "Queue", "Conversation", "Verdict" and "Ask omp" are plain words; the keys are still listed under `?`.
- **`tab` / `⇧tab`** cycle Changes → Conversation → Verdict (new `NextTab`/`PrevTab`). `c`/`v` still work.
- **"Plumbing" → "Low risk".** The planning prompt asks for "Low risk", and the fallback plan uses it. Plans cached with "Plumbing" are shown as "Low risk" (`diffview::category_label`).
- **"Looks good" → "Approved"**, "space unfold" → "space expand". The cheat sheet reads "Approve hunk", "Undo approval", "Collapse / expand hunk".

Verification: `./scripts/check.sh` passes.
