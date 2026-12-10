# Local patch to blitz-shell 0.3.0-beta.6

Upstream: https://github.com/dioxuslabs/blitz (`packages/blitz-shell`, MIT OR Apache-2.0).
Pulled in by `dioxus-native`: the window, the event loop and the way from winit events to the
document. `Cargo.toml` is the published one, unchanged.

First change: **the shell handles no key by itself** (stage-spec §13 K9, invariant I23).
Upstream's `WindowEvent::KeyboardInput` arm in `src/window.rs` has six handlers of its own,
by physical key, which an app can neither turn off nor veto (a window hook only observes):

| Chord | Upstream |
|-------|----------|
| `Ctrl` or `Super` + `=` | zoom the document by +0.1 |
| `Ctrl` or `Super` + `-` | zoom the document by -0.1 |
| `Ctrl` or `Super` + `0` | zoom back to 1.0 |
| `Alt+D` | toggle the layout debug overlay |
| `Alt+H` | toggle the hover highlight overlay |
| `Alt+T` | print the layout tree to stdout |

All six are removed. The arm now only forwards the key to the document
(`UiEvent::KeyDown` / `UiEvent::KeyUp`), as before. The `KeyCode` and `PhysicalKey` imports
of `src/window.rs`, used by nothing else, go with them.

Zoom is Neil's: `crates/neil-ui/src/gui/app.rs` reads the same physical keys in its window
hook, steps the model (`zoom.rs`) and sets the document viewport to that level
(`set_renderer_zoom`). Same keys, same 10 % steps, same reset as before.

Two keys are still handled below the shell, in blitz-dom's default actions
(`blitz-dom/src/events/keyboard.rs`), and are not part of this patch:

- `Tab` / `Shift+Tab`: the document's focus moves to the next / previous focusable node.
- `Ctrl+C` (`Cmd+C` on macOS): a text selection in the document, if there is one and no
  text input has the focus, is copied to the clipboard.

Neil has both first: dioxus-native calls the window hooks before it hands the event to the
shell (`DioxusNativeApplication::window_event`), so Neil's key path has acted on the key
when the document sees it. The document's own action cannot be vetoed from there; it does
not touch Neil's state (Neil takes no key from the DOM) and is as it was before this patch.

Test: `renderer_shell_handles_no_key` (`crates/neil-ui`, feature `gui`) reads this copy's
`src/window.rs` and fails if a handler is back, and drives the six chords, `Tab` and
`Ctrl+C` through a headless document. Drop this copy and the `[patch.crates-io]` entry once
upstream lets an app turn the shell's shortcuts off; on a renderer upgrade, re-apply.

Second change: **a poll that changed nothing draws nothing** (`View::poll` in `src/window.rs`).
Upstream asks for a redraw whenever `Document::poll` reports work. Dioxus reports work for
every woken task, so each pass of Neil's UI loop (an async task woken by terminal output,
the bus, timers) repainted the whole window even when it wrote nothing visible: two full
paints per output chunk of the stage terminal, measured with the stage probe
(`NEIL_PERF=probe`: `paints=` against `c=` loop passes). Now the poll asks for a redraw only
when the document has changes (`BaseDocument::has_changes`); a mutation asks for its own
redraw anyway (`DocumentMutator`'s drop). A poll that did work without a change wakes the
window for one more poll instead: upstream's redraw led to that poll (every window event
ends in a `Poll`), and the vdom only registers its waker again in a poll that finds no
work, so without it the UI stalls.

Third change: **a paint hook for the probe**.

`src/lib.rs` adds `pub static ON_PAINT: OnceLock<fn(Instant)>`. `View::redraw` in
`src/window.rs` reads the clock at its start only when the hook is set, and calls the hook
with that instant after `renderer.render` (paint and present) returned. Unset (every normal
run), a redraw costs one atomic load. Neil sets it from `perf::start_probe` (`NEIL_PERF=1`)
for the paint time and the PTY read -> paint latency (docs/design/native/03-plan.md, P0.1,
P0.2).

Fourth change: **the app's HTML parser**.

`src/lib.rs` adds `pub static HTML_PARSER: OnceLock<fn() -> Arc<dyn HtmlParserProvider>>`.
`View::init` in `src/window.rs` puts it on the window's document, before dioxus-native's
first build. Neil builds dioxus-native without its `html` feature (no html5ever) and sets
this to `gui/term_html.rs`, a reader of the terminal's own markup: the only inner HTML in
the app (docs/design/native/03-plan.md, P0.5). No other file differs from upstream.

Fifth change, `src/lib.rs` + `src/window.rs`: **a dropped frame is drawn again**
(`REDRAW_AGAIN`). The renderer skips a frame when the surface gives no image (acquire
timeout, occluded); upstream nothing asked for another redraw, so the window kept a stale
frame (hover styles shown late or not at all while only the mouse moved) until some other
event. Neil sets the hook to `anyrender_vello_gpu::take_dropped_frame` (vendored, bounded to a
few retries in a row so an occluded window does not spin).
