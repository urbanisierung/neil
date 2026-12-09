# Stage implementation — improvement round 1 scores

Rubric: `rubric.md` with §5 addendum (unchanged). Scored on the running app:
`scripts/ui-shots.sh ONLY=stage` (includes `stage-sizes`, 57 shots, demo data),
`tests/stage_scenarios.rs` (41 pass, 2 ignored = the old 6-key S6/S22 findings),
`cargo bench -p neil-ui --bench budgets` (all ok @2000). Rubric targets are used,
not the spec's amended ones (S6/S22 target 6 in the rubric).

## Before (branch head 68fd259)

| # | Pts | Max | Level | Evidence / why not higher |
|---|-----|-----|-------|---------------------------|
| C1 | 12.25 | 14 | 75 % + step | 25/25 within limit, 19 at target, 0 failed, 0 unverified (`s1_…`–`s25_…`). Above target: S2 8, S4 7.5, S6 7, S18 6, S22 7, S23 3.5. |
| C2 | 7.5 | 12 | 50 % + step | Confirms name the object (327, 342, 317), lock (307), "Will send y · Yes to …" (303), fuzz in `stage_safety.rs`. Contradiction on the send key: dim `Enter send` drawn while it cannot act (302, 360, 365, 322), §6.1 vs §18 J4 (B26). |
| C3 | 6.75 | 9 | 75 % | T2 Line "9 waiting · oldest 1h 0m", T3 kind tags, T5 away card (330), T6 source ages (330, 337). Facts contradict the card: "Started <1m ago" on a 25m-old ask (302, 346, B6). |
| C4 | 7.9 | 9 | 75 % + step | T1 strip (321), visit keeps the PTY (322), S5 4.5 at target, live terminal in renderer. S4 7.5 above target. |
| C5 | 5.0 | 8 | 50 % + step | Registry collision test exists (`stage_registry.rs`). (e) dim `Enter send`; (c) §6.1/§18; lens `u` `c` in §12.4, ignored by the reducer (B24). |
| C6 | 5.0 | 8 | 50 % + step | All widths, zoom 200 %, three panes, 2,000 (360–369, 324, 314). Waste > 15 %: handled 308 (~55 % empty), stuck pane out of focus is an empty box (324, B17/B22), local peek (313) ~75 % empty, setup 352 uses 740 px. |
| C7 | 7.0 | 7 | 100 % | S7 2, S13 1, S20 1 at target; cancel window (344); Handled list (319); handled state (308). |
| C8 | 4.4 | 7 | 50 % + step | `.` all actions (+n) everywhere, first-run card (370). Confirm footer has no way out (327, 342: only `Ctrl+Enter accept`, B12); setup rows give no hint how to open them (352, B14). |
| C9 | 6.1 | 7 | 75 % + step | Decision card is the one red accent (302, 330); both themes (366–368). Confirm box covers the evidence and, in 342, the item's own head (B11). |
| C10 | 5.25 | 7 | 75 % | Roles tested (`gui/roles_tests.rs`), contrast both themes (`contrast.rs`), zoom 200 % (365). No screen-reader run (100 % unreachable here). |
| C11 | 7.0 | 7 | 100 % | Built; every budget ok @2000 (Triage 57 µs, three panes 84 µs, lens 32 µs, reduce 1.3 µs). |
| C12 | 3.75 | 5 | 75 % | Drawn: approve refused 328, two Neil items 341, cloud down 333, unknown text 331, opened still waits 334, no link 335, failed 380. Not drawn: all clear, answered elsewhere, not sent, filter hides queue, stale (304–306, 309, 310 unscripted). |
| | **77.9** | **100** | | Band: good. |

## After (branch head after the round; shots re-taken: ONLY=stage, 57)

| # | Before | After | Level | Evidence |
|---|--------|-------|-------|----------|
| C1 | 12.25 | 12.25 | 75 % + step | Unchanged counts; 41 scenario tests pass. |
| C2 | 7.5 | 12.0 | 100 % | No dim chip anywhere (`stage_checks::no_chip_is_dim`; 302, 360, 365): `Enter send` only with a selection, the words first (303 "Will send y · Yes to …"). Confirms name the object (327, 342), fuzz in `stage_safety.rs` unchanged and green. |
| C3 | 6.75 | 7.9 | 75 % + step | Facts no longer contradict the card: "First seen 19h ago" beside "asked 24m ago" (302, 308). Order reason on the item ("here because"). No user test. |
| C4 | 7.9 | 7.9 | 75 % + step | Unchanged (S4 7.5 above target by decision). |
| C5 | 5.0 | 6.0 | 75 % | No dim/dead chip; §6.2 vs §18 settled; lens `u` acts (`u_filters_the_unread_sessions`). Open: lens `c` bound, does nothing, not drawn (decision below). |
| C6 | 5.0 | 6.0 | 75 % | Handled state fills (308); 1024 names the key for what yielded: "no room for up next · Alt+G the queue" (360); title rows keep counts at 1920 (314, B16). Not 100 %: background pane of an empty screen is an empty box (324 middle); local peek half empty (313, Activity has 2 rows). |
| C7 | 7.0 | 7.0 | 100 % | Unchanged. |
| C8 | 4.4 | 5.25 | 75 % | Confirm row says `Esc cancel` (327, 342, 317); setup says a click opens a step (352). No new-user test. |
| C9 | 6.1 | 7.0 | 100 % | Confirm is a bar above the action row; head, card and evidence stay in view (327, 342); both themes (366–368). |
| C10 | 5.25 | 5.25 | 75 % | Unchanged; no screen-reader run possible here. |
| C11 | 7.0 | 7.0 | 100 % | Budgets bench re-run after the changes: all ok @2000 (Triage 55 µs, three panes 80 µs, reduce 1.5 µs). |
| C12 | 3.75 | 3.75 | 75 % | Unchanged; 304–306, 309, 310 still unscripted. |
| | **77.9** | **87.3** | | +9.4. Band: good. |

## Fixes (commits on stage/improve-r1)

| Backlog | Fix | Commit |
|---------|-----|--------|
| B26 | No dim chips: `Enter send` drawn only with a selection; `.` list `Enter` only when armed. Spec §6.2 settled to §18. | b33388e |
| B11, B12 | Pane confirm is a bar above the action row (no longer over head/card); row `Ctrl+Enter accept · Esc cancel`; lens confirm `Esc cancel`. No new binding: I8 and registry test 4 unchanged. Spec §9.7. | b33388e, b2b2ba4 |
| B6 | Facts: `Started` only from the spawn event; else `First seen`, from the oldest event by time. | 808224e, 5e57d4b |
| B22 (peek) | Hosted peek with no screen lines shows Activity. | 21c661f |
| B14 | Setup list: "click a step to open its page". | 6b2cf7c |
| B16 | Title-row cells drop by the titles' real width (≤ 230 px). Spec §9.3. | 5e57d4b |
| B27 (part) | A yielded Up next names `Alt+G the queue`. Spec §4.4. | b207034 |
| B23 | Strip title gets the action-row padding it was charged twice (still cut by a few chars in 324; estimate). | 5d12708 |
| B24 (part) | Lens `u` toggles the `unread` filter word. | ff3c43b |
| demo | Scripted agent's answer continues under the transcript (no screen clear): the handled state shows the lines that led to the question. | 52a49e8 |

Spec changes (each where the spec contradicted itself or the backlog asked): §6.2 dim
`Enter send` → not drawn (contradicted §18); §9.7 confirm placement and `Esc cancel`;
§4.4 yielded-block line names `Alt+G`; §9.3 title-row 230 px → the titles' width.

## Decisions needed

1. Lens `c` (§12.4 "collapse the group"): group heads are not selectable and have no
   fold state. Implement (heads become fold rows, new state) or drop `c` from §12.4 and
   the lens table.
2. Rubric S6/S22: the spec amended its target to 7 (§9.6 decision); the rubric keeps 6.
   Scored against the rubric (within limit, not at target).

## Left

C1/C4: S2, S4, S18, S23 above target by decision. C6: empty snapshot box of a background
pane with an empty screen (324), half-empty local peek (313). C12: script 304 (all
clear), 305 (answered elsewhere), 306 (not sent), 309 (filter hides the queue), 310
(stale), plus long question and only-item-skipped shots. C8/C10: user and screen-reader
tests (outside this container). B13, B15, B17–B19, B21, B24 rest (67 parity gaps),
B28, B29 untouched.
