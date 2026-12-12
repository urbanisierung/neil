# Following cloud sessions from Neil

Neil runs a cloud session as a local `claude --cloud "<task>"` process. This page says what
claude 2.1.x does with that, what Neil does after, and what is still unverified.

## Main route: the session list of your claude login (`cloud_api`)

**On by default.** With no `cloud_api` source in the config, Neil runs one for you
(`every_secs = 60`, the same back-off while the window is idle) as soon as your local `claude`
is signed in with a claude.ai account. It checks this with its first list request, off the UI
thread. If `claude` is not signed in, Neil stays quiet and asks again every few minutes. To
turn it off, or to change it, write the source yourself (an explicit source always wins):

```toml
[[source]]
id = "cloud-api"
kind = "cloud_api"
every_secs = 60
# enabled = false   # no cloud_api at all, not even the implicit one
```

A session that waits for you (`cloud_waiting`) is red, counts in "need you" (`needs_me`) and
sends the usual notification.

Neil asks your local `claude` for your cloud sessions, the same list the
Claude apps show. Neil starts `claude` in headless mode for each poll, sends it one list request
and stops it. Neil reads no token and sends no message to any session. It needs a `claude` that
is signed in with a claude.ai account (checked with 2.1.336).

* It finds sessions that have no commit yet, and sessions on repositories your `gh` login can
  not read.
* The state is the real one: `cloud_busy`, `cloud_idle`, `cloud_waiting` (a question or a
  permission waits for you), `cloud_failed`, `cloud_done`.
* A session that another session started is shown under its parent.
* A session you archive at claude.ai is archived in Neil. Sessions older than
  `adopt_max_age_days` (default 3) are not added.
* One login is one organization. For a second organization, add a profile with its own
  `claude_config_dir`.
* Profiles that share a login are asked once. `profiles.<p>.cloud_scope` then says which
  profile gets a session, by its repository. When the first profile of the login has a scope,
  a session of a repository in no scope is not added, and an added row whose repository left
  every scope is archived. A session with no repository goes to the first profile.
* `neil doctor cloud` has the check `cloud.api`: it asks `claude` for the list and says how
  many sessions it would follow, or why the list is not available.

The requests Neil uses are internal to `claude` and not documented. If a `claude` update removes
them, or you are not signed in, or your organization turned cloud sessions off, Neil writes the
reason once to the log and the GitHub discovery below does the work as before. GitHub discovery stays as the fallback
for profiles where this does not work. Check your machine with `bash scripts/probe-cloud-api.sh`.



Not done yet: the title of a row does not follow a rename at claude.ai. Outside
`neil doctor cloud`, a refusal is in the log only (no Setup status row).

## Cloud routines (scheduled tasks)

The same `cloud_api` poll also asks `list_cloud_sessions {only_runs: true}`: the sessions your
scheduled tasks started. Neil groups them by `trigger_id` and keeps them in the local database
(30 days, 20 runs per routine, 500 per profile; rows go to a profile by `cloud_scope`). They
show in the Updates drawer (`Shift+U`, filter `routines`). Neil reads no token, so the routine's
schedule, next run and on/off switch are not available; `o` opens the routine on claude.ai.
Neil does not enable, disable or run routines. A `claude` without `only_runs` shows
"routines not available". Design: [design/cloud-routines.md](design/cloud-routines.md).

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

## A cloud session asks you to run something locally (hand-off)

Design: [roadmap-next 4.2](design/roadmap-next.md). Steps 1-4 are in the window; the
return routes R1 (Remote Control) and R2 (attach + `SendCloud`) are not built yet, so the
result goes back by copy (R3).

1. **Read.** When you open a `cloud_waiting` row, the window asks the desktop app's
   `LocalRequests` (`apps/neil-desktop/src/cloud_api_source.rs`) on a blocking thread. It
   reads one transcript page with the login's own CLI (`get_cloud_session_transcript`),
   once per session and state (the last event's time is the key; a failed read is kept too).
   Nothing polls transcripts. The question is redacted.
2. **Classify** (`neil_orchestrator::handoff::classify`): the last assistant entry holds a
   ` ```neil-run ` block, or a shell block plus words such as "on your machine". A hint only.
3. **Show.** The inspector shows **Asks you to run locally**: the question, the command as
   text, "asked explicitly" or "a guess", and a red tag for a command only a person can
   type (a login, a password, a code). The centre pane says the same in words.
   `Enter` / `Shift+R` open a local terminal, `Shift+O` opens claude.ai, `Shift+X` skips.
4. **Run.** The local terminal (`crates/neil-ui/src/gui/terminal.rs`) is your `$SHELL`
   (a known shell by absolute path, else `/bin/sh`; login shell) in a Neil PTY, in the
   session's checkout when it is inside the profile's `work_dirs`, else the profile's first
   folder, else home. Its environment is Neil's allowlist only
   (`neil_backend::shell_command`): no token of Neil's reaches it. The command is pasted
   as one bracketed paste, with escape sequences and control characters removed, so it
   cannot end the paste or press Enter; it is pasted only once the shell turned bracketed
   paste on. **Neil never runs it: your Enter does.** The terminal is a full terminal
   (interactive commands and logins work). It replaces the centre pane of that cloud
   session, under a tab bar with its folder. One local terminal at a time.
   Local surface only: the web surface cannot open it or type into it.
5. **Preview.** `Alt+U` (in the terminal, or from the tab bar) captures the output
   from the line where you first pressed Enter: plain text, secrets masked (`Redactor`),
   cut to 8 KB keeping the first and last lines. The preview shows the exact text that
   would leave the machine. `Enter` copies it and opens the session on claude.ai; `Esc`
   sends nothing. Input typed with echo off (passwords) never reaches the screen, so it is
   never in the capture.
6. **Queue and audit.** A waiting cloud row with a request is also a row of the needs-me
   queue (inbox, `Shift+I`): the window reads up to six waiting rows once when the inbox opens.
   Each stage writes one event, lengths only, never the question, the command or the
   result: `local_request.shown` (first time a request is on screen), `local_request.run`
   (you opened the terminal), `local_request.returned` (you copied the result; `route`
   `copy`). Code: `handoff::record`, `Cmd::Record`, `HubHooks::record`.
7. **Seam for R1 / R2.** `view::local_routes` is the only place that offers a return route.
   R1 (`remote_control`) and R2 (`attach`, needs the `SendCloud` verb) are `false` there
   until a real login is probed (`scripts/probe-cloud-loop.sh`); the card, the events and
   the preview already carry a `Route`, so a new route is one arm in `LocalReturn`.

## Handoff both ways (`H`)

`H` on a session row in the lanes opens the handoff card.

**A local session: "Continue in cloud".** Neil checks, read-only and on a job:

| Check | Fails when | Fix on the card |
|---|---|---|
| Repository allowed | origin is not a GitHub repository in the profile's cloud scope | add it to `cloud_scope`, or `c` copy the brief |
| Tree clean | a file is changed or untracked | `p` asks the session to commit and push |
| Branch pushed | `origin/<branch>` is missing or behind the local branch | `p` |
| Not behind | origin has commits the branch lacks (as of the last fetch) | `p` (the session pulls and pushes) |

Each check is a line with `✓`, `✗` or `?` (git could not say) and its fix. Neil runs only
`symbolic-ref`, `config --get`, `status`, `rev-parse --verify` and `rev-list --count`, with
`GIT_OPTIONAL_LOCKS=0`: no fetch, push, commit or stash, and no file in the repository or
its `.git` changes. `p` sends one line to the local session ("Please commit your current
work on this branch and push the branch to origin …"); you see it in its pane, and the
session does the write with its own tools. `r` checks again.

When every check passes, the brief is an editable field. Neil assembles it without a model:
the title, the repository, the branch, the last prompt you typed in the session (secrets
masked) and the check lines. `Ctrl+S` checks once more and starts a cloud session with the
brief as its task, in the same project. The local row gets `→`, the cloud row `←`; Details
says where the work went, and `o` on either row jumps to the other. The link is a row in
Neil's own database (`links`, kind `handoff`).

**A cloud session: "Work on it here".** The card says where the work lands before you press
a key: "this folder is on the branch already", "this folder is clean: it switches to
`<branch>`", "another worktree has `<branch>`", or "this folder has changes, a separate
worktree is used". Teleport is preselected; `←/→` picks a new local session alongside
instead. `Ctrl+S` (or Enter) starts it. Without a checkout or a known branch the card says
why and starts nothing.


* Whether GitHub search finds the session id inside the `claude.ai/code/session_…` link in
  a PR body (tokenization). If it does not, only PR links printed on screen are found.
* Whether the teleported conversation's transcript is a new `<uuid>.jsonl` in the project
  folder, and whether `--resume <uuid>` reopens it.
* Whether the refusal text is the same on every platform and version (the check uses the
  substring `not enabled for your account`).
* Attach on an account where it is enabled.
* Handoff to the cloud: whether `claude --cloud "<brief>"` starts on the branch the brief
  names (the brief asks the session to check it out; claude has no branch flag that Neil
  knows). Tested with the fake backend only; manual steps in `VERIFY-CLOUD.md` (d).

## Discovery: sessions Neil did not start

Or run the checks in the app: palette → Try cloud discovery.

A cloud session you start on your phone or on the web is not known to Neil. Neil finds it
from what the session leaves on GitHub, with your own local `gh` login (source
`kind = "cloud_discovery"`, in the example config). No hook, no setup script and no secret is
involved. Nothing is installed in or sent to the cloud session. Neil writes nothing remote
except one thing: it deletes leftover `claude/neil-status/*` branches of the old status hook,
once, only in a repository where it already has a checkout.

**What is read** (all read-only `gh api` calls with ETag):

1. Which repositories to watch:
   * `profiles.<p>.cloud_scope` (`owner/*` or `owner/name`). For `owner/*` Neil lists the
     owner's repositories by last push (`orgs/<owner>/repos?sort=pushed`, or the user form of it)
     every 10 minutes and watches the ones pushed within `adopt_max_age_days`.
   * The repository of every cloud session Neil started itself (no config needed).
   * `repos` of the source, `[[repos]]`, `profiles.<p>.repos`.
   * Your own push events (`users/<login>/events`, `scan_account = true`): a push to a
     `claude/*` branch of any other repository. This is why a phone session needs no config.
     Measured: this feed can lag by hours, and it may leave out organization repositories
     behind SAML SSO. It is the fallback, not the main path.
2. Which `claude/*` branches are yours: `repos/<r>/activity?actor=<login>` (pushes by you,
   immediate). In a shared repository only your branches are read. Repositories from the
   legacy lists (`repos`, `[[repos]]`, `profiles.<p>.repos`) count every `claude/*` branch.
3. The `claude/*` branches of each watched repository (`git/matching-refs/heads/claude`).
4. For one of your branches that changed: its last 50 commits. Each commit of a cloud session
   ends with `Claude-Session: https://claude.ai/code/session_<id>`. That trailer is the
   session id. One branch can hold many sessions; Neil splits them by trailer.

A session Neil has not seen gets a row: location cloud, status exited, in the state its last
commit gives (`cloud_active` / `cloud_quiet` / `cloud_stale`), events `session.discovered
{repo, branch, url}` and `session.cloud_activity`. A session Neil started (same id, `cse_…`
or `session_…`) gets no second row: its own row takes the cloud state and never reads
"exited" while it runs. A session Neil archived gets no row again. A `claude/*` branch with
no trailer at all gets one row without a claude.ai link.

**Which profile.** With `cloud_scope` set, a session goes to the first profile whose scope
matches its repository. A profile without `cloud_scope` takes what no other profile claims,
if it is the default profile. A session in no scope is not adopted, and a discovered row
that falls out of scope is archived. Edit the scope in Settings → Profiles → Cloud scope.

```toml
[profiles.work]
cloud_scope = ["camunda/*"]          # every repository of the organization
[profiles.oss]
cloud_scope = ["urbanisierung/neil"] # one repository
```

**Old sessions.** A session whose last commit is older than `adopt_max_age_days` (default 3)
is not adopted, and a discovered row that gets that old is archived (find it in the archived
drawer). Sessions Neil started are never archived for you. The states `cloud_stale` and
`cloud_done` are grey and dimmed; they never count as "review".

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
* One `gh` login per profile (`profiles.<p>.gh_config_dir`, else the default login).
* Organizations with SAML SSO: the token must be authorized for the organization, or its
  repositories answer 403 / are left out. `neil doctor cloud` names the organization and the
  fix (`gh auth refresh -h github.com -s read:org`, or the authorize link GitHub returns).
* A child session that pushes its own branch is a separate row unless the status ref is on.
* `owner/*` lists the 100 most recently pushed repositories of the owner, no more.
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
# adopt_max_age_days = 3   # ignore sessions whose last commit is older; archive discovered rows that old
```

**Check it.** `neil doctor cloud` (or Settings → Profiles → `t`) runs every step live
and read-only, and prints pass / fail with the fix: `gh` login and scopes, SSO per
organization, repository listing, the event feed, activity, branch list and ETag, trailers,
adoption and duplicates, status refs, delete permission (only while `status_ref` is on). `--repo owner/name` adds a repository. Trailers and adoption print one summary line per repository ("26 sessions in last 50 commits; 21 tracked, 5 pending"); `--verbose` names each session id, and `--json` always does. For a profile that `cloud_api` serves the adoption check says "followed via cloud.api": GitHub discovery adopts nothing there.

**Traffic.** Per 60 s tick: one events call, one activity call and one branch list per
watched repository, and one commits call per branch of yours that changed. Unchanged answers (304) cost no rate limit. At most 30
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

5. Discovery. Run `neil doctor cloud --repo <owner>/<repo>`. Every line must be `ok` or
   `skip`. Start a cloud session on your phone and make it commit. Expected in Neil within a
   minute or two when the repository is in a `cloud_scope` (or Neil started the session):
   a row in the repository's group with the `discovered` mark, state `cloud_active`, then
   `cloud_quiet` after 15 minutes. Check by hand with
   `gh api "repos/<repo>/activity?actor=<login>&per_page=5"` and
   `gh api repos/<repo>/git/matching-refs/heads/claude`. A session that has not committed
   yet must not show up. A second session on the same branch shows as an indented child.
   A repository found only through the event feed can take hours (see `docs/VERIFY-CLOUD.md`).

## Advanced (optional): status ref (`status_ref = true`)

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

**Enable it (opt-in, off by default; `cloud_api` above does not need it).**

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
