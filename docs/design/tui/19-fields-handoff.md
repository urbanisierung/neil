# 19 · cascivo-tui 0.6.0: statusline and text fields (lane tui19-fields)

`cascivo-tui = "=0.6.0"` (exact). Items L–P of cascivo#366 (the five asks of
[18-fields-handoff.md](18-fields-handoff.md)) re-checked against the 0.6.0 source.

## Done

- Neil's loop (`rt/loop_.rs`) drives a kit text leaf (a leaf widget whose `owns_text` is true):
  - paste: a paste the program does not take goes to the focused kit leaf's `Node::on_paste`
    (newlines kept, the field's own cap), before the typed one-line fallback;
  - mouse: a left press or a wheel notch on a kit text leaf goes to `Node::handle_mouse_in` with
    the leaf's outer rect from the focus ring (same cover and modal rule as click-to-focus); a
    press also focuses it. Other events, and every non-text leaf, keep Neil's own routing;
  - hardware cursor: `rt::cursor::request` (Neil's leaves) wins; else `LayoutOut::cursor` (what
    the kit leaf set with `RenderCx::set_cursor`). No second render: `Node::cursor_at` is not
    needed because Neil draws the whole tree with the kit's `render`.
  No production view holds a kit text leaf yet, so nothing visible changes; a field can now move
  alone.
- `tests/kit_editor_parity.rs` (12 tests):
  - flipped (now agree through Neil's loop): paste keeps newlines, a click places the caret, the
    hardware cursor follows the caret;
  - new, agree: `caret_cell(true)` + `word_wrap(true)` gives exactly Neil's wrapped rows at 10
    columns; `submit_key(alt+enter)` lets Enter insert a newline while Alt+Enter sends;
  - new tripwire: `submit_key` fires on a key repeat, Neil's field ignores a repeat of the send key.

## Kept, with reasons

| Neil code | Tried | Why it stays |
|---|---|---|
| lanes `footer` (+ `always_keys`) | Yes: `Statusline::hints` (Esc hints pinned), usage strip as a pinned `Seg` with its role colour, shell keys as `Seg::group("always")` + `max_group(cols*2/5)`, `Ctrl+Q quit` pinned, `gap_before("  ")` between strip and shell keys, `px-1`. | Four snapshots changed, all others equal; `. actions` kept in `lanes_usage/hot_80x24`. One loss: the kit keeps at least two cells between the left text and the first segment, Neil one, so `lanes_usage/rising_nocolor_80x24` drops `a add activity`. Also the hot strip's colour no longer covers the two blank cells after it (`lanes_usage/hot_*`, role layers only). A lost hint is a regression; reverted. |
| `neil_ui::stage::keys::lanes::fit` | — | Shared with the GUI (neil-ui has no kit dependency); the footer stays, so its fitter stays. |
| `dlg_kit::fit_hints` | Checked | Dialog hints are left-aligned and joined with two spaces. `Seg::gap_before` only applies to the right-hand segments; the left hints (`Statusline::hints`, `fit_hints`) are joined by a fixed ` · `. Adopting would change every dialog snapshot. |
| `ui/textarea.rs` | Checked, not moved | The loop gap is closed (above), but: (1) the note editor toggles checklist boxes from the wrapped row starts (`LineEdit::visual_lines`); `TextCursor` exposes the caret, selection, `top`, `rows`, `height`, not the row starts. (2) The send key is `keys.commit` (any configured chord) plus `Alt+Enter` and, with kitty, `Ctrl+Enter`, and a held key never sends twice; `submit_key` repeats (tripwire). Neil can intercept both itself, so (2) is not a blocker alone. (3) Eight fields (watched reply, note, brief, Slack, ext, handoff, prompts, plan) keep their model in Neil's state and are edited from the reducer; moving them one at a time changes each field's look (placeholder, selection, caret cell) and needs its own snapshot review. Not attempted in this lane. The 16K cap fits the kit (`max_bytes(16384).max_by(chars)`). |
| `neil_ui::lineedit` | — | Shared model for the GUI and the TUI, not a widget; neil-ui has no kit dependency. GUI unchanged. |

## Migrations

None.

## Checks

All with `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0`.

- `cargo fmt --all`; `cargo clippy -q --workspace --all-targets -- -D warnings`: clean.
- `UPDATE_SNAPSHOTS=1 cargo test -p neil-tui`: all pass, no snapshot file changed (411 files).
- `cargo test --workspace --no-fail-fast`: 4953 passed, 1 failed:
  `neil-backend/tests/cloud_host.rs::helper_exit_before_initialize_is_unsupported`
  (`Err(NoAnswer)` vs `Err(Unavailable(Unsupported))`, a timing race under full-workspace load;
  code this lane does not touch). Alone it passed 3 of 3 runs.
- `cargo check -p neil-desktop --no-default-features`: ok (its existing dead-code warnings only).
- `scripts/tui-probe.sh`, release (`neil-desktop`, perf.yml features), 2 runs per size, first-frame
  budget 150 ms:
  - this lane, 200x60: first frame 60–62 ms, key p99 1.48 / 2.14 ms, CPU ≤ 0.33 %, RSS 34 MB,
    idle switches 14.6/s;
  - this lane, 80x24: first frame 57–63 ms, key p99 0.86–0.92 ms, CPU ≤ 0.33 %, RSS 33 MB, idle
    switches 14.3/s;
  - same build with the loop change reverted (0.6.0 only), same machine: 200x60 first frame
    77–89 ms, key p99 1.59 / 1.99 ms, switches 13.9–14.6/s; 80x24 key p99 1.11–1.24 ms, switches
    14.6/s.
  The idle-switch budget (14/s) fails in both builds on this machine by the same margin, and the
  key p99 spread is the same: no change from this lane (the idle path is untouched; a frame adds
  one `Option` fallback). Binary 23.6 MB (size gate is report-only).

## Upstream issue text

**Title:** cascivo-tui 0.6.0: statusline lead gap, hint separator, wrapped rows, submit on repeat

Thanks for 0.6.0; `gap_before`, `group`/`max_group`, `caret_cell`, `submit_key`, `on_paste`,
`handle_mouse_in` and `LayoutOut::cursor` all work from a host's own loop. Left:

1. `Statusline`: the gap between the left text and the first shown segment is fixed at two cells
   (`gap_before` is ignored on the first shown segment). A host whose footer allowed a one-cell
   minimum gap loses a whole left hint in the tight case. Ask: honour `gap_before` on the first
   shown segment as the lead gap, or `Statusline::lead_gap(n)`.
2. `Statusline::hints` / `fit_hints`: left hints are always joined with ` · `. Ask: a hint
   separator option (e.g. `Statusline::hint_separator("  ")`) so a left-aligned dialog footer
   joined with two spaces can use it.
3. `textarea`: a host that hit-tests its own marks in the text (e.g. a checkbox at the start of a
   line) needs the byte offset each displayed row starts at. Ask: `TextCursor::row_starts()` (or
   `visual_rows()`) for the last render.
4. `textarea::submit_key`: the submit chord fires on a key repeat (`KeyEventKind::Repeat`), so a
   held send key sends many times with kitty key reporting. Ask: ignore repeats for submit (or an
   option).

Filed as https://github.com/cascivo/cascivo/issues/370 (widgets W1–W6, loop D1–D5, fields S1–S4).
