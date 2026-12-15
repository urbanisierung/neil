# 21 — Copy in terminal panes (lane tui21-copy)

## Bug

"In terminals it is not possible to copy anything. I can mark something, but the right
mouse click does not open anything."

## Root cause

Two gaps in `crates/neil-tui/src/term/mod.rs`, both in `mouse()`:

1. **A selection was drawn but never copied.** The drag built `View::sel` and painted it
   reversed, but the release (`MouseEventKind::Up`) only finished the drag. Copy ran only on
   `Ctrl+g c` / `Ctrl+Shift+C` (`Act::Copy` → `Msg::Copy`), and no hint on screen named that
   key.
2. **The right button was swallowed.** `raw_mouse` claims every mouse event over a pane (so
   the PTY gets full fidelity). In `mouse()` a right press fell into the catch-all `_` arm,
   which forwards to the application only when it asked for the mouse, and else does nothing.
   The event never reached Neil's normal click routing either, so no menu could open.

The OSC 52 path itself (`select::osc52`, `Fx::emit`, written by the loop) was fine.

## What changed

- **Copy on selection end** (xterm style): the release of a non-empty drag, double click
  (word) or triple click (line) runs `Msg::Copy`. A plain click copies nothing.
- **Copy targets**: OSC 52 to the outer terminal (always), plus the system clipboard helper
  (`neil_ui::clip::copy_wait`: wl-copy, xclip, xsel, pbcopy) on a job thread when the session
  is not over SSH (`SSH_CONNECTION` / `SSH_TTY` unset). Nothing runs on the UI thread; a
  missing helper is silent because OSC 52 already went out.
- **Toast** `Copied N chars` (kit toast, success) and the strip note `Copied N characters`.
- **Context menu** (`term/menu.rs`): right click on a pane opens the kit's `context_menu`
  with Copy, Paste, Select all, Clear selection. Arrows / `j` `k` move, Enter runs, Esc or a
  press outside closes. Focus goes to the list (`context-menu`) and back to the pane after.
  While it is open, `App::text_key` and `App::key` drop keys the list does not take, so
  nothing reaches the PTY.
  - Paste reads the system clipboard on a job (`clip::paste`) and writes it as a paste
    (bracketed when the app asked). `Ctrl+Shift+V` (kitty protocol) does the same now.
  - Select all selects every line (history and screen); its copy reads the host's history
    off the loop (`Cmd::Tail`) when the selection starts above the frame.
- **Hints**: the strip shows `Selected · Ctrl+Shift+C or Ctrl+g c copy · right-click menu ·
  Shift+drag over mouse apps` while a selection is up; the live hint now names `Ctrl+g c copy`
  and `right-click menu`.
- **Mouse apps**: when the app enabled mouse reporting, a right press goes to the app;
  `Shift`+right press opens Neil's menu and `Shift`+drag selects (unchanged in
  `input::mouse`, now covered by an integration test).
- Selection → text is unchanged (`select::text`): line coordinates count from the oldest
  history line, wide glyphs are never split, soft-wrapped rows are joined (heuristic: last
  cell used and the selection goes on), trailing blanks are trimmed. Existing unit tests in
  `select.rs` cover it.

Tests: `tests/term_session.rs` — `the_end_of_a_drag_copies_and_toasts`,
`right_click_menu_runs_by_key_and_by_click`,
`mouse_apps_get_the_right_click_and_shift_drag_still_selects`.

## Verify on a real terminal

1. Open a session pane, drag over text: the toast says `Copied N chars`; paste in another
   app. Double click a word, triple click a line: each copies.
2. Right click: the menu opens at the pointer. Try each entry with the keyboard and the mouse.
   Esc closes it; typed keys do not reach the shell while it is open.
3. Run `htop` or `vim` with `set mouse=a`: a plain right click goes to the app; `Shift`+right
   click opens the menu, `Shift`+drag selects.
4. Over SSH (no local helper): copy still works via OSC 52 where the terminal allows it.

OSC 52 support (write): kitty, WezTerm, Alacritty, foot, iTerm2 (enable "Applications in
terminal may access clipboard"), Windows Terminal, Ghostty, xterm (`allowWindowOps` /
`disallowedWindowOps` must allow it), tmux with `set -g set-clipboard on` (and an outer
terminal that supports it). GNOME Terminal / VTE and macOS Terminal.app ignore OSC 52: there
the native helper fallback is what copies (local sessions only). Very long copies are cut at
`OSC52_MAX` bytes on a char boundary.

Known limit: a drag selection whose start scrolls out of the frame while the button is held
copies only the part still in the frame (Select all reads the full history).

## Upstream issue text

> **cascivo-tui: `context_menu` mouse handling needs the kit's own event loop**
>
> `context_menu` handles clicks through `Node::on_mouse` and the list's own mouse handling.
> Apps that run their own loop and dispatch keys with `dispatch()` (keys work: the trap and
> the list's `on_key`) have no public way to route a mouse event to an overlay node: there is
> `handle_mouse_in` for a leaf, but no "route this mouse event through the tree from the root
> with the rects of the last render". Neil maps clicks to rows itself from the box geometry
> (`width`, `1 + index`). Please expose a tree-level mouse dispatch (like `dispatch` for keys),
> or let `context_menu` return its laid-out row rects.
