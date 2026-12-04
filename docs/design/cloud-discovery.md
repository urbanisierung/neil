# Cloud discovery: find and follow cloud sessions Neil did not start

Status: design, 2026-12-04. Base layer: hook-free discovery (always on). Optional layer: status ref
written by a hook (opt-in, unverified until the user runs docs/VERIFY-CLOUD.md).

## Decision

Hook-free. Neil reads what every cloud session already leaves on GitHub, with the user's own
local `gh` login. Nothing is installed in, sent to, or written by the cloud session.

Signal: a cloud session pushes a `claude/<name>` branch, and each of its commits ends with
`Claude-Session: https://claude.ai/code/session_<id>`. Branch + trailer = session identity.

## Facts

Checked inside a cloud session (child session, this repo, 2026-12-04):

* [checked] Commits: author `Claude <noreply@anthropic.com>`, trailers `Co-Authored-By: Claude <model>`
  and `Claude-Session: https://claude.ai/code/session_<id>`. 31 commits on the default branch match
  `search/commits "Claude-Session"`.
* [checked] One branch carries many sessions: `claude/adoring-franklin-auyz4s` has 21 distinct
  trailer ids in its last 100 commits. The trailer, not the branch, identifies the session.
* [checked] Pushes appear as `PushEvent` of the **user's** login (`actor = urbanisierung`), payload
  `{ref, head, before, push_id}` (no commit list). `repos/{r}/events` gives `ETag` and
  `X-Poll-Interval: 60`.
* [checked] PR body ends with the session URL.
* [checked] `~/.claude/settings.json` does not exist in this session. The harness runs with its own
  `~/.claude/launcher-settings.json` (edit-denied) that already holds a `Stop` hook. So in an
  environment without Neil's setup script nothing reports, which is every phone/web session.
* [checked] Writing a probe hook to `~/.claude/settings.json` from inside the session was refused
  by the permission classifier. The hook path can not be verified from here.
* [checked] Nothing on GitHub links a child session to its parent, and nothing shows subagents.
  `CLAUDE_CODE_CHILD_SESSION=1` exists only in the container env. Sibling ids share a prefix
  (time-ordered ids), which is not a relation.
* [checked 2026-12-03] Proxy: create/force-update of `claude/*` yes; delete, `refs/neil/*`,
  commit-status writes no. Leftover: `claude/neil-status-probe`.
* (unverified) `GET /users/{login}/events` with the user's local token lists private-repo
  pushes (documented; the cloud proxy scope blocked the test). Verify locally.
* (unverified) The branch is pushed only at the first commit, so a session with no commit is
  not visible.
* (unverified) Events API delay (GitHub documents 30 s to 6 h). Known branches are therefore
  polled by ref, not by events.

## How it works

Source kind `cloud_discovery` (`apps/neil-desktop/src/source.rs`), pure parsing in
`neil-core::cloud_discovery`. All calls are read-only `gh api -i` shapes with ETag.

1. **Enumerate repos.** Union of (a) repos in the source's `repos` list and the profiles' `repos`;
   (b) if `scan_account = true` (default): `user` (login, once) then `users/{login}/events`:
   every `PushEvent`/`CreateEvent` with `ref` under `claude/` adds its repo for 14 days.
   This is the phone case: no Neil config needed, the user's own push names the repo.
   (c) `cloud_scope` of the profiles: `owner/name` is watched directly, `owner/*` is enumerated
   (`orgs/{o}/repos`, else `user/repos` / `users/{o}/repos`, sorted by push, at most every 10 min,
   only repos pushed within the adopt age). (d) the repos of Neil-started cloud rows, so they are
   followed without the event feed. With a scope configured, event-feed repos outside every scope
   are not watched.
2. **List branches.** Per repo: `repos/{r}/git/matching-refs/heads/claude` gives every
   `claude/*` ref + sha in one call. 304 = nothing changed anywhere in that repo.
   Ownership comes from `repos/{r}/activity?actor={login}&time_period=month` (read per
   non-configured repo, ETag; the event feed lags by hours): a `claude/*` push or creation by
   the user makes the branch theirs. A 403/404 there means "no info" for that repo, no back-off.
3. **Read sessions.** Per ref the user owns (or any ref of a configured repo) whose sha changed: `repos/{r}/commits?sha=<branch>&per_page=50`.
   Parse trailers → per session id: first/last commit time, commit count, last subject.
   Ids pass `claude_ai::valid_session_id`. Commits without a trailer are ignored.
4. **Adopt / dedupe.** Lookup by `cloud_session_id` over live + archived rows.
   Known → only emit activity. Unknown → insert a row: `location = "cloud"`, `state = discovered`,
   title = `<branch> · <last subject>`, `agent = "claude"`, event `session.discovered
   {repo, branch, url}`. Archived rows stay archived (no resurrection).
5. **Status** (event `session.cloud_activity {branch, last_commit_at, commits}`), from commit time
   and the existing PR tracker:
   `cloud_active` last commit < 15 min · `cloud_quiet` < 24 h · `cloud_stale` ≥ 24 h (polled by
   the repo call only) · `cloud_pr` as today (never overwritten by activity) · `cloud_done` branch gone (a merged PR
   usually deletes it; a PR merge alone does not set it yet).
   Honest limit: this is push activity, not busy/idle of the turn.
6. **Relations.** Sessions sharing repo + branch form one group: the session with the oldest
   commit is the root, later ones are its children (`parent_id`), shown as "same branch
   (inferred)". A session Neil started stays the root of its branch. Subagents of a cloud session
   are not observable and are not drawn.
7. **Cleanup.** Discovery writes nothing remote. One-time: Neil deletes leftover
   `claude/neil-status/*` branches it sees in step 2 (existing `git_delete_status`, once per run, only through a
   checkout Neil already knows for that repo; else they are ignored).

## Rejected

| Alternative | Why not |
|---|---|
| Status hook as the **only** signal | Unproven load path, needs per-environment setup, so alone it never covers a phone session in a fresh environment. Kept as the optional layer below. |
| Private `/v1/code/sessions` + claude OAuth token | Off-limits (security rule). |
| Relay / webhook URL inside the session | Secret in a web session. Off-limits. |
| Hook committed to each repo (`.claude/settings.json`) | Not "any repo", pollutes repos, still unproven. |
| `search/commits` for the trailer | Default branch only; sessions live on unmerged branches. |
| PR-body search only | Finds nothing before the PR exists. Kept as today's `cloud_pr` path. |
| GitHub webhooks | Needs a public endpoint + secret; not local-first. |

## Edge cases

| Case | Behaviour |
|---|---|
| Several sessions on one branch | Split by trailer; grouped as inferred siblings under the oldest. |
| No commit yet / no repo | Not visible. Appears at first push. Documented limit. |
| Repo not configured in Neil | Found through the account event scan. |
| User CLAUDE.md removes the trailer | Commits ignored; a `claude/*` branch with zero trailers yields one row keyed `branch:<repo>#<branch>` with no claude.ai link (state `discovered`, "no session id"). |
| Branch not under `claude/` (user-named) | Not found by ref listing. `all_branches` is parsed but not implemented yet (ignored). |
| Fork | Refs are listed on the repo that received the push (the event's repo). PR lookup uses `head=<owner>:<branch>`. |
| Rate limit | 304s are free. On 403/429 or `gh` down: back off like `github_pr` (doubling, max 30 min). |
| Stale / abandoned | `cloud_stale` after 24 h; auto-archive by the existing rule after `auto_archive_after_secs`; branch deleted → `cloud_done`. |
| Archived in Neil | Dedupe includes archived rows; never re-adopted. |
| Offline Neil catching up | Step 2 lists current refs regardless of age; commits (last 50) rebuild sessions. Events are only a repo hint. Sessions whose commits are older than the 50 and already merged are not listed (default 3-day cutoff for adoption anyway; finished adopted rows older than that are archived on the next poll, Neil-started rows never). |
| Sessions Neil started | Same `cloud_session_id` → no second row; they also get `cloud_activity`. |
| Several GitHub accounts / profiles | A profile with `gh_config_dir` has its own source and login. `profiles.<p>.cloud_scope` routes repos to profiles (first match, else the default profile if it has no scope). |
| Force-push / rebase | Sessions are re-read from the new tip; a session that vanished from the branch keeps its row and gets no further activity. |
| Branch deleted while Neil is closed | Not noticed (the branch-gone check compares with the refs seen earlier in the same run). |
| Shared repo (other people's `claude/*` branches) | Adopt only when the branch was pushed by the user (activity API or own event feed, kept in memory 14 days), or a session of the branch is already a live row. This holds for a configured repository too (`source.repos`, `[[repos]]`, a profile's `repos`): being listed makes it watched, not yours. In a configured repository other branches are read (never adopted) so that a session Neil already knows gets activity; elsewhere they are not read. No ownership information (activity API refused and no event feed) means nothing is adopted. |

## Traffic budget (per 60 s tick)

* 1 × `users/{login}/events` (ETag, 304 free); 1 × `activity` per non-configured watched repo (ETag); owner listings every 10 min.
* 1 × matching-refs per watched repo (ETag, 304 free). Repos with no change for 24 h: every 10th tick.
* 1 × commits per branch whose sha changed. Typical: 0–2.
* Idle steady state: ~0 rate-limit cost. Cap: 30 repos, 10 commit reads per tick, rest next tick.

## Optional layer: status ref (opt-in)

User feedback 2026-12-04: children and subagents must be visible (also when done), and a coarse
live state (busy / idle / done) is wanted, no history. Only something running in the session can
report that, and only a hook does it with zero model tokens. So the hook returns, as an opt-in
layer **on top of** discovery. If it does not load, nothing breaks: the base layer still works.

* **Writer** (cloud session, `neil sessions cloud-hook --setup-script` pasted into the environment's
  setup script): plain `sh` + `git` plumbing, silent, always exit 0, no secret. One file
  `status.json` `{v, state, children:[ids], subagents:[{id,type,state}]}`, sorted keys, as **one
  orphan commit** with fixed author/date, force-pushed to `claude/neil-status/<own session id>`.
  Same status = same hash = no push. Pushes only on a change of state/children/subagents, not per
  tool call. Finished subagents and children stay in the file (state `done`), capped at 50.
* **Reader** (Neil, on = `status_ref = true` on the `cloud_discovery` source): the refs arrive for
  free in step 2 (`matching-refs/heads/claude/` already lists `claude/neil-status/*`). Changed sha →
  `repos/{r}/contents/status.json?ref=claude/neil-status/<id>` → `session.cloud_status`. No
  checkout needed, so it works for a repo Neil has never cloned.
* **Effects in Neil:** state `cloud_busy` / `cloud_idle` / `cloud_done` wins over the commit-time
  states. `children` gives the **true** parent (replaces "same branch, inferred"; a child with a
  status ref but no commit yet becomes visible). `subagents` are drawn as leaf rows under the
  session, with a light, kept when done.
* **Cleanup** (Neil only; the proxy refuses deletes in the session): when the session is done or
  archived, or the ref is older than 7 days, `gh api -X DELETE
  repos/{r}/git/refs/heads/claude/neil-status/<id>` (new write shape, path fixed to that prefix +
  a valid id). Neil deletes **only ids of sessions it has adopted for the scanned login**.

### Multi-contributor side effects

| Concern | What happens | Mitigation |
|---|---|---|
| CI on push (GitHub Actions) | A push runs the workflows found **in the pushed commit**. The orphan commit has only `status.json`, so none run. | By construction. (unverified: verify step b) |
| External CI / deploy previews (Vercel, Netlify, CircleCI, webhooks) | They receive every push webhook and may build the ref. | Few pushes (state changes only). Documented; exclude `claude/neil-status/*` in that tool, or leave the layer off for that repo. |
| Branch clutter for others | One extra branch per running session of users who opted in. | Fixed prefix, deleted when done, 7-day sweep of own refs. |
| "Compare & pull request" banner | Shown only to the pusher (the user), for about an hour. | Accepted. |
| Notifications / PR noise | Branch pushes send no notifications and create no PR. The orphan commit shares no history, so it can not be merged by accident. | By construction. |
| History pollution | Force-push of an orphan: one unreachable commit per state, garbage-collected by GitHub. Nothing on any real branch. | By construction. |
| Clobbering another user's status | The ref name contains the writer's own session id; nobody else writes it. | By construction. |
| Another user's Neil deleting my ref | Deletes only adopted ids of its own login. Unknown refs are never touched. | Rule in the reader + test. |
| Branch protection / rulesets on `claude/*` (no force-push, required PR) | The push is refused; the hook stays silent. | Falls back to the base layer. Verify guide says how to see it. |
| Repo without push rights (fork PR session) | Push refused, silent. | Base layer. |
| Collaborator forgets cleanup / Neil never runs | Stale refs stay. | `neil doctor` lists own stale status refs; they are tiny and inert. |

## Removed, then restored as opt-in

The first cut removed the hook. After the feedback above it is restored behind `status_ref`
(default off): `neil-core::cloud_hook`, CLI `neil sessions cloud-hook --setup-script`, states
`cloud_busy` / `cloud_idle`. Not restored: the checkout-based `git ls-remote` / `fetch` /
`cat-file` reader (replaced by the two `gh api` reads above).

## Decisions (2026-12-04, confirmed by the user)

1. Status ref layer: off by default (`status_ref = false`). Docs warn that external preview deploys
   (Vercel, Netlify) may build every pushed ref: keep it off in such repos or add an ignore rule
   for `claude/neil-status/*`.
2. GitHub accounts: one local `gh` login by default; optional per-profile `GH_CONFIG_DIR`.
3. `scan_account` defaults to on (own event feed, read locally).
