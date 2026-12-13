# Research round 1: inventory and external facts (2026-12-13, lane `stage/tui16-research`)

Scope: four owner topics. A = review loop (Copilot → Slack → Claude Tag), B = cloud vs local,
C = Slack mentions, D = more productivity. This round only collects facts. Round 2 evaluates,
round 3 plans. Tags: **[V]** verified on a fetched page or in the repo, **[O]** observed in a live
cloud session's tool list (not in docs), **[U]** unverified.

URL keys: WEB `code.claude.com/docs/en/claude-code-on-the-web` · ENV `…/cloud-environments` ·
RC `…/remote-control` · RT `…/routines` · CH `…/channels` · HL `…/headless` · CLI `…/cli-reference` ·
XS `…/cross-session-messaging` · WQ `…/web-quickstart` · TAG `claude.com/docs/claude-tag/concepts/how-it-works`
and `…/claude-tag/users/proactivity` · GH-CR `docs.github.com/en/rest/pulls/copilot-code-review` ·
GH-CCR `docs.github.com/en/copilot/using-github-copilot/code-review/using-copilot-code-review` ·
GH-EV `cli.github.com/manual/gh_event_listen` · SL `docs.slack.dev`.

## 1. What Neil has today

| Area | Exists [V] | Where |
|---|---|---|
| GitHub access | `gh` only, closed `Shape` enum, scrubbed env, no token read | `crates/neil-runner/src/shape.rs`, `docs/SECURITY.md` |
| Review data | `reviewDecision`, `latestReviews`, unresolved threads (`GhPrThreads`, first 50, first comments), events `gh.review`, `gh.comment` | `shape.rs`, `docs/SUBSCRIPTIONS.md` |
| Review → session | `pr_task::AddressReview` builds an editable brief; nothing written to GitHub | `crates/neil-github/src/pr_task.rs` |
| GitHub writes | PR comment, review request, ready, auto-merge, approve; journal + compare-and-set | `crates/neil-runner/src/write.rs`, `crates/neil-github/src/review_flow.rs` |
| PR polling | `pr_subs` (15 s tick, per-sub ≥ 60 s), ETag `GhApiGet`, leader instance only | `apps/neil-desktop/src/pr_subs.rs`, `kinds/poll.rs` |
| Slack read | `claude -p` + user's Slack connector; cheap model, ≥ 300 s, 48 runs/day; `mentions_me` is model-reported | `crates/neil-subscribe/src/connector.rs` |
| Slack post | root message + first thread reply only; `slack_send_message` tool only; redacted | `crates/neil-bridge/src/slack.rs`, `apps/neil-desktop/src/slack_post.rs` |
| Cloud start | `claude --cloud "<task>"` in a PTY; env via `remote.defaultEnvironmentId` | `CloudCliBackend`, `neil spawn --env` |
| Cloud list/follow | headless `claude` session list every 60 s (undocumented requests); fallback `gh` discovery | `apps/neil-desktop/src/cloud_api_source.rs`, `docs/CLOUD_FOLLOW.md` |
| Cloud send | `send_cloud(id, message)` verb | `crates/neil-orchestrator/src/cloud_follow.rs` |
| Local send | `Orchestrator::send_line` with a fresh PTY guard | `crates/neil-orchestrator/src/orchestrator.rs` |
| Local repos | `<work_dirs[0]>/<owner>/<name>`, `[[repos]] path`, `Store::local_repos` | `neil_core::checkout`, `docs/design/tui/08-local-repos.md` |
| Handoff | local → cloud, cloud → local (teleport) | `crates/neil-orchestrator/src/handoff.rs` |
| Notifications | OS only; quiet hours, cap, dedupe | `docs/NOTIFICATIONS.md` |
| Snooze / pin / mute | per session (`user_overlay.snooze_until`) | `crates/neil-storage/src/overlay.rs` |
| Cost | ledger from local transcripts; `daily_warn_usd`; cloud = `unknown` | `docs/LEDGER.md` |
| Workflows | TOML, triggers manual / cron / event, `notify` step | `docs/WORKFLOWS.md` |

Gaps [V]:
- No Copilot (or any bot) reviewer detection. No "review round" notion.
- No link PR ↔ Slack thread. No reply into an existing thread. No thread follow state
  (`slack_threads` table 0003 is unused).
- No reply to a GitHub review thread, no thread resolve.
- Remote Control not used. No environment list. Cloud cost unknown.
- No mention inbox, digest, reminders on non-session rows, focus mode, quick capture.

## 2. Topic A facts: review loop

Copilot review:
- Request: `gh pr edit N --add-reviewer @copilot` [V GH-CCR]. REST:
  `POST /repos/{o}/{r}/pulls/{n}/copilot-code-review` → 201 PENDING, 409 already pending,
  422 no quota, 429 rate-limited [V GH-CR]. The same call re-requests after a push.
- Rulesets can auto-review, and "Review new pushes" re-reviews each push [V GH-CCR].
- Default review state is `COMMENTED`, not an approval. An opt-in setting lets it approve; a push
  dismisses that [V GH-CCR]. So "Copilot is happy" = latest Copilot review on the head SHA
  has zero inline comments (or `APPROVED` where enabled).
- Copilot does not read replies to its comments [V GH-CCR]. Resolving threads is for humans.
- Author login in `/pulls/{n}/reviews` is probably `copilot-pull-request-reviewer[bot]` [U].
- Cost is per review, about 0.25 to 10 USD by effort; default about 1.50 USD [V
  `docs.github.com/en/copilot/concepts/agents/code-review`]. A blind re-request loop costs money.
- `gh event listen --resource <PR_URL> --event com.github.pull_request.review.submitted.v1`
  pushes events instead of polling; 24 h expiry, events can be lost or duplicated [V GH-EV].
- A 304 conditional GET does not count against the primary rate limit [V
  `docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api`].

Cloud session side:
- `claude -p "msg" --cloud <session_id|URL>` queues a follow-up into an existing cloud session
  and exits; `--output-format json` gives `{ok, session_id, url}` [V WEB]. This is the documented
  local → cloud hand-off for findings.
- Auto-fix reacts to CI failures and review comments by itself; needs the Claude GitHub App [V WEB].
  A cloud session can subscribe to PR activity [O].
- A cloud session cannot answer a Claude Tag session by message: what a Tag session posts goes to
  its Slack conversation only [O]. A cloud session "can't use `SendMessage` to answer a message
  from another machine" [V XS].
- Whether a plain cloud session can post to a Slack thread through the Slack connector: [U]. The
  owner reports it does not work reliably. Treat as "no".
- The GitHub proxy blocks GraphQL in cloud sessions [V ENV]. So a cloud session cannot read
  `reviewThreads` with `gh api graphql`; Neil locally can.

Claude Tag (reviewer in Slack):
- Team and Enterprise. `@Claude` in a channel starts a session; each thread binds to its own
  session; thread replies steer it with no new mention [V TAG].
- It can follow a thread or channel and "subscribe to PR #N" (wakes on comment, failed check,
  merge) [V TAG]. A follow from a thread ends after 7 idle days.
- Cannot post in Slack Connect, private or shared channels [V TAG].

Slack from the local machine:
- Official `slack` CLI has `slack api <method> k=v` [V SL `/tools/slack-cli/reference/commands/slack_api`]
  but takes a token from flag or env. That breaks "no tokens in Neil" unless the CLI's own stored
  login is enough [U].
- Official Slack MCP server `https://mcp.slack.com/mcp`: search, read threads, send [V SL `/ai/mcp-server`].
  This is what Neil's connector path already rides on.
- `conversations.replies` for new non-Marketplace apps: 1 request/min [V SL
  `/changelog/2025/05/29/rate-limit-changes-for-non-marketplace-apps`]. Polling many threads with
  an own app is slow; the connector path is not that app.

## 3. Topic B facts: cloud vs local

- Environment = network level + env vars + setup script + network secrets [V ENV].
- Network: None / Limited (default allowlist + listed hosts) / Full. GitHub proxy, enabled
  connectors and network-secret hosts are always reachable [V ENV].
- Env vars are plain text and readable by every command and every user of the environment [V ENV].
  **Never put a secret there.**
- Network secrets: stored outside the VM, injected by the proxy per host after the request leaves
  the VM, value not readable again, not in env vars [V ENV]. Not injected for GitHub, the
  Anthropic API, package registries, or setup-script requests [V ENV].
- Setup script: root, Ubuntu 24.04, ≤ 64 KB, about 5 min, runs before env vars exist, result is
  cached as a snapshot (rebuilt on edit or after about 2 days) [V ENV].
- GitHub credentials never enter the VM [V WEB].
- Repos: chosen in the selector, several per session [V WQ]. `claude --cloud` takes one repo [V WEB].
  A session can attach another repo mid-session with an `add_repo` tool, subject to the
  workspace's allowed repos [O]. URL pre-fill: `claude.ai/code?prompt=…&repositories=…&environment=…` [V WQ].
- `/remote-env` sets `remote.defaultEnvironmentId`; `--environment` is self-hosted only [V ENV].
- No documented non-interactive cloud session list [U]. Neil's list depends on undocumented requests.
- Remote Control: `claude remote-control` (server mode, `--spawn worktree`, `--capacity`) lets
  claude.ai or mobile drive sessions that run on the local machine; outbound HTTPS only; transcript
  stored on Anthropic servers [V RC]. A cloud session can also attach one local folder through the
  desktop app; Mac/Linux, Pro/Max/Ultra, session becomes trusted-devices-only [V WEB].
- Scheduled tasks: cron ≥ 1 h, API fire, GitHub events; each fire is a new session in the docs [V RT].
  A one-shot or cron task can also fire into an existing session [O].
- Teleport is cloud → local; needs clean tree, same repo, pushed branch [V WEB].

## 4. Topic C facts: Slack mentions

- Local today: connector subscription + event workflow + OS notification [V repo]. Costs one cheap
  model run per poll; mention flag is model-reported.
- `search.messages` needs a user token with `search:read` [V SL]. `app_mention` fires for bots only [U].
  So "mentions of the owner" has no bot-token push path; it is a search by a user identity.
- Cloud options: (1) Claude Tag follows a channel and reports in a chosen place [V TAG]; it needs
  `@Claude` or "Respond automatically", and stops reading after about 100 messages without its
  involvement [V TAG]. (2) An hourly scheduled task with the Slack connector that searches mentions [V RT, min 1 h].
  (3) Channels (`--channels`) push events into a running local session; sources are Telegram,
  Discord, iMessage, custom; no Slack source [V CH].
- No cloud path is faster than hourly unless Claude Tag is in the channel.

## 5. Topic D facts: comparable tools

- Snooze and reminders on any inbox item: Linear inbox [V `linear.app/docs/inbox`].
- Done / Saved states and saved filters: GitHub notifications [V
  `docs.github.com/en/subscriptions-and-notifications/get-started/configuring-notifications`].
- State sections "Needs your review / Returned to you / Waiting / Approved / Drafts": Graphite [V `graphite.com/docs/pr-inbox`].
- Per-repo sections and custom key actions: gh-dash [V `github.com/dlvhdr/gh-dash`].
- Neil already has: PR lens groups, session snooze, catch-up `w`, Feed lens, usage forecast.

## 6. Questions for round 2

1. Who drives the loop: Neil as a state machine per PR, or a prompt to the session?
2. Slack thread watch: connector poll (cost, 5 min) vs Claude Tag follow vs nothing new.
3. Post "fixed" replies: extend `ClaudeSlack` to reply by `thread_ts`. Auto or behind a key?
4. Cloud bridge: URL pre-fill vs `claude --cloud` vs Remote Control server. Which is default?
5. Mention authenticity: how to trust `mentions_me`.
6. Which productivity ideas survive value/effort.
