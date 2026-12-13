# 20 · cascivo-tui 0.7.0: tree row, nav, snapshots, footer (lane tui20-widgets)

`cascivo-tui = "=0.7.0"` was already pinned. 0.7.0 closes the asks W1–W6 and S1/S2 of
cascivo#370 (see the "Upstream issue text" of [19-widgets](19-widgets-handoff.md) and
[19-fields](19-fields-handoff.md)). This lane adopts what covers a custom piece and deletes it.
The event loop driver and the textarea are other lanes and are not touched.

## Adopted → removed

| Ask | Kit 0.7.0 | Neil now | Deleted |
|---|---|---|---|
| W1 selected row | `TreeData::row_selected`, `Tree::plain_selection(true)` | the selected row drops role colours in the kit | the `sel` branches of the row painter |
| W2 glyph-wise shrink | `TreeCol::keep`, `drop_order`, `min_label` (one column per glyph, the recipe in the `shrink_to` doc) | status glyphs are one `TreeCol` each: `gap(0)`, the first two `keep`, a tally all `keep`; the rest drop from the right | the whole row painter `paint()` (about 70 lines: count, alert, glyph, label, flag placement) |
| W3 fold role | `Tree::fold_role(Role::Muted)` | fold column muted, blank cell of a leaf row too | the re-style of the fold cell after the kit |
| W4 `Auto` | `TreeData::has_branches` + `FoldColumn::Auto` | `ui::tree::TreeData::has_branches` (default: row 0 has a fold state, O(1)); `Tree::new` is `FoldColumn::Auto` | the `Never`/`Always` pick in `Tree::new` |
| W5 nav empty list | `NavKeys::handles` | `ui::vlist::nav` is the documented recipe `apply(..).or((len == 0 && handles(key)).then_some(0))` | the `len.max(1)` trick |
| W6 snapshot | `PlainText::keep_blank_rows` | `rt::test::text_of` is one call (+ the final newline of the file format) | the blank-row re-adding code |
| S1 lead gap | `Statusline::lead_gap(1)` | `views::lanes::view::footer` is a kit `Statusline` (`bar`): focused keys as pinned-`Esc` hints, usage strip as a pinned `Seg` in its role, shell keys as `Seg::group("always")` + `max_group(cols*2/5)`, `Ctrl+Q quit` pinned, `gap_before("  ")`, `lead_gap(1)`, `text-muted px-1` | `always_keys`, the width sums (`w`, `sw`), the three-node row, `usage::class` |
| S2 hint separator | `fit_hints_sep(.., "  ")` | `dlg_kit::fit_hints` maps to kit hints (first and last pinned) | its drop loop and join |

The shell-keys test now renders `bar` through the kit (`the_shell_keys_keep_quit_at_every_width`).

## Kept, and why

- `neil_ui::stage::keys::lanes::fit` / `fit_str` (GUI shares them; neil-ui has no kit dependency; the
  other dialog hint lines still use them).
- `ui::tree::Row` / `Fold` / `Act` / `key_act` wrapper (the lanes view and the model use them; the
  wrapper maps the kit's directed fold to `Act::Fold(i, bool)`).
- **Role-layer letter grid and `TestApp::snapshot` compare/write** (`rt/test.rs`). The format stays
  (rewriting 400+ files is out of scope), and the kit file helper `assert_buffer_snapshot_at`
  cannot be used with it: see issue 1 below.
- `ListState` follow flag (kit `follow_once` is cleared by kit keys only), as in 19.

## Snapshot changes (151 files; no file changed in its background layer)

1. **Ellipsis on a cut tree label** (242 cells): the kit marks a truncated label with `…` on the
   last cell; the old painter cut it silently. Better: a cut name is now visible as cut. Two tests
   that matched the cut text were moved by one char (`lanes_issue` `#15 Not rea…`, `lanes_note`
   `Release checklist · tex…`).
2. **Foreground colour of blank cells** (1106 cells): the kit paints the second cell of the fold
   column and the space after a lead mark in the role colour; the old code did it for one cell.
   Nothing visible (a space has no ink).
3. **`lanes_usage/hot_*`** (3 files): the hot strip's colour no longer covers the two blank cells
   after it (role layer only, invisible). The `a add activity` loss in `lanes_usage/rising_nocolor_80x24` (19-fields) does not repeat:
   `lead_gap(1)` keeps the hint.

Right-hand columns (glyph column, `●n`, count, margin) and the 11-cell label floor give the
same text as the old painter at every snapshot width (`LABEL_MIN = 11`: the old "12" counted the
gap cell).

## Open

- `tests/kit_editor_parity.rs::a_held_send_key_sends_once_in_neil_but_repeats_in_the_kit` is a
  tripwire and now fails, as 0.7.0 makes `submit_key` ignore repeats (S3 closed). It belongs to
  the textarea lane (they drop the half that says "repeats in the kit"); left alone here.

## Checks

`cargo fmt --all`, `cargo clippy -q --workspace --all-targets -- -D warnings`: clean.
`UPDATE_SNAPSHOTS=1 cargo test -p neil-tui`: only the files above. `cargo test -p neil-tui -p
neil-desktop`: green except the tripwire. `cargo check -p neil-desktop --no-default-features`: ok.

## Upstream issue text (not filed: this lane cannot file issues)

**Title:** cascivo-tui 0.7.0: `assert_buffer_snapshot_at` never matches a screen that ends in a newline

**Body:** Thanks for 0.7.0: `row_selected`, `plain_selection`, `fold_role`, `has_branches`,
`NavKeys::handles`, `lead_gap`, `hint_separator` and `fit_hints_sep` replaced about 200 lines of
host code. One thing did not work, and two small asks:

1. **A format whose text ends in `\n` fails against the file it just wrote.** `compare_at` strips one
   `\n` from the file when `screen.ends_with('\n')` but compares it with the unstripped `screen`.
   Repro (any buffer, fresh directory):

   ```rust
   let mut b = Buffer::empty(Rect::new(0, 0, 6, 3));
   b.set_string(0, 0, "hi", Style::new());
   let fmt = PlainText::keep_blank_rows();               // formats as "hi\n\n"
   assert_buffer_snapshot_at("t.screen", &b, &Theme::default(), &fmt); // writes "hi\n\n"
   assert_buffer_snapshot_at("t.screen", &b, &Theme::default(), &fmt); // panics: "hi\n" != "hi\n\n"
   ```

   Expected: the second call passes. Compare after stripping one trailing `\n` from both, or from
   neither.
2. **A missing file is written and the test passes.** A host with its own snapshot corpus wants a
   test without a file to fail on CI. Ask: a `strict` switch (or `CI` env) that panics on a missing
   file, so a forgotten `UPDATE_SNAPSHOTS=1` is caught.
3. **`UPDATE_SNAPSHOTS` only counts as `1`.** Other values (`true`) silently compare. Ask: accept
   any non-empty value except `0`, or document it.

Filed as https://github.com/cascivo/cascivo/issues/373.
