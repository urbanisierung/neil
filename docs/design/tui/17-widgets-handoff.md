# 17 · cascivo-tui 0.4.0: list, tree and loop re-check (lane tui15-widgets)

Follow-up to [15](15-runtime-handoff.md). cascivo-tui 0.4.0 closes the gaps that 15 asked for
(E, I, J, L, M). This lane pins `cascivo-tui = "=0.4.0"` (exact; the theme, statusline and
textarea lane bumps the same) and re-checks steps 1, 2 and 4 of the table in 15.

## Done

- `cascivo-tui = "=0.4.0"`. The only code change is a `_` arm for the now `#[non_exhaustive]`
  `Dispatch` in `rt/loop_.rs` (Neil binds no key sequences). All neil-tui tests and snapshots
  pass unchanged.

## Decisions

| Step | Neil code | Kit 0.4.0 | Regression if adopted | Result |
|---|---|---|---|---|
| 1 list | `ui/vlist.rs` | `vlist` + `.paint`/`.marker`/`.selection_class`, `Scroll::scroll_by`/`follow_once`/`row_at`, `on_mouse`, `Hit::item` | The widget type is private (`VListW`), so it is only a `Node`: our wrappers (lens lists, host list, key-offering list, select popup painter) call `render`/`on_key` on the inner list. `Scroll::set_view` and `follow` are `pub(super)`: our shared `ListState` (also used by vtable, tree, scroll, form, select) cannot use the kit's window math. `RenderCx::hit_item` feeds only the kit `Runtime`'s hit map, not ours, so per-row click and context menu break under our loop. Kit nav hardwires `j`/`k` (no `arrows_only` for a list under a text field) and has no `g`/`G`. Selection style is not pixel-identical. | keep |
| 2 tree | `ui/tree.rs` | `tree_data`, `TreeData`, `TreeRowRef`, `Act` | `TreeW` is private (same embedding and hit-map problem as step 1). `TreeRowRef` (`#[non_exhaustive]`) has no label tone, no alert count, one glyph cell with one role (we colour each status cell), and drops columns before truncating the label (we keep a 12-cell label minimum and never cut `a/b` tallies). Kit `Act::Fold(i)` toggles; ours says open or close. Our `key_act` also binds `g`/`G`, PageUp/PageDown, Space-to-fold and is called by the lanes view directly. A trait-only adoption would have no consumer. O(viewport) is not affected (nothing changed; bench of plan 1.3 not re-run). | keep |
| 4 loop | `rt/loop_.rs`, `rt/hits.rs`, `rt/cursor.rs`, `rt/suspend.rs`, `rt/wake.rs` | `Runtime`, `Cmd::Suspend`, `Hit::item`, `Waker` | Steps 1-2 stay ours and need our hit map. Beyond that the kit `Runtime` lacks: click count (double click), a key hook before widgets (`intercept`) and a raw-mouse hook (terminal pane), kitty support query (we decode legacy vs kitty by it), cursor shape, DEC 2026 synchronized output and a frame floor, a "write host bytes" command (OSC 52 before the next frame), hover on/off, panic-text redaction, loop stats (the PTY probe and the "no storage on the loop thread" check). `Cmd::Suspend` does what `rt/suspend.rs` does, but only as a `Cmd` from `update`; the terminal leave/enter functions are private, and our views call `external(f)` synchronously. About 45 production files and 70 test files (402 snapshots, own format) would change. | keep |

The probe budgets (`scripts/tui_probe.py`) and the `$EDITOR` hand-over test were not run: no
loop or runtime code changed, so the numbers of handoff 14 stand.

The loop and the widget moves are coupled: the kit list and tree only get mouse through the
kit `Runtime`, and the kit `Runtime` only routes per-row mouse for kit widgets. Neither can
move first alone. Order for a later lane once the asks below land: embedding API (1) → list →
tree → loop.

## Not done + why

- No widget or loop adoption: each regresses on 0.4.0 (table above). No Neil code deleted.
- Text field (step 3 of 15): out of scope here (the parallel lane owns textarea).

## Migrations

None.

## Upstream issue: filed as https://github.com/cascivo/cascivo/issues/362 (with the look lane's gaps)

**Title:** cascivo-tui 0.4.0: embedding the list/tree widgets in an app's own loop, and the
runtime gaps that keep such an app on its own loop

**Body:**

Thanks for 0.4.0 (row painter, `scroll_by`, `tree_data`, per-item hits, `Cmd::Suspend`).
An app that has its own event loop, hit map and test harness still cannot use them:

1. **Embeddable widgets.** `vlist`, `vtable`, `tree` and `tree_data` return a `Node`; the
   widget types are private. Ask: public types that implement `Widget` (or `render` +
   `on_key` + `on_mouse` entry points), so an app can wrap them and call them from its own
   widgets.
2. **Public window math.** `Scroll::set_view` and `Scroll::follow` are `pub(super)`. Ask:
   make them public (or `Scroll::window(len, rows, selected) -> Range<usize>`), so an app that
   keeps scroll state in its model can reuse offset, detach and `row_at`.
3. **Hit sink.** `RenderCx::hit_item` only feeds the `Runtime`'s hit map. Ask: an optional
   sink callback on `RenderCx`, or a documented way to read `LayoutOut.hits` from a plain
   render, so per-row hits reach an app's own router.
4. **Navigation keys.** `nav` always treats `j`/`k` as moves. Ask: an "arrows only" switch
   (for a list under a text field), and optional `g`/`G` first/last, PageUp/PageDown and
   Space-to-fold in `tree`.
5. **Tree rows.** `TreeRowRef` asks: an optional label role, an optional alert count (count +
   role, painted before `count`), `glyphs` as a slice of `(&str, Role)` cells, and a
   minimum-label-width policy (columns give way before the label is cut below N cells, with
   an opt-out for short `a/b` tallies). `Act::Fold(row, open: bool)` (or Expand/Collapse)
   for owners that keep fold state themselves.
6. **Selection style.** A focus-aware `selection_class` (focused / unfocused variants) so an
   app can match its existing selection look exactly.
7. **Public terminal hand-over.** `Cmd::Suspend` is only reachable from `update`. Ask: make
   the leave/enter terminal functions public (e.g. `suspend_terminal(opts, f)`), callable
   from code that owns its loop or from a view.
8. **Click count.** Ask: `Mouse::clicks` (1/2/3, same target within an interval).
9. **Pre-routing hooks.** Ask: `App::intercept_key(&KeyEvent, focused) -> Option<Msg>` (before
   widgets and keymaps, no modal open) and `App::raw_mouse(&MouseEvent, hit) -> Option<Msg>`
   (before bubbling, full event), for an embedded terminal emulator or an app-owned text field.
10. **Hover control.** Motion reports are on whenever the mouse is on. Ask: `Cmd::MouseMotion(bool)`
    or `RunOptions::hover`.
11. **Frame pacing.** Ask: optional DEC 2026 synchronized update around each frame and
    `RunOptions::min_frame` for burst coalescing.
12. **Host bytes.** Ask: `Cmd::Emit(Vec<u8>)` to write raw sequences (OSC 52 …) in order with
    drawing.
13. **Cursor shape.** Ask: `RenderCx::set_cursor_shape(Block | Bar | Underline, blink)`, reset
    on exit.
14. **Kitty keyboard confirmation.** `RunOptions::kitty_keyboard` pushes flags without a
    query. Ask: query support (`CSI ? u`) and expose `Runtime::kitty() -> bool`.
15. **Panic text.** Ask: a filter (`RunOptions::panic_hook: fn(&str) -> String`) to redact the
    message printed after the terminal is restored.
16. **Loop stats.** Ask: `Runtime::stats()` (draw time, wakes, input-to-draw latency) and a
    hook around draw for probes.
17. **Key engine.** Ask: a `KeyResolver` trait for apps with their own chord matching, or
    `keys::route` documented as a stable embedding API.
18. **Test harness.** Ask: a pluggable `TestApp` snapshot format (e.g. with fg/bg role layers)
    and key delivery in kitty and legacy encodings.
