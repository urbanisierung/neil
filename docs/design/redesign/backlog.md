# Stage — improvement backlog (from screenshot reviews during implementation)

Input for the post-implementation improvement rounds. Each item is checked against
`stage-spec.md` and the rubric there; not every item is a spec change.

| # | Where | Finding | Source |
|---|-------|---------|--------|
| B1 | Sessions lens (313) | Needs-you rows (asks, stuck) sit behind a fold ("1 ask · 2 stuck — in the queue") while moving rows are open; for picking the next session that is backwards. Expand them first, or one key to unfold. | review of e3108a7 |
| B2 | Sessions lens (313) | Groups flow across columns; a group continues in the next column without a header. One group per column, or repeat the header at each column top. | review of e3108a7 |
| B3 | Sessions lens (313) | Rows do not say what a session waits for (stuck list shows "CI failed · #479", "stalled"); add the wait reason on needs-you rows. | review of e3108a7 |
| B4 | Sessions lens (313) | ~75 % of the frame empty below the rows; peek mostly empty. Denser rows or a bigger peek with last output lines. | review of e3108a7 |
| B5 | Triage (302) | Left 2/3 empty below a 5-line transcript. | review of e3108a7 |
| B6 | Triage (302) | Started "<1m ago" vs ask 24m old; Up next "0s" (demo clock / unknown wait shown as 0s). Fix in phase 8 (a). | review of e3108a7 |
| B7 | Lens at 1920 (314) | 1920 layout rendered into a 1440 capture. Phase 8 (c). | review of e3108a7 |
| B8 | Line | Mode word says "Triage" while a lens is open. Phase 8 (b). | phase 7 report |
| B9 | Lens marks (316) | Marked rows show no tick. Phase 8 (d). | phase 7 report |
| B10 | Lens at 760 | 4 rows in one column, no peek. | phase 7 report |
