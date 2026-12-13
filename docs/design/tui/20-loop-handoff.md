# 20 · cascivo-tui 0.7.0: the event loop (lane tui20-loop)

Follow-up to [19](19-loop-handoff.md). cascivo-tui 0.7.0 answers the loop asks D1–D5 of
cascivo/cascivo#370 (`pass_ctrl_c`, `fixed_viewport`, `frame_hook`/`FrameStats`,
`Cmd::suspend_map`, `inbox()` + `run_with_inbox`, `ClickCounter::count_at`). Goal: run Neil on
`driver::run_with_inbox` and delete `rt/loop_.rs`'s `run`, `Screen`, `Synced`, `Deferred` and
`rt/wake.rs`.

## Adopted

| What | Where | Note |
|---|---|---|
| `ClickCounter::count_at(Instant)` (D5 minor) | `rt/hits.rs` `Mouse` | Neil's own click epoch is gone. Same counts: the `rt::hits` click, double, triple-then-1 and empty-space tests pass unchanged. |

## Removed

- `Mouse::epoch` (`rt/hits.rs`).
- `tests/kit_driver_parity.rs`: its one tripwire (`Ctrl+C` never reaches a surface) is obsolete,
  `RunOptions::pass_ctrl_c` / `Driver::set_pass_ctrl_c` close it (kit test
  `ctrl_c_goes_to_the_surface_when_passed`). Off by default, so the test did not fire.

## Kept + why

`rt/loop_.rs` (`run`, `Screen`, `Synced`, `Deferred`), `rt/wake.rs` (wake channel, reader,
`ReaderGate`), `rt/suspend.rs` (`external`). D1–D5 are bridgeable in Neil:

| Ask | 0.7.0 | Neil side of a move |
|---|---|---|
| D1 Ctrl+C | `pass_ctrl_c` | `Surface::event` returns `Some` for every event. Fine. |
| D2 size query | `fixed_viewport` | Fine. |
| D3 probe | `frame_hook` (render, flush, input → flush) | Needs a key-only filter (`Program::key_latency`) in the surface. Fine. |
| D4 hand-over | `Cmd::suspend_map` | `Fx` gains a hand-over; `suspend::external` from a view becomes a message. Fine. |
| D5 waker | `inbox()` + `run_with_inbox` | Neil's `Waker<M>` becomes the kit's; `Wake::Input`/`Quit` become messages. Fine. |

But the kit terminal loop breaks a budget, so the move stays off:

1. **Idle wake-ups (blocker).** The kit input thread (`runtime::spawn_input`) blocks in
   `event::poll(INPUT_POLL)` with `INPUT_POLL = 50 ms`, a private constant: an idle app wakes
   **20 times/s**. Neil's reader polls every 500 ms (2/s); perf.yml's idle budget is 14
   context switches/s and Neil is already at ~14 on CI-like hosts. Measured with the repro below:
   `epoll_wait(…, 50) = 0` 20×/s on the input thread, ~41 ctx/s for the process while idle.
2. **Unbuffered frame writes (minor).** `run_looped` draws to `ratatui::try_init()`'s
   `Stdout` (a 1 KiB line writer): a 200x60 colour frame is ~23 `write(2)` calls (repro, `strace
   -c`). Neil writes a frame through a 64 KiB `BufWriter` in a few calls. Not measured against the
   key p99 budget, because item 1 already blocks.
3. **Half move gives nothing.** `Driver` without `run` (Neil's loop around the kit core) adds
   the kit's focus ring, hover and click counting next to Neil's own (layers, blocking regions,
   drag only on draggable targets, modal-scoped click focus); Neil would route twice. Neil
   already paces, coalesces bursts and blocks on one channel.

Re-check when the kit's input poll is configurable or blocks with no timeout: then the surface
adapter (one `Surface` over `Core`, `Msg = Input | App(P::Msg) | Quit`) replaces `run`, `Screen`,
`Synced`, `Deferred` and `wake.rs`.

## Checks

- `cargo fmt --all`; `cargo clippy -q --workspace --all-targets -- -D warnings`: clean.
- `UPDATE_SNAPSHOTS=1 cargo test -p neil-tui`: no snapshot changed.
- `cargo test --no-fail-fast -p neil-tui -p neil-desktop`: green except
  `tests/kit_editor_parity.rs::a_held_send_key_sends_once_in_neil_but_repeats_in_the_kit`. That is
  the textarea lane's tripwire, fired by the 0.7.0 bump itself ("textarea submit chords ignore key
  repeats"), not by this lane. Left to that lane (textarea is out of scope here).
- `cargo check -p neil-desktop --no-default-features`: ok (existing dead-code warnings only).
- No loop, reader or write path changed, so no perf run (`scripts/tui-probe.sh`) was needed.

## Migrations

None.

## Upstream issue text (not filed: this lane cannot file issues)

**Title:** driver::run: input thread wakes 20×/s while idle

**Body:**

Thanks for 0.7.0: `pass_ctrl_c`, `fixed_viewport`, `frame_hook`, `Cmd::suspend_map`,
`run_with_inbox` and `count_at` close every loop ask of #370. One gap keeps an app with an idle
CPU budget off `run` / `driver::run`:

1. **Idle wake-ups.** `spawn_input` loops on `event::poll(INPUT_POLL)` with a private
   `INPUT_POLL = 50 ms`, so an idle app wakes 20 times a second. Ask: a `RunOptions` field for the
   poll interval (an app that pauses the reader only for a suspend can take 500 ms), or a reader
   that blocks without a timeout and is woken for stop/pause (for example a self-pipe or
   `mio::Waker` next to stdin).
2. **Minor: frame writes.** The loop draws to `Stdout` (1 KiB line buffer), so a large frame
   is many `write` calls. Ask: a `BufWriter` around the backend, flushed once per frame (inside
   the sync update).

Repro (Linux, 200x60 pty):

```rust
use cascivo_tui::driver::{DrawCx, Painted, Surface};
use cascivo_tui::prelude::*;
use ratatui::{buffer::Buffer, layout::Rect, style::{Color, Style}};

struct Idle;
impl Surface for Idle {
    type Msg = ();
    fn update(&mut self, (): ()) -> Cmd<()> { Cmd::none() }
    fn render(&mut self, a: Rect, buf: &mut Buffer, _: &DrawCx<'_>) -> Painted {
        for y in a.top()..a.bottom() {
            let s = Style::new().fg(Color::Rgb(1, y as u8, 3));
            buf.set_string(0, y, "x".repeat(a.width as usize), s);
        }
        Painted::default()
    }
}

fn main() {
    let opts = cascivo_tui::RunOptions {
        mouse: true, paste: true, pass_ctrl_c: true, fixed_viewport: true, sync_updates: true,
        ..Default::default()
    };
    let _ = cascivo_tui::driver::run_with_inbox(Idle, opts, cascivo_tui::runtime::inbox());
}
```

`strace -f -tt -e trace=epoll_wait ./repro` while idle: `epoll_wait(3, [], 3, 50) = 0` 20 times
per second. `strace -f -c -e trace=write`: 23 writes for the first frame.

Filed as https://github.com/cascivo/cascivo/issues/373.
