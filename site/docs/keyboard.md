# Keyboard reference

Every action in Neil has a key. You do not need to memorize them: the action row shows the keys that work right now, `.` lists the keys of the object in front of you, `?` opens help, and `Ctrl+K` (or `,` or `Ctrl+P`) opens the menu with every action and every session by name. The menu never offers answers, because a prompt is answered on its card where you can read the question.

The complete tables, generated from the key registry, are in [UX design](../../docs/UX.md#keys-with-no-object-in-focus) and [Keys per view](../../docs/UX.md#keys-per-view). Every key can be rebound with `[[bind]]` in `neil.toml` (see the [config reference](../../docs/CONFIG.md)). Every action has a key that works in a terminal without the kitty keyboard protocol; with the protocol on, more chords work.

## The lanes

The main screen has three lanes: Projects, Activities, Details. The same key means the same in each (outside terminal focus). See [Lanes](../../docs/LANES.md).

| Key | Action |
|---|---|
| `Tab` / `Shift+Tab`, `h j k l`, arrows | Focus and move |
| `Enter` | Open, show, or type in the terminal |
| `o` / `O` | Open in the browser / open the failing check of a PR |
| `/` | Find across all projects (in terminal focus: find in the scrollback) |
| `g` | Next row that needs you, across projects |
| `a` then `l` `o` `c` `t` `p` `w` `s` `k` `q` | Add an activity: local, opencode, cloud, terminal, PR watch, command watch, subscription, discovered, quick session |
| `L` `Q` `S` | Local session, quick session, subscriptions |
| `n` `N` `r` `d` `m` `x` `u` `c` | Project and activity edits |
| `.` | Keys of this row |
| `@` / `Ctrl+V` | Attach a file / a clipboard image to the selected local session |
| `G` | Grant: allow the waiting session's MCP call for a while |
| `z` | Zoom the focused lane |
| `?` / `F1` | Help (`F1` also inside dialogs) |
| `Esc` | Clear, else close, else leave the lane |
| `Ctrl+S` | Commit: accept a confirm, send a field |
| `Ctrl+g` then `Esc` / `@` / `v` | In the terminal: leave / attach a file / attach an image |
| `Ctrl+K`, `Ctrl+Q` | Menu, quit |

`Ctrl+S` is the commit key everywhere. The older chords still work. Change it with `keys.commit` in `neil.toml`.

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
| `i` | Reply with a line (`Ctrl+S` sends) |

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
