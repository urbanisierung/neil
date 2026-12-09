# Stage layout — implementation plan

Spec: `stage-spec.md` (the only design document; § numbers below are
its). Scoring: `rubric.md`. Pictures: `stage-spec.md` §19.2.

Phase 1 is done and committed. Each later phase is sized for one
dedicated session. Daily use with one pane is reached after phase 11.

## 0. Ground rules

1. **Switch.** Config key `global.layout = "classic" | "stage"`, default
   `"classic"`. Environment override `NEIL_LAYOUT` for shots and tests. Read
   once at start and on config hot-reload. The classic layout stays complete
   and default until phase 17. **Phase 17 done:** Stage is the only layout;
   the key is a no-op (`classic` opens Stage with one notice).
2. **Every phase ships green** with the switch on either value:
   - `cargo fmt --all --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - release-ui test: `cargo test --profile ci-opt -p neil-ui --features gui --lib every_view_switch_redraws_the_body` (extended in phases 7, 10, 13, 14)
   - `cargo bench -p neil-ui --bench budgets` (2 ms frame assert at 2000 sessions)
   - `cargo check -p neil-desktop --no-default-features --features gui,web,keychain,plugins,os-notify` and the size budget (`perf.yml` desktop probe on rustc 1.100.1: 47 MiB while both layouts shipped; <=46.5 MiB = 48,758,784 B since phase 17.5, measured 47,922,568 B locally after the removal; no new dependencies in any phase)
   - `CHECK=1 scripts/ui-shots.sh` — classic shots must not change (until phase 17; after it, the shots are re-baselined)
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
7. Safety invariants (`stage-spec.md` §18) have a test each before the phase
   that could break them merges.

Model column: **F** = Fable (design-sensitive logic, safety, ordering,
reducers with many cases); **S** = Sonnet (well-specified components, tests,
wiring); **H** = Haiku (mechanical: constants, CSS from the token table, docs,
shot scripts).

Also in force for every phase: nothing blocks the UI thread; lists are
windowed; Blitz CSS subset only (spec, head table); demo data only in
shots; Neil reads no credential.

## Phases at a glance

| # | Phase | Depends on | Size | Parallel with | Shared files (merge care) |
|---|-------|-----------|------|---------------|---------------------------|
| 1 | Switch and skeleton | — | done | — | — |
| 2 | Safety harness and fixtures (tests only) | 1 | M | 3 | none |
| 3 | Chords: probe, builder, shell patch, registry | 1 | L | 2, 4 | none with 2; none with 4; `registry.rs` with 9, 12, 14 (later) |
| 4 | Line, queue, reach, age (view-models) | 2 | L | 3 | none with 3 |
| 5 | Stage reducer: answer path, lock, holds | 2, 3, 4 | L | — | — |
| 6 | Stage reducer: commit, recovery, hand-off | 5 | M | — | — |
| 7 | Pane frame and hosted Triage (GUI) | 6 | L | 9, 10 | `view.rs`, `termkeys.rs` with 9, 10; `neil.css` with 9; `benches/budgets.rs` with 10 |
| 8 | Watched Triage (GUI) | 7 | M | 9, 10 | `gui/stage.rs` (frame only) |
| 9 | Menu, find field, help, old chords | 3, 6 | M | 7, 8, 10 | `actions.rs`, `termkeys.rs`, `neil.css` (with 7), `registry.rs` |
| 10 | Lens core and Sessions lens (hosted peek only) | 4, 6 | L | 7, 8, 9 | `view.rs`; `benches/budgets.rs` (with 7) |
| 10b | Sessions lens for people: two columns, title rows, Needs you first, filter field, peek (§9.1, §9.3, §21) | 10 | L | — (before 11; 11.1 and 11.5 build on its frame) | `stage/lens.rs`, `gui/lens.rs`, `stage/fit.rs`, `view.rs` |
| 11 | Queue lens, hub lenses, watched peek, scenario replay | 8, 9, 10b | M | — | — |
| 12 | Panes, strip, visits (reducer), the band | 11 | L | 14, 15 | `stage/mod.rs`, `actions.rs` with 14 and 15 (15.3); `registry.rs` with 14 |
| 13 | Panes, strip, short pane, watch pane (GUI) | 12 | L | 14, 15 | `gui/stage.rs` with 15 |
| 14 | The other queue kinds | 11 | L | 12, 13, 15 | `stage/queue.rs`, `stage/mod.rs` with 12; `registry.rs`; `gui/stage_hosted.rs` with 15 (14.6, 15.4) |
| 15 | Remaining lenses, cancel window, wide Triage | 11 | M | 12, 13, 14 | `gui/stage.rs`, `stage/lens.rs`, `stage/mod.rs` and `actions.rs` (15.3, with 12), `gui/stage_hosted.rs` (15.4, with 14) |
| 16 | Parity, sizes, light, accessibility, shots, flip gate | 7–15 | L | — | — |
| 17 | Default flip, soak, removal | 16 | S | — | — |
| 18 | Multi-window (optional, separate decision) | 17 | ? | — | — |

To keep parallel phases apart, GUI code is split by file from the start:
`gui/stage.rs` (frame: `Line`, `Pane` shell, `ActionRow`, notice),
`gui/stage_hosted.rs`, `gui/stage_watched.rs`, `gui/stage_clear.rs`,
`gui/menu.rs`, `gui/lens.rs`, `gui/strip.rs`. `gui/app.rs` keeps one
branch on the layout.

## Safety invariants and their tests

Ids and test names: `stage-spec.md` §18. A test lands in the phase named
here, which is always before the first code it guards. Tests written
"red" against an interface are merged with the task that makes them
green, in the same phase, first in the task order.

| Id | Lands in | Guards code of phase |
|----|----------|----------------------|
| I1, I2, I14, I15 | 2 | 5, 7, 9, 10, 12 |
| I6 (advance hold), I7 (fuzz, session scopes, both allow-lists with `answer`, `open_shell`, `close_shell`), I9 (classic path), I16 | 2 | 5, 6, 14 |
| I10 (Line) | 1 (done); strip, notice, peek, rows: 2 | 7, 10, 12 |
| I13, registry tests 1, 2, 6, 7, 10–13, 15 | 3 | 9, 10, 12 |
| I23 | 3 | every later phase |
| I22 | 4 (with the age module) | 8, 10, 13 |
| I3, I4, I5, I18, I6 (focus hold), F5 repeat, F4, registry test 5, answer keys off after a send | 5.1 | 5.2 onward, 9, 10, 12 |
| I8 (with `alt_x_asks_when_a_job_runs`, `dot_list_enter_needs_a_chosen_row`), I17, I19, I20, I21 | 6.1 | 6.2 onward, 7, 8, 10, 13 |
| I12, registry tests 3, 9; I7 fuzz extended to the menu and the find field | 9.1 | 9.2 onward |
| registry tests 8, 14; bulk act is one undo entry; I7 fuzz extended to lens scopes and the `.` list; lens start selection | 10.1 | 10.2 onward |
| I11 fuzz (the keyboard goes to a terminal only by `Alt+Enter`, `Alt+T`, a click or `Esc`) | 7.0 | 7.4 onward, 12, 13 |
| I9 (stage and lens) | 11.0 (stage part: 7.0) | 11.2 (the PR lens with `Shift+A` ships in 11.2) |
| I6 (strip rename), registry test 4 (complete) | 12.1 | 12.2 onward, 13 |
| I7 extended to PR, run, config | 14.1 | 14.2 onward |

## Phase 1 — switch and skeleton (done)

| # | Task | Files | Model | State |
|---|------|-------|-------|-------|
| 1.1 | Config key `global.layout`, default, validation, schema, docs | `crates/neil-core/src/config/`, `docs/neil.schema.json`, `docs/CONFIG.md` | H | done |
| 1.2 | `LayoutKind` in `UiState`; `NEIL_LAYOUT` override; hot-reload | `neil-ui/src/model.rs`, start path | S | done |
| 1.3 | Width classes for stage | `neil-ui/src/stage/fit.rs` | S | done; values change in 4.1 |
| 1.4 | `LineVm` with drop order, redaction, bench @2000 | `neil-ui/src/stage/line.rs`, `tests/stage_line.rs` | F | done; segments change in 4.2 |
| 1.5 | GUI: `Line` over the classic center; `.stage-*` CSS, tokens; shot `300-stage-skeleton` | `gui/app.rs`, `gui/stage.rs`, `assets/neil.css` | S | done; tokens change in 4.3 |
| 1.6 | Contrast tests for the tokens | `neil-ui/src/contrast.rs` | H | done; pairs change in 4.3 |

What the final spec changes in phase 1 code (done in phase 4): compact is
< 900, not < 760; the kind-banner constant goes; the mode word is plain
text, not a badge; marks are 10 px in six shapes; the `--cv-info-*`
tokens go and teal and the inverse pair come; the Line gains total and
oldest, boxed kinds, `(n here)`, `[opened]`, source age, `+n`, the filter
chips and the new drop order.

## Phase 2 — safety harness and fixtures (tests only)

Goal: the guards exist before any stage code. No product code.

| # | Task | Files | Model |
|---|------|-------|-------|
| 2.1 | Fixtures F (2,000 sessions, 75 queue items) and F2 (1,760 watched, 30 of 40 asks away), shape from `mockups/round6/data.cjs` and `rubric.md` §3, §5; the counts are those of the Line example in `stage-spec.md` §5 and `mockups/round8/` (208 moving, 300 review, 1,427 quiet), not round 6's (212 / 311 / 1,414) | new `tests/support/stage_fixture.rs` | S |
| 2.2 | Harness: fixture and key stream in, backend commands and mode out, on the real reducer; a fake clock for holds | new `tests/stage_safety.rs` | F |
| 2.3 | Guards I1, I2, I5, I6 (advance), I7 (word list of §14.1 and random streams, both allow-lists), I9 (classic path), I10 (strip, notice, peek, row view-models: types only), I14, I15, I16 | `tests/stage_safety.rs` | F |

Tests: all of 2.3 green on the classic layout; those that need stage
types compile against stubs and are `#[ignore]`d with the phase that
un-ignores them named in the attribute.
Bench: none. Shots: none.

## Phase 3 — chords

Goal: every chord of §12 can be built, on three platforms, and nothing
but Neil handles a key. No stage screen.

| # | Task | Files | Model |
|---|------|-------|-------|
| 3.1 | `neil keyprobe`: prints logical key, physical key, modifiers per press, no UI | `apps/neil-desktop` (subcommand) | S |
| 3.2 | Probe runs (§13.2): macOS US, German, `OptionAsAlt`; Windows US, German with AltGr, AZERTY; Linux GNOME, sway `Mod1`, AZERTY. Table into `docs/UX.md` "Key delivery". In the running app: record what `Alt+D` `Alt+H` `Alt+T` and `Ctrl+=` do in the renderer shell today. **Needs people with those machines; a cloud session does the Linux rows only.** | `docs/UX.md` | — |
| 3.3 | K9: vendor `blitz-shell` with a patch that removes its six key handlers (three debug, three zoom); the two DOM keys that stay (`Tab` focus walk, `Ctrl+C` copy) are taken by the reducer first; `PATCH.md`; the fallback of §13 if the patch cannot be kept; `[patch]` entry as for `vendor/blitz-net`; gui test `renderer_shell_handles_no_key` (I23). No new dependency. | `vendor/blitz-shell/`, `Cargo.toml`, gui test module | F |
| 3.4 | `keymap.rs::chord_from_event(logical, physical, mods, platform, scope)` with K1–K8; `KeyChord` gains meta; `cmd` / `super` tokens; `Cmd` alias; `keys.go_modifier` with the desktop table, `"super!"` and the notice text (§13.4); unit tests for the three platforms on Linux | `keymap.rs`, `gui/app.rs` (one call), `neil-core` config, `docs/CONFIG.md`, schema | F |
| 3.5 | Registry: key classes (§12), scopes from the focused object kind and state, a find-field scope, verb and risk tags, `needs` (`stream`, `send`, `related`), a `repeat` flag; chords of §12.1–§12.5; `[[bind]] view=` unchanged; `Ctrl+K` in fields and `Ctrl+-` taken from readline recorded in help; `Ctrl+Shift+A` is approve all in the PR lens only. Starts when the Linux rows of 3.2 are in; macOS and Windows rows may correct letters later through one table. | `registry.rs`, `keymap.rs`; `tests/registry_golden.rs` | F |
| 3.6 | Registry tests 1, 2, 6, 7, 10, 11, 12, 13, 15 and I13 | new `tests/stage_registry.rs` | S |

Tests: 3.4 unit tests (German Mac `[` `]`, AZERTY digits, Cyrillic with
and without `Ctrl`, AltGr, left `Alt` only); 3.6; classic key tests
unchanged.
Bench: none. Shots: none.

## Phase 4 — Line, queue, reach, age

Goal: the view-models under every screen. The Line is final.

| # | Task | Files | Model |
|---|------|-------|-------|
| 4.1 | Width classes and measures of §4: compact < 900, narrow 900–1099; lens columns and lines; right columns 340 / 400 / 440; remove the kind-banner constant | `stage/fit.rs` | H |
| 4.2 | `LineVm` final (§5): total and oldest (`≥`), kinds, `(n here)`, `[opened]`, fleet with review, profiles, source-age chips, filter chips, `next` with `cloud`, `+n`, `1 ask`; drop order; label in words. Until phase 14 the Line counts only the kinds the queue holds, so `counts_agree` holds in every phase. | `stage/line.rs`, `tests/stage_line.rs` | S |
| 4.3 | Tokens of §15: teal, inverse pair, `--ctl`, split mark and text colours; remove `info`; marks 10 px, six shapes; mode word as plain text; contrast tests for every pair, both themes | `assets/neil.css`, `contrast.rs`, `gui/stage.rs` | H |
| 4.4 | `reach` per session (§2.1) | new `stage/reach.rs`; `tests/stage_reach.rs` | F |
| 4.5 | `queue.rs` (§3): items from sessions (ask, permission, run-locally, stuck); rank; the wait of a watched ask; pinned; snoozed, muted, opened (10 min); `Down` to the end; put off; the profile and `here` filters; recomputed on data change only; prefetch hook for the next item | new `stage/queue.rs`; `tests/stage_queue.rs` (golden order for F and F2; no-starvation property) | F |
| 4.6 | Age clock (§7.1): `age_text(as_of, now)`; one timer in the background runtime, one value per 10 s, stopped while hidden; view-models store text, written on change; I22 test | new `stage/age.rs`, runtime wiring | S |

Tests: I16 un-ignored and green on F and F2; queue golden; I22; Line
tests for every drop step and for 700 px (`+12: …` / `+12`).
Bench: `queue build + order @2000 / 75` < 500 µs; `reach @2000` < 300 µs;
`line_vm @2000` unchanged; `age tick @2000` < 100 µs.
Shots: `300-stage-skeleton` re-baselined; `301-stage-line-f2`.

## Phase 5 — stage reducer: answer path, lock, holds

Goal: the input rules of §10 exist as a reducer with no GUI.

| # | Task | Files | Model |
|---|------|-------|-------|
| 5.1 | Tests first, red: I3, I4, I5 (digits only select), I18, I6 (focus hold and restart), repeat (F5), F4 (a click is a non-text event), a key dropped in a hold counts as text, answer keys off on a sent item in every `ui.advance` mode, `Shift`+arrow never from a text stream; registry test 5 (`Enter` bound only to `answer_enter` and `away_open`) | `tests/stage_safety.rs`, `tests/stage_registry.rs` | F |
| 5.2 | `StageVm`, `Pane`, `PaneInput`, `ObjectRef`, `StageSnapshot`, `back` (8, with `term_focus`); actions `StageNext`, `StageBack`, `StageOpen` (§2) | new `stage/mod.rs`, `actions.rs`, `model.rs` | F |
| 5.3 | Answer path: nothing selected at start; R1; T3 with `prev` (non-text, safe, text; click; F1, F2); T5 lock with the typed keys; `Enter` = `answer_enter` or `away_open` by the card; "Will send" text; not sent; answered elsewhere | `stage/mod.rs`, `actions.rs` | F |
| 5.4 | Holds: 0.8 s after an app-driven change; after a focus gain, restarted by a dropped key; `Esc`, chords, `Ctrl+Z` live; advance on delivery; `ui.advance` | `stage/mod.rs`, `prefs.rs` | F |
| 5.5 | Queue-order keys on the stage: `Down`, `Shift+Down` (1 h), `Shift+Up`, `Shift+Right`; repeat ignored | `actions.rs`, `registry.rs` | S |

Tests: 5.1 green; I1, I2, I5 un-ignored; S1, S2, S24 as reducer replays
(2, 8, 4).
Bench: `stage reduce, one key @2000` < 50 µs. Shots: none.

## Phase 6 — stage reducer: commit, recovery, hand-off

| # | Task | Files | Model |
|---|------|-------|-------|
| 6.1 | Tests first, red: I8, I17, I19, I20, I21 | `tests/stage_safety.rs` | F |
| 6.2 | Commit (T1, T2): confirm accepts `Ctrl+Enter` only, any other key closes it and is used up; reply, follow-up, result fields and the four dialogs commit by `Ctrl+Enter`; `a`, `Shift+X`, `Shift+S`, `Shift+D` confirms on the stage | `actions.rs`, confirm model, `gui/widgets.rs` | F |
| 6.3 | Recovery (§6.5): notice; `Esc` to the handled state; `ui.handled` (20, no text); `Ctrl+Z` stack of eight, live in the hold, a bulk act is one entry; `ui.last_stage`; start-up order (§2.3) | `stage/mod.rs`, `actions.rs`, `prefs.rs`, `neil-storage` if needed | F |
| 6.4 | Hand-off (§7.4): `away_open` → opened, notice, `Ctrl+Z`, back after 10 min; one cloud check on window focus and on `r`, in the cloud source's task, one 30 s limiter; `r` inside the limiter checks nothing and sets the notice "checked 12s ago · next check at {time}" (§11) | `stage/queue.rs`, `stage/mod.rs`, `apps/neil-desktop/src/cloud_api_source.rs` | F |
| 6.5 | Stage states without an item (§17 rows 1–7): view-model and mode words `Clear`, `Filtered`, `Stale` | new `stage/clear.rs` | S |
| 6.6 | `Ctrl+Enter` (and `Cmd+Enter`) held back in every terminal focus; sets the strip notice flag | `termkeys.rs`, `actions.rs` | F |
| 6.7 | Object keys of §12.3 with no task before: `e` note (saves on `Enter`, one `Ctrl+Z` entry), `w` why view, `b` browser check… and `f` follow up… / start a session on it… fields (commit `Ctrl+Enter`); the `.` list scope (opens with no row chosen; `Enter` only after `Up`, `Down` or a click; §12.3) | `actions.rs`, `stage/mod.rs`, `registry.rs`, `gui/widgets.rs` | F |
| 6.8 | `Alt+X` (§10): idle shell closes at once; a shell with a running job opens the confirm "End shell n and its running job?"; the job flag is a view-model fed by the terminal backend, not a PTY handle (I14); the agent tab is never closed by it; `Alt+T` opens an empty shell | `actions.rs`, `termkeys.rs`, `stage/mod.rs` | F |

Tests: 6.1 green (with `alt_x_asks_when_a_job_runs`, `dot_list_enter_needs_a_chosen_row`, `r` inside the limiter shows the notice and starts no check; the words `Space` `.` `Enter` and `[y⏎` in the fuzz); `Ctrl+Z` restores item, position and stage (also an
opened item); handled holds no text; S3, S7, S13, S17, S18, S20 as
replays (12, 2, 1, 1, 6, 1).
Bench: unchanged budgets hold. Shots: none.

## Phase 7 — pane frame and hosted Triage (GUI)

Goal: with the switch on, the stage shows the queue's head and a hosted
ask can be answered.

| # | Task | Files | Model |
|---|------|-------|-------|
| 7.0 | Tests first, red: I11 fuzz (terminal focus begins only on `Alt+Enter`, `Alt+T`, a click, or `Esc` to a snapshot); I9 stage part (`approve_is_sha_pinned_not_own_not_unattended`) | `tests/stage_safety.rs` | F |
| 7.1 | `Pane` shell (head with "here because", body columns, block priority §4.4), `ActionRow` from one chip list per object kind and state, chips dropped whole with `(+n)`, notice | `gui/stage.rs`, `hints.rs`, `neil.css` | S |
| 7.2 | Hosted blocks: recap with Changed beside it, terminal lines, Facts, Up next, decision card from the real answer set (§6.2), lock card (a bar over the action row where a pane has no card, §9.7), handled state; fields for note, why, browser check, follow-up (6.7) | new `gui/stage_hosted.rs`, `gui/inspector.rs` (export blocks) | S |
| 7.3 | Clear, Filtered, Stale, only-item-skipped screens | new `gui/stage_clear.rs` | S |
| 7.4 | A session in one pane with its terminal: `t` shows it without the keyboard, `Alt+Enter` gives the keyboard (T4); existing terminal and shell tabs re-parented; one grid per session; resize on acts of the person only, debounced 150 ms; terminal-ended state | `view.rs` (`term_grid`), `gui/terminal.rs` | F |
| 7.5 | Release-ui test: item A → item B of the same kind redraws the pane | gui test module | S |
| 7.6 | Renderer probe: `NEIL_LAYOUT=stage` on `neil demo`, Triage at 2,000 sessions: frame time, idle CPU, RSS into `docs/BENCHMARKS.md` | `perf.yml` probe, `benches/budgets.rs` | S |
| 7.7 | Stuck reason card on hosted Triage (§6.1): reason, evidence, the item's keys; shot `346-stage-triage-stuck` | `gui/stage_hosted.rs` | S |
| 7.8 | Pointer (§4.3, §12.4): clickable chips, options, rows, heads; click on an option selects, click on `Enter send` sends (S14 = 2, replay); a click is a non-text event (F4); wheel to the pane under the pointer stays in 13.5 | `gui/stage.rs`, `gui/stage_hosted.rs`, `actions.rs` | S |

Tests: I14 green with a terminal in a pane; I11 fuzz green; chips resolve (registry
test 9 on the hosted lists); 7.5; `alt_x_asks_when_a_job_runs` in the GUI with a real shell tab; S14 replay (2).
Bench: 2 ms frame with Triage on stage; Triage node count ≤ 600.
Shots: `302-stage-triage-ask`, `303-stage-options-selected`,
`304-stage-all-clear`, `305-stage-answered-elsewhere`,
`306-stage-not-sent`, `307-stage-stray-key-lock`, `308-stage-handled`,
`309-stage-filtered`, `310-stage-stale`.

## Phase 8 — watched Triage (GUI)

| # | Task | Files | Model |
|---|------|-------|-------|
| 8.1 | `Activity` row model over cloud, GitHub and Neil events, windowed; a row source per row of every block; block heads from the row sources (§7.1) | new `stage/activity.rs`, `stage/reach.rs` | F |
| 8.2 | Reader for the stored last message (redacted, 500 characters, stage only) and status detail | `stage/reach.rs`, cloud source (read only) | F |
| 8.3 | Watched Triage (§7.2): head with boxed `CLOUD`, two main columns, Facts with "Not reported", the away card, Set aside, compact layout | new `gui/stage_watched.rs` | S |
| 8.4 | States §17 rows 5, 6, 18–22 | `gui/stage_watched.rs`, `gui/stage_clear.rs` | S |
| 8.5 | Watched stuck, failed, done and unknown (§7.6; shot `49` of §19.2): evidence, primary key, no claude.ai link variant | `gui/stage_watched.rs`, `stage/queue.rs` | S |
| 8.6 | Watch pane (§7.3), moved here from 13.4 so `Enter` on a lens row has a pane from phase 10: state block, recap, Activity, side column, action row, lock bar, the idle watched strip line from the age module (`r check now`); `Alt+Enter` opens the page; `Shift+D` with its confirm when offered | `gui/stage_watched.rs` | S |

Tests: I19 with the real components (no forbidden word or key in the
rendered tree of a watched pane); a polled row always has its source age
in the head; I10 for the last message.
Bench: `activity window @500 events` < 100 µs.
Shots: `330-stage-cloud-ask`, `331-stage-cloud-ask-no-text`,
`332-stage-after-hand-off`, `333-stage-cloud-not-checked`,
`334-stage-opened-still-waits`, `335-stage-no-link`.

## Phase 9 — menu, find field, help, old chords

| # | Task | Files | Model |
|---|------|-------|-------|
| 9.1 | Tests first: I12, registry tests 3, 9; I7 fuzz over the menu and the find field | `tests/stage_registry.rs` | S |
| 9.2 | The menu (§9.6): `Mode::Menu` is the palette input with the map as its empty state; `,`, `Ctrl+P`, `Ctrl+Shift+Space` (kept in terminal focus); `Alt` chords live in the find field; commands with an outside effect open their dialog or confirm; the band is not here: it reads the strip's item and is built in 12.3 | `model.rs`, `actions.rs`, `termkeys.rs`, `palette.rs` (no search change) | F |
| 9.3 | `Menu` component: find field, three map columns (the band is built in 12.3) generated from the registry, name list | new `gui/menu.rs`, `neil.css` | S |
| 9.4 | Old chords: free ones do the new act and hint three times (`ui.stage_hints`); help first page = the map; `.` from the object scope with its closing reason line | `registry.rs`, `help.rs` | H |
| 9.5 | `Profile…` dialog (`Shift+P`, §9.7), `Ctrl+Shift+P` every filter off, config key `ui.stale_days` (default 14) and `ui.stuck_after_h` (default 2) with schema and `docs/CONFIG.md`; the stale fold of 10.4 reads the first | `actions.rs`, `stage/queue.rs`, `neil-core` config, `docs/CONFIG.md`, `docs/neil.schema.json` | S |

Tests: the menu and the find field are in the I7 fuzz (9.1); every registry action is reachable by a chord, an object key or
the find field (golden); S6, S9, S11, S22 as replays (6, 1, 1, 6).
Bench: menu open < 2 ms frame; panel ≤ 600 nodes.
Shots: `311-stage-menu`; `312-stage-menu-band` moves to phase 12.

## Phase 10 — lens core and Sessions lens

| # | Task | Files | Model |
|---|------|-------|-------|
| 10.1 | Tests first: registry tests 8, 14; `bulk_act_is_one_undo_entry`; no line lost or doubled under paging (property); I7 fuzz over the lens scopes and the `.` list (`Space` `.` `Enter` snoozes nothing); a lens opens on its first row that is not a head or fold (S4 = 7.5 from `Alt+R`) | `tests/stage_registry.rs`, new `tests/stage_lens.rs` | F |
| 10.2 | Column flow: `lens_window(rows, height, cols)`, greedy fill of 24 px lines, one offset | `view.rs` | F |
| 10.3 | `LensVm` over `rail.rs` rows: head wording, filter and its words, sort, marks, the marks rule for `Shift`+arrows (§9.4), `/` in a pane | new `stage/lens.rs` | F |
| 10.4 | `LensList` and `Peek` (hosted only; the watched peek is 11.5); a hosted peek and a compact row show the lines above the question (I10); lock bar in a lens; Sessions lens by repository: state counts, ask and stuck fold, stale fold, where column, action row from the row's `reach`, archive confirm for watched rows | new `gui/lens.rs`, `gui/rail.rs` (row reuse), `bulk.rs` | S |
| 10.5 | Release-ui test: lens → object → `Esc` redraws; renderer probe: 3 and 4 columns with a live peek at 2,000 sessions; fall back to 3 columns at wide if a frame is over 2 ms (superseded by 10b: two columns at most) | gui test module, `benches/budgets.rs` | S |
| 10.6 | Lens pointer (§12.4): click selects, check box marks, `Shift`+click range, double click opens; S10 and S25 replays (5, 5) | `gui/lens.rs`, `stage/lens.rs` | S |

Tests: 10.1 green; marks and bulk acts equal to classic on the same
fixture; S10, S16, S25 as replays (5, 1, 5).
Bench: `lens_window @2000` < 300 µs; node count ≤ 1,400 (headless
`blitz-dom` test).
Shots: `313-stage-lens-sessions`, `314-stage-lens-sessions-2000-1920`,
`315-stage-lens-sessions-760`, `316-stage-lens-marks`,
`317-stage-lens-archive-confirm`, `336-stage-lens-mostly-cloud`.

## Phase 10b — Sessions lens for people

Reason: the user's review of shots 313–317 and 336 (`backlog.md` R1–R4,
B1–B4, B10). Phase 10 is built; this phase changes its frame and rows to
`stage-spec.md` §4.1, §9.1, §9.3, §9.4, §12.4 and the Back rows of §21.
It lands before phase 11, because the Queue lens (11.1) and the watched
peek (11.5) use the same frame. Logic first, as always.

| # | Task | Files | Model |
|---|------|-------|-------|
| 10b.0 | Tests first, red: `title_key_groups_equal_titles_only` (property: equal keys ⇔ one row inside a group; `title_key` is idempotent; `(n)` and `[n]` are removed, `#n` and a bare number are not; an empty key makes no row); `every_session_is_on_one_line_or_behind_one_count` (property over random fleets, filters, folds, sorts and layouts; sum = the head count; joins `counts_agree`, I16); `a_column_starts_with_a_head_and_cuts_no_row` (property over heights and both column counts; replaces "no line lost or doubled under paging"); `needs_you_is_first_open_and_within_its_budget`; `title_row_enter_only_unfolds` and the lens words of §14.1 with a title row selected (I7 fuzz, both allow-lists); registry: `[` `]` `Home` in the lens scope, no housekeeping chord on a title row, test 2 with the new type (a) rows of §14.2 | `tests/stage_lens.rs`, `tests/stage_safety.rs`, `tests/stage_registry.rs` | F |
| 10b.1 | Measures (§4.1, §4.2): `lens_page(width, height) -> (cols ≤ 2, column width, peek width or foot, lines)`; one column when the list fits; compact and a lens in a pane get the foot of 96 | `stage/fit.rs`, `stage/lens.rs` (`page_for`, `fit_page`) | S |
| 10b.2 | `title_key` and the key table: made when a title changes, kept as a number with the session's lens record; never in the row pass | `stage/lens.rs` (or new `stage/title_key.rs`) | F |
| 10b.3 | Row pass (§9.3 order): Needs you from the queue order with reason words, the budget and the more line; the stale fold; own groups, then repositories; title rows (count, state counts, `+n above`, `× m of n` under a filter); parent rows with children; the seen fold (reads the rail's `last_seen`); the archived group. One pass, one hash map by (group, key); rebuilt on data, filter, sort, layout or fold change only (`RowCache`) | `stage/lens.rs`, `rail.rs` (read only), `stage/queue.rs` (reason words, shared with the stuck list) | F |
| 10b.4 | Window: rows of one or two lines, never cut; the continued head as the first line of a column inside a group; `rows a–b of n · page`; the selected row keeps its screen line | `view.rs` (`lens_window`), `stage/lens.rs` | F |
| 10b.5 | Keys: `Enter` / `l` / click unfold a title row or parent row and select the first member, `h` closes; `Space` and `a` on a title row act on all its sessions (confirm with the list); `[` `]` group head before / next; `Home`; `Shift`+arrow, `t`, `Alt+Enter` not bound on a title row; chips by the key rule | `stage/lens.rs`, `registry.rs`, `actions.rs`, `hints.rs` | F |
| 10b.6 | Filter: words of §9.3 (`asks` … `quiet`, `needs`, `unread`, `stale`, `archived`, `is:` forms; text over title, repository, branch, group, profile; all words must match); the head's count buttons write and remove their word; the filter looks inside folds and title rows; `Enter` in the field | `stage/lens.rs`, `rail_search.rs` (reuse the token reader) | S |
| 10b.7 | Sort and layout: name / last event / state with the stable-order rule; `v`: by repository, by state, table (takes over 15.2's Sessions part; Artifacts and Notices stay in 15.2); `rail.group_by` sets the first layout | `stage/lens.rs`, `organize.rs` | S |
| 10b.8 | View-models: `LensRowVm` kinds (needs-you with reason, session, title, member, head, continued head, fold), unread dot, `LensHead` with the filter field and buttons; `PeekVm` for hosted, ended, title row, group/fold/marks table; the verdict function (pure, eight templates); detail loader: one load per rest, generation number, cache of 32, a failed block as one warn line | `stage/lens.rs`, new `stage/verdict.rs`, `brief.rs` (reuse the round-3 templates and loader) | F |
| 10b.9 | GUI: `LensList` with two-line rows, title and member rows, continued head, filter field in the head, count buttons, page note; `Peek` blocks (verdict, reason, terminal lines that fill, Changed, Checks, Facts, tables); the compact foot; `/ filter` as the second chip; roles and labels of §16 (`aria-expanded`, counts, reason) | `gui/lens.rs`, `gui/stage.rs`, `assets/neil.css` | S |
| 10b.10 | Activity: equal events in a row are one row `× n` (§7.2) | `stage/activity.rs` | H |
| 10b.11 | Bench and node test: `lens_rows @2000` < 1 ms; `title_key × 2000` < 200 µs; `lens_window @2000` < 300 µs (kept); headless `blitz-dom` node count ≤ 1,500 at 2 × 40 lines with a peek; renderer probe at 2,000 sessions with the two-column lens into `docs/BENCHMARKS.md` | `benches/budgets.rs`, gui test module, `perf.yml` probe | S |
| 10b.12 | Demo: `NEIL_DEMO_FLEET` titles keep their `(n)` counters (they are the test of title rows); a few same-title sessions and one own group in the small demo so shot 313 shows a title row; a `seen` mix so the seen fold shows | `apps/neil-desktop/src/demo.rs` | H |
| 10b.13 | Shots re-taken: `313-stage-lens-sessions` (1440: Needs you open, one title row open, hosted peek), `314-stage-lens-sessions-2000-1920` (two columns, title rows; the capture is 1920 wide, B7), `315-stage-lens-sessions-760` (one column, foot); `316`, `317`, `336` re-taken in the new frame; new `347-stage-lens-sessions-1024`, `348-stage-lens-filter`, `349-stage-lens-title-open`; each PNG is looked at against `mockups/lens-r1/` | `scripts/ui-shots.sh` | H |
| 10b.14 | Docs: `docs/UX.md` stage chapter (lens rows, title rows, filter words); `backlog.md` R1–R4, B1–B4, B10 marked done with the shot numbers | `docs/` | H |

Tests: 10b.0 green; marks and bulk acts equal to classic on the same
fixture with title rows closed and open; S10 (5: the stale fold is on
page 1), S16 (1), S25 (5) as replays; `counts_agree` with the new
relation of §3.1; every check of §18 that names the lens.
Bench: as 10b.11. The 2 ms frame assert at 2,000 sessions holds with the
lens open.
Shots: as 10b.13.
Not in this phase: the Queue lens and the watched peek (Activity, state
block) stay in 11.1 and 11.5; they take the frame, the foot and the
loader from here.

## Phase 11 — Queue lens, hub lenses, scenario replay

| # | Task | Files | Model |
|---|------|-------|-------|
| 11.0 | Tests first: I9 from a lens (`approve_from_stage_and_lens_same_gate`) | `tests/stage_safety.rs` | F |
| 11.1 | Queue lens (§9.2): rank order, position, "why here", Handled, marks, bulk acts, the `here` filter | `stage/queue.rs`, `stage/lens.rs`, `gui/lens.rs` | S |
| 11.2 | Hub views as lenses: PRs, Feed, Ledger (`[` `]`), Diary, Settings through the existing `ViewScreen` body inside a pane; settings draft kept, `settings: unsaved` chip | `gui/views/mod.rs`, `views/mod.rs`, `views/ledger/mod.rs` | S |
| 11.3 | Release-ui test: lens A → lens B redraws | gui test module | S |
| 11.4 | Scenario replay in the running app (`neil demo`, scripted keys): every scenario of S1–S25 whose screens exist, counts of §19.1 asserted | new `tests/stage_scenarios.rs`, shot script | S |
| 11.5 | Watched peek (boxed `CLOUD`, state block, verdict, reason, Activity that fills with `× n` rows, source ages, Changed, Checks, Facts with the dim "Not reported" row; no last message) in the `Peek` of 10b.9, and the watched line of the compact foot; after 8.1 | `gui/lens.rs`, `stage/lens.rs` | S |

Tests: S12 (4); S4 (7.5, from the first ready row); 11.4; I10 for the watched peek.
Shots: `318-stage-lens-queue`, `319-stage-lens-queue-handled`,
`337-stage-filter-here`.

**Daily use starts here** (switch on, one pane).

## Phase 12 — panes, strip, visits (reducer)

| # | Task | Files | Model |
|---|------|-------|-------|
| 12.1 | Tests first: strip-rename hold, registry test 4 complete (the three ways of §10 and `Alt+X`), "the strip draws no chip that goes to the PTY" | `tests/stage_safety.rs`, `tests/stage_registry.rs` | F |
| 12.2 | Panes: `Alt+V`, `Alt+C` (undoable), `Tab`, pane max per width class, shrink rule, `Shift+O` (only with a related object), `Alt+B` | `stage/mod.rs`, `actions.rs` | F |
| 12.3 | Strip view-model (§8.2): states and their order, chips by the focus the pane has, drop order, `+n more`, put off, `changed` with its hold, the commit-chord notice, never question text; the band of the menu (§9.6) from the strip's item | new `stage/strip.rs`, `gui/menu.rs` | F |
| 12.4 | Terminal chords `Ctrl+Shift+L` and `Ctrl+Shift+N`; the reserved set is exactly seven | `termkeys.rs`, `keymap.rs`, `registry.rs` | F |
| 12.5 | Visits (§8.3): `Stage.inset`, same `Pane` and reducer path; placement from the engine's alternate-screen mode and cursor row; nothing advances after an act; `Esc` back with terminal focus | `stage/mod.rs`, `neil-vt` (read cursor row, mode 1049) | F |

Tests: 12.1 green; pane limits per width; S5, S8, S23 as replays (4.5,
1, 3.5).
Bench: `strip vm` < 50 µs. Shots: `312-stage-menu-band`.

## Phase 13 — panes, strip, short pane, watch pane (GUI)

| # | Task | Files | Model |
|---|------|-------|-------|
| 13.1 | Stage with n panes; 2 px focus border; pane head 28; facts column | `gui/stage.rs`, `neil.css` | S |
| 13.2 | One live terminal (the focused pane); other panes a snapshot at most once a second on a generation change | `gui/terminal.rs`, `neil-vt` snapshot API if missing | F |
| 13.3 | Strip and short pane components; stacked layout under 560 px | new `gui/strip.rs`, `neil.css` | S |
| 13.4 | Watch pane gets the full strip (§8.2) in place of the idle line of 8.6 | `gui/stage_watched.rs`, `gui/strip.rs` | S |
| 13.5 | Wheel routing by pane; pointer focus | `gui/app.rs` | S |
| 13.6 | Renderer probe with a live PTY: strip and short pane over a running terminal; PTY resize count on arrival, open, send, `Esc` = 0; frame time with two and three panes | `perf.yml` probe, `docs/BENCHMARKS.md` | S |

Tests: one live terminal; release-ui test with two panes of the same
kind; S21 (0).
Bench: 2 ms frame with three panes; three-pane node count ≤ 1,000.
Shots: `320-stage-focus-split`, `321-stage-terminal-arrival`,
`322-stage-short-pane`, `323-stage-short-pane-sent`,
`324-stage-three-panes-1920`, `325-stage-short-pane-narrow-1600`,
`338-stage-watch-pane`, `339-stage-strip-commit-chord`.

## Phase 14 — the other queue kinds

| # | Task | Files | Model |
|---|------|-------|-------|
| 14.1 | Tests first: I7 fuzz extended to PR, run and config items (I9 is in 7.0 and 11.0) | `tests/stage_safety.rs` | F |
| 14.2 | Queue kinds from `pr_watch`: approve, review, merge-mine; neutral kind head; no answer keys; the Line gains `PR` | `stage/queue.rs`, `stage/line.rs`, `views/prs/mod.rs` (read only) | F |
| 14.3 | PR pane (§6.3): evidence pages, `d` diff by file, "You opened n of m files", approve confirm, refused state | new `gui/stage_pr.rs`, `views/prs` detail export | S |
| 14.4 | Queue kinds: workflow run, config change, Neil item (counted first); the Line gains `run`, `config`, `Neil` | `stage/queue.rs`, `stage/line.rs`, `configure.rs`, `integrations.rs`, `setup.rs` | F |
| 14.5 | Overlay store keyed by item (snooze, mute, pin for non-session items) | overlay model, `neil-storage` if persisted | F |
| 14.6 | Run-locally request card with the `Shift+S` confirm | `gui/stage_hosted.rs` | S |
| 14.7 | Release-ui test: a kind change (session → PR → session) redraws the pane | gui test module | S |
| 14.8 | Run pane, config-change pane and Neil-item pane (§6.1): evidence, keys of §12.3 (`l` `f` `o` · `k` `Shift+X` `d` · `o`), refusal and empty states; shots `329`, `340`, `341` are taken here | new `gui/stage_other.rs` | S |

Tests: 14.1 green with real items; I9 stays green; no key that answers a session acts on
another kind; S4 (7.5); two Neil items; `counts_agree` with all kinds.
Bench: `queue build @2000 / 75, all kinds` < 500 µs.
Shots: `326-stage-triage-pr`, `327-stage-approve-confirm`,
`328-stage-approve-refused`, `329-stage-triage-run`,
`340-stage-triage-config`, `341-stage-two-neil-items`,
`342-stage-run-locally-confirm`.

## Phase 15 — remaining lenses, cancel window, wide Triage

| # | Task | Files | Model |
|---|------|-------|-------|
| 15.1 | Workflows lens: workflows, schedules, runs, steps, output | new `views/workflows/`, `neil-workflow` read APIs | S |
| 15.2 | Artifacts and Notices lenses (by name); the Sessions lens layouts moved to 10b.7 | `stage/lens.rs`, `organize.rs` | S |
| 15.3 | Cancel window `ui.send_delay_s` (§11): one timer off the UI thread, static text, `Esc` cancel, `Enter` send now; cancel when the app loses the item | `stage/mod.rs`, `actions.rs`, `prefs.rs` | F |
| 15.4 | Wide Triage: up-next column and fleet table (§6.4) | `gui/stage_hosted.rs` | S |
| 15.5 | Setup and safe-mode screens hosted on the stage | `gui/setup.rs`, `gui/stage_clear.rs` | S |
| 15.6 | Settings: the notice "Draft kept. `Alt+,` goes back to it." and the discard key with its confirm (§9.5) | `gui/views/mod.rs`, `stage/lens.rs` | S |

Tests: with a delay, no answer command before the time and none after
`Esc`; I1–I5 green with the delay on.
Shots: `343-stage-lens-workflows`, `344-stage-cancel-window`,
`345-stage-triage-wide-1920`.

## Phase 16 — parity, sizes, light, accessibility, shots

| # | Task | Files | Model |
|---|------|-------|-------|
| 16.1 | Parity audit: each registry action exercised once in Stage by a reducer test; none "classic only" | new `tests/stage_parity.rs` | S |
| 16.2 | Compact, narrow and zoom 200 %: block priority (§4.4), chips dropped whole, Line drop order | `stage/fit.rs`, `neil.css` | S |
| 16.3 | Light theme pass; contrast tests for every pair of §15 | `neil.css`, `contrast.rs` | H |
| 16.4 | Roles and labels (§16); headless `blitz-dom` test of the accessibility tree | `gui/stage*.rs`, `gui/lens.rs`, gui test module | S |
| 16.5 | Edge states: one test per row of §17 | `stage/*`, `gui/widgets.rs` | S |
| 16.6 | First-run card (`ui.stage_intro`); `docs/UX.md` stage chapter; keymap table generated from the registry; `docs_ux` test | `gui/stage_clear.rs`, `docs/`, `tests/docs_ux.rs` | H |
| 16.7 | Scenario replay, complete: S1–S25 with the counts of §19.1 | `tests/stage_scenarios.rs` | S |
| 16.8 | Full `ONLY=stage` shot set: 1024, 760, 1600, 1920, 200 %, light, 2,000 fleet; before / after composites | `scripts/ui-shots.sh`, `scripts/before-after.sh` | H |
| 16.9 | OS notification as the announced channel for a new ask or stuck item (§16; `os-notify`); never question text (I10). Unify with S17's notify path: the first-ask toast still carries question text (tests pin it); the second-ask toast is title-only. Make both title-only and update those tests | `apps/neil-desktop` notify path, `stage/queue.rs` | S |
| 16.10 | The build checks of §18 as tests in the app: text under 11 px, a bar that overflows, a prose line over 110 characters, a key cap outside the allow-list, `all actions` without `(+n)`, a dim `Enter send`, `Shift+O` with no related object | new `tests/stage_checks.rs` | S |

Exit (the gate for phase 17): parity green; scenario replay green; no action "classic only"; the macOS and Windows rows of 3.2 are in `docs/UX.md` (3.2 needs people; a cloud session did only Linux); the numbers of 7.6, 10.5 and 13.6 are inside the budgets in `docs/BENCHMARKS.md`; the roles test of 16.4 is green.
Shots: `350-stage-*` to `379-stage-*` (sizes and light).

## Phase 17 — default flip, soak, removal

| # | Task | Model |
|---|------|-------|
| 17.1 | Default `global.layout = "stage"`; changelog; the first-run card is the notice | H |
| 17.2 | One release of soak with classic still selectable; feedback path `docs/FEEDBACK.md`. Watch: `Shift+Down` in a lens, the lock card, the focus hold. **Skipped by the owner's go-ahead (December 2026): no release of soak; the feedback path and the watch list are in `docs/FEEDBACK.md` ("The Stage layout").** | — |
| 17.3 | Remove the classic body, rail pane, inspector pane, footer, top-bar tabs; keep the models that lenses reuse; drop dead CSS; keep the key as a no-op with a notice. **Done:** the GUI panes and their CSS (190 rules) are gone; the classic reducer stays (overlays and hub views use it), so the parity gaps did not change; `stage_safety.rs` keeps its classic harness as a model of that reducer | S |
| 17.4 | Re-baseline shots and budgets. **Done:** desktop probe budgets x1.5 of new medians (`perf.yml`, docs/BENCHMARKS.md "Desktop probe"); the classic demo step is gone; bench budgets are design budgets (2 ms frame) and stay | H |
| 17.5 | Lower the `perf.yml` desktop binary size gate back to ≤ 93 × 512 KiB (it was raised while classic and Stage both ship); measure with CI's rustc first. **Done:** 48,968,072 B -> 47,922,568 B (rustc 1.100.1, local; CI about +74 KB); gate 48,758,784 B | H |

## Phase 18 — multi-window (optional, separate decision)

Spike first (F): can `dioxus-native` 0.8 open a second root window in
one process? If yes: per-window state for `RAIL_PX`, the perf atomics and
the window-root waiter; a window is a `Stage` on the shared queue. If no:
stop.

## Order

```
1 ─ 2 ─┬─ 4 ─┐
       3 ────┴─ 5 ─ 6 ─┬─ 7 ─ 8 ────┐
                       ├─ 9 ────────┼─ 11 ─┬─ 12 ─ 13 ─┐
                       └─ 10 ─ 10b ─┘      ├─ 14 ──────┼─ 16 ─ 17 ─ (18)
                                           └─ 15 ──────┘
```

Renderer measurements are in 7.6, 10.5 and 13.6: one per risky part,
not at the end. The key probe (3.2) and the scenario replay in the app
(11.4) are before daily use.

## Risks

| Risk | Likelihood | Effect | Answer |
|------|-----------|--------|--------|
| Release build merges identical components → stale pane | high if ignored | wrong content shown | rule 4; release-ui tests 7.5, 10.5, 11.3, 14.7 |
| Mixed line kinds drift in column flow | medium | lines cut at a column end | all lines are 24 px; property test 10.1 |
| Full repaint with more nodes (lens: at most 1,500 at two columns) | low | CPU while paging | rows change on input only; node budget and probe 10b.11 |
| Title rows hide the session a person looks for | medium | a missed session | the key is exact and predictable (§9.3); the filter looks inside rows and folds; Needs you is never grouped; `title_key` property test |
| Rows of two heights drift in the column flow | medium | a row cut at a column end | a row is never cut; property test 10b.0 |
| Two or three panes with terminals | medium | frame time | one live terminal; probe 13.6 |
| PTY resize breaks pending detection | medium | guard misfires | one grid per session; the strip and the short pane never change the grid; test counts resizes |
| `Alt` chords on macOS or under a window manager | medium | lenses need the menu | K1–K8; probe 3.2 before the registry is final; `keys.go_modifier` |
| The vendored shell patch drifts on a renderer upgrade | medium | debug keys return | `PATCH.md`; I23 test fails on the upgrade |
| Probe rows for macOS and Windows arrive late | medium | letters corrected after phase 3 | one chord table in the registry; golden test |
| Cloud data shown as fresher than it is | medium | wrong decision | source age per row (§7.1); age clock (I22); `stale: cloud` in the Line; I19 |
| A helper process per window focus | low | CPU, rate limits | one limiter, 30 s; off the UI thread (I20) |
| A person presses `Ctrl+Enter` in a terminal and expects `Enter` | low | nothing is sent | the strip says why; `Enter` submits as always |
| The focus hold annoys after Alt+Tab | medium | one lost key | it is 0.8 s and drawn by no text; measured in the soak (17.2) |
| Screen readers get no live announcement | certain today | arrivals are silent in the tree | OS notification; labels change with state; 16.4; revisit on a Blitz upgrade |
| Queue order surprises (weights) | medium | trust in the queue | golden fixture; weights in one place; "here because" on the item |
| Concurrent work on the PRs view | high now | merge conflicts in `views/prs` | phase 14 reads the PR models, does not edit them |
| Two layouts to maintain | certain until phase 17 | slower feature work | shared models; daily use after phase 11 |
| `app.rs` grows | high | hard reviews | stage code in `gui/stage*.rs`, `gui/lens.rs`, `gui/menu.rs`, `gui/strip.rs`; `app.rs` keeps one branch |
| CSS size / binary budget | low | CI fail | no dependency added; classic CSS removed in 17.3 |
