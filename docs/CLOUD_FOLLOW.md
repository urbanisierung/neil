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

## Cloud session status: what exists (claude 2.1.335 binary, docs)

* The `--teleport` picker (no id) lists sessions from the private endpoint
  `GET /v1/code/sessions`. Each entry has a `worker_status` of `running`, `idle` or
  `requires_action`, or the status `archived`. The call uses claude's own OAuth token. There
  is no `--json` or non-interactive form, and no `claude` subcommand lists cloud sessions
  or their status.
* There is no documented webhook, notification or event API for Claude Code on the web
  sessions.
* Neil does not call the private endpoint and does not read claude's token. Without the
  hook below, Neil shows `in_cloud` after create, then `cloud_pr` once GitHub has the PR.

## Live status with the opt-in hook

Run `neil sessions cloud-hook [DIR]` in a checkout of the repository. It only prints a
preview. `--write` writes the two files, and you commit and push them yourself:

* `.claude/hooks/neil-status.sh` (`neil_core::cloud_hook::SCRIPT`)
* `.claude/settings.json`: Neil merges three hooks into it and keeps anything that is
  already there (`UserPromptSubmit` → `busy`, `Stop` → `idle`, `SessionEnd` → `done`).

Repository hooks run inside the repository's cloud sessions (documented for
`SessionStart`). The script runs only when `CLAUDE_CODE_REMOTE` is set. It reads the
session id from `CLAUDE_CODE_REMOTE_SESSION_ID`, which holds `cse_<X>` (seen in a real
cloud session; claude.ai shows the same session as `session_<X>`). It then pushes one ref,
`refs/neil/<X>/<state>`, an empty commit, and deletes the other two state refs. It adds no
branch commits, makes no PR comments and leaves the work tree alone. It always exits 0, so
it never blocks or fails the session.

Neil's `github_pr` source runs `git ls-remote --refs origin refs/neil/<X>/{done,idle,busy}`
in the session's checkout. This uses your own git login, so Neil handles no secret
(new shape `git_ls_remote_status`, with `protocol.ext.allow=never`). It runs about once
per poll interval, only for cloud sessions in `in_cloud`, `cloud_busy`, `cloud_idle` or
`cloud_pr`. A new marker becomes `session.cloud_status`, which sets the state
`cloud_busy` (green), `cloud_idle` (blue, notifies) or `cloud_done` (grey, notifies), via
the attention rule `cloud_result`. A failed `ls-remote` (no network, or no hook) is silent.

Unverified:
* Whether the cloud git proxy accepts a push to `refs/neil/*`. The session may be allowed
  to push only its own branch; then nothing appears and Neil stays on `in_cloud`.
* Whether `Stop` and `SessionEnd` fire in cloud sessions as they do locally.

## Option: environment setup script (no repository commit)

`neil sessions cloud-hook --setup-script` prints a bash script (stdout only; it writes
nothing locally, and it cannot be combined with `DIR` or `--write`). Paste it into the
setup script box of a claude.ai cloud environment. In each new container it:

* writes `$HOME/.claude/hooks/neil-status.sh` (the same `SCRIPT`) and makes it executable;
* merges the three hooks into `$HOME/.claude/settings.json` with `python3`. It creates the
  file when missing, keeps existing keys and hooks, and adds no duplicate. When `python3` or
  a valid settings file is missing, it leaves the file alone and prints a note to stderr.

It is idempotent and exits 0 always, because a failing setup script blocks the session
start. It fits the environment limits (at most 100 lines of at most 200 bytes).

Notes:
* It applies to every session on that environment, not to one repository.
* The script is a snapshot. After a Neil update changes the hook, print and paste it again.
* Unverified: whether claude in the cloud reads the user-level `~/.claude/settings.json`
  that the setup script writes. The Neil side (refs and polling) is the same as above.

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

5. Hook: run `neil sessions cloud-hook --write` in the repository, then commit and push.
   Start a cloud session from Neil. Expected: `git ls-remote origin 'refs/neil/*'` shows
   `busy` while it works and `idle` after the turn. Neil's session goes `cloud_busy`, then
   `cloud_idle`, with one notification.

Report any difference as a row in `docs/design/claude-wrapper-audit.md` section 4.
