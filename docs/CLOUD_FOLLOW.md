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

## Live status: the status branch (opt-in, no repository commit)

claude has no CLI, webhook or public API for a cloud session's status. (The `--teleport`
picker reads the private `GET /v1/code/sessions` with claude's own token. Neil does not call
that endpoint and does not read the token.) What cloud sessions *can* do is run hooks and
push `claude/*` branches. Neil uses both.

**Hook.** `neil sessions cloud-hook --setup-script` prints a bash script (94 lines, at most
154 bytes per line; the environment box allows 100 and 200). Paste it into the setup script
of your claude.ai cloud environment. It installs `~/.claude/hooks/neil-status.sh` and merges
the hook entries into `~/.claude/settings.json` (user level: any repository, no commit). It
is idempotent and always exits 0. A `settings.json` it cannot parse is left alone. It needs
`python3` for the merge; without it only the script file is installed.

| Hook event | Meaning |
|---|---|
| `UserPromptSubmit` | `busy` |
| `Stop` | `idle` (the turn ended; the session waits for you) |
| `SessionEnd` | `done` |
| `SubagentStart` / `SubagentStop` | subagent list: id, type, `running` / `done` |
| `PostToolUse` on `mcp__claude-code-remote__create_session` | ids of the cloud sessions this one started (`children`) |

**What the hook does.** Plain `sh` and `git`. No model, no agent, no token spent. It prints
nothing (not to stdout, which `UserPromptSubmit` would add to Claude's context, and not to
stderr) and always exits 0. It builds the JSON with sorted keys, then one orphan commit with
exactly one file, `status.json`, using plumbing only (`hash-object -w`, `mktree`,
`commit-tree`). The commit has a fixed author, committer and date, so the same status is
the same commit hash on every machine, and a second identical event pushes nothing. A commit
with only that file starts no CI workflow. It never touches the work tree, the real index,
the session branch or (after the push) the checkout's refs: some git versions write a
remote-tracking ref when pushing, and the hook deletes it again. The push is `git push --force` to
`claude/neil-status/<id>` (`<id>` = the session id without `session_` / `cse_`), in the
background (`setsid`, 20 s `timeout`). A small state file per session lives in
`~/.claude/neil-status/<id>/`.

```json
{"children":["01Kid"],"state":"busy","subagents":[{"id":"a1b2","state":"running","type":"Explore"}],"v":1}
```

**Neil side.** With the user's own git login (no secret passes through Neil), in the
session's checkout, all new read-only runner shapes with `protocol.ext.allow=never`:

1. `git ls-remote --refs origin 'refs/heads/claude/neil-status/*'` (`git_ls_remote_status`),
   once per checkout and poll, for cloud sessions in `in_cloud`, `cloud_busy`, `cloud_idle`
   or `cloud_pr`.
2. A branch whose commit is new: `git fetch --no-tags --no-write-fetch-head --refmap= origin
   refs/heads/claude/neil-status/<id>` (`git_fetch_status`: that ref only, no local ref, no
   `FETCH_HEAD`) and `git cat-file blob <commit>:status.json` (`git_cat_status`).
3. `status.json` is parsed strictly (version, state, id characters). Each change becomes
   `session.cloud_status { state, subagents, children }`; states `cloud_busy` (green),
   `cloud_idle` (blue), `cloud_done` (grey) are in `examples/neil.toml`. `cloud_pr` still
   comes from PR discovery.
4. When the session is done, or archived, Neil deletes the branch:
   `git push origin --delete refs/heads/claude/neil-status/<id>` (`git_delete_status`). This
   is the only `git push` Neil runs; `deny_scan` accepts exactly that argv tail. The cloud
   git proxy refuses deletes from inside a cloud session, so the cleanup is Neil's job.
   Neil tries once per run; a failed delete leaves a stale branch you can delete by hand.

**What the proxy allows** (probe-tested from inside a cloud session on 2026-12-03): create
and force-update of `claude/*` branches yes; delete (`git push --delete` and the REST API)
no; `refs/neil/*` no; commit-status API writes no. That is why the older `refs/neil/<id>/…`
marker refs were removed, and why the status lives on a branch.

**Unverified: whether cloud claude loads the user-level `~/.claude/settings.json` that the
setup script writes.** The hook files are verified on a local scratch repository with a bare
origin (tests in `crates/neil-core/src/cloud_hook.rs`). Also unverified: that `$HOME` of the
setup script is the `$HOME` of the session's claude; that the `SubagentStart` /
`SubagentStop` / `PostToolUse` hook input has the fields the script reads (`agent_id`,
`agent_type`, `tool_response` with a `session_…` id); that the hook runs in the checkout (the
script uses `CLAUDE_PROJECT_DIR`); that a detached background push survives the end of the
hook process; and that Neil's checkout has an `origin` that is the same repository. If a
check fails, nothing breaks: no status branch, no `cloud_busy` / `cloud_idle`, and
`in_cloud` / `cloud_pr` as before.

Child cloud sessions and subagents are in the stored `session.cloud_status` events. The
Sessions tree does not draw them yet (see the changelog).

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

5. Paste `neil sessions cloud-hook --setup-script` into the environment's setup script and
   start a cloud session in it. Expected: `git ls-remote origin 'refs/heads/claude/neil-status/*'`
   lists one branch; the session shows `cloud_busy`, then `cloud_idle` after the first turn;
   when it ends it is `cloud_done` and the branch is gone.

Report any difference as a row in `docs/design/claude-wrapper-audit.md` section 4.
