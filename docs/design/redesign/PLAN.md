# Stage layout — implementation plan

Spec: `round3.md`. Reasons: `round1.md`, `round2.md`. Mockups:
`mockups/round2/`.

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

## Phase 1 — switch and skeleton

Goal: `layout = "stage"` starts, shows the Line and the classic center pane
under it. Nothing else changes.

| # | Task | Files | Model |
|---|------|-------|-------|
| 1.1 | Config key `global.layout`, default, validation, schema, docs | `crates/neil-core/src/config/{schema.rs,defaults.toml,validate.rs}`, `docs/neil.schema.json`, `docs/CONFIG.md` | H |
| 1.2 | `LayoutKind` in `UiState`; `NEIL_LAYOUT` override; hot-reload | `neil-ui/src/model.rs`, `apps/neil-desktop` start path | S |
| 1.3 | Width classes for stage (`compact/narrow/mid/wide`, pane max, right column, list columns) next to `view::fit` | `neil-ui/src/view.rs`, new `neil-ui/src/stage/fit.rs` | S |
| 1.4 | `LineVm` (mode, counts, profiles, next, usage, chips, drop order) from existing `TopBar`, `needs`, `vitals` | new `neil-ui/src/stage/line.rs`; tests `tests/stage_line.rs` | F |
| 1.5 | GUI: branch at the body in `gui/app.rs` (≈ line 3101): stage shell = `Line` + existing center; CSS block `.stage-*`, new tokens | `neil-ui/src/gui/app.rs`, new `gui/stage.rs`, `assets/neil.css` | S |
| 1.6 | Contrast tests for new tokens, both themes | `neil-ui/src/contrast.rs` | H |

Tests: `LineVm` drop order per width; zero counts stay; no question text in
`next`; switch round-trips through config reload.
Bench: add `line view-model @2000` to `benches/budgets.rs` inside the 2 ms
frame case.
Shots: `300-stage-skeleton.png`.

## Phase 2 — queue and Triage for sessions

Goal: the stage shows the head of the queue; session questions can be answered
with the same guard as today.

| # | Task | Files | Model |
|---|------|-------|-------|
| 2.1 | `queue.rs`: `QueueItem { kind, key, wait, weight, profile }`, build from sessions only (asks, permissions, run-locally, stuck); order per `round3.md` §4.3; skip / handed-off / snooze sets | new `neil-ui/src/stage/queue.rs`, uses `needs.rs`, `inbox.rs`; tests `tests/stage_queue.rs` | F |
| 2.2 | `StageVm`, `Pane`, `ObjectRef`, `back` stack; reducer actions `StageNext`, `StagePrev`, `StageBack`, `StageOpen(ObjectRef)` | new `neil-ui/src/stage/mod.rs`, `actions.rs`, `keymap.rs`, `registry.rs` | F |
| 2.3 | Triage rules: never swap by itself; `sent ✓` hold; advance after delivery; resolved-elsewhere strip; auto-advance pref default on for stage | `actions.rs`, `stage/mod.rs`, `prefs.rs` | F |
| 2.4 | `Pane` component: head, body (existing terminal / brief / decision card), right column (existing inspector blocks via `paging.rs`), `ActionRow` (from `hints.rs` fit) | `gui/stage.rs`, `gui/inspector.rs` (export blocks), `gui/widgets.rs` | S |
| 2.5 | All-clear stage: digest from `updates.rs` + feed unread since last focus; moving-now rows; start chips | new `neil-ui/src/stage/clear.rs`, `gui/stage.rs` | S |
| 2.6 | Terminal grid rule: one grid per session; resize only on user acts, debounced 150 ms | `neil-ui/src/view.rs` (`term_grid`), `gui/terminal.rs` | F |
| 2.7 | Release-ui test: item A → item B of the same kind redraws the pane | `neil-ui/src/gui/` test module | S |

Tests (safety): answer only from a session item on stage; `Enter` first press
never sends; digit only selects; guard 0.8 s after any app-driven move; no
advance on "not sent"; queue order golden for a 60-item fixture; weighted wait
has no starvation (property test: every item reaches the head in bounded
time).
Bench: `queue build + order @2000 sessions / 60 items` < 500 µs; inside the
2 ms frame case.
Shots: `301-triage-ask`, `302-triage-permission`, `303-all-clear`,
`304-resolved-elsewhere`.

## Phase 3 — menu, command field, scopes

Goal: everything reachable in two keys; old chords still work.

| # | Task | Files | Model |
|---|------|-------|-------|
| 3.1 | Registry: menu group + menu key per action; `Scope` resolves from the focused object kind; new ids `queue`, `workflows`, `artifacts`, `notices`; `[[bind]] view=` unchanged | `registry.rs`, `keymap.rs`; `tests/registry_golden.rs` | F |
| 3.2 | `Mode::Menu`; `,` and `Ctrl+Shift+Space` (kept in terminal focus: `termkeys.rs`); unbound key falls into the command field | `model.rs`, `actions.rs`, `termkeys.rs`, `keymap.rs` | F |
| 3.3 | `Menu` component (four columns from the registry) | `gui/stage.rs`, `neil.css` | S |
| 3.4 | Command field in the Line: palette input and results re-parented; `/` binding in stage layout | `gui/app.rs`, `palette.rs` (no logic change) | S |
| 3.5 | Help first page = menu content; `.` all-actions list uses object scope | `help.rs` | S |
| 3.6 | Ledger period keys `[` `]` in stage layout | `views/ledger/mod.rs`, registry | H |

Tests: every registry action is reachable by menu, object key, or command
field (golden); no menu key collides inside a group; terminal focus passes all
keys but the reserved set; docs test `tests/docs_ux.rs` gets a stage section.
Shots: `305-menu`, `306-command-field`.

## Phase 4 — lenses

Goal: every classic view has a lens; marks, bulk, groups work.

| # | Task | Files | Model |
|---|------|-------|-------|
| 4.1 | Column flow: `fleet_window_cols(rows, height, top, cols)` greedy fill over mixed 24/40 rows, one offset | `view.rs`; tests `tests/stage_lens.rs` | F |
| 4.2 | `LensVm` trait over `rail.rs` rows and the `views/*` row models; lens head; filter chip | new `neil-ui/src/stage/lens.rs` | F |
| 4.3 | `LensList` + `Peek` components; Sessions lens (columns layout) | new `gui/lens.rs`, `gui/rail.rs` (row reuse) | S |
| 4.4 | Hub views as lenses: PRs, Feed (+ updates, routines), Ledger, Diary, Settings through the existing `ViewScreen` body inside a pane | `gui/views/mod.rs`, `views/mod.rs` | S |
| 4.5 | Queue lens (buckets, marks, bulk snooze/mute, peek) | `stage/queue.rs`, `gui/lens.rs` | S |
| 4.6 | Sessions lens by-state layout and table layout (`v`) | `stage/lens.rs`, `organize.rs` (group-by state exists) | S |
| 4.7 | Artifacts and Notices lenses from the drawer / overlay models | `stage/lens.rs` | S |
| 4.8 | Aliases: `Ctrl+1..6`, `Shift+U/I/W/N`, `Ctrl+Shift+A` open the lens | `registry.rs` | H |
| 4.9 | Release-ui test: lens A → lens B, lens → object → back all redraw | gui test module | S |

Tests: column fill is stable under paging (no row lost or doubled; property
test); marks and bulk actions equal to classic on the same fixture; settings
draft survives leaving the lens; `Enter`/`Esc` stack.
Bench: `lens window 3 columns @2000` inside the frame case; node count of a
full lens asserted ≤ 140 rows in a headless `blitz-dom` test.
Shots: `307-lens-sessions`, `308-lens-sessions-2000` (`NEIL_DEMO_FLEET`),
`309-lens-by-state`, `310-lens-queue`, `311-lens-prs`, `312-lens-feed`,
`313-lens-settings`.

## Phase 5 — Focus panes and terminals

Goal: up to three panes; terminal and shells in a pane; interruptions.

| # | Task | Files | Model |
|---|------|-------|-------|
| 5.1 | Reducer: split, close, only, focus by `Tab`/digit, pane max per width class, shrink rule, layout memory per class | `stage/mod.rs`, `actions.rs` | F |
| 5.2 | Stage with n panes; focus ring; pane head 28 px; facts column toggle | `gui/stage.rs`, `neil.css` | S |
| 5.3 | Live terminal only in the focused pane; other panes a tail snapshot at ≤ 1 Hz on generation change | `gui/terminal.rs`, `neil-vt` snapshot API if missing | F |
| 5.4 | Shell tab strip and history in a pane (existing logic) | `gui/terminal.rs`, `shells.rs` | S |
| 5.5 | Interrupt strip on the focused pane; `g` pulls into the focused pane | `stage/mod.rs`, `gui/stage.rs` | S |
| 5.6 | Wheel routing by pane; pointer focus | `gui/app.rs` (≈ line 2255) | S |

Tests: pane limits per width; one live terminal invariant; PTY resize count
on advance = 0; strip appears in terminal focus; release-ui test with two
panes of the same kind.
Bench: frame case with two panes. Manual probe: `perf.yml` desktop probe with
`NEIL_LAYOUT=stage` (idle CPU, RSS) — numbers recorded in `docs/BENCHMARKS.md`.
Shots: `314-focus-split`, `315-focus-interrupt`, `316-focus-three-1920`.

## Phase 6 — the other queue kinds and Workflows

Goal: the queue is complete; workflows have a home.

| # | Task | Files | Model |
|---|------|-------|-------|
| 6.1 | Queue kinds: PR approve / review / merge-mine from `pr_watch`; kind banner; double hold; answer keys inert | `stage/queue.rs`, `actions.rs`, `views/prs/mod.rs` (read only) | F |
| 6.2 | PR pane: description, files, commits, ready card, checks (existing detail model) | `gui/stage.rs`, `views/prs` detail export | S |
| 6.3 | Queue kinds: workflow run failed / wants review; config changed by Claude (existing bar → item); Neil itself (safe mode, restart, integration, limit, resumable) | `stage/queue.rs`, `configure.rs`, `integrations.rs`, `setup.rs` | F |
| 6.4 | Overlay store keyed by item (snooze/mute/pin for non-session items) | `neil-ui` overlay model, `neil-storage` if persisted | F |
| 6.5 | Workflows lens: workflows, schedules, runs, steps, run output | new `neil-ui/src/views/workflows/`, uses `neil-workflow` read APIs | S |
| 6.6 | Setup / safe-mode screens hosted on the stage | `gui/setup.rs`, `gui/stage.rs` | S |

Tests (safety): approve needs `Shift+A` + confirm, sha-pinned, refused for
own PR — from the stage and from the lens; no key that answers a session acts
on a PR item; nothing approves without a key press (fuzz the reducer with
random key streams across item-kind changes: zero approvals without
`Shift+A`,`y`); the Line never contains question or command text.
Shots: `317-triage-pr`, `318-triage-run-failed`, `319-triage-config`,
`320-lens-workflows`, `321-safe-mode`.

## Phase 7 — parity, narrow, light, a11y

| # | Task | Files | Model |
|---|------|-------|-------|
| 7.1 | Parity audit: walk the registry action table; each action exercised once in stage layout by a reducer test | `tests/stage_parity.rs` | S |
| 7.2 | Narrow and compact layouts; Line drop order under zoom 200 % | `stage/fit.rs`, `neil.css` | S |
| 7.3 | Light theme pass; contrast tests | `neil.css`, `contrast.rs` | H |
| 7.4 | Roles and labels (`round3.md` §8); headless DOM test | `gui/stage.rs`, `gui/lens.rs` | S |
| 7.5 | Empty and error states table (`round3.md` §9) — one test per row | `stage/*`, `gui/widgets.rs` | S |
| 7.6 | Docs: `docs/UX.md` stage chapter, keymap table generated from the registry; README shot | `docs/` | H |
| 7.7 | Full `ONLY=stage` shot set incl. 1024, 760, light, 2000 fleet; before/after composites | `scripts/ui-shots.sh`, `scripts/before-after.sh` | H |

Exit: parity test green; no action marked "classic only".

## Phase 8 — default flip, then removal

| # | Task | Model |
|---|------|-------|
| 8.1 | Default `global.layout = "stage"`; changelog; one-time toast "New layout — `,` is the menu; classic: settings › layout" | H |
| 8.2 | One release of soak with classic still selectable; collect feedback (`docs/FEEDBACK.md` path) | — |
| 8.3 | Remove classic body, rail pane, inspector pane, footer, top-bar tabs; keep models that lenses reuse; drop dead CSS (expect `neil.css` to shrink); remove the key or keep it as a no-op with a notice | S |
| 8.4 | Re-baseline shots and budgets | H |

## Phase 9 — multi-window (optional, separate decision)

Spike first (F): can `dioxus-native` 0.8 open a second root window in one
process? If yes: move `RAIL_PX`, the perf atomics and the window-root waiter
into per-window state; a window = a `Stage` on the shared queue; menu
`PANES › w` "move pane to a new window". If no: stop; revisit on the next
dioxus-native upgrade.

## Order and size

| Phase | Depends on | Rough size |
|-------|------------|-----------|
| 1 | — | small |
| 2 | 1 | large |
| 3 | 2 | medium |
| 4 | 3 | large |
| 5 | 2 (4 for lens-in-pane) | medium |
| 6 | 2, 4 | large |
| 7 | 1–6 | medium |
| 8 | 7 | small |
| 9 | 8 | unknown |

Phases 4 and 5 can run in parallel after 3. The stage layout is usable for
daily work after phase 4.

## Risks

| Risk | Likelihood | Effect | Answer |
|------|-----------|--------|--------|
| Release build merges identical components → stale pane | high if ignored | wrong content shown | rule 4; release-ui test extended in phases 2, 4, 5 |
| Mixed 24/40 rows drift in column flow | medium | rows cut at column end | property test; fallback all rows 24 px |
| Full repaint with more rows (lens ≈ 100) | medium | CPU while paging | rows only change on input; probe in phase 4; reduce to 2 columns at mid if needed |
| Two/three panes with terminals | medium | frame time | one live terminal; pane max by width |
| PTY resize breaks pending detection | medium | guard misfires | one grid per session; resize only on user acts; test counts resizes |
| Approve reachable by habit keys | low after §4.2 | unwanted approval | own key, banner, double hold, reducer fuzz test |
| Queue order surprises (weights) | medium | trust in the queue | golden fixtures; weights are constants in one place; Queue lens shows the order |
| Concurrent work on the PRs view | high now | merge conflicts in `views/prs` | phase 6 reads the PR models, does not edit them; rebase before 6.1 |
| Two layouts to maintain | certain until phase 8 | slower feature work | shared models; phases 1–7 kept short; flip as soon as parity is green |
| `app.rs` (3.5k lines) grows | high | hard reviews | stage code in `gui/stage.rs` and `gui/lens.rs`; `app.rs` gets one branch |
| Key habits (`Tab`, `Space` unchanged; `,` new) | medium | friction | aliases stay through phase 8; one-time toast; help first page |
| CSS size / binary budget | low | CI fail | no dependency added; classic CSS removed in 8.3 |
