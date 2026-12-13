# Native notifications

Neil shows OS notifications (with sound) when something needs you. It works on Linux
(D-Bus), macOS and Windows (toast). Everything is configured in `[notify]`; nothing is on
by default that you did not already get from `notify = ["os"]` in an `[[attention]]` rule.
If your config defines no `[[attention]]` at all, built-in rules notify for a question or
blocked session (`needs_me`, asked) and a failed session. A finished turn (`idle`) and a
stall do not notify by default; add an `[[attention]]` rule with `notify = ["os"]` for them.
Define any `[[attention]]` rule and the built-in ones no longer apply (see CONFIG.md).

## What a notification contains

A short title (session title) and the rule and state word, nothing else. Never the
question, an option, a command or the last message: the notification only announces that a
session asks or is stuck, and the window shows what (I10). Text is redacted (same redactor as the trace), control characters are
removed, title ≤ 80 and body ≤ 160 characters. Never terminal contents, never tokens.
On Linux, `&`, `<` and `>` are escaped before the text goes to the notification server, so
servers that support markup show session or PR text as text (no links, images or bold).

## Config

```toml
[notify]
enabled = true              # global switch
only_when_unfocused = true  # silent while the neil window has focus
dedupe_secs = 60            # same (kind, session) at most once per window; 0 = off
max_per_minute = 6          # hard cap; 0 = unlimited
urgency = "normal"          # low | normal | critical (Linux urgency hint)
sound = true
sound_name = ""             # OS sound name; empty = platform default
sound_file = ""             # absolute path to a custom sound; wins over sound_name

[notify.quiet]              # no notifications in this window (local time, may wrap midnight)
start = "22:00"
end = "07:00"
utc_offset_minutes = 120    # optional; default = system local time (UTC if unknown)
allow_critical = true       # urgency = "critical" passes during quiet hours

[notify.kinds.ci_failed]    # per-kind overrides of everything above
enabled = true
sound = true
sound_name = "Basso"
urgency = "critical"

[notify.rules]              # attention rule name -> kind, if name matching guesses wrong
needs_me = "question_waiting"
```

Kinds: `question_waiting`, `session_done`, `session_failed`, `ci_failed`, `review_comment`,
`workflow_done`, `subscription`, `budget_warn` (the day's estimated cost passed
`[ledger] daily_warn_usd`, once per day), `limit_warn`, `limit_hit`, `limit_reset` (a plan
limit window passed its warning level, was reached, or opened again), `review_loop` (a PR under a
review loop changed state), `mention` (a verified Slack mention), `reminder` (a snooze or reminder is due),
`digest` (the first activity of a day) and `test` (used by `neil notify test`).
An attention rule's kind is its `[notify.rules]` entry, else guessed from its name
(`ci`+`fail`, `review`, `workflow`, `fail`, `done`, `wait`/`need`/`question`), else
red light ⇒ `question_waiting`, otherwise `session_done`.

Layering: any layer can turn notifications off or lower `max_per_minute`; once an earlier
layer sets `sound_file`, a later layer cannot change it. A repo-local `./neil.toml` may not set `[notify]` or `[[attention]]` at all: it is ignored and named by `neil doctor`; put them in your user config.

## Unknown channels

`notify = [...]` (in `[profiles.<p>]` or `[[attention]]`) knows `os`. Any
other name (for example `slack`) is not an error: the config loads, the name is ignored, and the warning shows in
`neil doctor` (`warn config`), `neil config check` (stderr) and at start-up.

## Sound

- Default: the platform's notification sound (`message-new-instant` on Linux, `Ping` on
  macOS, `Default` on Windows). `sound = false` suppresses it (Linux `suppress-sound` hint).
- `sound_name`: handed to the OS as is (macOS: a name from `/System/Library/Sounds`;
  Windows: `Default`, `IM`, `Mail`, `Reminder`, `SMS`; Linux: a freedesktop sound name).
- `sound_file`: played by `paplay` (Linux), `afplay` (macOS) or PowerShell
  `Media.SoundPlayer` (Windows, `.wav` only). The path is passed as an argument or
  environment value, never through a shell. A missing player is ignored.

## Mute a repository or a session

```toml
[notify]
mute_repos = ["acme/legacy-api"]   # owner/name, case ignored
mute_sessions = ["<session id>"]
```

- A session you mark as muted (the `mute` overlay mark) raises no desktop notification
  either. The mark is stored, so it holds across restarts.
- `neil_core::notify_rt::set_repo_muted(repo, on)` mutes a repository until restart (for
  UI switches); the config key is the persistent form.
- Mutes only silence the desktop notification. The session still shows as needing you in
  the window, and dedupe, rate limit and quiet hours apply as before to everything else.
- A new, different question from a session that already waits for you notifies again
  (subject to `dedupe_secs`). Like every notification, it names the session only, not the question.

## Click → inbox

Where the OS reports clicks (Linux notification servers with action support), clicking
focuses the neil window and opens the inbox (`Shift+I`). On macOS and Windows the click is
not reported; the notification still shows, open the inbox yourself.

## Commands

- `neil notify test [kind]` — shows one notification with your sound / urgency settings. The
  default `test` kind ignores focus, mute, quiet hours and dedupe; a real kind goes through
  the full policy and says why it was held back.
- Palette (`Ctrl+K`): *Desktop notifications: mute until restart* / *unmute*. The config is
  the persistent switch.
- `Shift+N` still shows the trace of what was sent.

## Sending from other features

```rust
use neil_bridge::{NotifyKind, NotifyRequest, send_notification};
send_notification(&NotifyRequest::new(NotifyKind::WorkflowDone, "deploy", "finished").session(id))?;
```

The call applies the same policy and redaction, and returns `Shown` or `Skipped(reason)`.
It errors with `NotSupported` when no notifier is installed (headless tests) or the build
lacks the `os-notify` feature (on by default in `neil-desktop`).
