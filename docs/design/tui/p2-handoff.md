# TUI phase 2: the terminal pane (2026-12-10)

Lane S2 of [`03-plan.md`](03-plan.md), tasks 2.1-2.6, branch `stage/tui-p2`.
Read [`p0-handoff.md`](p0-handoff.md) first.

## What exists

| Need | Use |
|---|---|
| Show a terminal | `term::view(app, &TermKey) -> Option<Node>`: a growing leaf. `TermKey { session, tab: Tab::Agent \| Tab::Shell(n) }` |
| Show a session (tabs, strip, terminal) | `views::stage::session::pane(app, &id, border)`; the Stage's session panes use it (Focus always; Triage when `t` shows the terminal or it has the keyboard). `SMsg::Open(id)` shows a session as a pane of its own (tests, bench) |
| Start reading a terminal | `term::Msg::Watch(key, HostRef)`; hosts: `term::host::Session` (orchestrator PTY), `term::host::Engine::shell` (local `$SHELL`), `Engine::test` (tests) |
| Terminal focus | follows the reducer's `Mode::Terminal` (`Alt+Enter`, `Alt+T` = new shell), or a click; `term::Msg::Enter(key)` / `Leave` (which also leaves the reducer's mode). In focus `term::intercept` takes every key before the reducer except `Ctrl+q` |
| Shells | the reducer's `Cmd::Local` (`shells::open`, close, close all) reach `term::local` from `drive::run`; the pane shows the reducer's selected tab |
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

- `app.rs`: `App.term`, `Jobs::wake`, the feed start in `App::live`, `term::sync` after each
  update, `term::intercept` in `intercept`, `raw_mouse`, `paste`, `key_latency`, shells
  stopped after the loop, `Deferred` writer and probe stats.
- `rt/loop_.rs`: `Fx::emit`, `Core::emitted`, `Program::raw_mouse`, `Core::term_frames` (probe).
- `views/mod.rs`: one line (full screen); `views/stage/mod.rs`: the 2.5 slot in `body` and one
  line in `view` (`SMsg::Open`); `views/stage/drive.rs`: `Cmd::Local` to `term::local`.
- `apps/neil-desktop/src/hub/shell_history.rs`: a test asserted the wrong row count (it ran
  once p4b built `hub/` without `gui`).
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

For each of `claude`, `opencode`, `vim`, `htop`, `less` in a shell tab (`Alt+Enter` on a
session, `Ctrl+g s`, run it): screen correct; arrows, `Esc`, `Ctrl+C`, `Tab` reach it; resize the host
terminal and it redraws; wheel scrolls it when it uses the mouse (`htop`, `vim` with
`mouse=a`) and Neil's history otherwise; `Shift`+drag selects, `Ctrl+g c` copies; `Ctrl+g z`
full screen and back; `Ctrl+g Esc` leaves; `Ctrl+Q` quits and the shell ends.

Done here (Linux, PTY script): `vim`, `less`, `top`, `claude --version` open, take keys and
quit; the shell works after them; `Ctrl+Q` exits with the shell ended. `htop` and `opencode`
are not installed in this container; interactive `claude` needs a login. macOS: not run.

## Numbers (200x60, PTY probe, this container)

flood frame p99 1.2-1.5 ms (budget 2), output-to-frame p50 9.6 ms (10; it is the loop's 8 ms
draw pacing), echo p50 1.2 ms vs the PTY's 1.7 ms (budget: +8 ms), bench `term_flood_frame`
0.36 ms. Size: the lane adds ~170 KB (20,917,640 B before the stage/tui merge).
