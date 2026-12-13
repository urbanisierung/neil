# 20 · cascivo-tui 0.7.0: the eight text fields (lane tui20-fields)

`cascivo-tui = "=0.7.0"`. 0.7.0 closes our asks S3/S4 of cascivo#370 (`TextCursor::row_starts()`,
textarea submit ignores key repeats). The eight multi-line fields now use the kit `textarea`.

## Adopted

- Watched reply, note editor, brief, Slack reply, ext, handoff brief, prompts body, plan field:
  all are `ui::textarea::TextArea`, now a holder of `String` + kit `TextCursor` (+ cap, + the
  rect of the last paint). Editing, wrapping, selection, undo, scrolling, caret and painting
  are the kit's. Reducers still own the text (`text()`, `with_text`, `key`, `paste`, `click`).
- Per field, behaviour checked against the old one:

| Behaviour | Result |
|---|---|
| Enter / Shift+Enter / Ctrl+J: new line | same (Ctrl+J mapped to Enter by the holder) |
| Send: `keys.commit`, Alt+Enter, Ctrl+Enter | same; Alt/Ctrl+Enter are the kit's `submit_key` (repeat ignored by 0.7.0), the configured commit chord is checked by the holder, repeat ignored |
| Paste | same: newlines kept, `\r\n`→`\n`, control chars dropped, capped at 16 K chars (note: its own cap); a tab becomes 4 spaces (the kit's rule) |
| Caret, Home/End, word moves, kills, undo/redo | same keys; selection (Shift+arrows, Ctrl+A) and Ctrl+C/X/V are new |
| Soft wrap | same rows: `word_wrap(true)` + `caret_cell(true)` |
| Placeholder | same text; kit paints it muted |
| Click, wheel | click places the caret via `handle_mouse_in` with the rect of the paint; a wheel notch is three rows |
| Checklist box tick (note) | uses `row_starts()`; the tick is one undo step (select the mark, type the new one) |
| Hardware cursor | from the kit's `LayoutOut::cursor`, forwarded to `rt::cursor::request` |
| Look | text identical in every snapshot; only the colour layers changed: the field has the kit's `bg-surface2`/`focus:bg-surface` |

- The kit is painted inside Neil's leaf (`TextAreaView` calls `render` on a one-node tree), so the
  loop, the hit map and the focus ring are untouched (no event-loop change).

## Removed

- `neil_tui::ui::textarea`'s `LineEdit` use, key mapper, painter, `visual_lines`, scroll and
  click code (the file is now an adapter of ~330 lines incl. docs, plus ~85 of tests; 0 lines of editing logic).
- `tests/kit_editor_parity.rs` (a comparison of Neil's editor with the kit: there is one now).
  Replaced by `tests/fields_kit.rs` (4 tests).

## Kept, with reasons

| Code | Why |
|---|---|
| `neil_ui::lineedit` | Shared model of the GUI and the one-line TUI fields (settings, attach, lens); not a widget. neil-ui has no kit dependency. |
| `ui::textarea::TextArea` (the holder) | The reducers keep the text and the cursor in app state and edit from `update`, and the commit key is any configured chord. |
| `is_commit` pre-check | `keys.commit` is runtime config; the kit takes fixed chords. |

## Not working, minimal generic repros

1. Programmatic edit and undo: a text the app replaces (a checklist tick, a reducer
   fill) is not in the `TextCursor` history; we select the char and type to get one step.
2. `textarea` in a leaf that is not the focused id: the hardware cursor and `focus:` classes
   need `render(.., Some(id))`; we render a one-node tree with the id when our field has the
   keyboard.

## Upstream issue text

**Title:** cascivo-tui 0.7.0: textarea edit API for hosts that own the text

Thanks for 0.7.0; `row_starts` and repeat-safe submit work. Left, small:

1. `TextCursor`: no way to replace a char range as one undo step from outside. Repro:
   `let c = TextCursor::default(); /* text "a [ ] b" */`. We need `c.replace(range, "x")`
   (history recorded) instead of `c.select(..)` plus a synthetic key.
2. `textarea`: a submit chord set by the host at run time (config) needs `Chord` values from a
   string; `Chord::parse` accepts the names but not Neil's `ctrl+s` aliases per terminal. Ask:
   `submit_key_fn(impl Fn(&KeyEvent) -> bool)`.
3. `textarea` paste: tabs become four spaces; a host that keeps tabs needs an option
   (`tab_width(Option<usize>)`).

Filed as https://github.com/cascivo/cascivo/issues/373.
