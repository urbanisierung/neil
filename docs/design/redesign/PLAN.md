# Stage layout — implementation plan

Spec: `round3.md` as amended by `round4.md`, `round5.md`, `round6.md` and
`round7.md`.
Where they differ, the later round wins. `no-terminal.md` is folded into
`round6.md` §3–§4. Reasons: `round1.md`, `round2.md`, `scores.md`.
Mockups: `mockups/round7/` (changed and new pages) over `mockups/round6/`
(Chrome, Blitz dark).

Rewritten for round 5, updated for round 6 (keys of `round6.md` §8, the
typing rules T1–T5, the chord rules K1–K8, watched cloud sessions) and for round 7 (queue-order keys on `Shift`+arrows,
`Ctrl+Enter` held back in terminal focus, the age clock, chord corrections;
`round7.md` §9 lists every key change). Phase 1 is done and committed. Daily use is reached
after phase 3. What left the plan with rounds 4 and 5 is listed at the end.

## 0. Ground rules

1. **Switch.** New config key `global.layout = "classic" | "stage"`, default
   `"classic"`. Environment override `NEIL_LAYOUT` for shots and tests. Read
   once at start and on config hot-reload. The classic layout stays complete
   and default until phase 8.
2. **Every phase ships green** with the switch on either value:
   - `cargo fmt --all --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - release-ui test: `cargo test --profile ci-opt -p neil-ui --features gui --lib every_view_switch_redraws_the_body` (extended in phases 2, 4, 5)
   - `cargo bench -p neil-ui --bench budgets` (2 ms frame assert at 2000 sessions)
   - `cargo check -p neil-desktop --no-default-features --features gui,web,keychain,plugins,os-notify` and the size budget (< 47 MB; no new dependencies in any phase)
   - `CHECK=1 scripts/ui-shots.sh` — classic shots must not change
3. **Logic first.** Each phase lands its view-model and reducer changes in the
   feature-free part of `neil-ui` with tests, then the GUI mapping. No logic
   in `gui/`.
4. **One component per role.** `Pane`, `LensList`, `ActionRow` are single
   components with an enum inside, keyed by object. No per-kind wrapper
   components with equal bodies (release builds merge them; see
   `gui/views/mod.rs:1-10`).
5. **No new signal that changes every frame.** `LineVm` and `StageVm` are
   written only when their value changed.
6. Screenshots: new shots go to `docs/screenshots/3xx-stage-*.png` under
   `ONLY=stage`, taken with `NEIL_LAYOUT=stage` on `neil demo`.
7. Safety invariants in `round3.md` §10 have a test each before the phase that
   could break them merges.

Model column: **F** = Fable (design-sensitive logic, safety, ordering,
reducers with many cases); **S** = Sonnet (well-specified components, tests,
wiring); **H** = Haiku (mechanical: constants, CSS from the token table, docs,
shot scripts).

## Safety invariants and their tests

Ids are those of `round5.md` §13 as changed by `round6.md` §12 and `round7.md` §10. Every invariant is one named test (or
test group) in `crates/neil-ui/tests/stage_safety.rs` or
`tests/stage_registry.rs`. The column "lands in" is always a phase before
the first code that could break it ("guards"). A phase does not start until
the tests that guard it are merged and green on both layouts.

The harness (task 1.7) drives the real reducer: fixture + key stream in,
backend commands and mode out. It needs no stage code, so it can be written
first.

| Id | Test name | Lands in | Guards code of |
|----|-----------|----------|----------------|
| I1 | `answers_leave_only_from_a_stage_session_item` | 1.7 | 2 (stage reducer), 3 (menu, lenses), 4 (short pane) |
| I2 | `enter_never_sends_without_a_drawn_selection` | 1.7 | 2, 4 |
| I5 | `digits_only_select` | 1.7 | 2, 3 |
| I6 | `app_driven_change_holds_for_800ms` (stage, advance, resolve elsewhere) | 1.7 | 2 |
| I7 | `fuzz_no_outside_effect_without_own_key_and_commit` (the word list of `round7.md` §7 over every scope, and random streams; the two allow-lists of `round7.md` §5.3: text keys and `Enter` may emit only note, open_url, hand_off, unread, collapse, keep_config, check_now / refresh) | 1.7 | 2, 3, 5 |
| I9 | `approve_is_sha_pinned_not_own_not_unattended` | 1.7 (classic path), extended 4.9 | 5 |
| I10 | `line_never_shows_question_or_command_text` | done in 1.4; extended to strip and notice in 3.10 | 2, 4 |
| I14 | `gui_holds_no_pty_handle`, `app_events_never_resize_a_pty` | 1.7 | 2 (terminal in a pane), 4 |
| I15 | `cloud_command_is_pasted_never_run` | 1.7 | 2, 5 |
| I16 | `counts_agree` (property: Line total = queue length; kinds and states sum; `+n` = total − on stage − shown) | 1.7 | 2, 3 |
| I3 | `selection_lives_for_one_key` | 2.3, before 2.4 | 3, 4 |
| I4 | `stray_key_locks_every_text_key_and_enter`; `key_that_closes_a_confirm_is_used_up_and_does_not_lock` | 2.3, before 2.4 | 3, 4 |
| I18 | `answer_key_and_away_enter_act_only_after_a_non_text_key_safe_key_or_focus_gain` | 2.3, before 2.4 | 3, 4 |
| I8 | `confirm_accepts_ctrl_enter_only_and_closes_on_any_other_key`; `outside_effect_fields_send_by_ctrl_enter_only` | 2.3, before 2.5 | 3 (bulk confirm), 5 (approve, rerun, discard) |
| I17 | `no_false_all_clear` (empty, filter hides, `here` filter, all sources down, cloud list down) | 2.3, before 2.8 | 3 |
| I19 | `watched_object_offers_no_stream_or_send_action`, `watched_object_never_says_live` | 2.3, before 2.13 | 2 (away card, Activity), 3 (lens rows), 4 (watch pane) |
| I20 | `cloud_check_is_off_the_ui_thread_and_30s_apart` | 2.3, before 2.13 | 2 |
| I12 | `menu_scope_binds_no_plain_key` | 2.10 | 3 (menu) |
| I13 | `one_chord_one_action_per_scope`, `same_verb_across_object_scopes` | 2.10 | 3, 5 |
| — | `terminal_scope_reserves_exactly_seven_chords`; `no_chord_uses_ctrl_alt`; `alt_chords_use_stable_letters`; `digit_chords_match_the_physical_key`; `no_text_key_gives_terminal_focus`; `no_housekeeping_action_on_a_text_key`; `alt_chords_live_in_the_find_field_only` (registry tests 7, 10–13 of `round6.md` §8.7 as changed by `round7.md` §9.2) | 2.10 | 3, 4 |
| I21 | `ctrl_enter_in_terminal_focus_never_reaches_the_pty` | 2.3, before 2.9 | 2 (terminal in a pane), 4 |
| I22 | `age_text_is_at_most_10s_behind_and_never_per_frame` (clock value in, text out; a tick writes only changed texts) | 2.3, before 2.15 | 2, 3, 4 |
| I11 | `app_never_gives_keys_to_a_terminal` (fuzz: terminal focus begins only on `Alt+Enter`, `Alt+T`, a click, or `Esc` to a snapshot) | 3.10 | 4 (panes, strip, short pane) |
| I6 | `strip_rename_holds_its_chords` | 3.10 | 4 |
| I9 | `approve_from_stage_and_lens_same_gate` | 4.9 | 5 |

## Phase 1 — switch and skeleton (done)

Goal: `layout = "stage"` starts, shows the Line and the classic center pane
under it. Nothing else changes.

| # | Task | Files | Model | State |
|---|------|-------|-------|-------|
| 1.1 | Config key `global.layout`, default, validation, schema, docs | `crates/neil-core/src/config/`, `docs/neil.schema.json`, `docs/CONFIG.md` | H | done |
| 1.2 | `LayoutKind` in `UiState`; `NEIL_LAYOUT` override; hot-reload | `neil-ui/src/model.rs`, start path | S | done (b42d734) |
| 1.3 | Width classes for stage | `neil-ui/src/stage/fit.rs` | S | done (b42d734) |
| 1.4 | `LineVm` with drop order, redaction, bench @2000 | `neil-ui/src/stage/line.rs`, `tests/stage_line.rs` | F | done (662fccd) |
| 1.5 | GUI: `Line` over the classic center; `.stage-*` CSS, tokens; shot 300 | `gui/app.rs`, `gui/stage.rs`, `assets/neil.css` | S | done (29b1293) |
| 1.6 | Contrast tests for the new tokens | `neil-ui/src/contrast.rs` | H | done |
| 1.7 | Safety harness and the ten guards marked "1.7" above. Tests only. Fixtures: F (2,000 sessions, 75 queue items; `mockups/round6/data.cjs`, ported) and F2 (1,760 watched cloud sessions, 30 of 40 asks away; rubric §5). | new `neil-ui/tests/stage_safety.rs`, `tests/support/stage_fixture.rs` | F | open; first |

1.7 is new in this plan. It adds no product code and must merge before
phase 2 starts.

## Phase 2 — Triage for sessions

Goal: the stage shows the head of the queue. A session question is answered
with the guards of `round6.md` §1. A session opens in one pane with its
terminal. A cloud ask shows the away card and can be handed off. The way back after an answer exists.

| # | Task | Files | Model |
|---|------|-------|-------|
| 2.0 | Key probe and chord builder. `neil keyprobe` prints logical key, physical key and modifiers per press. Run on macOS (US, German), Windows (US, German with AltGr), Linux (GNOME, sway with `Mod1`), AZERTY on Windows and Linux (digit row), one macOS run with winit `OptionAsAlt`; the table goes into `docs/UX.md` "Key delivery". `keymap.rs::chord_from_event(logical, physical, mods, platform)` with rules K1–K8 of `round6.md` §2.2 as corrected by `round7.md` §4 (macOS Option: a typed ASCII character that is a bound key wins, else the chord from the physical key when bound, else the character; digit chords always by physical key; non-ASCII logical keys by physical key; `Cmd` alias; `keys.go_modifier`, refused under GNOME and KDE; `Alt` chords live in the find field only), unit-tested for the three platforms on Linux. No stage code. | `apps/neil-desktop` (subcommand), `keymap.rs`, `gui/app.rs` (one call), `docs/UX.md` | F |
| 2.1 | Bring phase 1 code to rounds 4 and 5: width classes (compact < 900, narrow 900–1099; lens columns = floor((w − 360) / 330)); `LineVm` gets total + oldest, kind counts (PR, run, config, Neil), review, the word `asks` (`1 ask`), `(n here)`, `[opened] n`, `cloud {age}` and the `stale: cloud` chip, `+n`, filter chip with the hidden count, new drop order. **Until phase 5 the Line counts only the kinds the queue holds (asks, stuck); the PR, run and config segments appear with 5.1 and 5.3, so `counts_agree` holds in every phase;** tokens: `--teal`, inverse kind word, remove the `info` tokens; marks 10 px, six shapes | `stage/fit.rs`, `stage/line.rs`, `gui/stage.rs`, `neil.css`, `contrast.rs`, `tests/stage_line.rs` | S |
| 2.2 | `queue.rs`: items from sessions (ask, permission, run-locally, stuck); rank = wait × weight; the wait of a cloud ask from Neil's own `session.cloud_status` event, shown with `≥`; the opened state (out of the total, back after 10 min if it still waits); the `here` filter; pinned first; snoozed and muted out; a skipped item goes to the end and still counts; recomputed on data change only | new `stage/queue.rs`; `tests/stage_queue.rs` (golden order for the 75-item fixture; no starvation property) | F |
| 2.3 | Tests first: I3, I4, I8, I17, I18, I19, I20 against the reducer interface of 2.4 (written red, merged with 2.4–2.8) | `tests/stage_safety.rs` | F |
| 2.4 | `StageVm`, `Pane`, `ObjectRef`, `back` (8 deep, with `term_focus`); actions `StageNext`, `StageBack`, `StageOpen`; answer path: nothing selected at start, R1 one-key selection, T3 first-key rule (also for `Enter` on an away card; a focus gain counts as a non-text event), T5 lock, `Down` next, `Shift+Down` snooze, `Shift+Up` pin, `Shift+Right` mute, `Enter` = `answer_enter` or `away_open` by the card, "Will send" text, not-sent, answered-elsewhere; advance on delivery; `ui.advance` | new `stage/mod.rs`, `actions.rs`, `keymap.rs`, `prefs.rs` | F |
| 2.5 | Commit: a confirm accepts `Ctrl+Enter` only and closes on any other key (T1, T2; the closing key is used up and does not lock); reply, follow-up and result fields and the dialogs (new session…, resume…, run workflow…, edit config…) commit by `Ctrl+Enter`, `Enter` is next field or a new line; archive (`a`), terminate (`Shift+X`) and run-locally `Shift+S` (shell with the command pasted) confirm on the stage | `actions.rs`, existing confirm model, `gui/widgets.rs` | F |
| 2.6 | `Pane` component: head (with "here because"), main column (recap, tail), right column (facts, changed, up next, decision card from the real answer set, up to nine options, cut rules), `ActionRow` from one chip list per object kind, chips dropped whole with `(+n)` | `gui/stage.rs`, `gui/inspector.rs` (export blocks), `hints.rs` | S |
| 2.7 | Recovery: notice after a send; `Esc` to the handled state; `ui.handled` (20 entries, no question text); `Ctrl+Z` stack of eight housekeeping acts, live in the hold; `ui.last_stage` | `stage/mod.rs`, `actions.rs`, `prefs.rs`, `neil-storage` if needed | F |
| 2.8 | Stage states without an item: all clear (digest, moving now, start chips), filter hides the queue (`Filtered`), all sources down (`Stale`, answers off), the only item skipped | new `stage/clear.rs`, `gui/stage.rs` | S |
| 2.9 | A session in one pane with its terminal: `t` shows it without the keyboard, `Alt+Enter` gives the keyboard (T4); `Ctrl+Enter` (and `Cmd+Enter`) is held back in terminal focus and sets the strip notice `not sent` (I21); existing terminal and shell tabs re-parented; one grid per session; resize only on user acts, debounced 150 ms; terminal ended state | `view.rs` (`term_grid`), `gui/terminal.rs` | F |
| 2.10 | Registry tests I12, I13, the terminal-scope test and tests 6, 10–13 of `round6.md` §8.7 as changed by `round7.md` §9.2, against the current registry (guards for phase 3) | new `tests/stage_registry.rs` | S |
| 2.11 | Release-ui test: item A → item B of the same kind redraws the pane | gui test module | S |
| 2.13 | `reach` per session (`stream`, `answer`, `attach`, `as_of`); `Activity` row model over cloud, GitHub and Neil events; a reader for the stored last assistant message (redacted, 500 characters, stage only) and status detail; hand-off (`away_open` → opened, notice, `Ctrl+Z`); one cloud check on window focus and on `r`, in the cloud source's task, one limiter of 30 s | new `stage/reach.rs`, `stage/activity.rs`, `stage/queue.rs`, `apps/neil-desktop/src/cloud_api_source.rs` | F |
| 2.14 | Triage for a watched ask: head with the boxed `CLOUD`, last message, Activity, checks, commits, two main columns (`round7.md` §6), facts with source ages and "Not reported", the away card, Set aside block, the states of `round6.md` §4.11 (text unknown, opened and still waits, no link, cloud list down) | `gui/stage.rs`, `stage/clear.rs` | S |
| 2.15 | Age clock (`round7.md` §2.2): one timer in the background runtime, one clock value every 10 s, stopped while the window is hidden; `age_text(as_of, now)`; view-models store the text and are written only when it changes; source age in the head of every polled block of a watched object | new `stage/age.rs`, `stage/line.rs`, `stage/reach.rs`, `gui/stage.rs` | S |
| 2.12 | Renderer probe: the app with `NEIL_LAYOUT=stage` on `neil demo`, Triage at 2,000 sessions: frame time, idle CPU, RSS into `docs/BENCHMARKS.md` | `perf.yml` probe, `benches/budgets.rs` | S |

Tests: the guards of 1.7 stay green; I3, I4, I8, I17; queue order golden;
hold after every app-driven change; no advance on "not sent"; `Ctrl+Z`
restores item, position and stage (also an opened item); handled list holds no question text;
S1, S3, S7, S17, S18, S20, S24 as reducer replays on F and F2.
Bench: `queue build + order @2000 sessions / 75 items` < 500 µs, inside the
2 ms frame case.
Shots: `301-triage-ask`, `302-triage-options-selected`, `303-all-clear`,
`304-answered-elsewhere`, `305-not-sent`, `306-stray-key-lock`,
`307-handled`, `308-filtered`, `309-stale`, `330-triage-cloud-ask`,
`331-cloud-ask-no-text`, `332-after-hand-off`, `333-cloud-not-checked`.

## Phase 3 — menu, Queue lens, Sessions lens

Goal: everything is reachable. After this phase the Stage layout can be
used for daily work with one pane.

| # | Task | Files | Model |
|---|------|-------|-------|
| 3.1 | Registry: key classes and chords of `round6.md` §8 as changed by `round7.md` §9 (starts only when the probe table of 2.0 is in `docs/UX.md`); `Alt` chords for lenses and panes from the K8 letters; `Scope` from the focused object kind; a find-field scope in which the `Alt` chords resolve; queue-order actions on `Shift`+arrows in stage and lens scopes; verb and risk tags per action; `[[bind]] view=` unchanged | `registry.rs`, `keymap.rs`; `tests/registry_golden.rs` | F |
| 3.2 | The menu: `Mode::Menu` is the palette input with the map as its empty state; `,`, `Ctrl+P`, `Ctrl+Shift+Space` (kept in terminal focus: `termkeys.rs`); the map lists only chords with a modifier and is generated from the registry | `model.rs`, `actions.rs`, `termkeys.rs`, `palette.rs` (no search change) | F |
| 3.3 | `Menu` component: find field, band, three map columns, name list | `gui/stage.rs`, `neil.css` | S |
| 3.4 | Column flow: `lens_window(rows, height, cols)` greedy fill of 24 px lines, one offset; fold lines and repository heads are lines | `view.rs`; `tests/stage_lens.rs` (no line lost or doubled under paging: property) | F |
| 3.5 | `LensVm` over `rail.rs` rows; lens head with the line / session wording; filter; `/` finds inside the pane | new `stage/lens.rs` | F |
| 3.6 | `LensList` and `Peek`; Sessions lens by repository: state counts in the head, asks and stuck as one fold line, stale fold (`ui.stale_days`), `Space` on a fold marks all in it, `Shift`+click range; `Shift+Down` `Shift+Up` `Shift+Right` on the row or the marks; where column (`cl` / `lo`), action row from the selected row's `reach`, filter words `cloud` `local` `opened` `here`, `age = last event`, watched peek, archive confirm that says watched sessions keep running | new `gui/lens.rs`, `gui/rail.rs` (row reuse), `bulk.rs` | S |
| 3.7 | Queue lens: rank order, position, "why here", Handled bucket, marks, bulk snooze and mute, bulk confirm with the list | `stage/queue.rs`, `gui/lens.rs` | S |
| 3.8 | Hub views as lenses: PRs, Feed, Ledger, Diary, Settings through the existing `ViewScreen` body inside a pane; settings draft kept on leaving, `settings: unsaved` chip | `gui/views/mod.rs`, `views/mod.rs` | S |
| 3.9 | Old chords: free ones do the new act and show the new key three times (`ui.stage_hints`); help first page = the map; `.` uses the object scope | `registry.rs`, `help.rs` | H |
| 3.10 | Tests first for phase 4: I11 fuzz, strip-rename hold, I10 for strip and notice (against a strip view-model stub with the final interface) | `tests/stage_safety.rs`, new `stage/strip.rs` (types only) | F |
| 3.11 | Release-ui test: lens A → lens B, lens → object → `Esc` all redraw | gui test module | S |
| 3.13 | Scenario replay in the running app (`neil demo`, `NEIL_LAYOUT=stage`, scripted keys): every scenario of S1–S25 whose screens exist after phase 3, with the counts of `round7.md` §8 asserted | `tests/stage_scenarios.rs`, shot script | S |
| 3.12 | Renderer probe: Sessions lens, 3 and 4 columns with a live peek, at 2,000 sessions; node count asserted ≤ 1,400 in a headless `blitz-dom` test; fall back to 3 columns at wide if a frame is over 2 ms | `benches/budgets.rs`, gui test module | S |

Tests: every registry action is reachable by a chord, an object key or the
find field (golden); I12, I13 green with the real menu; marks and bulk
actions equal to classic on the same fixture; S6, S10, S11, S12, S16 as
reducer replays with their key counts asserted.
Shots: `310-menu`, `311-lens-queue`, `312-lens-sessions`,
`313-lens-sessions-2000-1920`, `314-lens-sessions-760`, `315-lens-stale-confirm`.

**Daily use starts here** (switch on, one pane).

## Phase 4 — panes, the strip, the short pane

Goal: up to three panes; the terminal tells about arrivals; a question is
answered without leaving the terminal view.

| # | Task | Files | Model |
|---|------|-------|-------|
| 4.1 | Reducer: `Alt+V` split, `Alt+C` close (on the `Ctrl+Z` stack), `Tab`, pane max per width class, shrink rule, `Shift+O` related beside | `stage/mod.rs`, `actions.rs` | F |
| 4.2 | Stage with n panes; 2 px focus border; pane head 28; `Alt+I` facts column | `gui/stage.rs`, `neil.css` | S |
| 4.3 | One live terminal (the focused pane); other panes a tail snapshot at ≤ 1 Hz on generation change | `gui/terminal.rs`, `neil-vt` snapshot API if missing | F |
| 4.4 | Status strip view-model for every session pane in Focus, hosted or watched (`round6.md` §4.6, `round7.md` §3.4): the states and their order, the age never dropped, `+n more`, put-off list, `changed` with the 0.8 s hold on both chords, never question text; chips by the focus the pane has (terminal focus: reserved chords only; `round7.md` §3.4); the `not sent` state | `stage/strip.rs` | F |
| 4.5 | Terminal chords `Ctrl+Shift+L` and `Ctrl+Shift+N`; the reserved set is exactly seven (six act; `Ctrl+Enter` is held back since 2.9) | `termkeys.rs`, `keymap.rs`, `registry.rs` | F |
| 4.6 | Visits (`round6.md` §6.2): `Stage.inset`, same `Pane` and reducer path; short or full pane; nothing advances after a send, a hand-off or a housekeeping act; `Esc` back to the terminal; `Ctrl+Shift+L` again = full pane; the away card with four Activity rows for a watched item; placement rule (main screen and cursor row below the pane, else full pane) from the engine's alternate-screen mode and cursor row | `stage/mod.rs`, `gui/stage.rs`, `neil-vt` (read cursor row, mode 1049) | F |
| 4.7 | Strip and short pane components; stacked layout under 560 px | `gui/stage.rs`, `neil.css` | S |
| 4.8 | Wheel routing by pane; pointer focus | `gui/app.rs` | S |
| 4.11 | Watch pane (`round6.md` §4.5; each fact once, strip with source ages: `round7.md` §6): state block, recap, Activity, side column, strip; `Alt+Enter` opens the page; `Shift+D` attach… with its confirm when offered | `gui/stage.rs` | S |
| 4.9 | Tests first for phase 5: I9 from the stage and from the lens; I7 fuzz extended to PR, run and config items (fixture items exist, commands must stay empty) | `tests/stage_safety.rs` | F |
| 4.10 | Renderer probe with a live PTY: strip and short pane over a running terminal; PTY resize count on arrival, open, send, `Esc` = 0; frame time with two and three panes | `perf.yml` probe, `docs/BENCHMARKS.md` | S |

Tests: I11, strip-rename hold; pane limits per width; one live terminal;
S5 (both branches), S8, S21, S23 as reducer replays (4.5, 1, 0, 3.5); the strip draws no chip that goes to the PTY; release-ui test with two panes of
the same kind.
Shots: `316-focus-split`, `317-terminal-arrival`, `318-short-pane`,
`319-short-pane-sent`, `320-three-panes-1920`, `321-short-pane-narrow-1600`.

## Phase 5 — the other queue kinds

Goal: the queue is complete.

| # | Task | Files | Model |
|---|------|-------|-------|
| 5.1 | Queue kinds from `pr_watch`: approve, review, merge-mine; neutral kind head with the boxed word; answer keys off | `stage/queue.rs`, `views/prs/mod.rs` (read only) | F |
| 5.2 | PR pane: description, files, checks, ready card, evidence pages (`PgUp` `PgDn`), `d` diff by file, "You opened n of m files"; approve confirm with `Shift+A` again; refused state | `gui/stage.rs`, `views/prs` detail export | S |
| 5.3 | Queue kinds: workflow run (`Shift+R` rerun…, `l` log), config change (`k` keep, `Shift+X` discard…, `d` diff), Neil itself (`o` open the fix; counted first in the Line) | `stage/queue.rs`, `configure.rs`, `integrations.rs`, `setup.rs` | F |
| 5.4 | Overlay store keyed by item (snooze, mute, pin for non-session items) | overlay model, `neil-storage` if persisted | F |
| 5.5 | Workflows lens: workflows, schedules, runs, steps, output | new `views/workflows/`, `neil-workflow` read APIs | S |
| 5.6 | Setup and safe-mode screens hosted on the stage | `gui/setup.rs`, `gui/stage.rs` | S |
| 5.7 | Release-ui test: a kind change (session → PR → session) redraws the pane | gui test module | S |

Tests: I7 and I9 with real PR, run and config items; no key that answers a
session acts on another kind; S4 as a reducer replay (7.5); two Neil items.
Shots: `322-triage-pr`, `323-approve-confirm`, `324-approve-refused`,
`325-triage-run`, `326-triage-config`, `327-two-neil-items`, `328-lens-workflows`.

## Phase 6 — remaining lenses and recovery extras

| # | Task | Files | Model |
|---|------|-------|-------|
| 6.1 | Sessions lens by-state and table layouts (`v`) | `stage/lens.rs`, `organize.rs` | S |
| 6.2 | Artifacts and Notices lenses (found by name) | `stage/lens.rs` | S |
| 6.3 | Cancel window `ui.send_delay_s` (default 0): one timer off the UI thread, static text, `Esc` cancel, `Enter` send now; cancel when the app loses the item | `stage/mod.rs`, `actions.rs`, `prefs.rs` | F |
| 6.4 | Wide Triage: up-next column and fleet table | `gui/stage.rs` | S |
| 6.5 | Ledger period keys `[` `]` in the lens | `views/ledger/mod.rs`, registry | H |

Tests: with a delay, no answer command before the time and none after
`Esc`; I1–I5 green with the delay on.

## Phase 7 — parity, sizes, light, accessibility

| # | Task | Files | Model |
|---|------|-------|-------|
| 7.1 | Parity audit: each registry action exercised once in Stage by a reducer test; none marked "classic only" | `tests/stage_parity.rs` | S |
| 7.2 | Compact, narrow and zoom 200 %: block priority, chips dropped whole, Line drop order | `stage/fit.rs`, `neil.css` | S |
| 7.3 | Light theme pass; contrast tests for every pair of `round5.md` §10 | `neil.css`, `contrast.rs` | H |
| 7.4 | Roles and labels; headless `blitz-dom` test of the accessibility tree: Line (`status` + label in words), strip (`alert` or `status` + label), options (`option`, `aria-selected`), confirm (`dialog`), chips (`button`, "key, action"); marks carry their state in the label | `gui/stage.rs`, `gui/lens.rs`, gui test module | S |
| 7.5 | Edge states: one test per row of `round3.md` §9, `round4.md` §9 and the ten of `round5.md` §6.1 | `stage/*`, `gui/widgets.rs` | S |
| 7.6 | First-run card (`ui.stage_intro`); `docs/UX.md` stage chapter; keymap table generated from the registry; `docs_ux` test | `gui/stage.rs`, `docs/`, `tests/docs_ux.rs` | H |
| 7.7 | Scenario replay, complete: S1–S25 of `rubric.md` as reducer tests with the key counts of `round7.md` §8 asserted (the first run in the app is 3.13) | `tests/stage_scenarios.rs` | S |
| 7.8 | Full `ONLY=stage` shot set: 1024, 760, 1600, 1920, 200 %, light, 2,000 fleet; before / after composites | `scripts/ui-shots.sh`, `scripts/before-after.sh` | H |

Exit: parity test green; scenario replay green; no action "classic only".

## Phase 8 — default flip, then removal

| # | Task | Model |
|---|------|-------|
| 8.1 | Default `global.layout = "stage"`; changelog; the first-run card is the notice | H |
| 8.2 | One release of soak with classic still selectable; feedback path `docs/FEEDBACK.md` | — |
| 8.3 | Remove the classic body, rail pane, inspector pane, footer, top-bar tabs; keep the models that lenses reuse; drop dead CSS; keep the key as a no-op with a notice | S |
| 8.4 | Re-baseline shots and budgets | H |

## Phase 9 — multi-window (optional, separate decision)

Spike first (F): can `dioxus-native` 0.8 open a second root window in one
process? If yes: per-window state for `RAIL_PX`, the perf atomics and the
window-root waiter; a window is a `Stage` on the shared queue. If no: stop.

## Order and size

| Phase | Depends on | Rough size | Layout usable for |
|-------|------------|-----------|-------------------|
| 1 | — | small (done; 1.7 open) | nothing new |
| 2 | 1.7 | large | answering, one session |
| 3 | 2 | large | daily work, one pane |
| 4 | 3 | medium | terminal work with interruptions |
| 5 | 2, 3 (4.9 for its guards) | large | the whole queue |
| 6 | 3 | small | — |
| 7 | 2–6 | medium | — |
| 8 | 7 | small | default |
| 9 | 8 | unknown | — |

Phases 4 and 5 can run in parallel after 3, once 4.9 is merged. Three
phases (1, 2, 3) reach daily use. Renderer measurements are in 2.12, 3.12
and 4.10, one per risky part, not at the end. The key probe (2.0) and
the scenario replay in the app (3.13) are before daily use.

## Out of the plan since round 3

| Was in the old plan | Now |
|---------------------|-----|
| Kind banner; 1.6 s double hold on a kind change | Removed (round 4). Neutral kind head; answer keys off on other kinds. |
| `sent ✓` on the card, 0.8 s, then advance | Advance on delivery; `sent` is a notice (round 4). |
| `/` as the command field | `/` finds inside the pane. The menu is `,` / `Ctrl+P` (round 5). |
| `StagePrev`, `Shift+G` on the stage | `Esc` (`StageBack`). |
| Menu groups with letter keys; `Mode::Menu` as a which-key mode | The menu is the find field with a map of chords (round 5). |
| `Enter` rerun, retry, next | `Enter` only sends (round 4). |
| Confirm with `y`; the asking key again (round 5) | `Ctrl+Enter` (round 6). |
| `g` next; plain `x` terminate; `t` gives the keyboard to the terminal; `Enter` sends a reply | `Down`; `Shift+X`; `Alt+Enter`; `Ctrl+Enter` (round 6). |
| `Alt+Q` `Alt+A` `Alt+,` `Alt+I` `Alt+W`; fallback `Ctrl+Alt` | `Alt+G` `Alt+O` `Ctrl+,` `Alt+B` `Alt+X`; `keys.go_modifier = "super"` on Linux (round 6). |
| Cloud item "can only be answered on claude.ai · `o`" (round 3 §9); hand-off leaves the queue until the state changes (round 2) | Away card, opened state, back after 10 min (round 6 §4). |
| 0.8 s hold on the shell after a short-pane send | The app never gives keys to a terminal (round 5). |
| `Ctrl+Shift+Enter`, `Ctrl+Shift+Z` | `Ctrl+Shift+L`, `Ctrl+Shift+N` (round 5). |
| `z` snooze, `p` pin, `m` mute; the lock after `z` then `y` | `Shift+Down`, `Shift+Up`, `Shift+Right`, on the stage and in lenses (round 7). |
| `o` on a watched session; `Shift+R` shell with the command pasted, no confirm | `Alt+Enter` (and `Enter` on the away card); `Shift+S` with a confirm (round 7). |
| Ages as static text redrawn on a check; "next check in 48s" | The age clock, 10 s steps under a minute; no countdown (round 7). |
| `keys.go_modifier = "super"` anywhere on Linux; `Alt+1`–`5` by logical key | Refused under GNOME and KDE; digit chords by physical key (round 7). |
| Aliases kept through phase 8 | Free old chords work with a hint; changed ones are on the first-run card. |

## Risks

| Risk | Likelihood | Effect | Answer |
|------|-----------|--------|--------|
| Release build merges identical components → stale pane | high if ignored | wrong content shown | rule 4; release-ui tests 2.11, 3.11, 5.7 |
| Mixed line kinds drift in column flow | medium | lines cut at a column end | all lines are 24 px (round 4); property test 3.4 |
| Full repaint with more nodes (lens up to 1,267 in the static render) | medium | CPU while paging | rows change on input only; node budget and probe 3.12; fall back to 3 columns |
| Two or three panes with terminals | medium | frame time | one live terminal; probe 4.10 |
| PTY resize breaks pending detection | medium | guard misfires | one grid per session; the strip and the short pane never change the grid; test counts resizes |
| `Shift+Down` in a lens is read as "extend the selection" | medium | one row snoozed by habit | notice and `Ctrl+Z`; the lens action row draws `Shift+J` `Shift+K` for ranges; measured in soak (8.2) |
| A person presses `Ctrl+Enter` in a terminal and expects `Enter` | low | nothing is sent | the strip says `not sent` and why; `Enter` submits as always |
| `Alt` chords on macOS or under a window manager | medium | lenses need the menu | physical-key match on macOS, stable letters, no `Ctrl+Alt` (K1–K8); probe 2.0 before 3.1; `keys.go_modifier = "super"` on Linux |
| Cloud data shown as fresher than it is | medium | wrong decision | every block head carries its source age, kept current by the age clock (I22); `stale: cloud` in the Line; I19 |
| A helper process per window focus | low | CPU, rate limits | one limiter, 30 s; off the UI thread (I20) |
| Approve reachable by habit keys | low | unwanted approval | own key twice, sha pin, fuzz I7, I9 |
| Screen readers get no live announcement (Blitz reads no `aria-live`, handles no reader actions) | certain today | arrivals are silent in the tree | OS notification is the announced channel; labels change with state; 7.4 tests the tree; revisit on a Blitz upgrade |
| Queue order surprises (weights) | medium | trust in the queue | golden fixture; weights in one place; "here because" on the item |
| Concurrent work on the PRs view | high now | merge conflicts in `views/prs` | phase 5 reads the PR models, does not edit them |
| Two layouts to maintain | certain until phase 8 | slower feature work | shared models; daily use after phase 3; flip when 7 is green |
| `app.rs` (3.5k lines) grows | high | hard reviews | stage code in `gui/stage.rs` and `gui/lens.rs`; `app.rs` keeps one branch |
| CSS size / binary budget | low | CI fail | no dependency added in any phase; classic CSS removed in 8.3 |
