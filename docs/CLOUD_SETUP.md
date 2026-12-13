# Cloud setup

This page lists the steps you do in claude.ai settings and in the terminal. Neil does not do
them for you. Never write a secret value in a doc, a prompt, an environment variable or a setup
script. Names on this page are examples (`acme/widgets`, `env_demo`, `#reviews`).

## 1. GitHub access

1. Install the Claude GitHub App on each repo that cloud sessions, Auto-fix or GitHub-event
   tasks use. A private repo needs it.
2. Protect the default branch with branch protection. The cloud proxy does not limit which
   branch a push updates.

## 2. Environments, by trust tier

Make one environment for each trust tier. Do not make one for each repo.

| Environment | Network | Variables | Setup script | Network secrets |
|---|---|---|---|---|
| `base` | Limited | none | none | none |
| `build-<stack>` | Limited, plus the hosts the build needs | non-secret config only | install the toolchain and the dependencies | none |
| `svc-<name>` | Limited, plus one API host | non-secret config only | optional | one key for one host |

Rules:

- A setup script must be safe to run twice. It must not ask questions. It must finish in under
  5 minutes. It holds no secret and fetches nothing private. It runs before variables exist, and
  its result is cached. Edit the script to rebuild.
- Every command and every user of the environment can read variables. Put config only in them.
- Add network secrets in the environment settings, or in the secure form a session opens. The
  value never enters the session, but the session can use it. Store only read-only or low-scope
  keys. A key that can change production stays on your machine.
- Do not use Full network access for an environment that holds a network secret.
- Shared (organization) environments hold no per-person keys. Claude Tag channels need an
  organization environment. Give them `base` unless a channel needs more.

## 3. Tell Neil

1. Run `/remote-env` in the terminal to set your default environment (`base`).
2. In your own config, describe each repo:

```toml
[[repos]]
name = "acme/widgets"
cloud_env = "env_demo"
cloud_with = ["acme/shared"]   # optional: repos it also needs
# needs_secrets = true         # instead: keep it on this machine
```

A project `./neil.toml` cannot set these keys. `needs_secrets` and `cloud_env` together are an error.

Neil routes a new session like this (`neil spawn --route auto`):

| Repo | Route |
|---|---|
| `needs_secrets = true` | Local. |
| One repo | `claude --cloud` in its `cloud_env`. |
| A repo with `cloud_with` | A pre-filled new-session page on claude.ai. It holds only the task, the repo names and the environment id. |

Choose a route yourself with `--route auto|local|cloud|url`. `--route url` (or `--print-url`) prints
the pre-filled link. A `needs_secrets` repo goes to the cloud only with `--allow-secrets-cloud` and a
typed `yes`.

To add a repo to a session that already runs, ask the session to add it. This works only for repos
your workspace allows.

## 4. Work that needs secrets: run it locally

1. Mark the repo `needs_secrets = true`.
2. Start the repo's Remote Control with `claude remote-control --spawn worktree --name widgets`.
   Drive it from claude.ai or your phone. Code, tools and secrets stay on your machine.
3. Turn on trusted devices for Remote Control.
4. The transcript is stored remotely. Do not print secret values in commands.
5. Optional: the desktop app can share a folder with a cloud session (Settings, Claude Code, Remote
   Control). The app must stay open. The session then accepts only your trusted devices.

## 5. Watch Slack mentions with the laptop closed

Neil polls only while it runs ([MENTIONS.md](MENTIONS.md)). Use one of these for the time it is closed.

- **Claude Tag.** In a public channel you own (for example `#my-inbox`), ask it to follow the
  channels you care about and report mentions of you there. It does not work for channels with
  guests or Slack Connect. Whether it can report in a direct message is not verified.
- **One scheduled task.** Run it hourly, which is the lowest rate. Reduce its connectors to Slack
  only. Use this prompt: "Search Slack for messages that mention me since the last run. Post one
  summary to me. Do nothing else." It needs no repo. Use the `base` environment.

Neil finds the same messages at its next poll and shows each one once.

## 6. Review loop setup

1. Copilot: turn on code review for the repo. Choose one of these:
   - Add a ruleset with "review new pushes". Copilot reviews each push by itself. It is billed per push.
   - Leave it off. Neil asks again when you press `c`. The rounds are capped.
2. Slack: connect the Slack connector in your local `claude`. Neil holds no token.
3. Claude Tag (Team or Enterprise; a workspace owner pairs it once in admin settings): invite it to
   `#reviews`. It cannot post in private channels, shared channels or Slack Connect channels. Use a
   public channel.
4. Set `[review_loop] channel` in your own config. See [REVIEW_LOOP.md](REVIEW_LOOP.md).
5. Keep cloud Auto-fix off for a PR under a loop. One driver for each PR.

## 7. Check

- Run `neil doctor cloud`. It must show no warnings. It warns when a `needs_secrets` repo has a cloud
  session or a `cloud_env`, and when a cloud session has no `cloud_env`.
- Start a test session for a repo with no secrets. It must start in the environment you expect.
- A `needs_secrets` repo must refuse the cloud route.
- Open the settings of each environment. Variables must hold no key, token or password.
- Run one demo PR through the loop in manual mode.
