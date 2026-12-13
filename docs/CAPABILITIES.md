# What Neil can do

Every capability in one list: what it does, which config keys and commands belong to it, and
where to read more. Run `neil capabilities` to see the same list with the status of each on
your machine (`--json` for scripts).

The table below is generated from `neil_core::capabilities::ALL`; a test keeps it current. A
new config section or command without an entry there fails CI.

Guides for the review loop, the mention inbox and the cloud setup: [REVIEW_LOOP.md](REVIEW_LOOP.md), [MENTIONS.md](MENTIONS.md), [CLOUD_SETUP.md](CLOUD_SETUP.md).

<!-- capabilities:begin -->
| Capability | What it does | Config keys | Commands | Docs |
|---|---|---|---|---|
| Cloud sessions | Run Claude Code in Anthropic's cloud on your repos and watch every session. | - | `spawn`, `explain`, `project`, `plan`, `prompts` | [CONFIG.md](CONFIG.md) |
| Cloud discovery | Find cloud sessions you started on the phone or the web. Try it step by step. | `source` | - | [CLOUD_FOLLOW.md](CLOUD_FOLLOW.md) |
| Local sessions | Run Claude on this machine, in folders you allow, so it can use your local tools. | `allow_rules` | - | [LOCAL.md](LOCAL.md) |
| opencode sessions | Use opencode instead of Claude for local sessions, per profile or per session. | - | - | [OPENCODE.md](OPENCODE.md) |
| Other coding agents | Run Codex CLI, Gemini CLI, aider or your own agent as local sessions. | `agent` | - | [AGENTS.md](AGENTS.md) |
| Resume after a restart | Pick up sessions a restart of Neil left behind with claude --resume. | - | `sessions` | [LOCAL.md](LOCAL.md) |
| Attachments and images | Drop, paste or pick files for a local session; images in its output show as previews. | - | - | [ATTACHMENTS.md](ATTACHMENTS.md) |
| Session rail relevance | Shows sessions that need you, run, or changed lately on top; the rest in collapsed groups. | `rail` | - | [CONFIG.md](CONFIG.md) |
| Reminders and daily digest | Snooze or remind a row, hold alerts in focus mode, print what needs you with neil digest. | `focus` | `digest` | [NOTIFICATIONS.md](NOTIFICATIONS.md) |
| Session grants | Let one MCP tool with pinned arguments run without a prompt, in one session, for a while. | `grants` | - | [GRANTS.md](GRANTS.md) |
| Review changes | Read what a local session changed, file by file, and send it notes as one prompt (R). | - | - | [REVIEW.md](REVIEW.md) |
| Handoff | Continue a local session in the cloud, or a cloud session here: read-only checks, one key. | - | - | [CLOUD_FOLLOW.md](CLOUD_FOLLOW.md) |
| Quick commands and watches | ! starts a saved command; kubectl, docker and your own patterns become row state. | `command` | - | [WATCHES.md](WATCHES.md) |
| Claude Code projects | Link a claude.ai/code project; group its sessions; paste a session link to file one. | `project` | - | [PROJECTS.md](PROJECTS.md) |
| Services | a d runs a dev server, a watcher or a test run from the lanes; it stops with Neil. | - | - | [SERVICES.md](SERVICES.md) |
| New-session wizard | The questions Neil asks when you start a new session; add or reorder your own. | `wizard` | - | [CONFIG.md](CONFIG.md) |
| Cloud environments | Name your Claude cloud environments and give each a starting prompt. | `environments` | - | [CONFIG.md](CONFIG.md) |
| Repositories | Tell Neil which repos you work on, their environment and per-repo prompt. | `repos` | - | [CONFIG.md](CONFIG.md) |
| Prompts | The standing instructions added to every new session, in layers you control. | `prompts` | - | [CONFIG.md](CONFIG.md) |
| Workflows | Repeatable tasks written as small files: steps, inputs, and your approval where needed. | - | `wf` | [WORKFLOWS.md](WORKFLOWS.md) |
| Schedules and triggers | Run a workflow on a timetable or when an event happens, while Neil is open. | - | - | [WORKFLOWS.md](WORKFLOWS.md) |
| Session states | Rules that decide what state a session is in and its traffic light. | `state` | - | [CONFIG.md](CONFIG.md) |
| Pull request flow | Stages a pull request moves through, and when it enters each. | `flow` | - | [CONFIG.md](CONFIG.md) |
| Attention rules | Rules that say what needs you now and how urgent it is. | `attention` | - | [CONFIG.md](CONFIG.md) |
| Queues | Named lists of work, such as a review queue, built from your own conditions. | `queue` | - | [CONFIG.md](CONFIG.md) |
| Groups | Group sessions on the board by a field you choose. | `group` | - | [CONFIG.md](CONFIG.md) |
| Traffic-light order | Which light colour outranks another when a session matches several rules. | `light` | - | [CONFIG.md](CONFIG.md) |
| Repo overlays | Which settings a repository's own neil.toml may change (it can only narrow). | `overlay` | - | [SECURITY.md](SECURITY.md) |
| Thresholds | Timings and limits: watchdog, context warning, polling speed. | `thresholds`, `ui`, `retention` | - | [CONFIG.md](CONFIG.md) |
| Checked writes | Name a write Neil may do, the shape it must have, and the check that proves it. | `write` | - | [CONFIG.md](CONFIG.md) |
| Sources | Where Neil looks for work, such as your open pull requests, and how often. | `source` | - | [CONFIG.md](CONFIG.md) |
| Subscriptions | Watch GitHub repositories or a Claude connector such as Slack and react to what is new. | `subscription` | `sub` | [SUBSCRIPTIONS.md](SUBSCRIPTIONS.md) |
| Notifications | Desktop alerts when a session asks something, finishes or fails, with quiet hours. | `notify` | `notify` | [NOTIFICATIONS.md](NOTIFICATIONS.md) |
| Integrations hub | One place to see, set up and test everything Neil talks to. | - | `connect` | [INTEGRATIONS.md](INTEGRATIONS.md) |
| GitHub (gh) | Show pull request status and review comments using your gh login. | - | - | [INTEGRATIONS.md](INTEGRATIONS.md) |
| Narro browser checks | Let Claude check a web page in a real browser, only on hosts you allow. | `integrations` | - | [NARRO.md](NARRO.md) |
| Slack | Slack via Claude's connector: Neil shows its state and posts a root with a thread reply. | - | - | [SLACK_THREADS.md](SLACK_THREADS.md) |
| anu.network | Read signals from anu and post with a preview first; keys stay in the keychain. | - | `anu` | [ANU.md](ANU.md) |
| Old bridges | The old [bridges] section is accepted and ignored so older files still load. | `bridges` | - | [SLACK_THREADS.md](SLACK_THREADS.md) |
| CLI tools | Register command-line tools Claude may use, with allowed arguments and no loose secrets. | - | `tools` | [TOOLS.md](TOOLS.md) |
| Plugins | Add sandboxed WebAssembly plugins that extend Neil, each with only the access you grant. | - | `plugin` | [PLUGINS.md](PLUGINS.md) |
| Plugin items as activities | a e adds a ticket or incident a plugin lists; its state shows on the row. | - | - | [PLUGINS.md](PLUGINS.md) |
| Profiles | Keep several Claude logins apart, each with its own folders, tools and settings. | `profiles`, `open` | `accounts` | [PROFILES.md](PROFILES.md) |
| Instances that know each other | Instances share one registry: one runs the schedules, others show what is open where. | - | `instances` | [PROFILES.md](PROFILES.md) |
| Key bindings | Change the keys for any action. | `bind`, `keys` | - | [UX.md](UX.md) |
| Find across projects | / in the lanes finds any project, activity, branch or PR; g goes to what needs you. | - | - | [FIND.md](FIND.md) |
| Notes in the lanes | a n writes a note; a click or Space ticks a box. Optional markdown sync folder. | `notes` | - | [LANES.md](LANES.md) |
| Issues in the lanes | a i adds a GitHub issue to a project; s starts a session from it after you edit the brief. | - | - | [LANES.md](LANES.md) |
| Workflow runs in the lanes | a r in the lanes follows the latest run of a workflow on a branch, read-only. | - | - | [RUNS.md](RUNS.md) |
| Web surface | A small page on your machine that shows chosen fields of your sessions. | `surface`, `web` | - | [CONFIG.md](CONFIG.md) |
| Remote surface | Let your phone or another machine see and answer sessions, with only the verbs you list. | - | - | [SECURITY.md](SECURITY.md) |
| Config commands | Check, explain and edit settings: set, add, rename or remove entries with a diff. | - | `config` | [CONFIG.md](CONFIG.md) |
| Setup and doctor | Write a first config, and check Claude, git, gh, folders and config with a fix for each. | - | `init`, `doctor`, `reset` | [ONBOARDING.md](ONBOARDING.md) |
| Secrets | Store a token in the OS keychain from stdin; Neil never shows it back. | - | `secret` | [SECURITY.md](SECURITY.md) |
| Demo | Try the app on a sample fleet; nothing real starts and nothing is written. | - | `demo` | [INSTALL.md](INSTALL.md) |
| Send feedback | Report a bug or an idea: a prefilled GitHub issue you review; nothing is sent by Neil. | - | `feedback` | [FEEDBACK.md](FEEDBACK.md) |
| What can I do | This list: every capability, its status and where its settings live. | - | `capabilities` | [CAPABILITIES.md](CAPABILITIES.md) |
| Deep links | Open a session, pull request or view from a link, in the right instance. | - | `open` | [DEEPLINKS.md](DEEPLINKS.md) |
| Backup and restore | Save the session database safely, by hand or on a timer, and restore it. | `backup` | `backup`, `restore` | [BACKUP.md](BACKUP.md) |
| Updates | Check GitHub for a newer Neil at startup and replace it after checking its hash. | `update` | `update` | [INSTALL.md](INSTALL.md) |
| Ledger | Tokens and an estimated cost per session and day, with an optional daily warning. | `ledger` | `ledger`, `usage` | [LEDGER.md](LEDGER.md) |
| Plan limits | A usage strip and card in the lanes, and an optional queue hold on the limit forecast. | `limits` | `usage` | [LEDGER.md](LEDGER.md) |
| Diary | Optional short summaries of finished sessions, per profile, with a spending cap. | `diary` | - | [CONFIG.md](CONFIG.md) |
| Session names and groups | Optional AI names and group suggestions for sessions. Nothing is grouped without you. | `organize` | `name`, `rename`, `organize` | [ORGANIZE.md](ORGANIZE.md) |
| Shell history | Records commands typed in a session's shell terminals (redacted, kept locally). | `shell` | - | [SHELLS.md](SHELLS.md) |
| Global settings | Where Neil keeps its data, how many sessions run at once, and which programs it calls. | `global`, `config_agent`, `review_loop`, `mentions` | - | [CONFIG.md](CONFIG.md) |
<!-- capabilities:end -->
