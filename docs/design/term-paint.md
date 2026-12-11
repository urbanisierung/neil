> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# Stage terminal: painted grid and latency (round "term-paint")

Goal: output and typing echo on the stage terminal feel close to a native terminal
(ghostty): input-to-screen latency under ~16 ms, smooth colored output at 60 fps for
235x49 cells, low CPU on the UI thread.

## Method

- Release build (`cargo build --release -p neil-desktop --features gui`), Xvfb 1920x1080,
  Mesa llvmpipe/lavapipe (the only GPU here; software), `neil demo` with
  `NEIL_LAYOUT=stage NEIL_DEMO_TICKER=color` (a full-width line of 12 colored runs every
  16 ms), the "Paginate list endpoints" session opened and in terminal focus (Alt+Enter).
- `NEIL_PERF=probe` prints one line a second. Added this round:
  - `paints=` frames the renderer painted (a 1 px custom widget counts its paints),
  - `lat_p50_us` / `lat_p95_us`: from the first PTY output not yet read
    (`neil_core::activity::output`) to the paint of the frame that drew it,
  - `c=a/b/c/d/e/f`: UI loop passes, snapshots applied, pane terminal renders, output wakes,
    surface paints with a new scene, with the kept one; `set_us`: output to applied snapshot.
- UI thread CPU from `/proc/<pid>/task/<pid>/stat`; `perf record` (sampling and
  `sched_switch`) and gdb stack samples of the UI thread.

## Bottleneck (measured, before)

| | |
|---|---|
| snapshots drawn | 12 /s |
| frames painted | 19.5 /s (1.6 per snapshot) |
| output → painted frame | p50 135 ms, p95 160 ms |
| UI thread | 19 % (~10 ms CPU per frame); process 220 % (4 llvmpipe threads ~44 % each) |

1. **The UI loop, not the renderer, set the pace.** Passes were at least 40 ms apart and a
   snapshot took 2-3 passes (asked at the end of one pass, started on the next, applied on
   the one after): at most ~12 snapshots/s and ~80-120 ms before a read even started.
   `set_us` (output → applied snapshot) was ~120 ms of the 125 ms total.
2. **Every woken loop pass repainted the whole window.** Dioxus reports work for any woken
   task; blitz-shell asked for a redraw on any such poll: two full paints per output chunk.
3. **On llvmpipe each full-window frame costs ~40-50 ms of (software) GPU time**; the UI
   thread waits in `SurfaceRenderer::maybe_blit_and_present` (19 of 25 gdb samples). This
   is the remaining cap here; a real GPU does the same work in ~1 ms.
4. UI thread CPU: about half was vello's CPU encoding (vello_common strips/clips, glifo
   atlas), ~9 % parley glyph-run iteration; DOM style/layout was small.

## Options considered

1. Keep the DOM rows (S21) and trim spans / clips: does not touch causes 1-3.
2. **Paint the cell grid as a Blitz custom widget** (chosen): no DOM, style, layout or
   shaping per cell; the vello scene gets one glyph run per colour and font per row.
   Small, stays inside Blitz, theme and zoom from the element.
3. A wgpu cell renderer of our own (texture + instanced quads): fastest per frame (S23's
   spike: 3.8 ms, 1.0 ms retained) but more code and binary size than the headroom allowed;
   the grid model (`neil_vt::grid`) is renderer independent, so it can follow later.

## What changed

- `neil_vt::grid`: the shown rows as cells (+ a hash per row). The orchestrator builds it
  once per screen generation (like the HTML before) and `TermSnap` carries it.
- `gui/term_paint.rs`: the surface. Glyphs: each char matched to a font of the CSS family
  list (then generic fallbacks) through fontique and the font's tables (skrifa), cached per
  grapheme, style and size; no text layout (parley's would have cost ~95 KB). Colours from
  the `--cv-*` custom properties; search marks, cursor, inverse, underline, wide cells.
  Selection: a drag on the wrapper (Blitz does not dispatch a press on a custom widget's
  element); Ctrl+Shift+C copies the selection, else the page. Accessible text: the
  element's label, at most once a second.
- UI loop: the terminal read is asked before the run check, starts in the pass its output
  woke and is awaited there (async, bounded 12 ms); passes woken by the shown terminal's
  output are 12 ms apart (others keep 40 ms; idle stays idle).
- `vendor/blitz-shell`: a poll that changed nothing draws nothing (and polls once more).
- `vendor/anyrender_vello_gpu`: mailbox present mode where the surface has it (FIFO blocked
  the UI thread until the vblank when a frame was queued).
- DEC 2026 synchronized output: `?2026h/l` tracked by both engines and reported by DECRQM;
  while an update is open the shown view keeps the last whole frame, at most
  `SYNC_HOLD` = 150 ms (the window reads again at the end of the hold).
- OUT_HOLD (250 ms) only delays the board read: shown-terminal output wakes the loop and
  is read at once (measured p50 1.6 ms at 10 lines/s).

## Results (after, same method)

| | before | after |
|---|---|---|
| snapshots drawn | 12 /s | 27 /s |
| frames painted | 19.5 /s | 23 /s, all with new content (0 empty repaints) |
| output → painted frame | p50 135 ms, p95 160 ms | p50 34 ms, p95 48 ms |
| at 10 lines/s | p50 44-143 ms, p95 187 ms | p50 1.6 ms, p95 45 ms |
| UI thread per frame | ~10 ms | ~6 ms (vello encoding is most of it) |

The p95 left is a frame already being drawn (llvmpipe). 60 fps is not reachable on a
software GPU at 1920x1080; on a real GPU the loop and the pipeline are no longer the cap.
