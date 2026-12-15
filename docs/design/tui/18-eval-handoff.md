# 18 · tui17-eval handoff

Branch `stage/tui17-wire`. Plan: `docs/research/round-3-plan.md` §2.8. All other tui17 lanes are
merged here (contract, route, remind, loop, thread, mention, queue). This lane wires what they
left open, writes the user docs and collects every open check in one list.

## What is wired now

| Ask | Where | How to use it |
|---|---|---|
| Remind prompt | `neil-tui` `views/lanes/{mod,view,remind,local}.rs` (`Mode::Remind`) | Lanes, Activities: `T`, type `1h`, `tomorrow 9am note`, …, `Enter`. |
| Row snooze writes `row_overlay` | `neil-ui` `HubHooks::rows` (`RowHooks`, `RowOp`); `apps/neil-desktop/src/hub/rows.rs` | Stage item snooze also writes the row; Slack row `b`. |
| Snoozed rows hidden | `stage::item_overlay::shown`, `lanes/rows.rs`, queue lens loader | A row with `snooze_until` in the future is not shown until `rows_wake`. |
| Reminders and digest notify | `apps/neil-desktop/src/remind.rs` → `neil_bridge::send_notification` | The global `Notifier`: `[notify]`, kind switch, mute, quiet hours, dedupe, focus hold. |
| Review queue lens | `LensId::ReviewQueue` (by name), `neil-ui/src/review_queue.rs` (shared types), `HubHooks::review_loop` | `Ctrl+K`, `review queue`. Keys in [REVIEW_LOOP.md](../../REVIEW_LOOP.md). |
| Loop keys → loop | `apps/neil-desktop/src/hub/review_queue.rs` (`QueuePort`) | `s` start, `c` Copilot, `b` brief, `d` stop: `review_loop::start` / `press`. |
| User docs | `docs/REVIEW_LOOP.md`, `docs/MENTIONS.md`, `docs/CLOUD_SETUP.md` | Linked from README, CAPABILITIES, `site/nav.json`. |
| `digest` capability | `capabilities.rs` row `sessions.remind` "Reminders and daily digest" | Was under "Session rail relevance". |

## Decisions

1. **Remind key `T`** (Shift+T) in the lanes Activities and Details lanes. It is a lane key, not a
   stage `Action`, so `tests/golden/keys.txt` is unchanged; `howto.txt` has one line.
2. **Snooze keeps the stage file.** `stage::item_overlay` (`ui-stage.toml`) still works; the
   snooze also writes `row_overlay` on a job when the item has an activity row (PR items: the
   WatchPr row, then the Pr row). Other item kinds have no row and keep only the stage overlay.
3. **The demo spawns the reminder tick without the digest** (`remind::spawn(.., digest: false)`):
   the demo has no instance gate, so a digest would fire on every tick.
4. **Brief goes through the loop** (`press(Key::Brief)`), not raw `send_brief`: that path takes the
   H24 step key per head, checks the session is idle and moves the loop to `fixing`. In the wired
   app the brief preview is a fixed text; the editable field stays for the `by_loop = false`
   path (lens tests).
5. **Shared queue types moved to `neil-ui`** (`HubHooks` cannot depend on `neil-tui`); the lens
   re-exports them, so the queue lane's tests did not change.
6. **H23 shows `unknown` on every loop row.** No data source reports cloud Auto-fix: the cloud
   session list row (`neil_core::cloud_api::CloudSession`, fields read in `parse_list`) has no
   such key, no fixture has one, and Neil reads transcripts only for waiting sessions. The row
   shows "⚠ Auto-fix state unknown" (`auto_fix: None`). When the service exposes the flag, set
   `auto_fix` in the loader (`apps/neil-desktop/src/hub/review_queue.rs`).
7. **`d` deletes the loop** (`loop_stop`), so a stopped loop does not show under "Done today".
8. **Grants test race** (`crates/neil-orchestrator/tests/grants.rs`): the helper `waiting` waited
   for `grant_pending` (hook socket) only. The pty bytes travel on another channel, so
   `create_grant`'s `prompt_check` could see no prompt yet ("no prompt on screen"); under load a
   second test hit "stale guard: state changed" for the same reason. Fix: the helper now also
   waits (bounded) for the prompt footer on screen and for the session state `needs_me` /
   `stalled`. Production code is unchanged: a real user who hits this order gets the normal
   prompt (a safe refusal).
9. `neil notify test` help now lists all 16 kinds (it stopped at `limit_reset`).
10. **Ctrl+K crashed a debug `neil demo`** (`ui_thread::assert_off`): the menu snapshot built the
    issue guard with `Db::get_session` on the UI thread. Now `Orchestrator::issue_guard_as(id,
    state)` takes the state from the board view the app holds; the send still checks the guard
    against the store on its job, so a stale state is refused, not sent.
11. **Lane counts leave snoozed rows out** (`Snapshot::shown_in_project`, `shown_loose`). Found in
    the pty run: the row was hidden, but the Activities title still counted it. Other views'
    counts (left rail, project view) still count every row.

## Verify on your machine

Use a test repository (below `acme/widgets`, PR `42`; put yours in) and a test Slack channel
(`#reviews`). `<data_dir>` is `[global] data_dir`; `neil doctor` prints it.

### Review loop (Copilot side, lane loop)

1. Copilot reviewer identity (H26). On a PR with Copilot review on:
   `gh api repos/acme/widgets/pulls/42/reviews --jq '.[] | {login: .user.login, type: .user.type, state, commit_id}'`
   and `gh api repos/acme/widgets/pulls/42 --jq '.requested_reviewers[] | {login, type}'`.
   Expect `type = "Bot"`. Put the login in `[review_loop] bot_logins`.
2. A review with zero comments reads as clean:
   `gh api repos/acme/widgets/pulls/42/reviews/<review_id>/comments --jq length` → `0`, and the
   loop row shows `copilot clean`.
3. The re-request endpoint and its answers (run twice, note both status codes; expect 2xx, then
   409, 422 or 429): `gh api -i -X POST repos/acme/widgets/pulls/42/copilot-code-review`.
   If it is 404: try `gh api -i -X POST repos/acme/widgets/pulls/42/requested_reviewers -f 'reviewers[]=<bot login>'`
   and change `Shape::GhCopilotReviewRequest` and `copilot::classify_request`.
4. A review changes the PR's ETag or not:
   `gh api -i repos/acme/widgets/pulls/42 | grep -i '^etag'` before and after a review.
5. Brief into a sleeping cloud session: `claude -p --cloud <session_id> "ping"` on an idle cloud
   session; check on claude.ai that the message landed.

### Review loop (Slack side, lane thread)

6. One full loop in the app, manual mode. User config:
   `[review_loop] enabled = true`, `channel = "#reviews"`, `bot_logins = ["<bot login>"]`.
   Run `neil`, `Ctrl+K` `review queue`, select your PR, `s` `Enter`, `c` `Enter`, `p` `Enter`,
   reply in the Slack thread with `1. rename foo`, `l` `Enter`, `b` `Enter`, push a fix, `f`
   `Enter`, `d` `Enter`. Check the Slack thread: one root, one reply.
7. Slack read after a cursor returns `ts`, `user`, `text`:
   `sqlite3 <data_dir>/neil.db "select repo, pr, state, looks_today, cursor from thread_watch"`
   after step 6. `cursor` JSON field `c` must move; your own messages are not findings.
8. Fallback words: set `channel` to a private channel the app is not in, press `p`. The row
   must say it posted a PR comment instead (`should_fallback`). Note the exact error text.

### Mentions (lane mention)

9. Connector search by user id. `[mentions] enabled = true`, `user_id = "<your Slack id>"`,
   `every_secs = 300`. Run `neil --headless` for 11 minutes (the first poll only sets the
   cursor), mention yourself in a public channel, then:
   `sqlite3 <data_dir>/neil.db "select channel, ts, verified, state from mention order by ts desc limit 5"`.
   Expect `verified = 1` and one OS notification. If no row: switch the prompt to a handle search.

### Reminders, snooze, digest (lanes remind, eval)

10. Notification kinds show: `neil notify test reminder`, `neil notify test digest`,
    `neil notify test review_loop`, `neil notify test mention`. Expect `sent … notification`.
11. A reminder fires once with two instances: run `neil` and `neil --instance other` side by
    side. In one, Activities, `T`, `2m check CI`, `Enter`. Expect one OS notification after
    about 2 to 2.5 minutes, not two.
12. Snooze and wake: Activities, select a PR row, snooze it from the stage (or `b` on a Slack row).
    `sqlite3 <data_dir>/neil.db "select activity_id, snooze_until, remind_at from row_overlay"`.
    The row comes back after `snooze_until` (on the next board read).
13. Digest text: `neil digest --since 24h`. The first leader tick of a day with something to
    say sends it once (`digest:<day>` slot).
14. Local time: in the real app `T` `tomorrow 9` means 09:00 local time (the demo uses UTC).

### Route and cloud (lane route, CLOUD_SETUP)

15. `neil spawn --repo acme/widgets --task "say hi" --route cloud` lands in the repo's
    `cloud_env`; `neil spawn --repo acme/widgets --task x --route url --print-url` prints a
    claude.ai link with `prompt`, `repositories`, `environment` only.
16. A `needs_secrets = true` repo: `neil spawn --repo <it> --task x --route cloud` refuses.
17. `claude remote-control --help` still has `--spawn worktree` and `--name`.
18. `neil doctor cloud --repo acme/widgets` is green.
19. Auto-fix (H23): turn Auto-fix on for a cloud session on a PR, then check whether any field
    of the session list says so (for example `neil doctor cloud --verbose`, or the raw list in
    the browser's network tab). If one does, set `auto_fix` in the queue loader.

### Docs site

20. `site/nav.json` has `review-loop`, `mentions`, `cloud-setup`; build the site as the site's
    README says and open the three pages.

### Small open points

21. Left rail and project view counts still include snoozed rows (only the lanes leave them out);
    decide whether they should match.
22. Reminder time in the demo is UTC; in the real app `T` `tomorrow 9` is local time (check with
    item 14).

## Issue text (cannot file from here)

- **Expose Auto-fix in the session list (H23).** Neil shows "Auto-fix state unknown" on every
  review loop row because no session field reports it. When one exists, read it in
  `hub/review_queue.rs`.
- Open issues from the lane handoffs stay valid: loop (verify Copilot on a real PR), thread (one
  live Slack look), mention (connector search by user id), route (Remote Control row and policy
  probe), fields and widgets (cascivo/cascivo#366, filed).

## What I checked

- `cargo fmt --all`, `cargo clippy -q --workspace --all-targets -- -D warnings`: clean.
- `UPDATE_SNAPSHOTS=1 cargo test -p neil-tui`: 802 passed, no snapshot changed (after the count fix).
- `cargo test --workspace --no-fail-fast` (before the count fix): 4,951 passed, 0 failed, 393 test
  binaries.
- `cargo check -p neil-desktop --no-default-features` and `--no-default-features --features
  tui,web,keychain,plugins,os-notify`: pass.
- Grants race: the single test 30 times, the whole grants file 15 times with 8 CPU-burner loops on
  4 CPUs: 0 failures. The original failure was not reproduced before the fix (0 of 40 runs); the
  cause is from reading the code.
- End to end in a pty (tmux, `neil demo`, normal debug build):
  - **Snooze:** Projects `j j j` (Widgets threads), `Tab`, `j j` to "unverified · Thread about the
    login timeout", `b`: the row is gone at once.
  - **Reminder:** `k`, `T`, type `1m check CI`, `Enter`: toast "Reminder set for 10:19", Details
    "Reminder   in 1 min check CI". After 10:19, `a` `Esc` (read again): the Reminder line is
    gone, so the tick took it (`reminder_take`). The OS notification itself is not visible in a
    container; the demo's Notices list shows session notices only. Covered by
    `a_due_reminder_sends_one_reminder_request` (one `NotifyRequest`, kind `reminder`).
  - **Review loop:** script `drive_review_queue.sh` (keys: `Ctrl+K`, `review queue`, `Down`,
    `Enter`, `j`×5, `s` `Enter`, `c` `Enter`, `p` `Enter`, `p` `Enter`, `d` `Enter`): acme/widgets#42
    goes `[copilot wait] round 0/3 · looks 0/24` with "⚠ Auto-fix state unknown", then `[copilot
    findings] round 1/3`, "Posted to Slack", then "already posted to Slack" (no second post), then
    "Marked done"; the selection stays on #42. Demo ports are fakes (`DemoDrive`, `MockThread`).
- Not available here: the `superpowers` and `caveman` skills named in the task are not installed
  in this session; work followed the same rules by hand.
