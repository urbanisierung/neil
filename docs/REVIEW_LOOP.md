# Review loop

The review loop follows your own open pull requests (PRs) from first review to done. It asks
Copilot to review. It hands the findings to the session that owns the PR. It can also post the
PR in a Slack thread, read the numbered replies there, and post "Fixed" when the fix is pushed.

The loop is off by default. When it is off, Neil makes no call for it. It is manual by default:
Neil sends nothing until you press a key and confirm a preview.

## Turn it on

Put this in your own config. A repo `./neil.toml` cannot set it.

```toml
[review_loop]
enabled = true
bot_logins = []        # review bot logins; see "Bots" below
max_rounds = 3         # Copilot rounds per PR, 1 to 10
auto_copilot = false   # let Neil ask Copilot again by itself
auto_reply = false     # let Neil post the "Fixed" reply by itself
channel = "#reviews"   # Slack channel for the thread; leave out for no Slack half
```

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Run review loops. |
| `bot_logins` | none | Logins that count as review bots. A login counts only when `gh` also reports it as a `Bot`. No login is built in. |
| `max_rounds` | `3` | Copilot rounds per PR. At the cap the loop stops in `capped`. |
| `auto_copilot` | `false` | Neil asks Copilot again after a push. Needs a non-empty `bot_logins`. |
| `auto_reply` | `false` | Neil posts the "Fixed" reply. Off: you press `f`. |
| `channel` | none | A public Slack channel. Without it there is no Slack half and a clean PR goes to `done`. |

Slack needs the Slack connector in your local `claude`. Neil holds no Slack token. See
[SLACK_THREADS.md](SLACK_THREADS.md). Account setup for the loop is in [CLOUD_SETUP.md](CLOUD_SETUP.md).

## What the loop does

1. A PR enters the loop. Neil asks for a Copilot review.
2. Copilot reviews. Neil reads the result with `gh`.
3. If Copilot left findings, you send a brief to the session. The session fixes them and pushes.
4. Neil asks Copilot again. This repeats until Copilot is clean or the round cap is reached.
5. With a channel: Neil posts the PR in the Slack thread and watches for numbered replies. Each
   numbered reply from another person is a finding. You send the findings to the session as a brief.
6. When the fix is pushed, you post "Fixed in `<sha7>`: N findings addressed." in the thread.
7. The loop ends in `done`.

Neil acts only on PRs that `gh` says you wrote. It refuses a PR that is not yours.

## States

| State | Meaning |
|---|---|
| `copilot_wait` | Neil asked Copilot. No verdict yet. |
| `copilot_findings` | Copilot left findings. They wait for a brief. |
| `fixing` | A session fixes the findings. |
| `copilot_clean` | Copilot reviewed the latest push and found nothing. |
| `slack_posted` | The root message is in Slack. |
| `slack_wait` | Neil watches the thread for findings. |
| `slack_findings` | Findings from Slack wait for a brief. |
| `slack_replied` | The "Fixed" reply is in the thread. |
| `done` | The loop is finished. |
| `capped` | A cap stopped the loop. Neil never raises a cap itself. |
| `unknown` | Neil cannot tell. The session is gone, `gh` failed, or Auto-fix is unknown. |

`done` and `capped` are final. These states send a `review_loop` notification: `copilot_findings`,
`copilot_clean`, `done`, `capped` and `unknown`. See [NOTIFICATIONS.md](NOTIFICATIONS.md).

## The review queue lens

Open it by name: press `,` for the menu, type `review queue`, press `Enter`. It has no chord.

The lens lists PRs in these sections: needs my review, returned to me, waiting (on a bot or a
person, with a stale marker), clean, done today. A row under a loop shows its state, the round
(`round 2/3`) and the looks (`looks 5/24`). The rows come from Neil's store: the PRs of your
sessions, the PRs Neil polls for you, and the loops. A snoozed row is not shown until its time.

| Key | Action |
|---|---|
| `j` `k` | Move. |
| `s` | Start a review loop on your own PR that has none. |
| `b` | Send the findings brief to the PR's session. |
| `c` | Ask Copilot for another review. |
| `p` | Post the PR to the Slack thread. |
| `f` | Reply "Fixed" in the thread. |
| `l` | Look at the thread now. |
| `d` | End the loop. |
| `z` | Snooze the row for 4 hours. |

All keys are plain characters. Every key that writes opens a preview first. Press `Enter` to send.
Press `Esc` to cancel.

`s` checks with `gh` that the PR is open and yours (H25), then starts the loop in `copilot_wait`.
If the PR belongs to one of your sessions, the loop uses that session. `s` needs `enabled = true`.

`b` runs the loop's own brief step: Neil reads the open review findings from GitHub, sends them
to the session, and the loop goes to `fixing`. The step is taken once per head commit (H24). The
preview says what Neil sends; you do not edit it.

`p` and `f` post the templates under "Rules you can count on" (the preview shows the exact
text). Neil takes the step key for the PR's head commit before it posts, so a second press, a
retry or a second Neil instance posts nothing more. Both need the head commit, so they work after
the loop's first check of the PR.

`c`, `b` and `d` act only in the leader instance. `z` hides the row of a PR that Neil follows (a
PR of a session or a watched PR); for another PR it says there is no row to snooze. `d` removes
the loop; the PR stays in the list without a loop.

Neil sends a brief only when the session is idle. If the session is busy or Neil cannot tell, it
refuses. One write runs at a time for each PR and action.

## Rules you can count on

- **One driver per PR (H23).** Keep cloud Auto-fix off for a PR under a loop. If Auto-fix and the
  loop both act, they fight. The row shows a warning, `⚠`, when the session reports Auto-fix on.
  It shows `unknown` when Neil cannot tell. Today no source reports Auto-fix, so every loop row
  shows "⚠ Auto-fix state unknown". Check the setting on claude.ai yourself.
- **Each write happens once (H24).** Every Slack post, PR comment and Copilot request is keyed by
  repo, PR, head commit and step. Neil takes the key before it writes. A retry or a second Neil
  instance never writes twice. Only the leader instance writes.
- **Your PRs only (H25).** The loop acts only where the PR author is you.
- **Bots come from `gh` (H26).** A reviewer is a bot only when `gh` says so. Neil takes Slack
  findings from numbered replies of other people. It skips your own messages and the root. Slack
  text never starts an automatic action.
- **Post text is a template (H27).** Neil fills the text. The model run only carries it. The root
  reads: "`@Claude` please review `<PR URL>`. Reply here with numbered findings."
- **Caps are visible (H28).** Rounds and looks show on the row. At a cap the loop stops in `capped`.

## Caps

| Cap | Value |
|---|---|
| Copilot rounds per PR | `max_rounds`, default 3. Round 4 is refused at 3. |
| Slack looks per thread | 24 per day. |
| Slack watch | Waits 5, then 15, then 60 minutes between looks. Stops after 24 hours. |
| Copilot read per PR | At most once every 60 seconds. |

`l` (look now) skips the wait. It does not lift the daily cap. A failed look also counts.

## Not verified yet

These items have tests with fakes but no run on a real PR or a real connector:

- The Copilot review endpoint (`POST .../pulls/{n}/copilot-code-review`) and its 409, 422 and 429
  answers. If the endpoint does not exist, the request fails with the `gh` error on the row and
  no state changes.
- The Copilot bot login and its `Bot` type. You must list the login in `bot_logins` yourself.
- That a review with zero comments shows as clean.
- That the Slack connector replies by `thread_ts` and reads one thread after a cursor.
- That `claude -p --cloud` reaches a sleeping cloud session.
- The review queue lens on a real PR, a real session and a real Slack connector. `neil demo`
  runs it on made-up ports: its `s` and `c` write the demo store only.
- The keyed `p` and `f` on a real Slack connector: the once-only record is tested with fakes
  only (a second press or a second instance posts nothing).
