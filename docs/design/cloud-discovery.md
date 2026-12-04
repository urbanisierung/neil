# Cloud discovery: find and follow cloud sessions Neil did not start

Status: design, 2026-12-04. Replaces the status-branch hook (CLOUD_FOLLOW.md "Live status").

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
2. **List branches.** Per repo: `repos/{r}/git/matching-refs/heads/claude/` gives every
   `claude/*` ref + sha in one call. 304 = nothing changed anywhere in that repo.
3. **Read sessions.** Per ref whose sha changed: `repos/{r}/commits?sha=<branch>&per_page=50`.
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
| Status-branch hook via setup script | Unproven (see facts), needs per-environment setup so it never covers phone/web sessions, one push per turn = traffic and branch litter Neil must delete. User reports it does not work. |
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
| Offline Neil catching up | Step 2 lists current refs regardless of age; commits (last 50) rebuild sessions. Events are only a repo hint. Sessions whose commits are older than the 50 and already merged are not listed (default 30-day cutoff for adoption anyway). |
| Sessions Neil started | Same `cloud_session_id` → no second row; they also get `cloud_activity`. |
| Several GitHub accounts / profiles | v1: the one login of the local `gh` (`gh auth switch` decides). Per-profile `GH_CONFIG_DIR` is open (question below). |
| Force-push / rebase | Sessions are re-read from the new tip; a session that vanished from the branch keeps its row and gets no further activity. |
| Branch deleted while Neil is closed | Not noticed (the branch-gone check compares with the refs seen earlier in the same run). |
| Shared repo (other people's `claude/*` branches) | Adopt only when the repo is in the configured `repos` list (or a profile's) or the branch was seen in the user's own event feed (kept in memory 14 days); else ignored. A session Neil already knows still gets activity. |

## Traffic budget (per 60 s tick)

* 1 × `users/{login}/events` (ETag, 304 free).
* 1 × matching-refs per watched repo (ETag, 304 free). Repos with no change for 24 h: every 10th tick.
* 1 × commits per branch whose sha changed. Typical: 0–2.
* Idle steady state: ~0 rate-limit cost. Cap: 30 repos, 10 commit reads per tick, rest next tick.

## Remove (done)

`neil-core::cloud_hook` (script, setup-script, status parser), CLI `neil sessions cloud-hook`,
the status poll in `source.rs` (`cloud_statuses`), shapes `git_ls_remote_status`,
`git_fetch_status`, `git_cat_status`, states `cloud_busy`/`cloud_idle` in the example config,
the doc section. Keep `git_delete_status` for the one-time cleanup, and `cloud_pr`.

## Open questions for the user

1. Subagents and true parent→child of cloud sessions are not visible without something running in
   the session. Accept "same branch (inferred)" grouping and no cloud subagents?
2. Several GitHub accounts: one `gh` login for all profiles, or per-profile `GH_CONFIG_DIR`?
3. Account scan on by default (reads the user's own event feed, incl. private repo names, locally)?
