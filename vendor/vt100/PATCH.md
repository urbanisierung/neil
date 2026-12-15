# Local patch to vt100 0.18.1

Upstream: https://github.com/doy/vt100-rust (vt100 by Jesse Luehrs, MIT; see LICENSE).

Single change, in `src/grid.rs`: `Grid::visible_row` indexes directly instead of
`self.visible_rows().nth(row)`. The old form walks a `chain/skip/take` iterator, so
`Screen::cell(row, col)` and `Screen::row_wrapped(row)` cost O(row) per call (a full-screen
cell walk is O(rows^2 * cols)). The new form is O(1) and returns exactly the same row for
every `(offset, row)`: the first `offset` visible rows come from the tail of scrollback, the rest
from the live rows, and rows at or past the screen height yield `None` (the old `.take(rows.len())`).

No public API change. Suitable to send upstream as-is. Drop this vendor copy and the
`[patch.crates-io]` entry in the root Cargo.toml once released.

## Second change: `vte/std` off

`Cargo.toml` feature `std` no longer enables `vte/std`. With it vte keeps an OSC string in an
unbounded `Vec` (a hostile program could grow it without limit); without it the buffer is a
fixed 1024 bytes and longer strings are truncated. The `std` feature of vt100 itself (the
`io::Write` impl) is unchanged.
