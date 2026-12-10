# Spike: cascivo-tui fit for a Neil TUI

Throw-away. Standalone cargo package (empty `[workspace]`), not part of the app build.
Results and reading: [`docs/design/tui/01-study.md`](../../docs/design/tui/01-study.md).

What it holds (`src/lib.rs`):

| Part | Why |
|---|---|
| `Model` (`impl cascivo_tui::App`) | A Neil-shaped screen at 200x60: tabs, sidebar, list, detail, status bar. Demo data only. |
| `VList` | Windowed list leaf over `Arc<Vec<Item>>`. cascivo's `list` takes a new `Vec<String>` per `view`. |
| `TermPane` | A `neil-vt` screen (the `termgrid` workload) painted cell by cell into the ratatui buffer. |
| `Hits` | Hit map filled by widgets while they render. cascivo has no mouse support. |
| `Loop` | Neil-owned loop core on cascivo's public parts (`layout::render`, `keys::dispatch`, `Focus`): one `view` per state change, mouse, paste, external messages. |
| `raw_draw` | The same screen in plain ratatui (floor). |

## Run

```sh
export CARGO_TARGET_DIR=/tmp/target-spikes     # never build into the repo
cd spikes/tui-cascivo
cargo test                                     # mouse, wheel, focus, paste, external message
cargo run --release                            # measurements (headless, no tty needed)
ROWS_N=100000 cargo run --release              # larger list
cargo run --release -- --interactive           # real terminal: mouse capture on, `t` terminal, `q` quit
```

## Numbers (4-core Xeon 2.3 GHz, root release profile, 400 samples)

| Case | mean | p99 |
|---|---|---|
| A2 cascivo `Runtime` + cascivo `list`, 10k rows: draw | 1445 us | 1592 us |
| A3 same, key `j` (cascivo builds the view twice per key) | 3050 us | 5224 us |
| A3 at 100k rows | 28.7 ms | 48.0 ms |
| B3 cascivo `Runtime` + `VList`: key `j` | 413 us | 517 us |
| C1 Neil `Loop` + `VList`: key `j` -> buffer | 260 us | 300 us |
| C1 at 100k rows | 254 us | 300 us |
| D1 raw ratatui, same screen | 141 us | 163 us |
| E1 C1 + ratatui diff + crossterm encode (5.0 KB/frame) | 399 us | 447 us |
| F1 VT feed, 1-3 lines | 32 us | 81 us |
| F3 VT pane 168x56 flood: feed + view + diff + encode (24.7 KB/frame) | 639 us | 977 us |
| G1 mouse click on a row -> buffer | 274 us | 462 us |

Binary 823,776 B. Peak RSS 32 MB at 10k rows (173 MB with cascivo `list` at 100k rows).
