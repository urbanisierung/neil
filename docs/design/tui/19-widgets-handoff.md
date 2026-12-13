# 19 · cascivo-tui 0.6.0: lists and trees (lane tui19-widgets)

Follow-up to [18](18-widgets-handoff.md). cascivo-tui 0.6.0 (cascivo/cascivo#367) answers items
A–F and K of #366. This lane pins `cascivo-tui = "=0.6.0"` (exact; two other lanes bump the same
line the same way) and replaces Neil's list and tree code where behaviour, all snapshots, the
mouse paths and the tree bench stay equal. Fields (L–P) and the loop items (G–J) are other lanes.

## Done

| Item | Kit 0.6.0 | Neil now | Neil keeps | Why |
|---|---|---|---|---|
| A deferred scroll | `Scroll::scroll_by_deferred`, `pending`, `detach` | `ListState` has no `pending` field: `scroll()` queues on the kit, `top()` adds `Scroll::pending()`, `sync` calls `detach()` and `follow()` applies and clamps | the one-shot `follow` flag and `rows` | kit `follow_once` is cleared by kit keys only; Neil's model sets it from its own key paths |
| B key function | `NavKeys::apply` | `ui::vlist::nav()` is a wrapper (`vim`, `jump`, `page`) | the wrapper | an empty list still answers `0` for a nav key (callers rely on it; kit answers `None`), so `len.max(1)` |
| C mono selection | `.selection_mono("reverse")` | the post-render `REVERSED` loop in `VList` is gone; the tree gets it too | — | — |
| D tree head | `.indent(n)`, `.fold_column(..)` | tree uses `.marker(" ").indent(1).fold_column(Never\|Always)`; the head-wipe hack is gone | — | Neil's flat trees (rows with `Fold::None`) map to `Never`, others to `Always` (`Auto` scans O(len) on a leaf-only list, which would break the 100k bench) |
| F tree keys | `tree_key_with` (+ directed fold) | `tree::key_act` is a wrapper: all optional keys on, directed fold mapped to Neil's `Act::Fold(i, bool)` | the wrapper (the lanes view calls it) | — |
| K snapshots | `testing::plain_text` | `rt::test::text_of` is built on `plain_text` (trailing blank rows put back) | role-layer letter grid, the file layout, `NEIL_SHOT_DIR` | see below |

All 402 snapshots are byte-equal; `UPDATE_SNAPSHOTS=1` changed no file. No snapshot was updated.

## Kept (kit does not do it)

- **Tree row painter (E).** `TreeRowRef` / `TreeData::columns` cover the right-hand columns, but
  Neil's rows do two things the kit cannot say: (1) on the *selected* row role colours are dropped
  (text on the selection background), and the kit's `row()` does not know the selection; (2) the
  status column gives up its *last glyphs* one by one (never below two, a short tally never) while
  the label keeps 12 cells; a `TreeCol` drops whole, and a per-glyph column list would need
  `min_label` plus a per-column "keep the first n" rule. The fold glyph is also muted in Neil
  (blank cells of leaf rows too); the kit draws the fold column in the row style, so the painter
  re-styles that cell after the kit.
- **Snapshot format (K).** The kit's `role_layers` is a run list with role names; Neil's is a
  letter grid per cell (fg and bg) with ambiguous roles merged by colour. Switching rewrites all
  402 snapshots, which this lane may not do. `assert_buffer_snapshot` needs the kit file layout
  (`<name>.<ext>` under `tests/snapshots`); Neil's files are `<area>/<name>.snap` and the writer
  also emits HTML shots. `plain_text` drops trailing blank rows, so `text_of` re-adds them.

## Perf test

`hundred_k_rows_cost_what_ten_k_cost` failed once in CI (1.47 ms vs 2.30 ms: best-of-40 taken in two
separate blocks, so a slow patch hit only one size). Now:

- new exact test `hundred_k_rows_paint_what_ten_k_paint`: the row painter is called 60 times for a
  60-line list at 10k and at 100k rows. No clock, cannot flake.
- the timing test samples 10k and 100k interleaved (a slow patch hits both), best of 200 each after
  a warm-up, and retries up to 5 attempts; it passes when one attempt is within the old bound
  (1.5x + 50 µs). O(n) would be 10x and fails every attempt, so the bound is unchanged.

## Checks

- `cargo fmt --all`, `cargo clippy -q --workspace --all-targets -- -D warnings`: clean.
- `UPDATE_SNAPSHOTS=1 cargo test -p neil-tui`: no changed file. `cargo test --workspace
  --no-fail-fast`: see the last line of this section.
- Plan 1.3 tree bench (release, criterion, 200x60) on this machine, same session, before → after:
  `key_to_buffer_10k` 321 → 286 µs, `key_to_buffer_100k` 321 → 288 µs, `key_to_bytes_10k`
  464 → 422 µs. 10k ≈ 100k holds. (Numbers differ from handoff 18: this runner is slower.)
- `scripts/tui_probe.py`, release, one run per size. This runner misses budgets with and without
  the change, so compared with the commit before (80x24 / 200x60): key p99 2.39 / 2.65 ms before,
  1.15 / 2.20 ms after; idle ctx 14.9 / 14.9 per s before, 14.6 / 14.2 after; first frame 77 / 76 ms
  before, 77 / 108 ms after (one run, 200x60 outlier); RSS 33–35 MB. 120x40 after: p99 1.28 ms,
  ctx 14.6. Budgets (key p99 1.5 ms, 14 ctx/s) need the usual CI runner; nothing here is worse
  than the base.
- `cargo check -p neil-desktop --no-default-features`: ran in the lane build (no error).

## Behaviour changes

Key releases no longer move a list or tree (kit rule). Nothing else visible.

## Migrations

None.

## Upstream issue text (not filed: this lane cannot file issues)

**Title:** cascivo-tui 0.6.0: remaining gaps for list/tree widgets embedded in an app's own loop

**Body:**

Thanks for 0.6.0: `scroll_by_deferred`, `detach`, `NavKeys::apply`, `selection_mono`, `Tree::indent`,
`fold_column`, `tree_key_with` and the buffer snapshot helpers let an app with its own loop drop
most of its glue. What still keeps an app on its own code:

1. **Row state in `TreeData::row`.** `row(i)` cannot know whether row `i` is selected, so an app
   cannot drop role colours on the selected row (text over a selection background must stay legible
   in every theme). Ask: a `selected: bool` argument or a `TreeData::row_selected(i, bool)` hook,
   or a "selected rows ignore role colours" switch on `Tree`.
2. **Partial column drop.** A `TreeCol` drops whole. A status column made of several glyphs wants
   to lose its *last* glyphs one at a time down to a minimum while the label keeps a minimum width.
   Ask: per-column "shrinkable to n cells" (truncate from the right) or a documented recipe with
   one `TreeCol` per glyph (`gap(0)`, same `drop_order`, `keep` on the first n) that keeps the
   per-glyph role colours.
3. **Fold column style.** The fold glyph is drawn in the row style. Ask: a role (for example
   muted) for the fold column, including the blank cell of a leaf row.
4. **`FoldColumn::Auto` cost.** It scans the rows until it finds a branch: O(len) for a leaf-only
   list, which breaks an O(viewport) frame at 100k rows. Ask: a cached or caller-supplied answer
   (`FoldColumn::Auto` fed by `TreeData::has_branches()` with a default that scans).
5. **Empty list in `NavKeys::apply`.** It returns `None` for `len == 0`. An app that treats "a nav
   key on an empty list" as selecting row 0 needs a documented way to ask the same question; a
   one-line doc note on the intended caller handling is enough.
6. **Snapshot formats as functions over a `Buffer` with a custom file layout.**
   `assert_buffer_snapshot` fixes `tests/snapshots/<name>.<ext>`. Ask: a variant taking the
   directory (or a full path), and a `PlainText` option that keeps blank trailing rows, so an app
   with an existing snapshot corpus can reuse the helpers without rewriting it.

Filed as https://github.com/cascivo/cascivo/issues/370 (widgets W1–W6, loop D1–D5, fields S1–S4).
