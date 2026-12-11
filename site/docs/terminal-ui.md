# Terminal UI

`neil` is mission control for your Claude Code sessions, cloud and local, in the terminal you start it from. It is built for one person supervising several sessions while doing other work.

Start it with `neil`, or try it with `neil demo` (invented data, `acme/widgets`). See [Install and update](install.md). It needs a terminal of at least 80 by 24 cells.

## The three lanes

The main screen has three lanes: **Projects**, **Activities** and **Details**. Select a project, see what belongs to it, and read or drive the selected activity. `Tab` moves between lanes, `z` zooms one, `?` shows the keys of the focused lane. The footer always lists the keys that work now.

Under 100 columns you see one lane at a time and the others open as overlays. From 100 columns all three lanes show. The full guide, with the status glyphs, is [Lanes](../../docs/LANES.md).

Red is the only loud colour. A row that needs you starts with `!`, is bold and sorts first. `g` jumps to the next one across all projects.

## Add an activity

Press `a`, then a letter: `l` local session, `o` opencode, `c` cloud, `t` terminal, `p` watch a PR, `w` watch a command, `s` subscription, `k` pick a discovered session, `q` quick session from a profile. Two keys start any kind.

## Find

`/` searches every project at once. Type a few characters, press `Enter`, and Neil jumps to the activity, branch or PR, unfolding what hides it. `Esc` restores the screen. See [Lanes](../../docs/LANES.md#find).

## The Stage and lenses

The classic Stage (the Line, Triage, up to three panes) and the full-screen lenses stay available from `Ctrl+K`. A lens is a full list. `Alt+G` Queue, `Alt+S` Sessions, `Alt+R` PRs, `Alt+O` Workflows, `Alt+F` Feed, `Alt+L` Ledger, `Alt+D` Diary, `Ctrl+,` Settings. `Esc` goes back.

## Marks

State is shown by shape as well as colour, so it survives colour-blindness and `NO_COLOR`.

| State | Mark |
|---|---|
| needs you | `!` and a filled mark, red |
| stalled | `‖`, yellow |
| working | `▶`, green |
| merged | `●`, purple |
| done | `✓` |
| idle | `◦`, grey |

The full glyph tables for PRs, sessions and command watches are in [Lanes](../../docs/LANES.md#status-at-a-glance).

## Answering

For a session that needs you, the question and its options are shown on the card. `y` and `n` select yes or no, `1` to `9` select a numbered option, and `Enter` sends only what is drawn as selected. `i` replies with a line; `Ctrl+S` sends it. If the terminal moved on, the card says so and offers a reply only. A stray letter locks the pane until `Esc`, so nothing is sent by accident. A confirm is accepted only with `Ctrl+S`; any other key cancels and says so.

## New sessions

Press `a` `l`, `L`, or `Ctrl+N`. A dialog lists the fields: **Repository**, **Where**, **Agent** (only when more than one agent is installed), **Directory** and **Prompt**.

- `Enter` takes the field and moves on; on the prompt it starts the session. `Ctrl+S` starts now with the default of every field still open.
- `Tab` and the arrows move through the choices. `Esc` closes the dialog and starts nothing.
- **Prompt** takes several lines: `Shift+Enter` breaks a line.

`Q` starts a quick session from a profile in two keys. With a local session selected, `@` attaches a file and `Ctrl+V` an image. `G` grants a waiting session's MCP call for a limited time. See [Lanes](../../docs/LANES.md#grants).

## The session terminal

`Enter` on a session shows its terminal and gives it the keyboard: every key goes to the session, except `Ctrl+Q` (quit) and `Ctrl+g`, a prefix whose next key is Neil's. `Ctrl+g` then `Esc` leaves the terminal, `@` attaches a file, `v` an image. `Alt+T` opens a plain shell beside the agent. There is no tmux; Neil draws the terminal itself.

## Why is it in this state

Press `w`. You see the timeline and the rule trace: which rule put the session in this state. On the command line: `neil explain <SESSION_ID>`.

## Housekeeping

Pin, mute, snooze and note an item from its keys (`.` lists them). Mark several with `Space` and act on all of them at once. Archive with `x` and undo with `Ctrl+Z`. The kinds of housekeeping you may use are set by `overlay.allow` in your config.

## Menu and help

`Ctrl+K` opens the menu: a find field, and every action with its key. `.` lists the keys of the row in front of you, `?` is help and `F1` is "how do I..." (also inside dialogs). `Ctrl+T` switches between light and dark.

## Deep links

`neil open <link>` shows a session, a pull request or a lens in the running Neil. See [Deep links](../../docs/DEEPLINKS.md).

See all keys in the [keyboard reference](keyboard.md). The design notes are in [docs/UX.md](../../docs/UX.md).
