# 12 Run lane handoff (`tui10-run`, 2026-12-12)

Plan: [`12-activities-r3-plan.md`](12-activities-r3-plan.md) §2.3. Spec: [`12-activities-r2.md`](12-activities-r2.md) S2.
User doc: `docs/RUNS.md`.

## What exists

| Piece | Where |
|---|---|
| Shapes `GhWorkflowList`, `GhRunList`, newtype `WorkflowRef` (read list, `--flag=value` arguments) | `crates/neil-runner/src/shape.rs` |
| Pure parsing, states, `RunSpec`, `parse_add`, failed step, log cleaning | `crates/neil-core/src/run.rs` |
| Runner reads (`read`, `failed_log`, `failed_step`, `workflows`) | `crates/neil-github/src/run.rs` |
| Kind row `Run` (`r`, `≫`, polled, can need, item) | `crates/neil-core/src/kind.rs` |
| The view: add field, poll read, Details, failed log, brief, notify | `crates/neil-tui/src/views/lanes/kinds/run.rs` |
| `BrowserLink::Run(RunLink)` (run page, checked URL) | `crates/neil-ui/src/model.rs` |
| Demo rows `CI · main` ✓, `deploy · main` ◔, `nightly · main` ✗ | `apps/neil-desktop/src/demo.rs` `seed_run_rows` |
| Tests | `neil-runner/tests/readonly_run.rs`, `neil-github/tests/run.rs`, `neil-core` unit tests in `run.rs`, `neil-tui/tests/lanes_run.rs` (+ snapshots `lanes_run/`) |

## Shared touch points changed

- `kind.rs`: `ActivityKind::Run` and its `KINDS` row (appended). `parent_of_sessions` is `false`.
- `kinds/mod.rs`: `pub mod run;`, one `view_of` arm, `seen()` and one condition in `item_badge`
  (a `rev` fact: a state is seen once the row was selected while it showed that `rev`).
- `lanes/status.rs` `mark_seen`: sets the seen `rev` of a polled row that can need you
  (generic; any item kind may use a `rev` fact).
- `lanes/mod.rs`: `Msg::RunKind(kinds::run::Msg)`, field `Lanes::run: kinds::run::Logs`, one arm.
- `home/store.rs` `Store`: `runs`, `run_log`, `run_failed_step`, `activity_state_get`,
  `notify_failure` (defaults), `activity_state_get` on `Db`.
- `home_store.rs` (desktop): the five above, and `activity_state_put` and `nest`, which the
  desktop store did not forward to the database before (item states never reached
  `activity_state` in the real app).
- `neil-ui` `BrowserLink::Run`, `RunLink`; `keys::lanes::PICK_TOP` spells `r`.
- `neil-runner/src/lib.rs` exports `WorkflowRef`; `tests/shape.rs`: two shapes in `all()`, the
  exhaustive match, count 30; the git golden picks its shapes by name (it took the last three).
- `picker.rs` test and `home_projects.rs` test (`all_seven_kinds…` skips item kinds).
- `capabilities.rs` `lanes.runs` + `docs/CAPABILITIES.md` table; `docs/LANES.md` two rows;
  `docs/PROJECTS.md`; `docs/SECURITY.md` one row; `site/nav.json` `runs`; `CHANGELOG.md`.

## Decisions

- One add field, not a three-step flow: `owner/name workflow@branch` (the repository may be
  left out with one repository in the project; the branch defaults to `main`). The workflow
  list shape explains an empty read (`no workflow named x; known: …`) instead of feeding a
  picker. A real picker needs a job-fed list in the picker; later.
- A workflow or branch goes as `--workflow=NAME` / `--branch=NAME`: the deny scan refuses the
  bare words `release`, `tag` and `push`, which are common workflow names.
- Item states cannot hold control characters (`ItemState::clean`), so the run facts use `|`.
- "Seen" is the `rev` fact (run id) compared with what the row showed when selected; in
  memory only, like the PR "unread".
- The failed `job · step` is read once per failed run (second `gh` call) and reused from the
  stored state; the notification fires when the latest failed run differs from the stored
  one, never on the first read of a row (baseline).
- `Enter` in Details loads the log (Enter in Activities opens the run page like other link
  kinds). `b` closes the log. The log is not stored.

## Cut or deferred

- Branch default from the repository (`main` is assumed), workflow picker, a three-step form.
- Nesting sessions under a run row (`parent_of_sessions` false): `s` opens the picker's
  cloud prompt with the brief (single line) as a stub for the issue lane's `kinds/brief.rs`
  (local or cloud choice, multi-line brief). Swap `kinds::run::brief` for that call.
- No `NO_COLOR` env variant of the snapshots (the glyphs and `!` carry the meaning; the
  snapshots hold the colours); the two-column rule is asserted at all three sizes.
- Footer hints in Details still read "Enter/i type" for a run row (generic footer).
- Plan names the shape tests `readonly_gh.rs`; the issue lane owns that file, so these are in
  `readonly_run.rs` (merge them if you like).

## Kit gaps (generic)

- A text field that takes more than one line, so a brief or a note can be edited whole.
- A footer that takes its key hints from the selected row's kind instead of one list per lane.
