# Stage implementation — improvement round 5 scores

Rubric: `rubric.md` with the §5 addendum and the S6/S22 note. Scored on the running app:
the shots of this round re-taken with demo data (`ONLY=stage`, `stage-edge`,
`stage-layers`, `setup`, `watch`, `main`, `prs`, `docs`), `cargo test -p neil-ui` and
`--features gui` green, the parity ratchet, the budgets bench and criterion A/B.

## Before → after

| # | r4 | r5 | Level | Evidence |
|---|----|----|-------|----------|
| C1 | 12.6 | 12.6 | 75 % + step | Unchanged. |
| C2 | 12.0 | 12.0 | 100 % | `stage_safety.rs` green; one match arm added (`Confirm::WriteSettings`, no session), no invariant changed. New outside acts go through a confirm: `post to anu…` (first `Ctrl+Enter` previews, the second posts the previewed text), Settings save and undo (`Confirm::WriteSettings`). Slash rows only insert text into the field (T1). |
| C3 | 8.4 | 8.6 | 75 % + step | A watched PR's detail names its checks (failed first), reviewers with their state and the top files (282); the clear frame says what is moving, what was handled and what is next (304, 309, 310). 100 % needs a 5-second test. |
| C4 | 7.9 | 7.9 | 75 % + step | Unchanged. |
| C5 | 8.0 | 8.0 | 100 % | `,` has one label, "menu", in the key table, help, action rows and the spec (B54). The own-group keys are back in §12.4 and the golden table. |
| C6 | 7.4 | 7.4 | 75 % + step | Background panes fill with the tail of their history (324: pane 1 to the bottom). The clear states hold Moving now / Handled / Next blocks under the card (304, 309, 310, 352), sized to their rows. Not 100 %: with the small demo fleet the lower half of a 1440 clear frame stays empty (the blocks hold up to 12 rows each with a larger fleet). |
| C7 | 7.0 | 7.0 | 100 % | Settings: undo the last save by name (behind a confirm). |
| C8 | 5.5 | 5.75 | 75 % + step | Parity gaps 50 → 21: own-group keys (B49), terminal scrollback keys `Shift+PgUp` `Shift+PgDn` `End` and find `/` with the current match marked (399), slash commands in the menu, Settings value edit (400), diary/ledger text fields, `post to anu…`. 100 % needs a new-user test. |
| C9 | 7.0 | 7.0 | 100 % | Feedback dialog's environment check box on one line (233). |
| C10 | 5.25 | 5.25 | 75 % | Unchanged (no screen-reader run here). The clear blocks are named groups of list items (`roles_tests`). |
| C11 | 7.0 | 7.0 | 100 % | No new dependency; budgets all ok. See Gates for the A/B and the size. |
| C12 | 5.0 | 5.0 | 100 % | Unchanged. |
| | **93.05** | **93.5** | | +0.45. Band: excellent. |

## Fixes (stage/improve-r5)

| Item | Fix |
|------|-----|
| B54 | `,` is "menu" everywhere (key table, help footer, action rows, spec §20 row 29). "the menu" was tried first: it dropped a chip of the Sessions-lens action row at 1440. |
| B49 | `stage/own_groups.rs`: `Shift+G` group picker (own groups in order, then "new group…"; no row chosen at open; `Enter` only after `Up`/`Down`), `Ctrl+N` new group from the marks, `F2` rename, `Alt+J`/`Alt+K` move the group. The classic `GroupEdit` commands (off the UI thread). Bound again (key table, class members, golden, help); spec §9.3/§12.4; `docs/UX.md`. Shot 401. 12 tests (`stage_groups.rs`). |
| B53 | Gaps 45 → 21. `stage/term_find.rs` (scrollback keys and find; the current match a third above the bottom row, rows with matches marked), `stage/slash_pick.rs`, `stage/text_field.rs` (one text-field layer for settings values, diary/ledger fields and own groups), `stage/anu.rs` (`Dialog::AnuPost`), Settings by-name rows. Shots 399, 400. Tests `stage_term.rs`, `stage_slash.rs`, `stage_fields.rs`, `stage_anu.rs`. |
| B51 | The PR lens reads the selected watched PR with the PR pane's reader (`neil_github::pr_detail`, read-only `gh`, no token): after 250 ms on the row, one read in flight per PR, cached by head. `views::prs::read_lines`: checks, reviewers, files. A `RefCell` double borrow in the first version panicked on `Alt+R`; found by the shots, fixed, and `ui-shots.sh` now fails on a panic in the app log. Shot 282. |
| B50 | A background snapshot at the bottom carries the tail of its history (`neil_vt::search::tail_text`, `Orchestrator::vt_tail`), read in the same off-thread job and pace as the snapshot; the pane draws the last lines that fit. Shot 324. |
| C6 | `stage/clear.rs` `clear_blocks`: Moving now, Handled, Next under the card (3 / 2 / 1 columns by width). Demo: edge and setup fleets no longer seed the stuck billing session, so 304, 309, 310 and 352 show the clear states. |
| Docs | ATTACHMENTS: 210 (the attach toast; the Stage has no chips, image strip or image view, so 211/212 are not reachable). FEEDBACK: 233 (dialog with the AI draft), 234 (after `Ctrl+Enter`). `ONLY=docs`. |

## Gates

At 97f19f2 (merged origin 43cac10):

- fmt (workspace + site): clean. clippy workspace and `-p neil-ui --features gui`, `-D warnings`: clean.
- Tests: neil-ui 1661, neil-ui gui 1716, neil-vt 134, neil-orchestrator 236, neil-desktop 334; 0 failed.
- Budgets: all ok (three panes 154.9 µs, now with a 120-line tail; stage clear 16.5 µs; lens_rows 351.5 µs).
- Criterion A/B against e8e493f: storage append_event −15.2 % / −16.0 % (2 runs, B52). `ui/` noisy:
  fleet_rows_for/2000 ≈ +5–7 %, visible_ids/2000 −2…+9 %, with no code on those paths changed.
  Flagged, not explained.
- Size (1.100.1 release, gui): local 48,613,000 B, CI estimated ≈ 48,687,000 B, about 72 KB under
  the 48,758,784 B gate. A trim pass took 55 KB off r5's own additions (shared `top_by` in place of
  four stable sorts, merged layer components). No profile changes.

## Decisions needed

1. Answering while a terminal is scrolled back: the strip says "answers are off", but
   nothing blocks an answer while `term_back > 0` (true before this round too; the
   decision card reads the live screen). Enforce it, or change the strip text?
2. Settings save and undo go through a confirm (treated as a write of `neil.toml`);
   classic `Ctrl+S` saved at once. Keep the confirm?
3. ATTACHMENTS: staged-attachment chips, the image strip and the image view have no Stage
   UI (dropped with the classic layout). Build them, or rewrite the doc to the toast?

## Left

21 parity gaps (settings delete/ask Claude/open file/pause/test/environments, learning
apply, diary summarise, screenshot, custom snooze, tools/setup pages, plugin commands,
group delete, schedule run, feed start/subscribe). C6 100 %: lower half of a clear frame
with a small fleet. User, screen-reader and 5-second tests. Drag of a group head. A "no
group" row in the group picker.
