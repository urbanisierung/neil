# TUI phase 2: the terminal pane (2026-12-10)

Lane S2 of [`03-plan.md`](03-plan.md), tasks 2.1-2.6, branch `stage/tui-p2`.
Read [`p0-handoff.md`](p0-handoff.md) first.

## What exists

| Need | Use |
|---|---|
| Show a terminal | `term::view(app, &TermKey) -> Option<Node>`: a growing leaf. `TermKey { session, tab: Tab::Agent \| Tab::Shell(n) }` |
| Show a session (tabs, strip, terminal) | `views::stage::session::view(app) -> Option<Node>` for the open session; `SMsg::Open(id)` / `SMsg::Close` (inside `term::Msg::Session`) |
| Start reading a terminal | `term::Msg::Watch(key, HostRef)`; hosts: `term::host::Session` (orchestrator PTY), `term::host::Engine::shell` (local `$SHELL`), `Engine::test` (tests) |
| Terminal focus | `term::Msg::Enter(key)` / `Leave`; `app.term.live(&key)`. In focus every key goes to the PTY except `Ctrl+q` and the `Ctrl+g` prefix |
| Acts the Stage owns | `Ctrl+g l` (look), `Ctrl+g n` (not now) and the kitty `Ctrl+Shift+L/N` land in `app.term.act` as `(TermKey, input::Act)`; 1.2/1.4 read and clear it |
| Full screen | `term::Msg::Full(Some(key))` (`Ctrl+g z`); `views::view` then shows only the terminal |
| Copy | `Fx::emit` carries OSC 52 bytes; the loop writes them before the next frame (`Core::emitted` in tests) |
| Raw mouse | `Program::raw_mouse(ev, under, now)`: terminal panes see presses, drags and releases before Neil's click resolution |

Keys in terminal focus (`term::input`): `Ctrl+g` then `Esc`/`t` leave, `g` a literal `Ctrl+g`, `Space`
menu, `l` look, `n` not now, `c` copy, `v` paste hint, `z` full screen, `/` find, `PgUp`/`PgDn`
history, `[`/`]` tabs, `s` new shell. Outside focus on a pane: `Enter` enters, `Shift+PgUp/PgDn`
history, `End` live, `/` find. Mouse: forwarded (SGR or legacy) when the application asked and
`Shift` is not held; otherwise drag selects, double click a word, triple click a line, wheel
scrolls history.

## How it runs

- `term::feed` (a task on the app runtime) owns every host. The loop only sends commands; it
  never locks a terminal (H3). A terminal's next frame is read only after the loop applied the
  last one (ack) and at least 8 ms after it: a flood costs one grid read per drawn frame.
  Output wakes it (`activity::output_ready`); idle terminals are not polled (1 s fallback).
- The PTY follows the pane's size only while the pane has terminal focus or is full screen
  (an act of the person, as GUI rule I14), 50 ms after the last change.
- Local shells end when Neil quits (D3 as in the GUI).

## Shared files touched

- `app.rs`: `App.term`, `FleetRow.id`, `Jobs::{handle, wake}`, the feed start in `App::live`,
  `Enter`/`Esc` on the Stage open/close the session pane (1.4 replaces), `raw_mouse`, `paste`,
  tab clicks in `mouse`, shells stopped after the loop, probe stats.
- `rt/loop_.rs`: `Fx::emit`, `Core::emitted`, `Program::raw_mouse`, `Core::term_frames` (probe).
- `views/mod.rs`: one line (full screen); `views/stage/mod.rs`: one line (session pane while
  open; 1.4 embeds `session::view` in its panes instead).
- `Cargo.toml` of `neil-tui`: workspace crates `neil-vt`, `neil-backend`, `neil-orchestrator`;
  tokio `macros`; dev: proptest, tokio `rt-multi-thread`. No new third-party crate.
- `scripts/tui_probe.py`: terminal phase (shell tab, typing echo, `seq` flood).

## Deviations

- Full-screen hand-over is the terminal pane on the whole screen, not a raw pass-through: the
  orchestrator's pump owns a session's output, so bytes cannot reach the host terminal
  unparsed. Image protocols (kitty graphics, sixel) stay out of scope (plan sec. 10).
- History search: find in scrollback (`/`) is done; the shell command history list needs the
  hub's `shell_history` hook, which is `None` in the TUI until 4.4 ungates it.
- Inner cursor shapes (DECSCUSR) are not forwarded; the pane uses a block cursor.

## G2 manual checklist (Linux and macOS, demo repo)

For each of `claude`, `opencode`, `vim`, `htop`, `less` in a shell tab (`Enter`, `Enter`,
`Ctrl+g s`, run it): screen correct; arrows, `Esc`, `Ctrl+C`, `Tab` reach it; resize the host
terminal and it redraws; wheel scrolls it when it uses the mouse (`htop`, `vim` with
`mouse=a`) and Neil's history otherwise; `Shift`+drag selects, `Ctrl+g c` copies; `Ctrl+g z`
full screen and back; `Ctrl+g Esc` leaves; `Ctrl+Q` quits and the shell ends.
