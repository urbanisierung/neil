# TUI best practices and where Neil stands (2026-12-11)

Base: [`01-study.md`](01-study.md), [`02-evaluation.md`](02-evaluation.md),
[`03-plan.md`](03-plan.md), [`05-lanes.md`](05-lanes.md). This note does not repeat them. It
lists what the best TUIs do, compares Neil's lanes screen with that, and ranks what to change.
Code facts are from `crates/neil-tui` and `vendor/cascivo-tui` on `stage/tui2-polish`.
Tool behaviour is from knowledge of the tools, not from a new survey.

Constraint: the binary has about 40 KB of headroom. Every item says what it costs.

## 1. What excellent TUIs do

**Focus indication**
- One focused container at a time, shown by more than one signal: border colour plus border
  weight or title style (lazygit: bold coloured border on the active panel; k9s: coloured
  title; btop: highlighted box title).
- The selected row in an unfocused list stays visible but dimmer (lazygit, yazi), so the
  user sees the context of the focused pane.
- The focus cue must work without colour: weight, bold, reverse video or a marker.

**Colour and semantic palettes**
- Colour carries meaning, not decoration: one accent, plus success, warning, danger, info
  (k9s resource state, gitui diff colours, btop load gradients).
- Colour is never the only carrier. A glyph or a word goes with it (lazygit `M`/`A`/`D`
  letters, k9s status text).
- Most of the screen is default foreground and a muted tone. Accent is rare, so it reads.

**16 / 256 / truecolor, NO_COLOR, light and dark**
- Detect depth from `COLORTERM`, then `TERM`; quantize the palette down (helix themes,
  btop `truecolor = false` fallback).
- `NO_COLOR` set and non-empty turns colour off; attributes (bold, dim, reverse, underline)
  stay (no-color.org, clig.dev).
- Safest default: ANSI 16 colours and the terminal's own background, so the user's scheme
  decides light or dark (lazygit, gitui, atuin defaults). A TUI that paints its own
  background must ship a light variant and a switch (helix, btop, k9s skins).

**Contrast**
- Body text at 4.5:1 or better against its background; muted text not below 3:1.
- Selection is a background change plus bold or reverse, so it survives low contrast and
  monochrome (gitui, yazi use reverse video in fallback).
- `dim` is unreliable (some terminals ignore it): never use it as the only signal.

**Borders and titles**
- A border groups; it is not decoration. Few box styles: one for panes, one for overlays
  (lazygit single-line panes; helix rounded popups; btop rounded boxes with a title).
- The title sits in the border and may hold a count or position (lazygit `2 of 14`,
  k9s `Pods(default)[12]`).
- No nested boxes when padding does the job (ratatui guidance; yazi has almost no borders).

**Keybinding discoverability**
- Three levels: a footer with the few keys that matter in the current context (lazygit,
  k9s header, gitui command bar); a which-key popup after a prefix key (helix `space`, `g`;
  yazi); a full, searchable help on `?` (lazygit, k9s, gitui).
- Keys and labels differ in style (key in accent or bold, label muted).
- The footer changes with focus and mode, and drops the least important hints first when
  narrow (gitui `more` toggle).

**Consistency**
- Vim keys and arrows both work everywhere: `j k`/arrows, `g G`/Home End, `Ctrl+d Ctrl+u`/
  PgDn PgUp, `/` filters, `q`/`Esc` goes back, `Enter` confirms (lazygit, k9s, yazi).
- One key means one thing in every pane. `Esc` always backs out one level and never
  destroys data.

**Modal and modeless**
- Modeless by default. A modal is for a decision that blocks (confirm delete) or a short
  form (lazygit commit box, k9s confirm dialog).
- A modal dims or covers the rest, has a title that says what it is, and shows its own keys
  in its last row. Destructive confirm defaults to "no".
- Text entry is a visible mode: a cursor and a changed footer (helix mode label).

**Empty, loading and error states**
- Empty: say what is missing and the key that fills it (lazygit "No stashes", atuin first
  run).
- Loading: a spinner or a word within 100 ms, in the place where the data will be (k9s,
  lazygit bottom-line spinner). No blank pane.
- Error: in place, in the danger colour, with the cause and the next step; details one key
  away (k9s flash line, gitui popup).

**Responsiveness at 80x24**
- 80x24 is the floor and is fully usable. Below it, a plain message (btop "terminal size
  too small" with the needed size).
- Narrow: fewer columns, then stacked or one pane at a time (lazygit shrinks side panels,
  `+` cycles screen modes; yazi ratio config; btop presets).
- Text truncates with `…`; the focused pane gets the space.

**Scrolling and selection**
- The selection stays in view with a margin (helix `scrolloff`, yazi). The wheel scrolls
  without moving the selection.
- A position cue: scrollbar or `n/total` in the border (lazygit, gitui scrollbars; k9s
  counts).
- The selection survives a refresh, keyed by identity, not index (k9s, lazygit).

**Mouse**
- Optional, never required. Click focuses and selects, wheel scrolls, double click
  activates (lazygit, btop, yazi).
- Mouse capture breaks the terminal's own text selection: document Shift+drag, or offer a
  switch (btop, helix `mouse = false`).

**Feedback**
- Each action answers within one frame: a status line or a toast (lazygit toasts, k9s
  flash, helix status line).
- Toasts are short, expire by themselves, never take focus, never cover the focused row,
  and are rate limited. Errors stay longer or stay until dismissed.
- Long work shows progress and can be cancelled.

**Performance**
- Draw only on events, not on a timer (ratatui guidance); diff the buffer and write only the
  changed cells (ratatui does this).
- Synchronized output (DEC 2026) stops tearing; coalesce bursts of events into one draw.
- Keys feel instant: under about 16 ms key to paint. Never block the loop on I/O (gitui's
  async git is the model).
- Restore the terminal on exit and on panic (alternate screen, raw mode, mouse, cursor).

## 2. Gap analysis

"Polish lane" = the focus-border work in progress on this branch (see section 3, note).

| Practice | Neil today | Gap | Severity |
|---|---|---|---|
| Focus: two signals, colour-free | Title gets `▶`; every lane has the same `border`. Polish lane adds thick border, accent bold title, dim unfocused. | None after the polish lane. | High, in progress |
| Unfocused selection dimmer | `tree.rs`/`vlist.rs` paint `Selection` bg + bold in every lane, focused or not. | Three equal selection bars; the eye cannot rank them. | Medium |
| Selection without colour | Under `NO_COLOR` the bg is `Reset`, so the selected row is bold only. | Weak in lists where other rows are bold too. No reverse video. | High |
| Depth detection | `from_vars`: `NO_COLOR`, then `COLORTERM`, else 256. `TERM` is not read. | `Ansi16` exists but is never chosen (Linux console, `TERM=xterm`, old Terminal.app get 256-colour codes). | Medium |
| Light terminals | Runtime uses `Theme::default()` ("terminal", paints its own dark bg). The kit has `light` and 9 more; no switch reaches the user. | No light option; no way to keep the terminal's own background. | Medium |
| Colour is not the only carrier | Tone -> role map; lights are coloured glyphs. | Check that each state light has a distinct glyph, not only a colour. | Low |
| Contrast | Not measured. `muted` on `surface2` (dialogs, popups) is the risky pair. | No test guards the ratios. | Low |
| Borders and titles | Panes plain, overlays rounded `border_strong`: two styles, consistent. Titles hold only the name. | No count or position in titles. | Low |
| Footer hints | Per lane and per mode, shell keys pinned right, lane keys truncated left. | Key and label share one muted style; when cut, the tail is lost with no `…`/"? more" cue. | Medium |
| Which-key | Ctrl+K menu and `?` help. Sequences exist in `keymap.rs`. | No popup after a prefix key. Acceptable while there are few sequences. | Low |
| Vim + arrows | `j k`, arrows, `g G`, Home/End, PgUp/PgDn, `h l` in trees and lists. | `Ctrl+d`/`Ctrl+u` half page and `/` filter are missing in the lanes. `q` does not quit (Ctrl+Q does): fine, but say so in help. | Low |
| Modal use | Delete confirm, rename and move are inline modes in the Projects lane, shown as muted text; dialogs take all keys but Ctrl+Q. | The delete prompt is muted, same as hints: a destructive question looks like a tip. | Medium |
| Empty states | Each lane names the next key ("press n", "press a"). | Good. Details shows an internal `id:` with no explanation. | Low |
| Loading states | "Reading…" as text; `ui/spinner.rs` exists but is not used in the lanes. | Fine for a fast local Db. No cue when a session pane is starting. | Low |
| Error states | `lanes.status` is appended to the Projects lane as muted text. | Errors look like hints; not in `danger`; easy to miss; position is the lane bottom, not the footer. | Medium |
| 80x24 | `MIN_COLS` 80 x `MIN_ROWS`; plain message below. Lanes at 80: 18 + 24 + 38 cells. | Details gets 36 inner cells at 80; a terminal pane there is cramped. No "zoom the focused lane" key. | Medium |
| Scrolling | Window follows selection; wheel scrolls without moving it; PgUp/PgDn. | No scrollbar or `n/total`. No scroll margin. | Low |
| Mouse | Click focuses and selects; wheel; hit layers; popups block the pointer. | Shift+drag for native selection is not mentioned in help. | Low |
| Toasts | TTL 6 s, dedup with count, rate cap per 10 s window, "held" count. | Same TTL for errors and info. | Low |
| Performance | Draw on events, coalescing, DEC 2026, ratatui diff, 0.26 ms key to buffer, F12 perf overlay. | None. | - |

## 3. Ranked improvements

Value H/M/L, cost S/M/L (S = under 20 lines). Size = estimated effect on the binary.
`*` = cheap and high value: do these first.

Already covered by the lane in progress (do not redo): per-container focus borders on
lanes, dialogs, Ctrl+K menu, picker, terminal pane and settings. Focused = thick border,
accent bold title, `▶` marker. Unfocused = dim plain border, muted non-bold title. Works
under `NO_COLOR` through border weight and bold. All colours come from theme roles.

1. `*` **Reverse video for the selected row when depth is `None`.** In `tree.rs`, `vlist.rs`
   and `dlg_kit` `sel`: add `Modifier::REVERSED` when `Selection` resolves to `Reset`.
   Value H, cost S. Size: under 0.2 KB.
2. `*` **Dim the selection in unfocused lanes.** Pass "focused" to `Tree`; unfocused uses
   `Surface2` bg and no bold (under `NO_COLOR`: bold only, no reverse). One bool, one
   branch. Value H, cost S. Size: under 0.3 KB.
3. `*` **Errors and the delete prompt in their role.** `lanes.status` -> `text-danger` when
   it is an error; delete prompt -> `text-warning` and bold. Class strings only.
   Value H, cost S. Size: about 0.
4. `*` **Footer overflow cue.** When the lane hints are cut, end them with `…` (the
   `truncate` class may already do it; verify in a snapshot at 80 cols) and order each hint
   table most important first. Data order only. Value M, cost S. Size: 0.
5. `*` **Help text additions.** State in `?`: Shift+drag selects text with the mouse on,
   `NO_COLOR` is honoured, Ctrl+Q quits (not `q`). Strings only. Value M, cost S.
   Size: under 0.3 KB.
6. **`TERM`-based `Ansi16`.** In Neil (not the kit): if `COLORTERM` is unset and `TERM` is
   `linux`, or has no `256color`/`direct` in it, use `Ansi16`. Value M, cost S.
   Size: under 0.3 KB. Risk: some 256-capable terminals report plain `xterm`; limit the
   rule to `linux`, `vt100`, `ansi` and `dumb` if in doubt.
7. **Theme choice from config.** `theme = "light" | "dark" | "terminal" | ...` read at start
   through `Theme::by_name`; the tables are already linked for the snapshot themes (check
   with the size script: if `by_name` is only used in tests, release may gain up to about
   2 KB of palette data). No picker UI. Value M, cost S. Size: 0.2 to 2 KB.
8. **Position in the lane title.** `Activities 3/17` from data the view already has.
   Value M, cost S. Size: about 0.3 KB (one `format!`). Skip a scrollbar widget: ratatui's
   `Scrollbar` would add several KB.
9. **Zoom the focused lane** (`z` or `+`, as lazygit): when on, `widths` gives the focused
   lane the full row. Helps Details and terminals at 80x24. Value M, cost M.
   Size: about 0.5 KB.
10. **Longer TTL for error toasts** (12 s against 6 s). One `match`. Value L, cost S.
    Size: under 0.1 KB.
11. **Key and label in two styles in the footer** (key `fg`, label `muted`). Needs styled
    runs in place of one string per group. Value M, cost M. Size: 0.5 to 1 KB. Do it only
    if `ui/rich.rs` runs can be reused.
12. **`Ctrl+d`/`Ctrl+u` half page in `Tree` and `VList`.** Two match arms each. Value L,
    cost S. Size: about 0.2 KB.
13. **Scroll margin of one row** in `state.window`. Value L, cost S. Size: under 0.1 KB.
14. **Spinner where a session pane is starting.** `ui/spinner.rs` is already linked.
    Value L, cost S. Size: about 0.2 KB. It needs a tick while visible; keep draw-on-event
    otherwise.
15. **Contrast test.** A `#[cfg(test)]` check of the role pairs (fg/bg, muted/surface2,
    accent_fg/accent) for each shipped theme. Value L, cost S. Size: 0 (test only).
16. **Which-key popup for sequences.** Value L today, cost M. Size: 1 to 2 KB. Defer until
    there are more than a handful of sequences.
17. **`/` filter in lanes.** Value M, cost L. Size: 2 KB or more. Defer; Ctrl+K covers
    search for now.

Not recommended: ratatui `Scrollbar`, animated transitions, a theme picker screen, auto
detection of light or dark through OSC 11 (a terminal query with a timeout, 1 to 2 KB and
a start-up delay risk). Each costs size for little gain.

Budget: items 1 to 5 together are under 1 KB. Items 1 to 10 are about 3 to 5 KB, well inside
the 40 KB headroom. Measure each with the size script before merge.

## 4. Applied on `stage/tui2-polish`

| # | Decision |
|---|---|
| P1 | One theme module, `neil_tui::ui::theme`: `FOCUS`/`IDLE`/`MODAL` frame classes, `frame(on)`, `block()` for hand-drawn frames, `selected()` row style, `pick()`/`from_env()` palette. Views name roles or these, never colours. |
| P2 | Focus frame: thick accent border + bold accent title (+ `▶` in lane titles); idle: plain muted border + plain muted title. Applied to the three lanes, dialogs (`dlg_kit`, dialog card), popups (Ctrl+K menu, lists), cascivo `modal` (picker, settings pops), help, paste, settings lens (Sections/fields), session pane frame. Lanes go idle while a picker, menu, dialog or layer has the keys. The wizard/setup layers belong to `stage/tui2-setup` and were not touched. |
| P3 | The kit draws every border title accent-bold, so cascivo-tui 0.2.1 is vendored with one patch (`vendor/cascivo-tui/PATCH.md`): with an explicit `border-<role>` the title follows the border colour, bold only on heavy borders. No class used explicit border colours before: other frames are unchanged. Since cascivo-tui 0.3.0 the kit does this itself and the vendored copy is gone (14-cascivo-handoff.md). |
| P4 | No per-lane hue. The semantic roles would be overloaded (in `terminal`, accent = success = info = focus) and a private palette would need its own quantizer. One accent for focus, read the same in every theme and depth. |
| P5 | NO_COLOR: focus by border weight + bold title; selected rows add reverse video (item 1). 16 colours: `TERM` linux/vt100/vt220/ansi/`*-16color` without `COLORTERM` picks `Ansi16` (item 6). Light terminals: `COLORFGBG` background 7 or 9-15 picks the kit's `light` palette (cheap form of item 7; no OSC 11 query). |
| P6 | Not done (size/scope): dim selection in idle lanes (item 2), danger-styled lane status (item 3: `lanes.status` mixes results and errors), footer cues, zoom, which-key. |

Tests: `tests/lanes.rs` `focus_frame_follows_the_lane_and_dims_under_an_overlay` (corner glyph, title fg role and bold per lane for each focus, picker open, NO_COLOR, 16 colours; goldens `focus_picker_80x24`, `focus_nocolor_80x24`), `no_color_selection_is_reverse_video`, `ui::theme` unit test; existing style-aware goldens updated. Release binary: 20,930,800 → 20,936,560 B (gate 20,971,520).

## 5. The input rule (text fields own typed keys)

Rule: while any text field has the keyboard, every printable character goes to that field.
This covers `Shift` variants, non-ASCII text (`ä é €`) and paste. Fields include pickers with
a filter, name and rename edits, the prompt and reply fields, the command menu, settings
fields, the wizard, lens filters and the terminal find bar. Only these keys can be shortcuts
in a field: `Esc`, `Enter`, `Tab`/`Shift+Tab`, the arrows, `Backspace`/`Delete`,
`Home`/`End`, and `Ctrl` or `Alt` chords. No letter, digit, `Space`, `/`, `?`, `.` or `q` is
a shortcut there. Lists in a field use the arrows, not `j`/`k`.

Where it lives:
- `views::types(k)` is the predicate for a typed key (a character without `Ctrl`, `Alt` or
  meta).
- `Program::text_key` runs first in `Core::key`, before any widget, modal, keymap or shell
  shortcut. The app sends typed keys straight to the field of its own state there (for
  example, the lanes picker filter, whose list widget would eat `g`, `G`, `j` and `k`).
- `Program::typing` tells the loop that a field has the keyboard. A paste that no field
  handler takes is then typed into the field, one line, at most 512 characters.
- `views::typing(app)` (a stage or hub-lens field) gates the shell's own plain-key toggles
  (`0`).
- Typed text is never parsed as a chord string. `+` and `ä` are keys, not chord syntax.

The one exception is a list whose items cannot contain the key. In the lanes picker,
`Space` marks while the filter is empty. In the local-session repository filter, `Space`
always marks (repository names have no spaces).

Test: `crates/neil-tui/tests/typing.rs` opens each input, types all printable ASCII plus
`äé€` key by key, and asserts the stored value. It then does the same with a paste. A new
text field gets a row in that table.
