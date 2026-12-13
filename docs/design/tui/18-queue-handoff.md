# 18 · tui17-queue handoff

Branch `stage/tui17-queue`. Plan: `docs/research/round-3-plan.md` §2.5. Contract:
`docs/design/tui/18-contract-handoff.md`. Demo data only (`acme/widgets`, `#reviews`).

## What is built

- `crates/neil-tui/src/views/lens/review_queue.rs`: state, view, keys, `run` (the job body).
- `crates/neil-tui/tests/review_queue.rs` (12 tests) and `tests/snapshots/lens/review_queue_{80x24,120x40,200x60}.snap`.
- Registration in `views/lens/mod.rs`: `pub mod`, `Msg::ReviewQueue`, `Lenses::review_queue`, one `update` arm.

Sections: needs my review, returned to me, waiting on a bot / a person (`· stale` after `stale_hours`),
clean, done today. Loop rows: `[state]`, `round 2/3`, `looks 5/24`, `⚠` plus a detail line for H23
(Auto-fix on, or unknown). Keys (plain characters, no kitty): `b` brief, `c` re-request Copilot,
`p` post to Slack, `f` reply fixed, `l` look now, `d` done, `z` snooze (4 h), `j k` move.
Every write key opens a preview; `Enter` sends, `Esc` cancels. The brief preview is an editable field:
all characters type into it.

## Decisions

1. **Port surface.** `ThreadPort` and `SessionPort` do not cover Copilot re-request, done, snooze or storing
   the thread of a posted root. I added a small `LoopPort` trait (+ `MockLoop`) in the lens file. The loop lane
   should implement it, or tell me the real names and I rename. The view makes no `gh` call.
2. **Not a `LensId` yet.** A `LensId` touches `neil-ui` in ~10 places (keys, prefs, stage mod), outside this
   lane's files. The lens is a self-contained module with its own `State`, `Msg`, `view`, `mouse`, `ID`.
   Registration into `LensId` is a wiring task (eval lane).
3. **Writes are jobs.** `State::io` takes a `Job`; `run(&Ports, Job) -> Msg` is the blocking body for a
   `spawn_blocking`. The UI never blocks. One write per (PR, action) at a time (`busy`).
4. **Caps (H28).** `c` at `round >= max_rounds` and `l` at `looks >= max_looks` refuse with `capped:` and send no
   job. A `PortError::Capped` shows `capped: …`. The view never raises a cap.
5. **Brief safety.** The brief is built by Neil from findings (H27); finding text is stripped of control
   characters and cut (H26). The job sends only if `is_idle` is `Some(true)`; busy or unknown refuses.
6. **Slack texts** (`Review requested: …`, `Fixed: …`) are placeholders of mine; the thread lane owns the real
   templates. Replace `slack_root` / `slack_fixed`.
7. **`stale_hours`** is `State::stale_hours` (default 24); the plan names it but no config key exists yet.

## Unverified / follow-ups

- No `typing.rs` row: that table opens inputs on the real `App` by `LensId`. The same rule is checked in
  `brief_field_takes_every_printable_character` (all printable ASCII, äé€). Add the row when registered.
- No key golden (`tests/golden/keys.txt` lists the Stage keymap): the keys are local to the lens. Add to the golden
  when registered in the Stage keymap.
- Wiring needed: load `Vec<Item>` from `review_loop` / `pr` storage (off the UI thread), set `State::io`,
  `State::channel` (`[review_loop].channel`), and a real `Ports`. Snooze/done should write `row_overlay`
  (remind lane) through `LoopPort`.
- H24 (keyed compare-and-set) is the port implementor's duty; the lens only de-bounces in memory.
- Mouse: click selects a row (headers skip to the next row). No click on keys.
- 80x24 truncates long titles; the detail pane shows the full loop line.

## Checked

`cargo fmt`, `cargo clippy --workspace --all-targets -D warnings`, `UPDATE_SNAPSHOTS=1 cargo test -p neil-tui
--test review_queue` (12 pass). `cargo test --workspace --no-fail-fast`: 387 test binaries ok, 0 failed.

## Issue text (cannot file)

Title: Register the review queue lens as a `LensId`. Body: `views/lens/review_queue.rs` is a standalone module;
add `LensId::ReviewQueue` (neil-ui stage mod, keys, prefs), the hub wiring in `lens::{seed,view,mouse}`, a
`typing.rs` row and key golden, and the loader job.
