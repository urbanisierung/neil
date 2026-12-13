# Research round 3: implementation plan and cloud setup guide (2026-12-13, lane `stage/tui16-research`)

Base: `round-1.md` (facts), `round-2.md` (decisions E1 to E6). Rules H1 to H22 from
`docs/design/tui/10-eval-r3-plan.md`, `11-strategy-r3-plan.md`, `12-activities-r3-plan.md` apply.

Correction to round 2 §A4: `SlackPoster::post_message(channel, text, Some(thread_ts))` already
replies into a thread (`crates/neil-bridge/src/slack.rs:53`). Only a call site and the template are missing.

Part 1 is the plan. Part 2 is the cloud setup guide for the owner.

---

# Part 1: implementation plan

## 1. Rules added for this batch

| # | Rule |
|---|---|
| H23 | **One driver per PR.** A PR under a Neil review loop must not also run cloud Auto-fix in auto mode. The loop row shows a warning when the session reports Auto-fix on (`unknown` when it cannot tell). |
| H24 | **Outward writes are keyed.** Every Slack post, PR comment and Copilot re-request stores `(repo, pr, head_sha, step)` with compare-and-set before the write. Leader instance only. |
| H25 | **Own PRs only.** The loop acts only where `gh` says the PR author is `@me`. |
| H26 | **Bot identity from `gh` JSON only** (`author.login` + type `Bot`). Slack authors are model-reported and never trigger an automatic action. |
| H27 | **Post text is a template** filled by Neil. The model run only transports it (extends H15). |
| H28 | **Caps are visible.** Copilot rounds, Slack looks and their limits show on the row. At a cap the loop stops in `capped`, it never raises the cap itself. |
| H29 | Account data (environment ids, Slack user id, channel ids) lives in the user config only; never in a repo `neil.toml`, docs, fixtures or snapshots. Demo data: `acme/widgets`, `#reviews`, `env_demo`. |

## 2. The lanes

All branch from `stage/tui2` **after** `tui17-contract` merges. After that, files are disjoint.

| Lane | Scope | Size | Starts |
|---|---|---|---|
| `tui17-contract` | shared types, config stubs, 4 migrations, notify kinds | S | first, alone |
| `tui17-loop` | Copilot side: shapes, state machine, poller, hand-off | L | after contract |
| `tui17-thread` | Slack side: root post, thread watch with backoff, reply | M | after contract |
| `tui17-mention` | mention inbox with literal check, Slack kind row | M | after contract |
| `tui17-queue` | review queue lens, loop row keys | M | after contract (mock port) |
| `tui17-remind` | row snooze / remind-at, focus mode, digest | M | after contract |
| `tui17-route` | spawn routing, pre-filled URL, Remote Control row | M | after contract |
| `tui17-eval` | wiring, shared docs, gates, site | S | last |

### 2.1 `tui17-contract`

Owns (new unless marked):
- `crates/neil-core/src/review_loop.rs`: `LoopState` (`copilot_wait, copilot_findings, fixing,
  copilot_clean, slack_posted, slack_wait, slack_findings, slack_replied, done, capped, unknown`),
  `Step`, `ThreadRef{channel, ts}`, `Finding{source, author, path, line, text}`, traits
  `ThreadPort` (`post_root`, `reply`, `look`) and `SessionPort` (`send_brief`, `is_idle`), with mocks.
- `crates/neil-core/src/config/review_loop.rs`, `mentions.rs`, `focus.rs`: config structs
  `[review_loop] {enabled, bot_logins, max_rounds=3, auto_copilot=false, auto_reply=false, channel}`,
  `[mentions] {enabled, user_id, handle, every_secs=300, max_runs_per_day=48}`, `[focus] {default_minutes=45}`.
- Shared lines: `config/schema.rs` (three fields on `Config`; `[[repos]]` gets `cloud_env`,
  `cloud_with`, `needs_secrets`; `NOTIFY_KINDS` 12 → 16: `review_loop`, `mention`, `reminder`,
  `digest`), `config/validate.rs` (reject these sections in a repo `neil.toml`), `migrate.rs` (4 lines).
- Migrations, each with `.down.sql`:
  - `0033_review_loop.sql`: `review_loop(id PK, repo, pr, session_id NULL, head_sha, state,
    round, slack_channel NULL, slack_ts NULL, findings '[]', last_error '', updated_at,
    UNIQUE(repo, pr))` and `loop_step(repo, pr, head_sha, step, at, PRIMARY KEY(repo, pr, head_sha, step))`.
  - `0034_thread_watch.sql`: `thread_watch(channel, ts, cursor '{}', next_look, looks_today, day,
    state, last_error '', PRIMARY KEY(channel, ts))`.
  - `0035_mention.sql`: `mention(channel, ts, thread_ts NULL, author, excerpt, state 'new',
    verified, seen_at, PRIMARY KEY(channel, ts))`.
  - `0036_row_overlay.sql`: `row_overlay(activity_id PK REFERENCES activity(id) ON DELETE CASCADE,
    snooze_until NULL, remind_at NULL, remind_text '')`.

Tests: config round-trip and repo-file rejection; migration up/down; schema test regenerated.
Acceptance: workspace builds; no behaviour change; `docs/neil.schema.json` updated.

### 2.2 `tui17-loop`

Owns: `crates/neil-github/src/copilot.rs` (parse reviews → round verdict),
`crates/neil-github/src/loop_flow.rs` (pure `next(state, facts) -> (state, Vec<Step>)`),
`crates/neil-storage/src/review_loop.rs`, `apps/neil-desktop/src/review_loop.rs` (leader-only
poller, 60 s floor, ETag), `crates/neil-orchestrator/src/loop_send.rs` (`SessionPort` over
`send_cloud` / `send_line`), `crates/neil-runner/tests/copilot.rs`.
Only lane that edits `crates/neil-runner/src/shape.rs`, `write.rs`, `crates/neil-github/src/policy.rs`:
- read `GhPrReviewRounds` (reviews + inline comment count per review id, head SHA, pending requests);
- write `GhCopilotReviewRequest` (`gh api -X POST repos/{o}/{r}/pulls/{n}/copilot-code-review`),
  409 is success, 422/429 → `capped` with the reason.

Tasks:
1. **Verify first** on a real PR (result in the handoff, no real names): bot login and type;
   that a zero-comment review is distinguishable; `claude -p --cloud` into a sleeping session.
2. `copilot.rs` + `loop_flow.rs` test-first (table tests for every transition, including push
   during `copilot_wait`, PR closed, session gone → `unknown`).
3. Shapes with `readonly_gh.rs` / `write_cas.rs` cases. H24 key before the write.
4. Poller: detect ruleset auto re-review (pending request after push) and skip the POST.
5. Brief: reuse `pr_task::gather(AddressReview)`; add a Slack-findings wrapper (quoted, clipped
   to 4,000 bytes, redacted). Manual default; `auto_copilot` only for H26-verified bots.
6. Emit `loop.*` events and notify kind `review_loop`.

Acceptance: with fixtures, a PR goes `copilot_wait → findings → fixing → wait → clean` with zero
writes in manual mode until a key is pressed; a second instance performs no duplicate write;
a non-owner PR is refused; round 4 is refused at `max_rounds = 3`.

### 2.3 `tui17-thread`

Owns: `crates/neil-bridge/src/thread.rs` (templates: root "`@Claude` please review `<PR URL>`.
Reply here with numbered findings." and reply "Fixed in `<sha7>`: N findings addressed."),
`crates/neil-subscribe/src/thread_watch.rs` (backoff 5 → 15 → 60 min, stop after 24 h, per-day
cap, "look now"), `crates/neil-storage/src/thread_watch.rs`, `apps/neil-desktop/src/slack_thread.rs`
(`ThreadPort` implementation; `SlackRun` call sites).

Tasks:
1. **Verify first**: the connector replies by `thread_ts` and reads one thread after a cursor.
2. `ThreadPort::post_root` over `post_root_with_thread`; `reply` over `post_message(.., Some(ts))`.
3. `look`: one read-only connector run, returns `Vec<Finding>` only from messages after the
   cursor that are not the owner's; parse numbered findings; everything else is "no finding".
4. Fallback: on post failure or a private / Connect channel → PR comment through the existing
   `GhPrComment` path (called by `tui17-eval` wiring, text from this lane's template).
5. Backoff and caps test-first with a fake clock.

Acceptance: `MockSlack` shows exactly one root and one reply per `(pr, head_sha)`; a failed reply
retries without a second root; looks stop at the cap and the state reads `capped`.

### 2.4 `tui17-mention`

Owns: `crates/neil-subscribe/src/mention.rs` (one search run per poll for all channels by user
id; **local literal check** for `<@ID>` or handle → `verified`), `crates/neil-storage/src/mention.rs`,
`crates/neil-tui/src/views/lanes/kinds/slack.rs` (replaces the hidden `Plain`; one line in
`kinds/mod.rs` `view_of`, one `KINDS` row edit), `apps/neil-desktop/src/mention.rs` (leader poller).

Tasks: verify first that the connector can search by user id. Row = one per thread; keys: open
link, done, snooze (via `row_overlay`), start session with editable brief (`s`, H20), reply
(template-free text typed by the owner, sent through `ThreadPort::reply`). Unverified results
show as `unverified` and never notify. Demo rows + `NO_COLOR` snapshots (H22).

Acceptance: an invented mention (text without the literal) never notifies; a duplicate `(channel, ts)`
is one row; zero runs when `[mentions] enabled = false`.

### 2.5 `tui17-queue`

Owns: `crates/neil-tui/src/views/lens/review_queue.rs` (+ one registration line in the lens
list), `crates/neil-tui/tests/review_queue.rs` and snapshots.

Sections: needs my review · returned to me (findings) · waiting (bot / human, age, stale marker
after `stale_hours`) · clean · done today. Loop rows show state, `round 2/3`, `looks 5/24`, the
H23 warning. Keys (all work without kitty): send brief, re-request Copilot, post to Slack, reply
fixed, look now, done, snooze. Each write key opens a preview first.

Tests: snapshots 80x24, 120x40, 200x60; key goldens; `typing.rs` row for the brief field.
Acceptance: built only on `ThreadPort` / `SessionPort` mocks and the storage API; no `gh` call from the view.

### 2.6 `tui17-remind`

Owns: `crates/neil-storage/src/row_overlay.rs`, `crates/neil-core/src/focus.rs`,
`crates/neil-core/src/digest.rs` (pure, deterministic text from events; no model),
`apps/neil-desktop/src/digest.rs` (`neil digest [--since]`), `apps/neil-desktop/src/remind.rs`
(leader tick → notify kind `reminder`), `crates/neil-tui/src/views/lanes/remind.rs` (prompt:
`1h`, `tomorrow 9`, text). Listed lines only in the existing snooze handler (session rows keep
`user_overlay`; other rows use `row_overlay`).

Focus: `focus [minutes]` filters to needs-me and holds every notify kind except
`question_waiting`; held items are delivered as one summary when focus ends. Digest: one OS
notification on the first activity of a day, content = needs-me count, loops by state, new
mentions, failed sessions.

Acceptance: a snoozed PR row hides and returns on time; a reminder fires once across two
instances; focus end delivers one summary; `neil digest` output is stable under a fixed clock.

### 2.7 `tui17-route`

Owns: `crates/neil-core/src/route.rs` (pure: `needs_secrets` → local; one repo → `--cloud` with
`cloud_env`; `cloud_with` non-empty → pre-filled URL), `crates/neil-core/src/claude_ai.rs`
(`new_session_url(prompt, repos, env)`; percent-encoding tests), `crates/neil-orchestrator/src/remote_control.rs`
(service preset `claude remote-control --spawn worktree --name <repo>`; manual start only; row
warning "transcript is stored remotely; do not print secrets"), listed lines in
`apps/neil-desktop/src/cli.rs` and `main.rs` (`neil spawn --route auto|local|cloud|url`, `--print-url`),
`apps/neil-desktop/src/doctor_cloud.rs` additions (warn: `needs_secrets` repo with a cloud
session; `cloud_env` unset; Remote Control disabled by policy).

Acceptance: routing table test covers all rows of round 2 §B1; the URL never contains anything
but prompt, repo slugs and the environment id; a `needs_secrets` repo cannot be sent to the cloud
without an explicit override key and a confirm.

### 2.8 `tui17-eval`

Owns: wiring `ThreadPort` / `SessionPort` into the poller and lens; `docs/REVIEW_LOOP.md`,
`docs/MENTIONS.md`, `docs/CLOUD_SETUP.md` (Part 2 below, reworded for users); shared docs
(`CHANGELOG.md`, `docs/CONFIG.md`, `docs/CAPABILITIES.md`, `docs/NOTIFICATIONS.md`,
`docs/SUBSCRIPTIONS.md`, `site/nav.json`); `neil demo` data for a full loop; all H10 gates; size gate.

## 3. Shared touch points

| File | Lane | Change |
|---|---|---|
| `crates/neil-storage/src/migrate.rs`, `config/schema.rs`, `config/validate.rs` | contract only | listed above |
| `crates/neil-runner/src/shape.rs`, `write.rs`, `neil-github/src/policy.rs` | loop only | 2 shapes |
| `kinds/mod.rs`, `neil-core/src/kind.rs` | mention only | 1 line each |
| lens registration | queue only | 1 line |
| `apps/neil-desktop/src/cli.rs`, `main.rs` | route (spawn), remind (`digest`) | separate subcommands, listed lines |
| `crates/neil-storage/src/lib.rs` (`mod` lines) | loop, thread, mention, remind | one `mod` line each, alphabetical |

## 4. Merge order into `stage/tui2`

contract → route, remind (independent) → loop → thread → mention → queue → eval.
Each lane ends with `docs/design/tui/18-<lane>-handoff.md` (H13), including its verified facts.

## 5. Later (not in this batch)

`gh event listen` as an accelerator; replying to or resolving GitHub review threads; cloud cost;
environment listing; auto reply for Slack findings; notification channels other than `os`.

## 6. Open points for the owner (defaults chosen)

1. Loop mode: **manual** keys; `auto_copilot` off.
2. `max_rounds` **3**; Slack looks **24/day** per thread.
3. Reviewer channel is one configured channel (`[review_loop] channel`), default none → Slack half is off.
4. Auto-fix in cloud: **off** for PRs under a loop (H23).
5. Mention poll **300 s**, one run for all channels.

---

# Part 2: cloud setup guide (owner)

Steps happen in claude.ai settings or the terminal. No secret value is ever written in a doc,
a prompt, an environment variable or a setup script. Names below are examples.

## G1. GitHub access
1. Install the Claude GitHub App on each repo that cloud sessions, Auto-fix or GitHub-event
   tasks need (required for private repos).
2. Protect default branches with branch protection; the cloud proxy does not restrict which
   branch a push updates.

## G2. Environments (by trust tier, not per repo)

| Environment | Network | Variables | Setup script | Network secrets |
|---|---|---|---|---|
| `base` | Limited | none | none | none |
| `build-<stack>` | Limited + the hosts the build needs | non-secret config only | install toolchain and dependencies | none |
| `svc-<name>` | Limited + one API host | non-secret config only | optional | **one** key for **one** host |

Rules:
- Setup script: idempotent, non-interactive, under 5 minutes, no secret, no private fetch. It
  runs before variables exist and its result is cached; edit it to rebuild.
- Variables are readable by every command and every user of the environment. Config only.
- Network secrets: add them in the environment's settings (or through the secure form a session
  opens). The value never enters the session. Still, the session can **use** it, so store only
  read-only or low-scope keys. A key that can change production stays on your machine.
- Never use Full network access for an environment that holds a network secret.
- Shared (organization) environments: no per-person keys. Claude Tag channels need an
  organization environment; give them `base` unless a channel needs more.

## G3. Tell Neil
1. `/remote-env` in the terminal sets your default (`base`).
2. In your **user** config: `[[repos]] name = "acme/widgets"`, `cloud_env = "env_demo"`,
   optional `cloud_with = ["acme/shared"]`, or `needs_secrets = true`.
3. Neil then routes: `needs_secrets` → local; one repo → `claude --cloud`; several → opens the
   pre-filled new-session page with repos and environment selected.
4. A repo missing in a running cloud session: ask the session to add it. It works only for repos
   your workspace allows.

## G4. Work that needs secrets: run it locally
1. Start the repo's Remote Control row in Neil (`claude remote-control --spawn worktree`). Drive
   it from claude.ai or the phone. Code, tools and secrets stay on your machine.
2. Turn on trusted devices for Remote Control.
3. The transcript is stored remotely: do not print secret values in commands.
4. Optional: the desktop app can share a folder with a cloud session (Settings → Code → Remote
   Control). The app must stay open; the session becomes trusted-devices-only.

## G5. Review loop
1. Copilot: enable code review for the repo. Either add a ruleset with "review new pushes"
   (hands-free, billed per push) or leave it off and let Neil re-request (capped).
2. Slack: connect the Slack connector for your local `claude` (Neil uses it; Neil holds no token).
3. Claude Tag (Team / Enterprise; a workspace owner pairs it once in admin settings): invite it
   to `#reviews`. It cannot post in private, shared or Slack Connect channels; use a public channel.
4. Set `[review_loop] channel` in your user config. Neil posts the root message, watches the
   thread, hands findings to the session, and replies when the fix is pushed.
5. Keep cloud Auto-fix off for PRs under a loop (one driver per PR).

## G6. Mentions when the laptop is closed
- With Claude Tag: in a public channel you own (for example `#my-inbox`), ask it to follow the
  channels you care about and report mentions of you there. Not available for channels with
  guests or Slack Connect. Whether it can report in a DM is unverified.
- Without Claude Tag: one scheduled task, hourly (the minimum), connectors reduced to Slack
  only, prompt: "Search Slack for messages that mention me since the last run. Post one summary
  to me. Do nothing else." No repository needed, environment `base`.
- Neil finds the same messages on its next local poll and dedupes them.

## G7. Check
- `neil doctor cloud` is green; a test spawn of a no-secret repo lands in the expected environment.
- A `needs_secrets` repo refuses the cloud route.
- In each environment's settings: variables contain no key, token or password.
- A demo PR runs one full loop in manual mode.
