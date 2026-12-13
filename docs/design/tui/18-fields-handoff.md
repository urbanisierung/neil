# 18 · cascivo-tui 0.5.0: statusline, theme and text fields (lane tui16-fields)

`cascivo-tui = "=0.5.0"` (exact). Gaps 1-12 of cascivo#362 (look lane) re-checked.

## Done

- Theme (gap 4): `app_colors` uses `with_custom_at` (dark) plus `with_custom_at_for("light", ..)`; the
  per-theme index and the 16-colour magenta come from the kit. Test `merged_is_purple_by_depth` unchanged.
- `tests/kit_editor_parity.rs` tripwires fired and were flipped: `Ctrl+U`/`Ctrl+K` (gap 5) and
  selection with typing-replaces (gap 6) now agree with Neil's field; `word_wrap(true)` breaks at
  spaces (gap 11).

## Kept (would regress), with reasons

| Neil code | Why it stays |
|---|---|
| `ui/textarea.rs` | Neil's loop calls only `Program::paste` (newline becomes space for a kit field), never routes a click to a kit leaf, and reads `rt::cursor::request` only, so `RenderCx::set_cursor` gives no hardware cursor. Neil's field also owns the commit key, `Alt+Enter`, `Esc`, the 16K char cap. Needs the loop lane first (forward `on_paste`, `handle_mouse`, `LayoutOut::cursor`). Then flip the three tripwires and retry. |
| `neil_ui::lineedit` | Shared model for GUI and TUI, not a widget; neil-ui has no kit dependency. |
| lanes `footer`, `hints::fit`, `dlg_kit::fit_hints` | With no usage strip, 0.5.0 pinned segments + cap + ` · ` give identical text at 80x24 and 120x40. With the strip, the separator also sits between strip and keys (3 cells, was 2): at 80x24 one hint (`. actions`) is lost. `dlg_kit::fit_hints` joins with two spaces; the kit uses ` · `, which changes every dialog snapshot. Snapshots unchanged. |

## Migrations

None.

## Upstream issue text

**Title:** cascivo-tui 0.5.0: footer separators per group, caret cell in wrap, host-driven text node

Thanks for 0.5.0; pinned segments, the cap, the separator, selection and word wrap work. Left:

1. `Statusline`: the separator is used everywhere between segments. Ask: a per-segment
   gap (e.g. `Seg::gap_before(&str)`) so `["5h 62%", "menu", "quit"]` can render as
   `5h 62%  menu · quit`.
2. `Statusline`: the width cap covers all segments. Ask: a cap per segment group.
3. `textarea` word wrap: a line exactly as wide as the field leaves no cell for the caret at its end.
   Ask: reserve one cell (or an option).
4. A host with its own loop cannot drive a text node's paste, mouse and cursor without the full
   `App` runtime. Ask: loop-agnostic public methods, e.g. `Node::on_paste(text)`,
   `Node::handle_mouse(ev, rect)`, `Node::cursor_at(rect)`.
5. `textarea`: `on_submit` is fixed to Enter. Ask: a submit-key option so a host can make Enter
   insert a newline while its own chord sends.

Filed as https://github.com/cascivo/cascivo/issues/366 (items A–K widgets, L–P fields).
