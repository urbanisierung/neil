# 12 Kind lane handoff (`tui10-kind`, 2026-12-11)

Plan: [`12-activities-r3-plan.md`](12-activities-r3-plan.md) §2.1. Design:
[`12-activities-r2.md`](12-activities-r2.md) §3. The five kind lanes start from here.

## What exists

| Piece | Where |
|---|---|
| `ActivityKind`, `KindSpec`, `KINDS`, `Origin`, `State`, `ItemState`, `add_item_allowed` | `crates/neil-core/src/kind.rs` (`project::ActivityKind` re-exports it) |
| `Step::AddItem { item, key, title, repo, spec }` + `validate`, `describe`, prompt line | `crates/neil-core/src/plan.rs` |
| Executor arm, TUI allow-list | `apps/neil-desktop/src/projects_cmd.rs`, `home_store.rs` `add_activity` |
| `activity_state`, `activity_spec` (migration 0032 + down), `activity_nest`, `session_tokens` | `crates/neil-storage/src/activity_state.rs`, `usage.rs` |
| `KindView`, `view_of`, `AddRow`/`Flow`, `item_badge`, `state`, `can_nest`, `tokens_line` | `crates/neil-tui/src/views/lanes/kinds/mod.rs` |
| Generic poll (`PollReq`, `Polled`, `due`, `refresh`, `run_batch`, `got`, `leader`) | `kinds/poll.rs` |
| The seven kinds | `kinds/{session,terminal,pr,watch_pr,watch_cmd}.rs`; `slack` is `Plain` in `mod.rs` |
| Item badge (two cells: `!` and the state glyph) | `views/status.rs` `item` |
| Snapshot fields `states`, `tokens` | `views/home/store.rs` `Snapshot` (filled by the `Db` store) |
| Store hooks `activity_state_put`, `nest` | `views/home/store.rs` `Store` (defaults: no-op / refused) |
| Tests | `neil-core/tests/kinds.rs`, `neil-storage/tests/activity_state.rs`, `neil-tui/tests/lanes_kinds.rs` (H18 grep, poll), `kinds/stub.rs` (a test-only kind) |

## Adding a kind (the five lanes)

1. `kind.rs`: append one variant to `ActivityKind` (at the end) and one row to `KINDS` (at
   the end, same order). Set `add` to your letter, `origin: Direct`, `polled`, `can_need`,
   `parent_of_sessions`, and `item: true` if rows come from `add_item`. Tests check unique
   marks and letters and that the row index is the discriminant.
2. `views/lanes/kinds/<kind>.rs`: a unit struct, `pub static VIEW`, `impl KindView`. Override
   only what differs from the defaults: `role`, `badge` (default: the stored or polled
   `ItemState`), `details`, `target`, `keys`/`key` (lower-case, Activities lane, only for
   this kind), `adds` (first row's letter = `KindSpec::add`; `Flow::Field`, `Now` or `Open`),
   `add_op` (usually `Op::Add(project, Step::AddItem { .. })`), `poll`.
3. `kinds/mod.rs`: one `pub mod <kind>;` and one arm in `view_of`. Nothing else matches on the
   kind; `lanes_kinds.rs` fails on a `match`, `matches!` or or-pattern elsewhere.
4. Polled: return `PollReq::new(read)` from `poll`, with `fast: poll::running(app, x)`. `read`
   is `fn(&dyn Store, &ActivityRow) -> Polled::Item(Option<ItemState>)`, runs on a job, may
   call a new read-only `Store` method (add it with a default). `None` keeps the last value.
   The batch stores the state (`activity_state`) for other instances and restarts. No timer,
   no thread, no `gh` call of your own (H19).
5. Spec: `add_op` puts the work spec in `Step::AddItem.spec` (JSON object, ≤ 4 KiB, keys like
   `env`, `token`, `password` are refused); read it back with `Db::activity_spec` on a job.
6. Sessions from a row (`s`): after the session's row exists, check `kinds::can_nest(parent,
   child)` and call `Store::nest(child, parent)` on a job. Details then show
   `Tokens 48.1k (2 sessions)` (`tokens_line`, from the snapshot's `tokens`).
7. Hints: the picker's top hint `PICK_TOP` in `neil-ui` `keys::lanes` spells the letters
   (`l o c t p w s k q`): add yours there and regenerate the goldens. Per-kind keys go in the
   kind's `keys()` and in `keys::lanes`.
8. Demo rows (`apps/neil-desktop/src/demo.rs`, `acme/widgets` only) and snapshots at 80x24,
   120x40, 200x60 with `NO_COLOR` (H22). Docs row in `docs/LANES.md` and `docs/PROJECTS.md`.

## Decisions

- `ActivityKind::ALL` is computed from `KINDS` at compile time; `spec()` indexes `KINDS` by
  discriminant. Stored strings did not change; unknown stored kinds are still filtered on
  load (`known_kinds_sql`).
- `Origin` keeps three values; `item` (a fourth flag) says which kinds `add_item` may add.
  Today none: watched PRs and command watches keep their own steps. `add_item` shows in the
  planner prompt only once an item kind exists.
- A PR read stores its full status as one fact (`watch_pr::encode`); a non-leader fills the
  shared PR cache from it (`watch_pr::adopt`), so the PRs lens and badges match the leader.
- Specs and item URLs: `neil_core::plan::check_item_spec` (keys naming a secret or the
  environment, values that look like a token or carry `user:pass@`) runs in `validate`, in
  the executor before the row exists, and in `Db::activity_spec_put`; `ItemState::clean`
  drops such URLs.
- The poll reads one row per source (a PR watched twice is one read) and catches a panicking
  reader, so `PollDone` always clears `busy`.
- Picker rows come from the kinds' `adds()` in table order; `Start` is `Kind(kind, letter)`
  plus the picker's own `s k q`. Opencode `o` is the local session kind's second row.
- The PR status read is the poll's first user. Its PR cache (`status::Cache`) stays, as the
  PRs lens shares it; the poll keeps per-row read times and item states (`poll::Cache`). A
  PR read also stores an `ItemState` summary, so a non-leader shows state and "needs you".
- Leader: `poll::leader` asks the instance registry snapshot; no registry means alone.
- Archive: what an archived row stops is still decided in `home/store.rs` `archive_rows` by
  kind equality (`is_session`, `WatchPr`); a kind that needs clean-up on archive adds one
  `if` there (not a `match`).
- `tokens` sums `usage_day` input and output of `owner_kind = 'session'` rows by Neil session
  id.

## Second review

An independent review read the migration, the poll and the allow-list. Fixed: PR lens on a
non-leader, weak secret filter, spec check only in `validate`, a stuck `busy` on a reader
panic, a duplicate read per source, the error text of a multi-line key, and the H18 grep
(any alias, glob imports). Left as is: equality chains on the kind (`==`) for session-only
logic in `grants.rs`, `review.rs`, `mod.rs`, `find.rs` (not per-kind behaviour); the stored
state shows on the leader until its first read after a restart; an unknown stored kind
still reads as `local` in `projects.rs` (filtered from lists by `known_kinds_sql`, but a lane
that adds a kind should keep its rows out of a build that does not know it).

## Cut or deferred

- No capability entry: the lane adds no user-facing feature.
- `KindView::add` from the round 2 sketch became `adds()` + `add_op()` + `Flow`: the existing
  flows (local session, PR watch) are modals of their own.
- The 2 s reader probe runs in a debug test with a 250 ms reader and a sanity bound (100 ms
  p99 of key plus frame while a batch reads on another thread); the release probe stays G1's.
