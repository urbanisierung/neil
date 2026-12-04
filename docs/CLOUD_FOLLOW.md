# Following cloud sessions from Neil

Neil runs a cloud session as a local `claude --cloud "<task>"` process. This page says what
claude 2.1.x does with that, what Neil does after, and what is still unverified.

## What claude does (real captures, 2026-12-03, logged-in account)

```text
$ claude --cloud "say hi and stop"
Created cloud session: Say hi and stop
View: https://claude.ai/code/session_013rdtRmtj82hdAobEo7kNqu?from=cli&m=0
Resume with: claude --teleport session_013rdtRmtj82hdAobEo7kNqu
```

The command then **exits at once** (exit 0). The session runs on in the cloud.

```text
$ claude --cloud session_013rdtRnq67xjEu1FvVWqBhy
Error: Attaching to an existing cloud session is not enabled for your account.
```

**Attaching is gated per account.** `--help` says `--cloud <session_id|url>` attaches, but
claude refuses it for accounts that do not have it.

| Need | claude | Neil |
|---|---|---|
| Create | `claude --cloud "<task>"`: prints the title, the `View:` URL and a teleport hint, then exits. | Reads the id from the `View:` URL. After exit 0 the session goes to the state `in_cloud`, not "done". |
| Open in a browser | `https://claude.ai/code/<id>` | Palette "Open session on claude.ai" (`Shift+O`). The link is shown without the query string. |
| Pull it here | `claude --teleport <id>` in a checkout of the same repository. Needs a clean git state (it offers to stash), a pushed branch and the same login. It works one way only. | Palette "Teleport cloud session to this machine". |
| Attach live | `claude --cloud <id>`, if the account allows it. | Palette "Attach to cloud session (follow live)". It is hidden for a profile after claude refused it once. |
| Status / transcript / list | **No CLI command** (docs and `--help`). `--resume` does not list cloud sessions. | Not used. |
| Result | Claude pushes a branch and usually opens a PR that links back to `claude.ai/code/<id>`. | GitHub discovery (below). |

## What Neil does

* **After create:** the id is read off the screen (`csid.rs`; the `?from=cli&m=0` after it
  ends the id). When claude exits 0, Neil emits `session.in_cloud` with the claude.ai URL.
  The session stays `exited` and its state is `in_cloud` (green, "running in cloud").
  Neil never restarts the process on its own.
* **Getting the result back without attaching:** the desktop app's `github_pr` source
  (`apps/neil-desktop/src/source.rs`) checks each cloud session that has a repository, a
  claude.ai id and no PR yet. It runs
  `gh pr list -R <repo> --state all --search <session id> --json number,url,state`
  (new read-only shape `gh_pr_search`; the id must pass
  `claude_ai::valid_session_id`, so it can never be a flag or a search operator). The
  first check runs at once. After that it backs off: 60 s, doubling, up to 30 min. A PR
  found this way, or one whose link the session printed, is tracked like any other PR.
  The session gets `session.cloud_pr`: state `cloud_pr` (blue), which sends an OS
  notification by default (attention rule `cloud_result`). The PR card then follows
  open / review / merged.
  This needs a `[[source]] kind = "github_pr"` entry (it is in the example config) and a
  `gh` that is logged in.
* **Attach:** `Orchestrator::follow_cloud(id, Attach)` runs `claude --cloud <id>` in the
  same session view. If the screen shows "not enabled for your account", Neil records
  `session.cloud_attach_unavailable` for the profile and keeps the session `in_cloud`
  (no failure, no notification). It never retries. Attach then disappears from the
  palette for that profile, and a call through the API is refused with the reason.
  "Resume session" after a restart does the same.
* **Teleport** (verified on a real account: plain `claude --teleport <id>` works) runs as a
  local session in the session's checkout. The checkout is checked again against the
  profile's `work_dirs`, and teleport is refused when it is gone. The row becomes `local`.
  For up to 10 min Neil watches claude's project folder,
  `<CLAUDE_CONFIG_DIR or HOME/.claude>/projects/<cwd, every non-alphanumeric as '-'>`
  (claude 2.1.335's encoding). When exactly one new `<uuid>.jsonl` appears there, Neil
  stores its uuid, so a restart can offer `claude --resume <uuid>`. If there are none, or
  more than one (another claude in that folder), nothing is stored and the session is not
  resumable, with the reason.
* A re-attach does not record PR links again when they are already known.
* No secret is involved. claude and gh use their own logins. Only the claude.ai id and
  PR URLs reach events and the UI.

## Not verified against a real claude / GitHub

* Whether GitHub search finds the session id inside the `claude.ai/code/session_…` link in
  a PR body (tokenization). If it does not, only PR links printed on screen are found.
* Whether the teleported conversation's transcript is a new `<uuid>.jsonl` in the project
  folder, and whether `--resume <uuid>` reopens it.
* Whether the refusal text is the same on every platform and version (the check uses the
  substring `not enabled for your account`).
* Attach on an account where it is enabled.

## Discovery: sessions Neil did not start

Or run the checks in the app: palette → Try cloud discovery.

A cloud session you start on your phone or on the web is not known to Neil. Neil finds it
from what the session leaves on GitHub, with your own local `gh` login (source
`kind = "cloud_discovery"`, in the example config). No hook, no setup script and no secret is
involved. Nothing is installed in or sent to the cloud session. Neil writes nothing remote
except one thing: it deletes leftover `claude/neil-status/*` branches of the old status hook,
once, only in a repository where it already has a checkout.

**What is read** (all read-only `gh api` calls with ETag):

1. Your own push events (`users/<login>/events`): a push to a `claude/*` branch tells Neil
   which repository to watch. This is why a phone session needs no Neil config.
2. The `claude/*` branches of each watched repository (`git/matching-refs/heads/claude/`).
3. For a branch that changed: its last 50 commits. Each commit of a cloud session ends with
   `Claude-Session: https://claude.ai/code/session_<id>`. That trailer is the session id.
   One branch can hold many sessions; Neil splits them by trailer.

A session Neil has not seen gets a row: location cloud, status exited, state `discovered`,
event `session.discovered {repo, branch, url}`. A session Neil started, or already archived,
gets no second row. A `claude/*` branch with no trailer at all gets one row without a
claude.ai link.

**States.** They show push activity, not whether the turn is busy or idle (events
`session.cloud_activity {branch, last_commit_at, commits, state}`):

| State | Meaning |
|---|---|
| `cloud_active` | last commit less than 15 minutes ago |
| `cloud_quiet` | last commit less than 24 hours ago |
| `cloud_stale` | last commit 24 hours ago or more |
| `cloud_pr` | a PR exists (as before; activity never overwrites it) |
| `cloud_done` | the branch is gone (a merged PR usually deletes it) |

**Tree.** Sessions on the same repository and branch are grouped: the one with the oldest
commit is the root, the others are its children, shown as "same branch (inferred)". A
session Neil started stays the root of its branch.

**Limits.**

* A session with no commit yet, or with no repository, is invisible. It appears at its first push.
* There is no true parent and child between cloud sessions, and no cloud subagents. Nothing on
  GitHub shows them. Only the inferred same-branch grouping exists.
* One `gh` login is used for everything (`gh auth switch` decides which).
* A branch that is deleted while Neil is closed is not noticed as `cloud_done`.
* After a restart, a repository that is not in your config is found again at your next push.
* Branches not under `claude/` are not found (`all_branches` is not implemented yet).

**Config.** The example config has this; `scan_account = false` turns off the event scan.

```toml
[[source]]
id = "cloud"
kind = "cloud_discovery"
every_secs = 60
# repos = ["acme/api"]     # always watch these (profile repos are added automatically)
# scan_account = true      # find repositories from your own push events
# adopt_max_age_days = 30  # ignore sessions whose last commit is older
```

**Traffic.** Per 60 s tick: one events call, one branch list per watched repository, and one
commits call per branch that changed. Unchanged answers (304) cost no rate limit. At most 30
repositories and 10 commit reads per tick. On 403, 429 or a missing `gh`, Neil backs off
(doubling, at most 30 minutes). The design is in `docs/design/cloud-discovery.md`.

## How to verify on a logged-in machine

1. In a pushed repository that has the Claude GitHub App, run
   `neil spawn --cloud --task "add a line to README and open a PR"`.
   Expected: the terminal shows the three lines above. The session goes to `in_cloud`, and
   Session info shows the claude.ai link without `?from=…`.
2. Wait for the cloud session to open its PR (watch it on claude.ai). Expected: within one
   source tick plus the back-off (at most a few minutes), the session goes to `cloud_pr`.
   You get one OS notification, and "Open pull request in browser" opens it. Check by hand
   that `gh pr list -R <repo> --state all --search <session id>` lists it.
3. Palette "Attach to cloud session". On an account without attach: no error state, the
   session stays `in_cloud`, and Attach disappears from the palette. On an account with
   attach: the live transcript appears.
4. Palette "Teleport cloud session to this machine": you are asked to stash if the
   checkout is dirty. Then the branch is checked out and the conversation goes on locally.
   Restart Neil: "Resume session" is offered for it.

5. Discovery. Run `gh api users/<login>/events` and look for a `PushEvent` to a `claude/*`
   branch of a **private** repository. (Not yet verified: the docs say private pushes are
   listed for your own token.) Start a cloud session on your phone, make it commit, and
   note when the event shows up (not yet verified: GitHub documents a delay of 30 seconds to
   6 hours). Expected in Neil within a minute or two of the branch appearing:
   a row in the repository's group with the `discovered` mark, state `cloud_active`, then
   `cloud_quiet` after 15 minutes. Check by hand with
   `gh api repos/<repo>/git/matching-refs/heads/claude/`. A session that has not committed
   yet must not show up. A second session on the same branch shows as an indented child.

Report any difference as a row in `docs/design/claude-wrapper-audit.md` section 4.

## Optional status ref (`status_ref = true`)

`neil sessions cloud-hook --setup-script` prints a bash script for the environment's setup
script. It installs a user-level hook (plain `sh` + git plumbing, silent, always exit 0, no
secret) that force-pushes one orphan commit holding `status.json`
(`{children, state: busy|idle|done, subagents:[{id,state,type}], v:1}`, at most 50 children /
subagents) to `claude/neil-status/<own session id>`. Same status, same commit, no push.
With `status_ref = true` on the `cloud_discovery` source Neil reads it (`gh api
repos/<r>/contents/status.json?ref=...`, no checkout) for sessions it knows: event
`session.cloud_status {state, hook_state, children, subagents, ref}`, states `cloud_busy` /
`cloud_idle` / `cloud_done` (they win over the commit-time states, never over `cloud_pr`),
`children` become the true `parent_id` (a child with only a status ref becomes a `discovered`
row), subagents are in the event data. Neil deletes the ref (`gh api -X DELETE`) only for
sessions it has a row for, in that row's repository, when the session is done, archived, or
the ref did not change for 7 days (counted from when Neil first saw it). Off: the refs are
ignored. A profile may set `gh_config_dir` to scan with another `gh` login.

**Enable it (opt-in, off by default).**

1. In the config, on the `cloud_discovery` source: `status_ref = true`.
2. Run `neil sessions cloud-hook --setup-script` and paste the output into the claude.ai
   environment's setup script. Nothing is committed to the repository.
3. `scan_account` (default `true`) still finds repositories from your own push events; set it
   to `false` to watch only `repos` and the profile repositories.
4. For a second GitHub login set `profiles.<p>.gh_config_dir` (a `gh` config folder). Neil
   scans that profile's repositories with that login, other profiles keep the default one.

```toml
[[source]]
id = "cloud"
kind = "cloud_discovery"
status_ref = true
# scan_account = true      # default

[profiles.work]
gh_config_dir = "~/.config/gh-work"
```

**WARNING: external preview deploys.** The hook pushes a branch `claude/neil-status/<session id>`
to the repository. Services that build every pushed ref (Vercel, Netlify, Cloudflare Pages
previews and the like) may start a build for each of these pushes. Keep `status_ref` off in
such repositories, or add an ignore rule for `claude/neil-status/*` (for example Vercel's
Ignored Build Step or the branch filter of the Netlify deploy settings) before you turn it on.

What it shows in the window (true children, subagent leaf rows, Branch row): UX.md section
"Sessions" and shots 141-143.

Design and side effects: [design/cloud-discovery.md](design/cloud-discovery.md).
