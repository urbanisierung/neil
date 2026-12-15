# Mention inbox

The mention inbox finds Slack messages that mention you. Each Slack thread with a mention is one
row in the lanes. It is off by default. When it is off, Neil starts no run.

## Turn it on

Put this in your own config. A repo `./neil.toml` cannot set it.

```toml
[mentions]
enabled = true
user_id = "U0DEMO1"     # your Slack user id
handle = "@alex"        # your handle, the second text that counts
every_secs = 300        # seconds between polls, at least 60
max_runs_per_day = 48   # most runs per day, 1 to 288
```

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Poll for mentions. Needs `user_id` or `handle`. |
| `user_id` | empty | Your Slack user id. |
| `handle` | empty | Your handle. |
| `every_secs` | `300` | Seconds between polls. The lowest value is 60. |
| `max_runs_per_day` | `48` | Most polls per day. |

Slack must be reachable through the Slack connector in your local `claude`. See
[SLACK_THREADS.md](SLACK_THREADS.md).

## How a poll works

1. Neil runs `claude -p` once. One run searches all channels for your user id.
2. Neil checks every result itself. The text must hold `<@your_id>` or your handle, written
   exactly. This is a local literal check.
3. A result that passes is verified. A result that fails is stored as unverified.
4. Neil makes one row for each thread. A duplicate `(channel, ts)` is one row.

The first poll only sets the start point. Older messages do not appear.

Only the leader Neil instance polls. A model can be wrong, so Neil never trusts a "this mentions
you" answer from the model. A result without your id or handle never sends a notification.

## Rows

A Slack row shows the thread and an excerpt. An unverified row starts with `unverified ·` and
shows a `?` badge. It never shows "needs you".

| Key | Action |
|---|---|
| `o` | Open the thread link. |
| `d` | Mark the row done. |
| `b` | Snooze the row for one day. |
| `s` | Start a session with a brief. You can edit the brief first. |
| `r` | Reply. You type the text. `Ctrl+S` sends it. |

Snooze and reminders use the same store as other rows. See [NOTIFICATIONS.md](NOTIFICATIONS.md).

## Budget

Each poll is one model run. The cap `max_runs_per_day` limits the runs. The count is stored, so a
restart does not reset it. The cap shows on the row.

## Notifications

A new verified mention sends one `mention` notification. An unverified mention sends none. Turn the
kind off with `[notify.kinds.mention] enabled = false`. Focus mode holds it. The daily digest counts
new verified mentions. See [NOTIFICATIONS.md](NOTIFICATIONS.md).

## With the laptop closed

Neil polls only while it runs. For a closed laptop see [CLOUD_SETUP.md](CLOUD_SETUP.md). Neil
finds the same messages at its next poll and shows each one once.

## Not verified yet

- That the Slack connector can search by user id. If it cannot, a poll finds nothing or returns
  hits that fail the local check. The local check keeps wrong hits harmless.
- A live poll with a real `claude` and a real OS notifier.
- The reply key `r` uses a port that may not be connected in your build. The row then shows
  "reply port not connected".
- A snooze through the row overlay does not hide the row yet.
