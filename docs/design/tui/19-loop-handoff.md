# 19 · cascivo-tui 0.6.0: the event loop (lane tui19-loop)

Follow-up to [18](18-widgets-handoff.md), step 3. cascivo-tui 0.6.0 (cascivo/cascivo#367) answers
#366. This lane pins `cascivo-tui = "=0.6.0"` (exact; two other lanes bump the same line) and
takes items G–J: the event loop in `crates/neil-tui/src/rt/{loop_,hits,cursor,wake,suspend}.rs`.

## Done

| Step | Commit | Kit 0.6.0 now does | Neil keeps | Why |
|---|---|---|---|---|
| bump | `build(tui): pin cascivo-tui =0.6.0` | — | — | Builds unchanged; no tripwire fired. |
| H clicks | `refactor(tui): click counting on the kit ClickCounter` | `rt/hits.rs` `Mouse` counts double and triple clicks with `events::ClickCounter<Target>` (interval kept at Neil's 400 ms; a fourth press counts 1). | Hit map (layers, blocking regions, last-pushed wins), drag capture only on draggable targets, `MouseAct`/`MouseIn`. | The counter takes a `Duration` clock: `Mouse` keeps an epoch (first press). A press on empty space or a drag start calls `reset()`, so neither chains (as before). |
| I cursor | `refactor(tui): cursor shape and $EDITOR hand-over on kit helpers` | `cursor::Shape` is the kit `CursorShape`; frames write it with `set_cursor_shape(w, shape, false)`; `suspend::write_leave` resets with `reset_cursor_shape`. | The per-frame request (`cursor::request`/`take`). | Same bytes (`CSI 6 SP q` bar, `CSI 0 SP q` reset; test `shapes_are_steady_decscusr`). The kit flushes after the write; inside a frame the writer is Neil's held `Deferred`, so the flush stays deferred to the end of the frame. |
| J suspend | same commit | `suspend::suspend` runs on `suspend_terminal_with` + `SuspendHooks`: `before` pauses the reader gate and flushes, `after` resumes it (also when `f` panics, which the old code did not), `hide_cursor(true)`. | `install`/`external`/`forget`, the gate, enter/leave for start, exit and panic. | The gate was left paused if the editor closure panicked; now it resumes. A failed `Hide` write is no longer returned as an error (the kit ignores it; the next frame hides the cursor anyway). |
| G driver | not adopted | — | `rt/loop_.rs`, `rt/wake.rs` | See "Not done". A tripwire, `tests/kit_driver_parity.rs`, fails when the kit stops quitting on `Ctrl+C`. |

Nothing visible: no snapshot changed (`UPDATE_SNAPSHOTS=1 cargo test -p neil-tui` left the tree
clean).

## Not done + why

**G, `driver::{Surface, Driver, run}`.** The adapter itself is possible (Neil's `Core` renders,
reports a flat hit list sorted by layer and an empty focus ring, and maps `EventCx` back to
`MouseIn`), but these break a gate or a behaviour:

1. `Driver::step` turns `Ctrl+C` into quit before `Surface::event`. Neil's terminal pane must send
   it to the PTY (0x03, `term/input.rs`). No option turns this off. Blocker (tripwire test).
2. `run` starts the terminal with `ratatui::try_init()` (full-screen viewport), so every
   `term.draw` asks the terminal size (`autoresize`). Neil sizes a fixed viewport from resize events
   only, because crossterm opens `/dev/tty` for each size query.
3. The probe needs key → flushed-frame time per key (p99) and render time without the terminal
   write. `LoopStats` has last/max latency up to the end of render only, and `run` flushes inside
   `term.draw`.
4. Neil's `$EDITOR` hand-over runs synchronously from a view and returns the editor's result
   (`external(f) -> R`); `Cmd::Suspend` is `FnOnce() + Send` with no result and runs after the
   update.
5. Neil's own wake channel is made before the loop (jobs and the board reader hold a `Waker`
   before the first frame); `run` makes its own and hands it over only in `Surface::connect`.

Items 2–5 could be bridged in Neil, but item 1 alone keeps the move off, and a half move (kit
`Driver` without `run`) gives Neil nothing it lacks: Neil already paces, coalesces bursts and
blocks with zero idle wake-ups. `wake.rs` stays because it is the loop's input.

## Checks

- `cargo fmt --all`; `cargo clippy -q --workspace --all-targets -- -D warnings`: clean.
- `UPDATE_SNAPSHOTS=1 cargo test -p neil-tui`: 805 passed, no snapshot changed.
- `cargo test --workspace --no-fail-fast`: 4954 passed, 0 failed, 11 ignored.
- `cargo check -p neil-desktop --no-default-features`: ok.
- Perf, release (`--features tui,web,keychain,plugins,os-notify`), `scripts/tui-probe.sh`, 3 runs per
  size, base (parent commit `d753028`) and new built on the same host, interleaved:

  | size | binary | first frame ms | key p99 ms | pty p99 ms | idle CPU % | idle ctx /s | RSS MB |
  |---|---|---|---|---|---|---|---|
  | 80x24 | base | 54.3–57.8 | 1.05–2.04 | 1.92–2.39 | 0–0.66 | 14.26–14.94 | 33–35 |
  | 80x24 | new | 54.0–57.0 | 1.34–1.85 | 1.76–2.47 | 0–0.33 | 14.27–14.93 | 33 |
  | 120x40 | base | 53.7–62.9 | 1.29–2.57 | 2.03–3.13 | 0–0.33 | 14.58–14.61 | 33–34 |
  | 120x40 | new | 55.2–65.4 | 1.57–2.01 | 2.27–2.65 | 0.33 | 14.27–14.60 | 32–34 |
  | 200x60 | base | 53.9–61.1 | 1.81–2.97 | 2.33–3.59 | 0–0.33 | 14.59–14.60 | 34 |
  | 200x60 | new | 60.3–71.2 | 1.90–2.54 | 2.54–3.49 | 0 | 14.60–14.61 | 34–35 |

  Budgets (perf.yml): first frame 150 ms, key p99 1.5 ms (scaled with the run's median), pty p99
  4 ms, idle CPU 0.75 %, idle ctx 14 /s, RSS 120 MB. On this host **base and new fail the same way**:
  idle ctx 14.3–14.9 /s in every run of both, and key p99 over in some runs of both. Nothing in this
  lane is on the idle path (the reader and the wake channel did not change), and the two binaries
  overlap on every metric, so this is the host, not a regression. CI on its own runner decides.
- perf.yml self-test (`NEIL_TUI_INJECT_VIEW_SLEEP_MS=5`, 200x60) still fails as it must:
  key p99 7.32 ms > 4.5 ms.
- Mouse paths: `rt::hits` unit tests (click, double, triple then 1, empty space never chains, drag
  capture until release, wheel, right click, hover) and the view tests that click, double-click,
  wheel and drag through `TestLoop` all pass unchanged.
- `$EDITOR` hand-over in a PTY with a fake editor, legacy and kitty keyboard, base and new:
  running at commit time; result follows in a later commit.

## Migrations

None.

## Upstream issue text (not filed: this lane cannot file issues)

**Title:** Loop driver for apps with their own widget tree: remaining gaps

**Body:**

Thanks for `driver::{Surface, Driver, run}`, `events::ClickCounter`,
`term::set_cursor_shape`/`reset_cursor_shape` and `suspend_terminal_with` + `SuspendHooks`. The
counter, the cursor helpers and the hooked suspend drop in for an app's own loop with no change in
output. Moving the loop itself onto `Driver`/`run` is still blocked by:

1. **`Ctrl+C` always quits.** `Driver::step` sets quit on `Ctrl+C` before `Surface::event` sees the
   key, with no way to turn it off. An app with an embedded terminal must forward it (0x03) to the
   child. Ask: let the surface see `Ctrl+C` first (quit only when `event` returns `None`), or a
   `RunOptions`/`Driver` flag to disable the built-in quit key.
2. **Size query on every frame.** `run` uses a full-screen viewport, so each `Terminal::draw`
   calls `autoresize`, which queries the terminal size (with crossterm on Unix this may open
   `/dev/tty`). Ask: a fixed viewport sized from `Event::Resize` (the loop already sees every
   resize).
3. **Latency probe.** `LoopStats` has last/max input latency up to the end of render. A perf gate
   needs per-input samples (for p99) measured to the flushed frame, and render time without the
   terminal write. Ask: a hook called after the frame is flushed with (render time, flush time,
   input → flush latency when an input started the frame).
4. **Synchronous hand-over with a result.** `Cmd::Suspend` is `FnOnce() + Send` and runs after
   the update. Ask: a way for an update to run a closure with the terminal handed over and get its
   result back as a message (for example `Cmd::suspend_map(f: FnOnce() -> T, map: FnOnce(T) -> M)`).
5. **Waker before the loop.** `run` creates the channel and hands the `Waker` over in
   `Surface::connect`. Background work started before the first frame needs one. Ask: a `run`
   variant that takes a caller-made `(Waker, Receiver)` pair, or `Waker` creation before `run`.

Minor, no change needed in the app: `ClickCounter::count` takes a `Duration` clock, so an app on
`Instant` keeps its own epoch; an `Instant` overload would remove that.

Filed as https://github.com/cascivo/cascivo/issues/370 (widgets W1–W6, loop D1–D5, fields S1–S4).
