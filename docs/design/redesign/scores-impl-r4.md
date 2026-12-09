# Stage implementation — improvement round 4 scores

Rubric: `rubric.md` with the §5 addendum and the S6/S22 note. Scored on the running app:
`ONLY=stage scripts/ui-shots.sh` re-taken twice with demo data (74 shots), `cargo test -p
neil-ui` and `--features gui` all green, the parity ratchet, the budgets bench.

Decisions applied (user): 1. `views::badge` is a Line chip in words, a click opens what
needs the person (spec §5). 2. "what can I do" by name opens the capabilities overlay.

## Before → after

| # | r3 | r4 | Level | Evidence |
|---|----|----|-------|----------|
| C1 | 12.6 | 12.6 | 75 % + step | Unchanged. |
| C2 | 12.0 | 12.0 | 100 % | `stage_safety.rs` unchanged and green. The nine new by-name acts are `Harmless`: each opens a modal overlay, copies, or stages files for the next message typed in the session's own terminal; none sends. |
| C3 | 8.1 | 8.4 | 75 % + step | A folded group's peek counts as its head (379: "3 sessions · 2 in Needs you"); a local session's Activity says what Neil read on its terminal (asked, answered from, context used, output stopped) and no cloud look (313); setup/integration state in words on the Line (352: `setup: 1 open`); one "why not ready" line and a readiness checklist (282); help shows keys only (383). |
| C4 | 7.9 | 7.9 | 75 % + step | Unchanged. |
| C5 | 8.0 | 8.0 | 100 % | Golden updated (9 by-name acts). The new-session row says `start` as its dialog (385); a plain key cap is lowercase everywhere (383). |
| C6 | 6.6 | 7.4 | 75 % + step | Clear, filtered, stale and setup states are a centred 760 px card (304, 310, 352); background panes carry one quiet line, no empty bar (324); the local peek is filled (313). Not 100 %: the clear states still leave most of a 1440 frame empty (nothing to show is the content). |
| C7 | 7.0 | 7.0 | 100 % | Unchanged. |
| C8 | 5.25 | 5.5 | 75 % + step | By name: organize sessions, slack thread, send feedback, performance overlay, copy the agent config guide, open claude.ai, memory of this session, attach files, attach the clipboard image; "what can I do" opens capabilities. Parity gaps 59 → 50. `docs/UX.md` describes the Stage only. 100 % needs a new-user test. |
| C9 | 7.0 | 7.0 | 100 % | Unchanged; the quiet pane line is `stage-dim`. |
| C10 | 5.25 | 5.25 | 75 % | Unchanged (no screen-reader run here). |
| C11 | 7.0 | 7.0 | 100 % | Budgets bench: see Gates. No new dependency. |
| C12 | 5.0 | 5.0 | 100 % | Two Neil items on start are never missed (B31): 376 shows both. |
| | **91.7** | **93.05** | | +1.35. Band: excellent. |

## Fixes (stage/improve-r4)

| Item | Fix |
|------|-----|
| Decision 1 | `settings::attention`: `config: safe mode` · `config: n problems` · `setup: n open` · `integrations: n need you` · `settings: restart to apply` · `settings: file changed` · `settings: unsaved`; Line chip with target Setup / Integrations / Settings. Tests adapted (`settings/tests.rs`, `integrations.rs`, `setup_surface.rs`, `views.rs`) and one new (`stage_line.rs`). |
| Decision 2 | `what can I do` → `Cmd::OpenCapabilities` (`stage_menu.rs`). |
| B42 | Nine by-name acts (`keys::act`, `menu::session_cmd`, `screen_cmd`); parity routes; `MAX_GAPS` 59 → 50. Left: slash picker, anu composer (its mode is classic), settings value edit, diary text fields. |
| B31 | `EventBus` keeps the newest `storage.degraded` / `detect.untested_version`; the window reads them back after subscribe and after a lag (`Told::with_event` ignores repeats). Unit test in `neil-core`. Shot 376: two items. |
| C6 | Clear card CSS; `ActionRow::quiet` ("Tab or a click to focus") for panes without the keys. |
| 379 | `Facts::Set::needs`, from the head's state counts. |
| 313 | Activity rows for `vt.decision`, `user.answered`, `vt.context_high`, `vt.stall` (no text); no cloud-look row for a local session; the shot waits for the detail read. |
| 383 | `key_words`: a plain letter stays lowercase. |
| 385 | `layers::verb_of`; the field row's `Ctrl+Enter` chip takes the dialog's verb. |
| 282 (review) | One `Why not ready` row ("behind base · 1 required check pending", plural fixed); a "Ready to approve when" checklist (✓/○ per condition of `neil_runner::ready`) fills the detail; the Details column no longer repeats it. Chart readout with a legend gives values only ("12-08 · 2 · 0"). Checks, reviewers and files are not in the watch data (not fetched for watched PRs): not shown. |
| 383 (review) | The six §13.3 notes moved from the key page to "What can I do" ("About the keys"); spec §13.3 amended. |
| 324 (review) | Pane 1's log already shows every row of that session's screen snapshot (39); filling the column needs scrollback in background snapshots (left). A CSS stretch of the last terminal block was tried and reverted: it disturbed the focused live terminal. |
| B43 | `docs/UX.md` rewritten to the Stage (1664 → ~640 lines); `docs_ux.rs` checks every chord of "Keys per view" against the Stage key table. Removed the Sessions-lens group keys from the doc: bound but not built (B49). |

## Gates

Merged `origin/claude/adoring-franklin-auyz4s` (already up to date), then: `cargo fmt --all
--check` and `(cd site && cargo fmt --check)` ok; `cargo clippy --workspace --all-targets --
-D warnings` ok; `cargo clippy -p neil-ui --features gui --all-targets -- -D warnings` ok;
`cargo test -p neil-ui`, `-p neil-ui --features gui` (82 suites) and `-p neil-core` green;
budgets bench all ok @2000 (Triage 55 µs, three panes 114 µs, reduce 2.9 µs, lens rows
541 µs, age tick 95 µs of 100 µs, title_key 181 µs of 200 µs: both nearer their budget than
in r3 on this shared container, no code on those paths changed); release `neil` 46,702,728 B
(gate 48,758,784 B). No new dependency, no opt-level change.

## Decisions needed

1. B49: the Sessions-lens group keys (`Shift+G`, `Ctrl+N`, `F2`, `Alt+J/K`) are bound in
   the Stage key table but do nothing (parity gaps). Build them (a title field and a group
   picker) or unbind them so `.` and help stop listing them?

## Left

B42 rest (50 gaps, each with its reason): slash picker, anu composer, settings value edit,
diary/ledger text fields, terminal scrollback keys and search. C6 100 %: the clear states
are a card on an empty frame. 324: background snapshot panes show the screen only, no
scrollback. 282: checks, reviewers and files of watched PRs are not fetched. C8/C10/C3: user, screen-reader and 5-second tests (outside
this container). ATTACHMENTS/FEEDBACK docs images (B43).

## Release batch (after the review)

- B49: the Sessions-lens own-group keys (`Shift+G`, `Ctrl+N`, `F2`, `Alt+J`, `Alt+K`) are
  unbound (key table, golden, class members, `.` and help follow; spec §9.3 and §12.4
  notes). Backlog: build them, then bind them again.
- `ui/fleet_rows_for` vs 918c83d (criterion, this container, two A/B rounds, each base
  then head): round 1 head was 16-42 % faster (a noisy base run); round 2 200: +0.7 %
  (p = 0.52, no change), 2000: +2.3 % (CI −0.4…+4.6 %), 20: −4.4 %. Within +3 %; the code
  on that path (view.rs, rail, groups, board) is unchanged since 918c83d (only dead code
  removed), so nothing was hoisted.
- Budgets bench after the batch: all ok (Triage 82.5 µs, three panes 121 µs, age tick
  93 µs of 100, lens_rows 511 µs, title_key 178 µs of 200).
