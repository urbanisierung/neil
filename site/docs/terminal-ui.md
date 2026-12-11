# Terminal UI

`neil` is mission control for your Claude Code cloud sessions, in the terminal you start it from. It is built for one person supervising several sessions while doing other work.

Start it with `neil`, or try it with `neil demo`. See [Install and update](install.md). It needs a terminal of at least 80 by 24 cells.

## The Stage

The Line at the top is one row. It counts what waits for you and names what is next. Under it, Triage shows the oldest item that waits: the question with its answer keys, what the session did, its facts and what is up next.

Red is the only loud colour. A session is always selected, so `y`, `n` and `i` work without a first keystroke. `Down` goes to the next item.

The layout follows the terminal width. Under 100 columns you see one pane and the side columns open as overlays. From 100 columns the fleet column stays, from 140 the facts column too, and from 200 columns up to three panes sit side by side (`Alt+V` splits, `Alt+C` closes, `Tab` moves).

## Lenses

A lens is a full list. Open one with its key, or `1` to `8`. `Esc` goes back.

| Key | Lens | Shows |
|---|---|---|
| `Alt+G` | Queue | Everything that waits, in rank order, with why each item is here |
| `Alt+S` | Sessions | The fleet: what needs you first, then your groups and one group per repository |
| `Alt+R` | PRs | Your pull requests, Neil's, and those that wait for your review |
| `Alt+O` | Workflows | Scheduled and manual workflows and their runs |
| `Alt+F` | Feed | Events your subscriptions recorded |
| `Alt+L` | Ledger | What sessions cost, by day, session, model or repository |
| `Alt+D` | Diary | Sessions by week or topic, with summaries and learnings |
| `Ctrl+,` | Settings | The config file, edited in place |

`neil demo` fills every lens with invented data.

## Marks

State is shown by shape as well as colour, so it survives colour-blindness.

| State | Mark | Colour |
|---|---|---|
| needs you | filled square | red |
| stuck | hollow square | yellow |
| moving | filled dot | green |
| review | two bars | teal |
| quiet | ring | grey |
| pending | two posts | violet |

## Answering

For a session that needs you, the question and its options are shown on the card. `y` and `n` select yes or no, `1` to `9` select a numbered option, and `Enter` sends only what is drawn as selected. `i` replies with a line. If the terminal moved on, the card says so and offers a reply only. A stray letter locks the pane until `Esc`, so nothing is sent by accident.

## New sessions

Press `Ctrl+N` (or `Ctrl+K` and type "new"). A dialog lists every field at once: **Repository**, **Where** (`local` or `cloud`), **Agent** (only when opencode is installed and the session is local), **Directory** (local sessions; optional) and **Prompt**.

- `Enter` takes the field and moves on; on the prompt it starts the session. `Ctrl+Enter` starts now with the default of every field still open.
- `Tab` and the arrows move through the choices. `Esc` closes the dialog and starts nothing.
- **Prompt** takes several lines: `Shift+Enter` breaks a line.

When a session ends, its pane shows the PR state and the next steps: `o` open the PR, `f` follow up in the same repo, `a` archive.

## The session terminal

`t` shows the session's terminal in the pane. `Alt+Enter` gives the keyboard to it: every key then goes to the session, except `Ctrl+Q` (quit) and `Ctrl+g`, a prefix whose next key is Neil's. `Ctrl+g` then `Esc` leaves the terminal. `Alt+T` opens a plain shell beside the agent. There is no tmux; Neil draws the terminal itself.

## Why is it in this state

Press `w`. You see the timeline and the rule trace: which rule put the session in this state. The same information is on the command line as `neil explain <SESSION_ID>`.

## Housekeeping

Pin, mute, snooze and note a session from the object's keys (`.` lists them). Mark several with `Space` and act on all of them at once. Archive with `a` and undo with `Ctrl+Z`. The kinds of housekeeping you may use are set by `overlay.allow` in your config.

## Menu and help

`,`, `Ctrl+K` or `Ctrl+P` opens the menu: a find field, the item that waits, and every action with its key. `.` lists the keys of the object in front of you, `?` is help and `F1` is "how do I...". `Ctrl+T` switches between light and dark.

## Deep links

`neil open <link>` shows a session, a pull request or a lens in the running Neil. When none runs and you are in a terminal, it starts the terminal UI there and shows the link; without a terminal, or with `--no-start`, it leaves the link for 5 minutes and exits 1. Neil registers no launcher or URL handler. See [Deep links](../../docs/DEEPLINKS.md).

See all keys in the [keyboard reference](keyboard.md). The design notes are in [docs/UX.md](../../docs/UX.md).
