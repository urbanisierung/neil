# Desktop app

The desktop app is mission control for your Claude Code cloud sessions, built for one person supervising several of them while doing other work.

Start it with `neil` (a build with the `gui` feature), or try it with `neil demo`. See [Install and update](install.md).

## The Stage

The Line at the top counts what waits for you and names what is next. Under it, Triage shows the oldest item that waits: the question with its answer keys, what the session did, the files it changed, its facts and what is up next.

![Triage: the oldest ask on the stage](../../docs/screenshots/302-stage-triage-ask.png)

Red is the only loud colour. A session is always selected, so `y`, `n` and `i` work without a first keystroke.

## Six views

The window has six views, shown as tabs at the top. Switch with `Ctrl+1` to `Ctrl+6`, or with `Tab` and `Shift+Tab`. `Ctrl+,` opens Settings.

| View | Shows |
|---|---|
| Sessions | The fleet, as described here |
| PRs | Your pull requests, Neil's, and those that wait for your review |
| Feed | Events your subscriptions recorded |
| Ledger | What sessions cost, by day, session, model or repository |
| Diary | Sessions by week or topic, with summaries and learnings |
| Settings | The config file, edited in place |

![The Ledger lens (Alt+L)](../../docs/screenshots/126-ledger-days.png)

Each view uses the same three panes. Try them with `neil demo`: it fills every view with invented data.

## Traffic lights

Lights differ by shape as well as colour.

| Light | Meaning | Dot |
|---|---|---|
| red | Needs you: a decision is pending or checks failed | solid, with a "needs you" tag |
| blue | A review or info is waiting | solid |
| yellow | Stalled | solid |
| green | Working | solid |
| pending | Spawning or queued | hollow ring, violet |
| grey | Done | hollow ring, grey |
| unknown | Lost contact | ring with muted fill |

The pills in the top bar count sessions per light. Click one to jump.

## Inbox

Press `Shift+I`. The inbox lists everything that needs you, longest waiting first. Each row shows the repo, the wait, and the question. The highlighted row also shows the last lines of the terminal above the prompt. Answer with a key and Neil moves to the next one. `s` skips, `z` snoozes for an hour.

The Queue lens (`Alt+G`) lists everything that waits, in rank order, with why each item is here.

![Queue lens](../../docs/screenshots/318-stage-lens-queue.png)

## Decision card

For a session that needs you, the question and its options are shown above the terminal. Buttons do the same as the keys. For a numbered menu, each option shows its number. If the terminal moved on, the card says so and offers a reply only.

## New sessions

Press `Ctrl+K` (or use the palette, or the empty fleet's button). A dialog opens in the middle of the window over a dimmed backdrop. It lists every field at once: **Repository**, **Where** (`local` or `cloud`), **Agent** (only when opencode is installed and the session is local), **Directory** (local sessions; optional) and **Prompt**. The open field is highlighted; the others show what they hold or the default they would take.

- `Enter` takes the field and moves on; on the prompt it starts the session. `Ctrl+Enter` starts now with the default of every field still open (it stops at the first field that needs typing, and says which).
- `↑`/`↓`/`Tab` move through the choices. `Backspace` on an empty field goes back one field. `Esc` closes the dialog and starts nothing.
- **Directory**: empty means the repository's checkout. With nothing typed it lists recent folders; type a path (`~/code/ap`) to browse the folders under it, and press `→` to open the highlighted folder.
- **Prompt** takes several lines: `Shift+Enter` breaks a line.
- With several profiles, the header says who the session runs as; `Alt+P` switches (the fields start over, because profiles allow different things).
- The dialog says what is wrong under the open field (no match for the repo, a path that is not a folder, an empty or too long prompt); `Enter` refuses with the same words.

When a session ends, its pane shows the PR state and the next steps: `o` open the PR, `f` follow up in the same repo, `a` archive.

In the Sessions lens (`Alt+S`) an ended session says how it ended and lists the next steps.

![Sessions lens: an ended session with its next steps](../../docs/screenshots/373-stage-terminal-ended.png)

## Inspector and PR flow

Each PR card shows the stage on your configured review flow, problem tags such as "checks failed", and its age. A quiet line of tags shows what your repo policy allows, for example `comment` or `auto-merge`. These tags are display only. Press `o` to open the PR.

## Why is it in this state

Press `w`. You see the timeline and the rule trace: which rule put the session in this state. The same information is available on the command line with `neil explain <SESSION_ID>`.

On the stage, `w` shows why the item is here: its place in the queue and the rule that put it there.

![Why it is here](../../docs/screenshots/20-why.png)

## Housekeeping

Pin, mute, snooze and note a session with `p`, `m`, `z` and `e`. Mark several with `Space` and act on all of them at once. Archive with `a` and undo with `Ctrl+Z`. Archived sessions are in their own drawer (`Ctrl+Shift+A`). The kinds of housekeeping you may use are set by `overlay.allow` in your config.

## Command palette

`Ctrl+P` opens a fuzzy list of every action and every session by name.

`,` (or `Ctrl+P`) opens the menu: a find field, the item that waits, and every action with its key.

![The menu](../../docs/screenshots/312-stage-menu-band.png)

## Themes, zoom and small windows

`Ctrl+T` switches between light and dark.

![Light theme](../../docs/screenshots/366-stage-triage-light.png)

`Ctrl+=`, `Ctrl+-` and `Ctrl+0` zoom. The layout adapts to the window: below 1100 px the inspector is hidden, and below 760 px the fleet narrows and hints shrink. The minimum window is 480 by 320.

See all keys in the [keyboard reference](keyboard.md). The design notes are in [docs/UX.md](../../docs/UX.md).
