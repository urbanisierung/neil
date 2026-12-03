# Following cloud sessions from Neil

Neil sees a cloud session only through a local `claude` process attached to it, in the
session's terminal. This page says what claude 2.1.335 offers for that, what Neil does, and
what is not verified.

## What claude offers (checked 2026-12-03)

Sources: `claude --help` of 2.1.335, strings in its binary, and the official docs
(code.claude.com/docs/en/claude-code-on-the-web, …/cli-reference).

| Need | claude | Neil uses it |
|---|---|---|
| Create | `claude --cloud "<task>"`. Prints `Cloud session created · code here or at <url>` and **stays attached**: the TUI shows the cloud session live and takes input ("code here"). | yes (since the start) |
| Re-attach (live) | `claude --cloud <session_id\|cse_id\|claude.ai/code URL>`. Prints `Attached to cloud session · code here or at <url>`. | **yes, new**: palette "Attach to cloud session (follow live)"; after a Neil restart, "Resume session" does the same |
| Pull it here | `claude --teleport <id>` in a checkout of the same repository: loads the conversation and fetches the session's branch. Needs a clean git state (it asks to stash), a pushed branch, the same claude.ai login. One way only. | **yes, new**: palette "Teleport cloud session to this machine" |
| Open in a browser | `https://claude.ai/code/<id>` | yes (palette "Open session on claude.ai", `Shift+O`) |
| Send a message without attaching | `claude -p "<msg>" --cloud <id> [--output-format json]` queues it and exits (`{ok, session_id, url}`); `stream-json` is refused with `--cloud <id>`. | no (not needed: attach takes input) |
| List / status / transcript | **No documented CLI command.** `--resume` does not list cloud sessions; `claude agents`, `logs`, `attach` are for local background sessions. The binary has an internal SDK control request that reads a stored cloud transcript (`@internal`); Neil does not use internal protocol. | no |
| Result / PR | Shown in the attached TUI; a PR is created from claude.ai or by the session. No callback to the CLI. | PR links printed on screen are recorded (`session.pr_url`, `pr_urls.rs`) |

## What Neil does

* The claude.ai id is read off the screen when claude prints it (`csid.rs`) and stored once
  (`sessions.cloud_session_id`). Only an id that passes `claude_ai::valid_session_id` is ever
  passed back to claude.
* `Orchestrator::follow_cloud(id, Attach | Teleport)` (`crates/neil-orchestrator/src/cloud_follow.rs`)
  starts a new local process **in the same session view**, for an ended (exited, failed,
  stopped) cloud session:
  * `Attach`: `claude --cloud <id>` (same environment setting, same profile login, the
    session's checkout as cwd when it still exists). Live transcript, prompts, PR links,
    state lights and notifications work as for the first run.
  * `Teleport`: `claude --teleport <id>` as a local session in the session's checkout
    (re-validated against the profile's `work_dirs`). Refused when the checkout is gone. The row becomes `local`; a teleported session is not resumable after a Neil restart (no local Claude id is known; teleport again).
* After a restart of Neil, a cloud session that was attached is marked resumable when its id
  is known; "Resume session" re-attaches it. Without an id it is not resumable, with the reason.
* Events: `session.cloud_attached`, `session.teleported`.
* No secret is involved: claude uses the profile's own login; nothing is sent to a web
  session, a log or the UI besides the claude.ai id (not a secret, already shown as a link).

## Not verified against a real claude (no login in the test container)

* That `claude --cloud "<task>"` really stays attached after create, and how the TUI looks
  then (only the message strings were found in the binary).
* That re-attaching to a finished cloud session shows its transcript and exits or idles.
* That Neil's screen rules (working / needs me / done) match the attached cloud TUI.
* `--teleport` dialogs (stash prompt, repository mismatch) inside Neil's terminal.
* Why the user saw "nothing comes back": if `--cloud "<task>"` exits right after create in
  some setups, the session now shows as ended and can be re-attached; if it stays attached,
  progress is in the session's terminal. A capture of a real create is still needed.
