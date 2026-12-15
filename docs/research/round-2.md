# Research round 2: evaluation (2026-12-13, lane `stage/tui16-research`)

Builds on `round-1.md` (facts, tags [V]/[O]/[U]). This round picks options. Round 3 plans them.

Hard constraints used as filters:
- **K1** no token in Neil (only `gh`, `claude`, the user's connectors).
- **K2** nothing blocks the UI thread (jobs + `Msg`).
- **K3** multi-contributor safe: Neil writes only on the owner's own PRs and threads, every outward
  write is idempotent and journaled, only the leader instance polls.
- **K4** public repo: demo data only (`acme/widgets`, `#reviews`).
- **K5** untrusted text (GitHub, Slack) is data: redacted, clipped, never executed as instruction by Neil.
- **K6** anything that needs a secret runs locally.

## A. Review loop

### A1. Who drives

| Option | For | Against | Verdict |
|---|---|---|---|
| Neil state machine per PR | deterministic, survives session sleep, works for local and cloud sessions, `gh` GraphQL works locally | new table and poller | **choose** |
| Prompt the cloud session to do all | no Neil work | this is what fails today; GraphQL blocked in cloud; cannot answer Tag | reject |
| Claude Tag drives ("subscribe to PR") | real push | Tag cannot hand findings to the coding session; Team/Enterprise only | use as helper only |

The loop, one row per PR (`review_loop`), owner's PRs only:

```
copilot_wait → copilot_findings → fixing → (push) → copilot_wait …  [max_rounds]
            ↘ copilot_clean → slack_posted → slack_wait → slack_findings → fixing → (push)
                                                        ↘ slack_replied → slack_wait … → done
```

- `copilot_clean` = latest Copilot review is on the head SHA and has zero inline comments, or is
  `APPROVED`. Bot identity comes from `gh` JSON (`author.login` + type `Bot`), not from text.
  The login is configurable; the default is [U] and must be checked on a real PR in the lane.
- `fixing` ends when the head SHA changes **and** the session is idle. No model judges "fixed".
- `done` = Slack reviewer posts no finding after a reply, or the owner presses done, or the PR merges/closes.

### A2. Handing findings to the session

- Cloud session: `claude -p "<brief>" --cloud <id>` [V]; Neil has `send_cloud`.
- Local session: `send_line` with a fresh PTY guard.
- The brief is built by `pr_task::AddressReview` (exists) from unresolved threads. Slack findings
  get the same wrapper: fixed header by Neil + quoted, clipped, redacted finding text.

Risk: this is a prompt-injection path (K5). A PR comment or Slack message becomes session input.
Decision:
- Default **manual**: the row shows "3 findings"; one key opens the editable brief; Enter sends. Keeps H20.
- Opt-in **auto for Copilot only** (`[review_loop] auto_copilot = true`): the author is a
  `gh`-verified bot and comments on other people's PRs are never used. Capped by `max_rounds` (default 3).
- Slack findings are **never auto**: the author field is model-reported (round 1 §4).

### A3. Re-requesting Copilot

- If a ruleset reviews new pushes, do nothing. Detect: a pending Copilot review request exists after the push.
- Otherwise one compiled write shape: `POST …/copilot-code-review`. Each call costs about 1.50 USD [V],
  so: manual key by default, auto only with `auto_copilot`, never more than `max_rounds`, 409 = already pending = success.
- `gh event listen` (push instead of poll): 24 h expiry and lost events mean polling stays anyway. **Later**.

### A4. Slack side

Watch options:

| Option | Latency | Cost | Verdict |
|---|---|---|---|
| Connector subscription on the thread (exists) | ≥ 5 min | 1 cheap model run per look, ≤ 0.05 USD | **choose**, but only while state is `slack_wait`, with backoff 5 → 15 → 60 min, stop after 24 h, plus a manual "look now" key |
| Own Slack app / `slack api` CLI | fast | needs a token in env (K1), 1 req/min limit for new apps | reject |
| Claude Tag follows its own thread | n/a | Tag already lives in the thread | nothing to build |

Post options:
- Extend `ClaudeSlack` with `reply(channel, thread_ts, text)`. Text is a **fixed template** filled by
  Neil ("Fixed in `abc1234`: 3 findings addressed. <PR URL>"), no model wording (H15). Thread
  replies steer the Tag session with no new mention [V], so the reply wakes the reviewer.
- Default: one key, preview, Enter. Auto reply is opt-in (`auto_reply = true`).
- Fallback when Slack post fails or the channel is private/Connect (Tag cannot post there [V]):
  a PR comment through the existing `GhPrComment` shape. If the root post asked Tag to
  "subscribe to PR #N", the comment wakes it [V wake on comment; re-review behaviour U].

Idempotency (K3): each outward step has a key `(repo, pr, head_sha, step)` stored before the
write with compare-and-set; a second instance or a retry sees the key and skips. Leader only.

### A5. Cost and failure bounds

- Per loop: `max_rounds` Copilot (3), Slack looks ≤ 24/day after backoff, all visible on the row.
- Any unknown state (gh error, connector missing, session gone) shows `unknown` and stops the
  loop; it never guesses forward.

## B. Cloud vs local

### B1. Routing rule (Neil decides at spawn)

| Case | Route | Why |
|---|---|---|
| Repo marked `needs_secrets` (or a task the owner marks so) | **local** session; optional Remote Control so it is reachable from web/mobile | K6 |
| One repo, no secrets | `claude --cloud` with the repo's `cloud_env` | exists |
| Several repos | open pre-filled URL `claude.ai/code?prompt&repositories&environment` [V] | `--cloud` is single-repo [V]; no undocumented call |

New config, user file only: `[[repos]] cloud_env`, `cloud_with = ["acme/shared"]`, `needs_secrets`.
Environment ids are account data: never in a repo `neil.toml`, never in docs.

Rejected: Neil adding repos to a running cloud session (only the session's own tool can [O]);
Neil creating or editing environments (no documented CLI); listing environments (same).

### B2. Remote Control

- `claude remote-control --spawn worktree` as a Neil **service row** in a repo folder: the owner
  drives from claude.ai or phone, code and secrets stay local [V]. This is the answer to "I want
  cloud convenience for a repo that needs secrets".
- Risks: transcript is stored on Anthropic servers [V], so a secret that a command prints still
  leaves the machine → the guide says so and Neil's row shows a one-line warning. Process must
  stay up; server gives up after about 10 min offline. Start is manual (a key), never automatic.
- "Cloud session attaches a local folder" [V] is a desktop-app setting, not Neil's. Guide only.

### B3. Secrets model for cloud environments

- Env vars: non-secret config only [V].
- Network secrets hide the **value** from the VM [V], but the session can still **use** the
  credential against that host. A prompt injection can therefore call that API. So: only
  read-only or low-scope keys as network secrets; anything that can write to production stays local.
- Environments by trust tier, not per repo: `base` (Limited, no secrets), `build-<stack>` (setup
  script), `svc-<name>` (one network secret, one host). Fewer environments, smaller blast radius.

## C. Slack mentions

| Option | Works when laptop is closed | Latency | Trust | Verdict |
|---|---|---|---|---|
| C1 local connector poll (exists) | no | ≥ 5 min | model-reported | **primary**, harden |
| C2 hourly cloud scheduled task + Slack connector, result as DM to self / push | yes | ≤ 1 h [V] | model-reported | **fallback**, guide only |
| C3 Claude Tag follows channels, reports in one place | yes | near real time | first-party | **use where available**, guide only; no private/Connect/guest channels [V] |
| Channels (`--channels`) | no | push | n/a | reject: no Slack source [V] |
| Own Slack app with Socket Mode | no | push | exact | reject: token (K1) |

Hardening C1 in Neil:
- Query by the owner's user id (user config), and Neil **verifies locally** that the returned
  text contains the literal `<@ID>` or handle. A model that invents a mention fails the check.
- New `mention` rows: one per thread, with done / snooze / "start session with brief" / "reply".
  Dedupe by `(channel, ts)`; C2/C3 results that arrive in Slack are found by the same search.
- Budget: one search per poll for all channels, not one run per channel.

Neil does nothing in the cloud for C. It documents C2/C3 and dedupes.

## D. Productivity ideas, ranked

| # | Idea | Value | Effort | Verdict |
|---|---|---|---|---|
| 1 | Review queue lens: sections "needs my review / returned to me / waiting (bot or human) / clean", age column, stale marker | high | low-med (data exists) | **keep**, hosts the loop rows |
| 2 | Snooze / remind-at on any row (PR, mention, loop), not only sessions | high | low | **keep** |
| 3 | Focus mode: `focus 45m` = show only needs-me, hold all notifications except `question_waiting` | med | low (quiet hours exist) | **keep** |
| 4 | Daily digest: deterministic text from events since last active day, `neil digest` + one OS notification | med | low (catch-up `w` exists) | **keep, small** |
| 5 | Follow-up nudges ("waiting on review 2 d") | med | low | **fold into 1** (stale marker) and 2 (reminder) |
| 6 | Per-loop cost caps | needed | low | **fold into A** |
| 7 | `gh event listen` push | low now | med | later |
| 8 | Quick capture | low | low | drop: notes `a n` exist |
| 9 | Notification policy matrix per kind/repo | low | med | drop: kinds, quiet hours, cap exist; only add new kinds |
| 10 | Time tracking | low | med | drop: parallel agents make time meaningless; privacy cost |
| 11 | General agent cost budgets | low | high | drop: ledger + `daily_warn_usd` exist; cloud cost is `unknown` and cannot be fixed locally |

## E. Decisions carried to round 3

1. Neil-driven `review_loop` state machine; manual by default; Copilot-only auto opt-in.
2. `ClaudeSlack::reply` with template text; thread watch by connector with backoff.
3. Spawn routing: local / `--cloud` / pre-filled URL; Remote Control as a manual service row.
4. Mention inbox with local literal check; cloud paths are a guide, not code.
5. Review queue lens, generic snooze/remind, focus mode, digest.
6. Open [U] items each lane must verify first: Copilot bot login, connector can reply by
   `thread_ts`, connector search by user id, `claude -p --cloud` behaviour when the session is asleep.
