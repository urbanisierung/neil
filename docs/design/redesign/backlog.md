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

## User feedback on the Sessions lens (2,015-session demo, filter cloud, 4 columns)

> "hard to find sessions, and in the screenshots it looks like there are many sessions with
> a similar name. can't they be grouped? remember this view is for humans, I guess 4 column
> are too much. what about the designs from before, that improved the design/layout already.
> they must be included as well"

These come before B1–B10. Design first (stage-spec.md lens section, Fable), then phase 11
implements them.

| # | Requirement |
|---|-------------|
| R1 | Group same or similar titles ("Add the CSV import (12)", "(7)"): one row per title with a count and a status summary; expand to the sessions. |
| R2 | Fewer columns: at most 2 at wide widths, 1 when narrow; group header repeated at each column top. |
| R3 | Finding: filter/search obvious and one key; needs-you rows first and expanded (B1). |
| R4 | Carry over earlier improvements (round-3 redesign shots 240–259: rail on a synthetic fleet, tables, brief, commits/files, question card, CI checks; classic rail: user groups, rail search, group_by toggle). List what the Stage spec drops; bring each back unless the spec has a hard reason. |

Design answer (stage-spec.md §4.1, §9.1, §9.3, §9.4, §12.4, §21; pictures in
`mockups/lens-r1/`; build in PLAN.md phase 10b):

| # | Answer |
|---|--------|
| R1 | Title rows: equal `title_key` (counter `(n)` / `[n]`, case, spaces, end dot removed) in the same group → one row `× n` with state counts; `l` / `Enter` opens it. |
| R2 | One or two columns, never more; two from 1320 wide; a column inside a group starts with a `continued` head. |
| R3 | Filter field always in the lens head, key `/`; state counts are filter buttons; Needs you is the first part, open, two-line rows with the reason. |
| R4 | §21: 50 rows; 21 back, 4 dropped with a reason. |
| B1–B4, B10 | §9.3: Needs you first; continued head; reason line; peek with verdict, terminal lines or Activity, Changed, Checks, Facts; compact foot. |
