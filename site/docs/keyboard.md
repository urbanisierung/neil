# Keyboard reference

Every action in Neil has a key. You do not need to memorize them: the action row shows the keys that work right now, `.` lists the keys of the object in front of you, `?` opens help, and `Ctrl+K` (or `,` or `Ctrl+P`) opens the menu with every action and every session by name. The menu never offers answers, because a prompt is answered on its card where you can read the question.

The complete tables, generated from the key registry, are in [UX design](../../docs/UX.md#keys-with-no-object-in-focus) and [Keys per view](../../docs/UX.md#keys-per-view). Every key can be rebound with `[[bind]]` in `neil.toml` (see the [config reference](../../docs/CONFIG.md)). Every action has a key that works in a terminal without the kitty keyboard protocol; with the protocol on, more chords work.

## Move and triage

| Key | Action |
|---|---|
| `Down` | Next item that needs you |
| `Alt+G` | Queue: everything that waits, longest first |
| `1` to `8` | Lenses: queue, sessions, PRs, workflows, feed, ledger, diary, settings |
| `Alt+S` `Alt+R` `Alt+O` `Alt+F` `Alt+L` `Alt+D` · `Ctrl+,` | The same lenses by letter |
| `Tab` / `Shift+Tab` | Next / previous pane |
| `Alt+V` / `Alt+C` | Split the stage / close the pane |
| `/` | Find inside the pane or lens |
| `Esc` | Back one layer |

## Answer

| Key | Action |
|---|---|
| `y` / `n` | Yes / no, for a y/n prompt |
| `1` to `9` | Pick option N of a numbered menu |
| `Enter` | Send what is drawn as selected |
| `i` | Reply with a line (`Ctrl+Enter` sends) |

Answer keys only go to a prompt that is pending on the live screen. If the terminal moved on, Neil sends nothing and says why. A stray letter locks the pane ("Keys are off") until `Esc`.

## Sessions

| Key | Action |
|---|---|
| `Ctrl+N` | New session (dialog) |
| `f` | Follow up on an ended session, same repo |
| `o` | Open the PR or the session elsewhere |
| `a` | Archive (asks first) |
| `Shift+X` | Terminate a running session (asks first) |
| `Ctrl+Z` | Take back the last act |
| `w` | Why is the session in this state (rule trace and timeline) |
| `[` / `]` | Page the facts column |

## Housekeeping

Snooze, pin and mute are `Shift+Down`, `Shift+Up` and `Shift+Right` on a queue item or session; `e` adds a note. `Space` marks a row, `Shift+J` and `Shift+K` extend the marks, `Esc` clears them. With marks set, `a` acts on all marked rows after a confirm that lists them. `.` lists the keys that apply.

## The session terminal

| Key | Action |
|---|---|
| `t` | Show the terminal in the pane |
| `Alt+Enter` | Type in it: every key goes to the session |
| `Alt+T` | New shell beside the agent |
| `Ctrl+g` then `Esc` | Leave the terminal (`Ctrl+g` is the prefix; `Ctrl+g` `Ctrl+g` sends one `Ctrl+g`) |
| `Ctrl+g` then `/`, `PgUp`, `PgDn` | Find in the history, scroll it |
| `Ctrl+g` then `c`, `v` | Copy, paste |
| `Ctrl+Q` | Quit Neil from anywhere |

## Other

| Key | Action |
|---|---|
| `Ctrl+T` | Light / dark theme |
| `Shift+P` | Switch profile |
| `F1` | How do I... |

Theme and order are remembered between runs.
