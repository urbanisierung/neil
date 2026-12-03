# Keyboard reference

Every action in Neil has a key, and this page lists them all.

You do not need to memorize them. The footer shows the keys that work right now. Press `?` for help. Type in the help overlay to search keys and labels. Press `Ctrl+P` for the command palette: every action and every session by name. The palette never offers answers, because a prompt is answered on its card where you can read the question.

The footer badge names the mode: `NORMAL` (keys are actions), `INPUT` or `WIZARD` (keys are text; `WIZARD` is the new-session dialog), or the help overlay.

## Move and triage

| Key | Action |
|---|---|
| `j` / `k` | Move down / up |
| `g` | Jump to the next session that needs you |
| `Shift+I` | Open the inbox |
| `Shift+A` | Answer and go to the next session, everywhere |
| `/` | Filter by title, repo or state (`Enter` keeps, `Esc` clears) |
| `u` | Unread only |
| `h` / `l` | Fold / unfold a session's children |
| `c` | Fold or unfold a group |
| `s` | Order by name (rows stop moving) |

In the inbox: `s` skips, `z` snoozes the highlighted session for 1 hour, `Ctrl+Y` copies the question.

## Answer

| Key | Action |
|---|---|
| `y` / `n` | Yes / no, for a y/n prompt |
| `Enter` | Confirm |
| `1` to `9` | Pick option N of a numbered menu (sent alone, without Enter) |
| `i` | Send a line to the session |

Answer keys only go to a prompt that is pending on the live screen. If the terminal moved on, or you are looking at scrollback, Neil sends nothing and says why. After every automatic move of the selection, answers are held for a short moment so you cannot answer a question you have not seen.

## Sessions

| Key | Action |
|---|---|
| `Ctrl+K` | New session (dialog) |
| In the dialog: `Enter` | Take the field and go on; on the prompt, start |
| In the dialog: `Ctrl+Enter` | Start with the defaults of the open fields |
| In the dialog: `Shift+Enter` | New line in the prompt |
| In the dialog: `↑` `↓` `Tab` / `→` | Move through the choices / open the highlighted folder |
| In the dialog: `Backspace` / `Alt+P` / `Esc` | Back one field (empty field) / switch profile / close |
| `f` | Follow-up on an ended session, same repo |
| `o` | Open the PR in your browser |
| `a` | Archive an ended session (asks first); on an archived session, bring it back |
| `x` | Terminate a running session (asks first) |
| `Ctrl+Z` | Undo the last archive (while the toast shows) |
| `Ctrl+Shift+A` | Archived drawer |
| `Ctrl+Shift+M` | Send `/compact` to the session (Ctrl+Shift+C is left to the terminal for copy) |

## Housekeeping

| Key | Action |
|---|---|
| `p` | Pin |
| `m` | Mute |
| `z` | Snooze 1 hour, or wake |
| `Shift+Z` | Snooze for a duration you type (`45m`, `2h`, `1h30m`, `3d`) |
| `e` | Note |
| `Space` | Mark a session and move down |
| `Shift+J` / `Shift+K` | Mark while moving |
| `Esc` | Clear marks |

With marks, `p`, `m`, `z`, `Shift+Z` and `a` act on all marked sessions. The labels then say "(N marked)".

## Read the terminal

| Key | Action |
|---|---|
| `PgUp` / `PgDn` | Scroll history |
| `End` | Back to live |
| `Ctrl+F` | Search history |
| `Ctrl+G` / `Ctrl+Shift+G` | Older / newer match |
| `Ctrl+Y` | Copy the visible page |
| `Ctrl+Shift+Y` | Copy the matched line |

## Understand

| Key | Action |
|---|---|
| `w` | Why is the session in this state (rule trace and timeline) |
| `Shift+N` | Notification trace |
| `[` / `]` | Page the inspector |

## View

| Key | Action |
|---|---|
| `Ctrl+1` … `Ctrl+6` | Go to Sessions, PRs, Feed, Ledger, Diary, Settings |
| `Tab` / `Shift+Tab` | Next / previous view |
| `Ctrl+,` | Settings |
| `` ` `` | Back to the previous view |
| `Ctrl+T` | Light / dark theme |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom in / out / reset |
| `Ctrl+P` | Command palette |
| `?` | Help |

Theme, fleet order and auto-advance are remembered between runs. Zoom is not.

## Custom bindings

Add your own keys with `[[bind]]` in `neil.toml`. See the [config reference](../../docs/CONFIG.md).
