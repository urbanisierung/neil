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

## After

(filled in after the fixes)
