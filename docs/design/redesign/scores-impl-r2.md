# Stage implementation — improvement round 2 scores

Rubric: `rubric.md` with the §5 addendum and the S6/S22 note (target 7, user decision).
Scored on the running app: `scripts/ui-shots.sh ONLY=stage` (now 70 shots with the new
`stage-edge` block, demo data), plus 324, 313 and 379 re-taken after the last fixes;
`cargo test -p neil-ui -p neil-desktop` all green; `cargo bench -p neil-ui --bench budgets`
(stage rows all ok @2000; see C11).

## Before (round 1 after, 87.3) → after

| # | Before | After | Level | Evidence |
|---|--------|-------|-------|----------|
| C1 | 12.25 | 12.6 | 75 % + step | 25/25 within limit; with S6/S22 at target 7 (rubric note) 21 at target (was 19). Above target by decision: S2 8, S4 7.5, S18 6, S23 3.5. 100 % needs all at target. |
| C2 | 12.0 | 12.0 | 100 % | Unchanged; `stage_safety.rs` only gained tests (stacked short pane). |
| C3 | 7.9 | 8.1 | 75 % + step | Counts are words everywhere: the Line keeps `3 asks (1 here)` `4 stuck` at 760–1920 (it dropped them at 1440 in r1, 330); title rows say `18 sessions`, the unread dot says `unread`, no `−0` cells (314). No 5-second user test (100 % unreachable here). |
| C4 | 7.9 | 7.9 | 75 % + step | Unchanged (S4 above target by decision). |
| C5 | 6.0 | 8.0 | 100 % | The last open exception is gone: lens `c` folds and unfolds a group, the folded head is a row and the action row says `c unfold` (379; `c_folds_the_group_of_the_row_and_unfolds_it`). No dim or dead chip (`no_chip_is_dim`); registry collision test unchanged and green; one more parity gap closed (`notify_mute`, 67 → 66). |
| C6 | 6.0 | 6.5 | 75 % + step | Three panes: the stuck pane with no lines shows one line and its facts, no empty box (324). Session rows end long titles with `…` instead of a hard clip; titles that fit stay whole (313). Not 100 %: the local peek is still half empty (313: a board row has 2 Activity rows and no screen); setup (352) and the clear states (304, 310) use the left part only. |
| C7 | 7.0 | 7.0 | 100 % | Unchanged. |
| C8 | 5.25 | 5.25 | 75 % | `c` is drawn where it acts (379); mute has a name (375). No new-user test (100 % unreachable here). |
| C9 | 7.0 | 7.0 | 100 % | Unchanged; both themes re-taken (366–368). |
| C10 | 5.25 | 5.25 | 75 % | Unchanged; no screen-reader run possible here. |
| C11 | 7.0 | 7.0 | 100 % | Every stage budget ok @2000 (Triage 134 µs, three panes 185 µs, reduce 2.7 µs, lens rows 775 µs with fold, 755 µs without). Fails (age tick, title_key, classic rail rows) are the same on the PR branch without r2 (A/B: age tick 157 vs 157 µs, title_key 241 vs 260 µs, rails 2.4–2.6 ms both): container noise, not this round. |
| C12 | 3.75 | 5.0 | 100 % | All ten drawn in the real renderer: queue empty 304, filter hides the queue 309, all sources down 310, resolved elsewhere 305, send failed (not sent) 306, long question with 7 options 371, only item skipped 372, approve refused 328, terminal dead 373 (ended session with next steps), two Neil items 341/376. Addendum four: 333, 331, 334, 335. Plus the r1b surfaces: unknown screen 374, muted chip 375, storage/untested 376, Allow rules 377, away digest 378. |
| | **87.3** | **91.6** | | +4.3. Band: good. |

## Fixes (commits on stage/improve-r2)

| Item | Fix | Commit |
|------|-----|--------|
| Line | Count words go last in the drop order: `asks` `stuck` stay at every width (spec §5). | 13fc059 |
| B17, B22 | A background pane with no lines (empty screen, or a terminal this process cannot read) shows one line and every fact row, no empty box. | 29bcbab, 687f872, 020706a |
| §12.4 `c` | Fold state per grouping, folded head is a selectable row, `h` on a session row folds, click unfolds (spec §9.3 row). | b3ee76b |
| words | Title rows keep `n sessions` longest (drop `+n in Needs you`, quiet, moving, review first); `unread` beside the dot; no `−0`. | 48b5da9 |
| B15, B19, B18 | Session rows end with `…`; a wheel offset survives a refresh; the stacked short pane yields whole blocks. | 2574cc7, a5d8ea8 |
| C12 | Demo knobs and shots 304–306, 309, 310, 371–373 (`ONLY=stage-edge`). | 94fa075 |
| B30 | Demo knobs and shots 374, 376–378; `mute notifications` by name for 375. | 95a1244, ca8d4a7 |
| shots | Stage set re-taken; 313, 324, 379. | 020706a, e009969 |

Spec changes: §5 drop order (count words last; user decision, counts as words); §9.3
title-row drop order (words kept, `× n` last); §9.3 new row "Folded group head".

## Decisions needed

None blocking. Open choice: Needs you cannot be folded with `c` (§9.3 says it is "never
folded by default", which would allow it); kept unfoldable.

## Left

C1/C4: S2, S4, S18, S23 above target by decision. C6: local peek half empty (313), setup
and clear states narrow (352, 304, 310). C8/C10/C3: user, screen-reader and 5-second tests
(outside this container). B13 (resume item, `.` list states), B18 half line under the
edge (needs a shot check of 322), B19 wheel over a background/PR pane (per-pane scroll
design), B28 (`pr_write` refusal is a toast, not the head-moved card), B24 remaining 66
parity gaps, §17 row 24 grid (the backend drops the screen at exit, 373 shows row 23).
