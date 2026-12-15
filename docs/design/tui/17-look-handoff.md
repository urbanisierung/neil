# 17 · cascivo-tui 0.4.0 (lane tui15-look)

Branch `stage/tui15-look`. `cascivo-tui = "=0.4.0"` (exact pin). Scope: gaps A, B, C, D, F, G, H of
[cascivo/cascivo#357](https://github.com/cascivo/cascivo/issues/357), K of the follow-up.
The widgets lane owns list, tree, hits and loop (E, I, J, L, M).

## Done

| Gap | Result |
|---|---|
| 0.4 compile | `Dispatch` is `#[non_exhaustive]`: `rt/loop_.rs` matches `_ =>`. Nothing else broke. |
| A | `theme::app_colors(theme)` uses `with_custom_at(0, violet, 135 or 98, Magenta)` and `with_custom_for("light", 0, light violet)`. The depth parameter and the 16-colour twin colours are gone. Test `merged_is_purple_by_depth` unchanged. |
| F | `term::select::osc52` is `clipboard_copy_truncated(text).0`. Our own cut is deleted. |
| G | Done by the wildcard arm above. |

## Kept (would regress), with reasons

- **B, lanes footer.** Tried `statusline_hints_class` (usage strip + shell keys as `Seg`s,
  `Esc…` hints pinned). Rejected: the shell keys cannot be protected or capped, so at 80x24 all
  four always show and the lane hints lose room (`. actions`, `key run directly` gone), and the
  separator between the shell keys is two spaces, not ` · `. Reverted, snapshots untouched.
  `hints::fit` (neil-ui, no renderer dependency; keeps any `Esc…` hint) and `dlg_kit::fit_hints`
  (joins with two spaces, drops from the middle, keeps the last) differ from the kit's
  `fit_hints` in output, so they stay.
- **C, D, K, text fields.** `tests/kit_editor_parity.rs` (9 tests) drives the kit `textarea`
  in a real `Program`/`TestLoop` next to ours. Equal or better in the kit: undo/redo, `Ctrl+W`,
  word moves, soft wrap, graphemes, stored-size budget (`max_by` + `max_bytes`). Missing in the
  kit: `Ctrl+U`/`Ctrl+K`, selection and clipboard keys, `↑`/`↓` overflow marks, wheel that does
  not move the caret; `input` has no undo, word moves or `Ctrl+U/K`. Also, our loop never calls
  `Node::on_paste`, `Node::handle_mouse`, `LayoutOut::cursor`, so a kit field would lose paste
  newlines, click-to-place and the hardware cursor. Every Neil field stays. Tests that assert a
  gap are tripwires: when upstream closes it they fail, which says "migrate this field".
- **Fixed in our editor:** `neil_ui::lineedit` `prev_boundary` split ZWJ emoji (Backspace on a
  family emoji left half). Test `zwj_sequence_is_one_grapheme_both_ways`.

## Upstream issue: filed as https://github.com/cascivo/cascivo/issues/362 (with the widgets lane's gaps)

**Title:** cascivo-tui 0.4.0: remaining gaps for apps with their own event loop and editor

Thanks for 0.4.0; #357 A, F, G, H and the textarea basics work for us. What is left:

1. `statusline_hints*`: a segment cannot be protected. The left text reserves
   `min(width, 12)` cells and any segment, even the highest priority, drops when it does not
   fit. Ask: a way to pin a segment, as `Hint::pinned` does.
2. `statusline_hints*`: an app cannot say "segments get at most N cells, hints get the rest".
   Ask: a width cap or share for the segment group.
3. `statusline*`: segments are joined by two spaces. Ask: a separator option (e.g. ` · `).
4. `with_custom_at` fixes one 256-colour index for every palette, so a light palette cannot
   have its own. Ask: per-palette index, like `with_custom_for`.
5. `textarea`: `Ctrl+U` / `Ctrl+K` (kill to line start / end), as `Ctrl+W` was added.
6. `textarea` and `input`: selection (Shift+arrows, select all) with cut/copy/paste-over.
7. `input`: word moves, word delete, undo/redo, `Ctrl+U/K` as in `textarea`; it now skips
   Ctrl/Alt keys entirely.
8. `textarea`: expose scroll state (`top`, row count) or an overflow indicator for
   "more above/below" marks.
9. `textarea` wheel: scroll without moving the caret (it moves it three lines).
10. Hosts with their own event loop cannot use paste, mouse and cursor of a widget.
    `Node::on_paste`, `Node::handle_mouse` and `LayoutOut::cursor` are public but easy to
    miss. Document the contract, or add a `route`-style helper that forwards all three.
11. `textarea` soft wrap breaks mid-word. Ask: a word-wrap mode that breaks at spaces.
12. `byte_counter_with(used, max)` takes a number, so the measure runs twice per frame. Ask:
    a form that takes the measure closure.
13. Gap H (stale `## Unreleased` section in the crate CHANGELOG): not re-checked here; the
    0.4.0 CHANGELOG is clean.

## Migrations

None.
