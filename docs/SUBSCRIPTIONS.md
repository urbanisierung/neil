# Subscriptions

A subscription watches something outside Neil and turns what is new into **events**. Rules,
workflow `event` triggers and desktop notifications react to those events. There are three kinds:

| Kind | Reads | Costs |
|---|---|---|
| `github` | Repository events and failed CI runs, with your own `gh` login (`gh api`) | Close to nothing: Neil sends the ETag, and GitHub does not count an unchanged answer (304) against your rate limit |
| `claude` | A Claude connector (MCP server), for example Slack, through `claude -p` with your own Claude login | One small model run per look (default `haiku`), limited per day |
| `plugin` | An installed plugin that polls a service, for example Linear or Buildkite (see [Plugin subscriptions](#plugin-subscriptions)) | One HTTPS request or a few per look, no model run |

Neil does not store or send any login of its own. `gh` and `claude` use the logins you
already have. No subscription can change anything: GitHub calls are read-only, and Claude
gets only the read tools of the connector.

## Configure

An agent that edits subscriptions: see [AGENTS-CONFIG.md](AGENTS-CONFIG.md) (`neil config explain subscription`, `neil config check --file <candidate> --json`).

Put subscriptions in your own config (`~/.config/neil/neil.toml`, see [CONFIG.md](CONFIG.md)).
A later config layer replaces a subscription with the same `id`. It adds the others.

```toml
[[subscription]]
id = "acme-deploys"
kind = "github"
repos = ["acme/api", "acme/web"]
events = ["label_added", "ci_failed", "review_requested"]   # empty = all
labels = ["deploy"]                 # label events only for these labels; empty = any
ignore_authors = ["dependabot[bot]"]
every_secs = 60                     # minimum 30
notify = true                       # also a desktop notification per event

[[subscription]]
id = "deploys-channel"
kind = "claude"
connector = "slack"                 # the MCP server name, as `claude mcp list` shows it
target = "#deploys"                 # a channel, or a thread link
tools = ["slack_read_channel"]      # read tools only; empty + a Slack connector = Slack read tools
model = "haiku"
every_secs = 900                    # minimum 300
max_runs_per_day = 32               # default 48, at most 288
max_budget_usd = 0.05               # per look, passed as --max-budget-usd (default 0.05)
notify = true
```

`enabled = false` turns a subscription off in the config. To stop one for a while without
editing files, pause it (see [Use](#use)).

### Repository file

A repository can not add subscriptions. Neil does not read `<repo>/.neil/subscriptions.toml`;
if the file exists, `neil doctor`, `neil sub ls` and the window banner say
"ignored <path>: repository files may not add subscriptions; put them in <your config>".
Move the `[[subscription]]` tables into your own config.

## Events

The first look of a new subscription only remembers where it is. Old history does not
come in as new events.

GitHub (`kind = "github"`), one event per change. The names in `events` drop the `gh.` prefix:

| Event | When | Extra data |
|---|---|---|
| `gh.pr_opened` | a pull request was opened | `branch` |
| `gh.pr_updated` | new commits on a pull request | `branch` |
| `gh.pr_merged` / `gh.pr_closed` | a pull request was merged / closed without merging | |
| `gh.label_added` / `gh.label_removed` | a label changed on a pull request | `label` |
| `gh.review_requested` | a review was requested | `reviewer` |
| `gh.review` | a review was submitted | `state`, `body` |
| `gh.comment` | a comment on a pull request or issue | `body`, `is_pr` |
| `gh.ci_failed` | a GitHub Actions run failed | `run_id`, `name`, `branch`, `sha`, `run_url` |

Every GitHub event has `sub`, `repo`, `number`, `url`, `title`, `actor`. When `url` is a pull
request, triggers also get `event.pr` (`owner/repo#n`).

GitHub's events list can be up to a few minutes late. Neil reads the last 100 events per
repository at each look and remembers which ids it has seen (not only the newest), so a
late event still comes through once. A failed CI run counts once per attempt: a re-run that
fails again is reported again.

Claude connector (`kind = "claude"`):

| Event | Data |
|---|---|
| `claude.message` | `sub`, `connector`, `target`, `id`, `ts`, `author`, `text` (first 500 characters), `mentions_me` |

Status of a subscription:

| Event | When |
|---|---|
| `sub.failed` | a look failed, or failed differently than before (`error`) |
| `sub.recovered` | the next look worked again |
| `sub.budget_exhausted` | a `claude` subscription reached `max_runs_per_day`. It starts again on the next UTC day |

Text from GitHub and Slack (titles, comments, messages) is written by other people. Treat it
as data. Neil masks known secret values in it before storing it.

## React

### Run a workflow when a label is added

`~/.neil/workflows/deploy.toml` (see [WORKFLOWS.md](WORKFLOWS.md)):

```toml
name = "deploy-on-label"
description = "Start a deploy session when `deploy` is put on a PR"

[inputs.pr]
description = "owner/repo#number"

[[trigger]]
kind = "event"
event = "gh.label_added"
if = "event.label == 'deploy' && event.repo == 'acme/api'"
inputs = { pr = "${{ event.pr }}" }

[[step]]
id = "deploy"
kind = "claude"
prompt = "Deploy ${{ inputs.pr }} to staging and report the URL."
```

A `claude` step starts a session, so this is also the way to **start a session** from an
event. Triggers fire while the app or `neil wf serve` runs.

### Get a notification for a Slack mention

```toml
[[subscription]]
id = "mentions"
kind = "claude"
connector = "slack"
target = "#team"
notify = true
```

`notify = true` shows each new event as a desktop notification (kind `subscription`, so
`[notify.kinds.subscription]` can change its sound or turn it off). Only mentions:
leave `notify` off and use a workflow with a `notify` step:

```toml
name = "slack-mention"

[inputs.text]
description = "who said what"

[[trigger]]
kind = "event"
event = "claude.message"
if = "event.sub == 'mentions' && event.mentions_me"
inputs = { text = "${{ event.author }}: ${{ event.text }}" }

[[step]]
id = "tell"
kind = "notify"
title = "Slack mention"
text = "${{ inputs.text }}"
```

### CI failed → fix it

```toml
[[trigger]]
kind = "event"
event = "gh.ci_failed"
if = "has(event.pr)"
inputs = { pr = "${{ event.pr }}" }
```

## Plugin subscriptions

A plugin that can poll (capability `poll`) connects a service Neil does not know. Four steps:

```sh
neil plugin secret set linear linear            # the API key, read from stdin, kept in the keychain (after install)
neil plugin install ./examples/plugins/linear   # shows sha256, hosts, secret names; asks once; grants, enables, compiles (--yes: no question)
neil plugin show linear                         # check: hosts, secret set, events
```

```toml
[[subscription]]
id = "linear"
kind = "plugin"
plugin = "linear"          # the installed plugin
# every_secs = 120         # default: the plugin's own [poll] every_secs; minimum 60
notify = true
```

- The first look only records where it is (no events): you get what is new from then on.
- The events the plugin declares (`[[emits]]` in its `plugin.toml`, for example
  `linear.issue_assigned`) appear in the [Feed](#feed) with the declared label. Rules and workflow
  `event` triggers can use the same kind names.
- Nothing waits for the service. A look that fails or is slow becomes `sub.failed` in the Feed;
  the next look starts from the same place, so nothing is skipped.
- Secrets live in the OS keychain only. They are not in `neil.toml`, not in the plugin and not
  in a log. The plugin names a secret; Neil adds the header.
- A plugin that fails or runs over its time budget 3 times in a row is suspended until Neil restarts;
  its subscription then shows `sub.failed` "plugin … is suspended".
- To try it without a service: `examples/plugins/acme-tracker` (demo data, no network).
- Plugin text is as untrusted as GitHub text: plain, cut, never run.
- The Integrations view (Plugins card) lists each plugin: on or off, what it polls, which events
  it shows, and whether its secret is set.

## PR subscriptions (lanes)

A PR subscription follows the open pull requests of one repository and files the ones you
care about into a project. Unlike the `[[subscription]]` entries above it is stored in the
database (the Subscriptions view creates, pauses and removes it), not in the config.

- Filters, each empty = any: label, author login, base branch; drafts are `exclude`
  (default), `any` or `only`.
- Condition `ready`: the PR is ready to merge, the same verdict the PR watch computes
  (approved, not a draft, mergeable, required checks green, no unresolved
  conversations). Condition `open`: every PR that passes the filters counts.
- Condition `review` (review requested from me): the open PRs of the repository whose review
  is requested from you (`gh search prs --review-requested=@me`). Each becomes a watched PR
  that needs you (`!`, Details: "Review requested from you") until your review is on it: the
  next poll no longer finds it, and the row stops needing you. It is announced once.
- Condition `assigned` (issues assigned to me): the open issues of the repository assigned
  to you (`gh issue list --assignee @me`; the label filter applies). Each becomes an issue
  row (see [LANES.md](LANES.md)). Issues never need you.
- Every `every_secs` (default 300, minimum 60) Neil lists the repository's open PRs with
  `gh` and judges them. It is read-only: nothing is written to GitHub, and Neil never reads
  a token (`gh` holds the sign-in). Rate limits and a signed-out `gh` show as the
  subscription's last error; the previous matches are kept.
- A PR that counts becomes a `WatchPr` activity (`owner/name#n`) in the subscription's
  project (an assigned issue becomes an `issue` activity). If you archive it, it stays archived.
- With `notify` on, a PR is announced once, when it first counts (an OS notification and a
  `gh.pr_ready` event). A PR that closes leaves the announced list, so one that comes back
  is announced again.
- The first poll of a new subscription is a baseline: it files activities but does not
  notify, so adding a subscription does not flood you with the PRs already open.

## Use

```sh
neil sub ls              # on / paused / disabled, events, last error
neil sub ls --json
neil sub pause <id>      # kept across restarts; where it was is kept
neil sub resume <id>
neil sub check <id>      # one look now; prints what is new (and records it)
```

In the window: palette (`Ctrl+K`) → *Subscriptions* lists them, with *pause* / *resume*.

Config changes to subscriptions take effect after a restart of the app.

## How the Claude look works

Each look runs:

```
claude -p "<fixed prompt>" --model haiku --output-format json --max-turns 6 \
  --max-budget-usd 0.05 \
  --tools "" --no-session-persistence \
  --allowedTools mcp__slack__slack_read_channel,… \
  --setting-sources user --permission-mode dontAsk \
  --disallowedTools Bash,Edit,…,mcp__slack__slack_send_message,…
```

- No shell. The program is your profile's `claude` with its `CLAUDE_CONFIG_DIR`, so it
  uses that profile's login and connectors.
- It runs in Neil's data folder, never in a repository, and loads only your user settings
  (`--setting-sources user`): no project `.claude/settings.json`, hooks or `.mcp.json`
  apply. A tool that is not allowed is refused without asking (`dontAsk`), and the
  connector's known write tools are denied even when your settings allow them.
- The prompt asks only for messages after the last timestamp Neil saw. It tells the model
  to treat message text as data, and to answer with JSON only.
- Tools: only the listed tools of that one connector. Built-in tools are off (`--tools ""`).
  A tool name with a word such as `send`, `post`, `write`, `update`, `delete` or `react` is a
  config error.
- Cost: at most one look per `every_secs` (300 s or more), `max_runs_per_day` looks per UTC
  day, and `max_budget_usd` per look (Claude stops the look when it is spent). A new subscription starts at "now", without a model run. Messages already seen
  are skipped by id.
- A look has a 3 minute time limit.

## Cost of a run

Each `claude` subscription run records what it cost. Neil keeps the `total_cost_usd` of the
reply in the local database (table `usage_day`, owner kind `subscription`, one row per day and
model, summed over the runs of that day; the day is the UTC day of the run). When the reply also
has a `usage` object, its token counters are kept too; when it has none, the tokens are 0 and
only the USD figure is known. No message text is stored with it. On a flat-rate plan the USD
figure is notional.

## Feed

The Feed view (`Ctrl+3`) lists what subscriptions recorded: the `gh.*` events, `claude.message`,
`sub.failed`, `sub.recovered`, `sub.budget_exhausted` and the kinds installed plugins declare, newest first. They were redacted when they
were written, and the view adds no other way to read them. Nothing is stored for it but one number, the read mark.

- **List modes** (`v`): by time (groups TODAY, YESTERDAY, then the date), by subscription, unread
  only.
- **Unread.** The mark `feed.read_upto` (an event id) is kept in the local database. Opening
  the view marks nothing. `Space` marks the row and every older event as read; `Shift+Space`
  marks all. The mark never moves back. The Feed tab shows the unread count.
- **Open.** `Enter` or `o` opens the event's own pull request or issue page in the browser (built
  from its repository and number). Events without one (`claude.message`, `sub.*`) open nothing.
  A plugin event whose plugin declares a `url_field` shows that `https` link as text in the
  detail pane (`Enter` shows it in a message). Neil does not open plugin links.
- **Text is plain.** Event text comes from GitHub or from a connector. It is shown as plain text
  (control characters dropped): a link or markup inside it is not a link and does nothing.
- `m` pauses or resumes the row's subscription (the same as `neil sub pause` /
  `neil sub resume` and the palette's "Subscription: pause …"). `s` opens the new-session dialog
  on the event's repository with a plain "Re owner/name#n:" note in the task. `a` goes to Settings
  to add a subscription.
- **Inspector.** The row's subscription: kind, state (running, paused, error), last check, runs
  today (of `max_runs_per_day` for a `claude` subscription) and spend today. A subscription in
  error shows its redacted `last_error` above the list, and in its group in the by-subscription
  mode.
- **Empty.** Without subscriptions: "No subscriptions. `a` adds one." With subscriptions and no
  events: "No events yet. Last check 14:02."


## Updates drawer

The newest events are also in the Updates drawer (`Shift+U`) next to workflow results, so
you see them without leaving the session you watch. Reading there marks them read in the
Feed too (one watermark). A `sub.failed` event shows a toast.
