# 11 rows handoff (lane `stage/tui9-rows`, 2026-12-11)

Spec S2 of [`11-strategy-r2.md`](11-strategy-r2.md), tasks of
[`11-strategy-r3-plan.md`](11-strategy-r3-plan.md) §2.2.

## Shipped

| Task | What | Where |
|---|---|---|
| 1 | `title_group::group` / `group_classed`: 2+ shared leading words, 3+ siblings of one class, Unicode word split (alphanumeric runs, lowercased), stable FNV keys. Property test: every row in at most one group, same groups for reversed and rotated input. | `crates/neil-ui/src/title_group.rs` |
| 2 | `ARow::Title` / `ASel::Title(key)`: `≡ fix flaky test in … (12)` with a state tally (`✗1 ✓11`); members show their rest one level deeper; closed until opened; `l`/`h`/`Enter`/Space fold; closing moves a hidden selection to the group. Open groups kept per project by key in `ui-lanes.toml` (numbers only), read and written on a job. | `views/lanes/rows.rs`, `views/lanes/catchup.rs` |
| 3 | A member that needs you stays under a closed group; the group row starts with `!`. | `rows.rs` |
| 4 | Two columns: branch rows `name` + `↑2↓1`/`✓`/`○`/`⊘`; PR rows `#n title` + state glyph. `rows::columns` counts columns of a painted row; tests assert ≤ 2 for every Activities row at three sizes (`lanes_rows.rs`, `lanes_status.rs`). Details already had the words (sync, PR state); a title group's Details lists its members with their glyph. | `rows.rs`, `view.rs` |
| 5 | Catch-up `w`: card in Details, `✓ done · ✗ failed · ? waiting · ● merged`, one line per changed activity, `j`/`k`, `Enter` jumps, `Esc`/`w` close. Opens by itself once on focus regained after ≥ 600 s away, only when something changed; `ui.catch_up = false` switches that off. Compares in-memory state classes taken at focus loss (or at first load). | `catchup.rs`, `views/mod.rs` (focus hook) |
| — | Sessions lens helper `list::group_titles` (same grouping for `list::Row`s). | `crates/neil-ui/src/views/list.rs` |
| — | Bench `tui/title_group_5000` (budget 0.3 ms in `bench.yml`). | `benches/frame.rs` |

Find (`/`) and `g` open the group of the row they jump to (`find::jump` → `catchup::reveal`).

## Cut or deferred

- `last_focus_at` and the state snapshot live in memory only: catch-up does not span a restart (a persisted snapshot would need per-activity state in a file; left for later).
- `list::group_titles` is not wired into the Sessions rail (the rail has its own grouping; wiring it is outside this lane's files).
- `apps/neil-desktop/src/demo.rs`: the demo seeds no lane activities, so no similar-titles block was added; the tests carry the demo data.
- In narrow lanes the group label is cut (`fix flaky test in …`); the count stays in the tally and in Details.

## Shared touch points changed

- `views/lanes/mod.rs`: `pub mod catchup`; `State.open_titles`, `State.catchup` appended; `Msg::CatchUp` + its update arm; `key()` one call `catchup::key` after the find bar; `Fold` arm for `ASel::Title`; `activate` toggles a title group; `start` loads kept folds; `want_refs` takes the catch-up baseline; `act_rows` passes `open_titles`.
- `views/lanes/view.rs`: `rows::fill` after `grants::mark_rows`; catch-up card first in `details`; `ASel::Title` arm + `title_details`.
- `views/lanes/status.rs`: `ARow::Title` in the no-badge arm. `menu.rs`: `ASel::Title` arm. `find.rs`: one argument, one `reveal` call.
- `views/mod.rs`: focus events also go to `lanes::catchup::focus`.
- `neil-ui/src/stage/keys.rs`: `w catch-up` in `lanes::PROJECTS` and `lanes::ACTIVITIES`; `tests/golden/howto.txt`.
- Config: `ui.catch_up` (schema, docs, `docs/neil.schema.json`, `docs/CONFIG.md`).
- `rows::activities` takes one more argument (`open_titles`); `ARow::Act` has `skip`; branch/PR labels lost their status words (lanes using them regenerate `refs_*`, `lanes_find/rollup`).

## Gates

- `cargo fmt --all`, `cargo clippy --workspace --all-targets -D warnings`, `cargo test --workspace`: pass. Goldens: `howto.txt` (`w catch-up`). Schema blessed, `CONFIG.md` table updated.
- Snapshots regenerated and reviewed: new `lanes_rows/{group_*,open_120x40,details_120x40}`, `lanes_catchup/card_*`; changed `lanes/refs_*` and `lanes_find/rollup_120x40` (branch/PR status became glyphs), `layers/help_*` (the `w` row).
- Bench `tui/title_group_5000`: 172 µs median (budget 300 µs; first version 3.6 ms at `opt-level = "z"`, now an ASCII fast path and an identity hasher). `tui/find_scan_5000` 124 µs.
- `scripts/size-gate.sh target/release/neil 20971520` (release set of `perf.yml`):
  base `d1a7fab` 21,795,056 B, head 21,854,704 B: **+59,648 B**. Both over the 20 MiB gate, which
  `perf.yml` runs report-only (owner decision 2026-12-11); the gate was not raised.
- `scripts/tui-probe.sh target/release/neil demo --cols 200 --rows 60`, head (quiet machine): first frame 69.5 ms, key p99 1.03/1.06 ms, pass. Base on the same machine: key p99 1.42/1.30 ms. During a concurrent build the head measured 1.8–3.0 ms (noise). `--cols 80 --rows 24` fails on base and head alike: marker `Ctrl+Q quit` not seen (the 80-column footer is cut); not from this lane.

## Kit gaps (generic)

- A tree row's status column paints one glyph per cell from `&'static str`; counts (`✓11`) need a digit table. A string-valued status cell (or a width-aware cell) would avoid that.
- A tree row has no way to keep a suffix (a count) visible when its label is cut; a "label tail that never truncates" slot would help grouped rows.
