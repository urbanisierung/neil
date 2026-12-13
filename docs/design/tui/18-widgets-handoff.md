# 18 · cascivo-tui 0.5.0: list, tree and loop (lane tui16-widgets)

Follow-up to [17](17-widgets-handoff.md). cascivo-tui 0.5.0 (cascivo/cascivo#363) answers the 18
asks of #362. This lane pins `cascivo-tui = "=0.5.0"` (exact; the statusline, theme and text-field
lane bumps the same) and adopts what does not regress, in the order of 17: list → tree → loop.

## Done

| Step | Commit | Kit 0.5.0 now does | Neil keeps | Why |
|---|---|---|---|---|
| bump | `build(tui): pin cascivo-tui =0.5.0` | — | — | Builds unchanged. Two tripwires in `tests/kit_editor_parity.rs` fired (kit `textarea` has `Ctrl+U/K` and selection now); flipped to "in both". Migrating the field is the text-field lane's work. |
| 1 list | `refactor(tui): list on cascivo-tui 0.5.0 VList` | `ui/vlist.rs` is a thin wrapper over kit `VList`: window math (`Scroll`), selection style, `j`/`k`, `g`/`G`, Home/End, pages, arrows-only (`NavKeys`). Per-row hits come from `RenderCx::with_item_sink` and go into Neil's hit map. `ListState` wraps kit `Scroll`. | A follow flag and a pending wheel delta in `ListState`; free `nav()` (vtable, select, settings, extension list); `REVERSED` on the selected row at `ColorDepth::None`. | Upstream A, B, C below. |
| 2 tree | `refactor(tui): tree render on cascivo-tui 0.5.0 Tree (keys stay)` | `ui/tree.rs` renders through kit `tree_data` / `Tree` (window, selection, per-row hits via the sink). | Row painter, `key_act` (the one key path, also called by the lanes view), `Fold`/`Row`/`Act`/`TreeData` types. | Upstream D, E, F. |
| 3 loop | `refactor(tui): loop pieces on cascivo-tui 0.5.0` | `rt/suspend.rs` hands the terminal over with kit `suspend_terminal` (terminal now restored if the closure panics); `rt/input.rs` asks kit `kitty_keyboard_supported()`. | `rt/loop_.rs`, `hits.rs`, `cursor.rs`, `wake.rs`, `test.rs`, terminal enter/leave for start, exit and panic. | Upstream G–K. |

Behaviour changes: `j` on an empty list emits no select any more; the kitty support query is not
repeated after an `$EDITOR` hand-over (the first answer is kept). Nothing visible: all 402
snapshots (own format) are byte-equal; no snapshot was updated.

## Checks

- Plan 1.3 tree bench (release, criterion, 200x60), before → after: `key_to_buffer_10k` 160.6 →
  168.9 µs, `key_to_buffer_100k` 166.1 → 174.4 µs, `key_to_bytes_10k` 260 → 264 µs. 10k and 100k
  stay equal: O(viewport) holds; ~5 % cost from the adapter.
- `scripts/tui_probe.py`, release, 3 runs per size (budgets: first frame 150 ms, key p99 1.5 ms,
  14 switches/s, 0.75 % CPU, 120 MB):
  - 80x24: first frame 50–52 ms, key p99 0.64–0.98 ms, CPU ≤ 0.33 %, 13.3–14.0 switches/s, RSS 32–35 MB.
  - 120x40: first frame 50–52 ms, key p99 0.69–1.05 ms, CPU ≤ 0.66 %, RSS 32 MB; switches 13.3/s in
    two runs, 15.3/s in one (idle sample; nothing on the idle path changed).
  - 200x60: first frame 48–55 ms, key p99 0.87–1.15 ms, CPU ≤ 0.33 %, 13.3 switches/s, RSS 33 MB.
  - perf.yml self-test (5 ms sleep in every view build) still fails as it must (key p99 7.16 ms).
- `$EDITOR` hand-over in a PTY with a fake editor, legacy and kitty keyboard: alternate screen left
  and re-entered, mouse/paste/focus modes and kitty flags back, cursor hidden, full repaint, the
  edit lands, clean exit.

## Not done + why

- Full loop move: kit `Runtime` only runs a kit `App` whose `view` returns a kit `Node`; Neil's views
  build Neil's own node tree, hit map, focus ring and snapshots (about 45 production and 70 test
  files). Moving would rewrite every view and the 402 snapshots, so gates "all mouse paths" and
  "snapshots equal" cannot hold in one lane. Click counting and cursor shape are reachable only
  inside `Runtime`.
- Tree rows and keys: see D–F.
- Text field: the parallel lane's scope.

## Migrations

None.

## Upstream issue text (not filed: this lane cannot file issues)

**Title:** cascivo-tui 0.5.0: remaining gaps for apps that embed the list/tree widgets in their own loop

**Body:**

Thanks for 0.5.0: public `VList`/`Tree`, `Scroll::window`, `with_item_sink`, `NavKeys` and
`suspend_terminal` let an app with its own loop render the kit list and tree and keep per-row mouse.
What still keeps such an app on its own code:

A. **Deferred scroll and detach.** `Scroll` follows the selection on every render unless detached,
   and there is no public detach; `scroll_by` clamps against the previous frame's length. An app that
   scrolls by wheel and reads the offset before the next render cannot use it alone. Ask: a public
   `detach()` and a scroll delta that is clamped at the next render.
B. **Key-to-index function.** `NavKeys` is flags only. Ask: a public
   `NavKeys::apply(key, selected, len, page) -> Option<usize>` for apps that navigate their own
   tables, selects and settings lists with the same keys.
C. **Monochrome selection.** The selection class cannot say "reverse only when there is no colour"
   (default reverses whenever focused). Ask: a `ColorDepth::None` variant of `selection_classes`,
   or a `mono:` class variant.
D. **Own the whole tree row.** The row painter runs after a fixed head (two cells per level plus a
   fold glyph on every row). Ask: an option for indent width, a fold column only when some row can
   fold, or a painter that owns the whole line.
E. **Tree row columns.** With `TreeRowRef` an app cannot get: a marker before the alert count, count
   and alert placed after the glyph column, short tallies (≤ 6 cells) that never drop, and a
   configurable drop order with `min_label`. Ask: an ordered column list with per-column drop
   priority and a "never drop" flag.
F. **Stateless tree keys.** Keys work only through `Widget::on_key` on an owned `'static` tree, with
   the page from the last render. Ask: `tree_key(key, &impl TreeData, selected, page) -> Option<Act>`
   and a page-size setter.
G. **Runtime over an app's own tree.** `Runtime` only drives a kit `App`/`Node`. Ask: a lower-level
   driver that takes a render callback plus the app's hit map and focus ring (or a trait for them),
   so an app with its own widget tree gets pacing, `Emit`, hover control, stats and the hooks.
H. **Click counting outside `Runtime`.** Ask: a public `ClickCounter` (target, time, count).
I. **Cursor shape outside `RenderCx`.** Ask: a public `set_cursor_shape(writer, shape, blink)` and
   a reset helper.
J. **`suspend_terminal` guards.** It does not pause an app's own input reader thread and re-enter
   does not hide the cursor. Ask: before/after callbacks, or a `hide_cursor` option.
K. **Snapshots for non-kit trees.** `TestApp` formats are pluggable but only over kit nodes. Ask: the
   snapshot formats (`RoleLayers` …) as a function over a `Buffer`, so apps can reuse them.

Filed as https://github.com/cascivo/cascivo/issues/366 (items A–K widgets, L–P fields).
