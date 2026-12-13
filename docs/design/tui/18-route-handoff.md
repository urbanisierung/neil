# 18 · tui17-route handoff

Branch `stage/tui17-route`. Plan §2.7, round 2 §B1/B2. On top of `18-contract-handoff.md`.

## Unverified item first: does `claude -p --cloud <id> "msg"` reach a sleeping session?

**Not verified.** In this container `claude` 2.1.346 has no valid login: `claude -p --cloud
session_00000000 ping` fails with "Session expired. Please run /login". `--help` says `--cloud
[description|session_id|url]` creates a session or attaches to an existing one by id, and says
nothing about sleeping sessions. Neil does not depend on it: routing only starts new sessions.
To check: sign in, pick an idle cloud session, run the command, see whether the message lands.

## What was built

- `neil_core::route` (pure): `Want`, `RepoFacts`, `Route`, `decide`. Table tests cover every
  round 2 §B1 row, the secrets refusal and the no-repo case.
- `neil_core::claude_ai::new_session_url(prompt, repos, env)`: strict slug and env id checks,
  prompt max 2000 bytes, percent-encoding; test shows only `prompt`, `repositories`, `environment` appear.
- `neil_orchestrator::remote_control::spec(repo, dir)`: service `Spec` with argv
  `claude remote-control --spawn worktree --name <repo name>`, `autostart` false, no restart;
  `WARNING` text for the row. The name is the repo part of the slug, not `owner/name`.
- `neil spawn --route auto|local|cloud|url`, `--print-url`, `--allow-secrets-cloud` (`cli.rs`, `main.rs`).
- `cloud_doctor.rs::route_checks` (the plan names `doctor_cloud.rs`; the file is `cloud_doctor.rs`).

## Decisions and deviations

1. Override for `needs_secrets` is the CLI flag `--allow-secrets-cloud` plus a typed `yes` (60 s
   timeout, read off the async thread), not a config key: new keys are contract-owned (§3).
2. `--route` conflicts with `--local` / `--cloud`. `--print-url` alone means route `url`.
3. Cloud route fills `--env` from `cloud_env` only when `--env` is not given.
4. Remote Control row is a `Spec` builder only. Wiring it to a row or key and showing the
   warning in the UI was not done (no shared UI file is listed for this lane).
5. Doctor "Remote Control disabled by policy" is a parameter (`rc_disabled`), fixed to `false`
   at the call: Neil has no way to read that policy. Needs a probe later.
6. Doctor `route.secrets` warns when a `needs_secrets` repo has `cloud_env` or any profile
   defaults to cloud.

## Checked

fmt, clippy `-D warnings` clean; unit tests of route, claude_ai, remote_control pass; `neil-tui`
snapshots and the workspace test run were started in the background (see below if finished).

## Not checked

- No end-to-end `neil spawn` run (no cloud login). The confirm prompt was not driven by hand.
- `claude remote-control --spawn worktree --name` flags were read from `--help` only.

## Issue text (cannot file from here)

"Remote Control row: add service row + one-line warning in the UI; probe for org policy that
disables Remote Control so `neil doctor cloud` can warn."
