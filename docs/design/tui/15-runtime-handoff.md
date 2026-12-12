# 15 · Adopt the cascivo-tui widgets and runtime (lane tui13-runtime)

Branch `stage/tui13-runtime`. Goal: move Neil's list, tree, text editor and event loop onto
cascivo-tui where that does not regress, and delete the Neil code it replaces.

## Done

- crates.io check (2026-12-12): the newest cascivo-tui is **0.3.0** (versions 0.1.0, 0.2.0,
  0.2.1, 0.3.0). No 0.3.x or 0.4 exists, so none of the gaps of
  [cascivo/cascivo#357](https://github.com/cascivo/cascivo/issues/357) is fixed. No upgrade.
- Each of the four steps was compared against the 0.3.0 source. Every step regresses, so
  Neil keeps its code for all four (lane rule). No Rust change, no snapshot change.

## Decisions

| Step | Neil code | Kit 0.3.0 | Regression if adopted | Result |
|---|---|---|---|---|
| 1 list | `ui/vlist.rs` (`VList`, `ListState`, `nav`) | `widgets::vlist` / `vtable`, `Scroll` | Rows are `Vec<Cell>` only: our row painters (glyph columns, mixed colours) cannot be expressed. Fixed `› ` marker shifts every row by 2 columns. Selection style differs (bold, reversed when focused). No mouse: our per-row hit targets (`hits::push(..).item(i)`) and `row_at` (popup anchors) are gone. `Scroll::follow` always pulls the window to the selection, so the wheel cannot scroll without moving the selection. No `arrows_only` (list under a text field). | keep |
| 2 tree | `ui/tree.rs` (`TreeData`, `Row`, `Act`) | `widgets::tree`, `TreeNode::flatten` | Takes an owned `Vec<TreeRow>` (Strings): flattening and cloning every row each frame breaks the O(viewport) cost (plan 1.3, 100k rows). Rows have no lead mark, flag, alert count, status cells, tally rule, count or label tone; no bold header. No mouse. Fold acts go out as two callbacks; our owner-decides `Act::Activate` on headers is lost. | keep |
| 3 text editor | `ui/textarea.rs` over `neil_ui::lineedit` | `widgets::textarea` | No undo/redo, no word moves, no `Ctrl+W`/`Ctrl+U`/`Ctrl+K`; edits by `char`, not grapheme; no soft wrap ("lines do not wrap"); `max_bytes` is raw bytes (our limit is chars / stored size). A thin wrapper could add undo and word keys through `TextCursor::set`, but not wrap or graphemes, so the note and reply fields would change behaviour. | keep |
| 4 loop | `rt/loop_.rs`, `rt/hits.rs`, `rt/cursor.rs`, `rt/suspend.rs`, `rt/wake.rs` | `Runtime`, `run_with`, `Waker` | Our list, tree and text field stay (steps 1-3) and route mouse through `rt::hits` per row; 31 files use `rt::hits` or `rt::cursor`. The kit's hit map is one `Hit` per node id, no per-row item. The kit runtime has no suspend/resume for a program that takes the terminal (`$EDITOR`, full-screen hand-over, `rt/suspend.rs`). Moving would rewrite every view's mouse path with no gain while steps 1-3 stay ours. | keep (not started) |

The probe budgets (`scripts/tui_probe.py`, 80x24 and 120x40, release build) were not run:
step 4 was not started, and no runtime code changed, so the numbers of handoff 14 stand.

Order for a later lane, once upstream closes the gaps below: list (E, I) → tree (J) →
text field (C, D, K) → loop (L, M).

## Not done + why

- No widget or loop adoption: every step regresses on 0.3.0 (table above).
- No canary tests on kit behaviour: they would only restate the table; re-check the table
  when a new cascivo-tui is on crates.io.

## Migrations

None. (Lane number reserved for runtime: 0036, unused.)

## Upstream issue: added to https://github.com/cascivo/cascivo/issues/357#issuecomment-7653072160

The lane session could not post it; the parent session added the text below to the running issue #357.

---

**Title:** cascivo-tui 0.3.0: what still blocks an app with its own list/tree/editor from
moving to the kit's widgets and `Runtime`

**Body:**

Follow-up to #357 (items A-H there are still open as of 0.3.0). These are the gaps that keep
an app on its own list, tree, text field and loop.

**E (from #357, restated). Row painter for `vlist` / `vtable` / `tree`.** Rows are
`Vec<Cell>`, one line, with a fixed `› ` marker and a fixed selection style. Ask: a row
painter `|i, area, buf, cx, selected|`, an optional marker (or none), and a selection class.

**I. Wheel scroll that keeps the selection.** `Scroll::follow` always clamps the window to
the selection, so a wheel step cannot scroll the view while the selection stays put. Ask:
`Scroll::scroll_by(d)` plus a "follow once" flag (follow only after a key moved the
selection), and `Scroll::row_at(i) -> Option<(x, y)>` so an app can anchor a popup at a row.
Also: `vlist` / `tree` have no `on_mouse` (click selects, wheel scrolls); please add it.

**J. A borrowed, windowed tree.** `tree` takes a `Vec<TreeRow>` of owned strings built by
`TreeNode::flatten` each frame, so cost grows with the whole tree, not the viewport. Ask: a
`TreeData` trait (`len()`, `row(i) -> TreeRowRef<'_>`) read only for visible rows, plus row
extras: a lead glyph with a role, a trailing flag, a right-aligned glyph column that gives
way to the label, a count, a bold header style, and one `on_act(Act)` callback (move, fold,
activate) so the owner decides what Enter on a header does.

**K. `textarea` wrap and graphemes.** Besides undo/redo and word moves (#357 C), the
textarea does not soft-wrap and edits by `char`, so combined emoji and accents split.
Ask: soft wrap at the width, and grapheme-cluster editing.

**L. Per-item hits.** `Hit` is one per node id. A windowed list needs a hit per visible row
(id + item index) so a click selects that row and a context menu opens for it. Ask: an
`item: Option<usize>` on `Hit` and in `Mouse`, set by `vlist`/`table`/`tree`.

**M. Suspend and resume in `Runtime`.** An app that runs `$EDITOR` or hands the whole
terminal to a child program must leave raw mode, the alternate screen, mouse, paste, focus
and keyboard-enhancement modes, wait, then restore them and redraw. Ask: a
`Cmd::Suspend(Box<dyn FnOnce() + Send>)` (or `Runtime::suspend(f)`) that does this around
`f`, and the same on panic.

---
