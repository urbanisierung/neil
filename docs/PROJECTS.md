# Projects, accounts, plans and prompts

Phase 6 core lane of the TUI plan (`docs/design/tui/03-plan.md`). The commands work today;
the TUI home views come later.

All of this is **local metadata** in Neil's database. Nothing here is synced or sent
anywhere, and Neil never reads a token.

## Projects and activities

A *project* has a name, the repositories it covers (`owner/name` or `owner/*`) and a default
account. An *activity* is one thing that runs inside a project. Each kind is one row of the
kind table (`neil_core::kind::KINDS`: stored name, mark, `a` letter, origin, polled,
can need you, parent of sessions). The kinds:

- a local session
- a cloud session
- a terminal
- a pull request
- a Slack thread (hidden: kept so stored rows still parse; not in the picker)
- a watched PR
- a command watcher
- a note (text with an optional checklist, kept in `activity_spec`, local only)
- an issue (`owner/name#12`, added with `a i` or by an "assigned to me" subscription;
  sessions started from it with `s` file under it)
- a workflow run (`a r`, [Workflow runs](RUNS.md))
- a service (`⇄`, `a d`): a local process Neil runs, see [SERVICES.md](SERVICES.md)
- an external item (a ticket or incident a plugin lists; `a e`, [PLUGINS.md](PLUGINS.md#items-as-activities))

Activities come from what Neil already stores. A new activity lands in **Unsorted**. If exactly
one project covers its repository, Neil suggests that project. An exact `owner/name` match wins
over `owner/*`. A PR, terminal or thread of a session is filed wherever its session is.

```
neil project new "Billing" --repo acme/api --repo acme/web --account work
neil project unsorted            # refreshes, lists Unsorted with suggestions
neil project file local:<session id> Billing
neil project file 42             # back to Unsorted
neil project show Billing
neil project list | rename | repos | account | archive | rm | refresh | set-account
```

### Sub-projects, tree order and working folders

These commands are the stable contract the magic palette plugin uses (docs/MAGIC.md).

```
neil project new "api" --parent 1       # a sub-project; prints its id
neil project move 3 1                   # under project 1
neil project move 3                     # back to the top level
neil project dirs 3 --json
neil spawn --project 3 ...              # the new session is filed into project 3
```

- `new --parent ID` fails when the parent is missing, the tree would be too deep or the name is bad.
- `move ID [PARENT_ID]` exits 1 on a loop, a too deep tree or a missing parent, and 3 when `ID`
  itself is missing.
- `list --json` is in tree order: parents before children, siblings by `ord,id`. Archived
  projects are included. The old keys stay; `parent_id`, `depth` (0 = top), `path` (ancestor
  names joined by ` / `), `children` (direct sub-projects) and `activities` are new.

```json
[{"id":3,"name":"api","parent_id":1,"depth":1,"path":"Billing / api","note":"","account":"work",
  "repos":["acme/api"],"archived":false,"children":0,"activities":4}]
```

- `dirs ID [--json]` lists folders a local session of the project may start in, best first, at
  most 20. Each is canonical, exists and lies inside the `work_dirs` of the effective profile
  (`--profile`, else the project's account if it is a profile, else the default). Sources:
  `recent` (folders of the project's local sessions, newest first), `repo` (git checkouts 1 to 2
  levels under a work dir whose `origin`, read from `.git/config`, matches the project's repo
  patterns) and `work_dir` (the roots). A path appears once.

```json
[{"path":"/home/u/src/acme/api","label":"acme/api","source":"repo"}]
```

**State of polled rows.** A kind that changes on its own (a watched PR today) is read by one
generic poll: at most every 120 s (30 s while it runs), 8 rows at a time, the selected row
first, never on the UI thread. Only the leader instance reads (docs/PROFILES.md); it stores
the last state in `activity_state`, so other instances and a restart show it. A failed read
keeps the last value. `activity_spec` holds what an item kind needs for its work.

**Discovery.** When `neil.toml` lists repositories (in `[[repos]]` or in the `repos` of a
`[[source]]`), cloud discovery adopts no session outside them.

## Claude Code projects you declare

Claude Code Projects (claude.ai/code) have **no public API or CLI**: Neil cannot list or read
them, never reads a token for them and uses no compliance interface. So a Claude Code project
is a **link you declare yourself** in your own config, next to the local projects above (those
are Neil's own filing; these are a bookmark with a repository list).

```toml
[[project]]
name  = "Widgets"                                  # unique, shown in the Left column
url   = "https://claude.ai/code/proj_acme_widgets" # your project's page on claude.ai/code
repos = ["acme/widgets"]                           # owner/name
dirs  = ["~/src/widgets"]                          # optional folders
```

- **Check.** `url` must be `https://claude.ai/code/<id>` (https, host `claude.ai`, one to three
  names after `/code/`, no user, port, query or fragment). Names are unique (case ignored).
  Unknown keys, a bad link or a bad repository are errors that name the entry
  (`project[0].url`). `neil config explain project.url` shows the rule.
- **Your config only**, like `[[agent]]` and `[[command]]`. A `./neil.toml` in a repository
  cannot add or change one (it is listed as ignored, `neil doctor` shows the line), and a later
  layer cannot change the links of the first.
- **Left column.** Root sessions whose repository is listed in `repos`, or whose working folder
  is in or under a folder of `dirs`, sit under a `◈ Widgets` row (count and a red needs-you
  count like a group). Sessions of an own group stay there. The first matching project in file
  order wins. Similar titles fold under it as everywhere. The row folds with `Enter` or a
  click. The board only carries the project name, never a folder.
- **Palette (`Ctrl+K`).** `Open project in browser: <name>` hands the link to the same
  browser path as other claude.ai links (a command, run on a blocking thread, never on the UI
  thread). `Filter sessions: project <name>` narrows the Left column to that project;
  `Filter sessions: all projects` clears it (not kept across runs).
- **`!` palette.** Start the query with `project:<name>` (`project:"My App" pods` for a name
  with spaces) to list only the saved commands that name that project or one of its repos.
- **`neil doctor`** lists each project: name, link and repositories (folders are not shown).

Neil does not know which Claude Code sessions belong to the project on claude.ai; the grouping
is by the repository or folder you wrote.

### Project threads: a pasted session link

Because nothing lists a project's sessions, a link you paste is the only way to bring one in.
`Ctrl+K` has two rows; choosing one opens a one-line field, and `Enter` in the field is your
commit (the row alone runs nothing):

- `Follow claude.ai session link as a cloud row…` makes (or finds) a cloud row for the session
  and keeps it as one. It starts no process. Send to it with the usual cloud message
  (`claude -p "<message>" --cloud <id>`).
- `Teleport claude.ai session link to this machine…` makes the same row, then runs
  `claude --teleport <id>` in the checkout of its repository, as the teleport of any cloud row.
  It needs a checkout (`[[repos]]` or a clone Neil knows); without one it says why, and the
  row stays.

The link check is strict: `https://claude.ai/code/<session id>` only (`session_…` or `cse_…`,
a `?query` or `#fragment` is dropped). A project link (`/code/proj_…`), a routine link, a link
without `https://`, another host, a second path part or more than one link is refused and the
field stays open. Only the id goes to `claude`, never the whole text.

**Project tag.** The row is tagged with a project (a link row of kind `project` in Neil's own
database, `project:<name>`; no migration) only when it is clear: the project you filtered the
Left column to, else the one project whose `repos` lists the repository of the session in focus.
Two projects naming the repository, or none, leave the row untagged and Neil asks nothing. A
tag you have wins over the repository match in the Left column, as long as the project is still
declared; if its name is gone from your config the row falls back to the repository match. A
project with exactly one repository also gives that repository to a new row (so a teleport finds
its checkout).

| Works | Does not, and why |
|---|---|
| Open a project's page; group and filter by repository or folder | List a project's sessions or files, or know which sessions a project holds: there is no public API or CLI for projects, and no Compliance API is used |
| Follow or teleport a session whose link you paste | Find sessions by themselves, or read a project's name or id from a session: a session link does not carry its project |
| Tag a row with a declared project, shown in the Left column | Tag by what claude.ai says: Neil never reads a token or a page |

## Accounts

An account is a profile (`[profiles.<name>]`, see `PROFILES.md`). It has a name, the Claude
config folder (`claude_config_dir`) and, optionally, a `gh` folder (`gh_config_dir`). Spawned
commands get only those paths.

```
neil accounts                    # list
neil accounts --status           # asks each account's `claude auth status --json`
neil accounts --repo acme/api    # the default account for that repository
neil accounts --repo acme/api --set work   # `-` clears it
```

Neil picks the default account for a repository in this order:

1. the local choice set with `--set`
2. the one profile whose `repos` names the repository exactly
3. the one profile whose `repos` names its owner as `owner/*`
4. the active profile

A test gate (`crates/neil-core/tests/no_credential_reads.rs`) fails the build if any source
file reads a credential file.

## `neil plan`

```
neil plan "add invoices to acme/api and watch the CI" [--json] [--yes] [--budget 0.5]
```

1. Claude runs once with no tools, no MCP servers, one turn and a cost cap. The prompt goes
   on stdin.
2. Claude answers with a typed plan from a closed set of steps:
   - `create_project`
   - `add_repo`
   - `start_session`
   - `open_terminal`
   - `watch_pr`
   - `watch_command`
   - `attach_prompt`
   - `note`
   - `add_item` (a row of an item kind with its work spec; offered only once such a kind
     exists. Derived and hidden kinds, and kinds with a step of their own, are refused. A
     spec is a JSON object of at most 4 KiB with no secret or environment key.)
3. Neil refuses the plan if it has an unknown step or a step that fails validation.
4. Neil prints the plan as a checklist and asks you to confirm.

**Nothing runs before you confirm.** With `--json`, Neil prints the plan and runs nothing.

After you confirm, Neil creates the project and its activities. Then it starts the planned
sessions and hosts them until they end, as `neil spawn` does.

## Saved prompts

Each saved prompt is one `*.md` file in `<config folder>/prompts/`. For example, on Linux:
`~/.config/neil/prompts/`. A file can start with optional TOML front matter:

```
+++
title = "Small commits"
attach = "auto"          # or "manual" (default)
repos = ["acme/*"]       # scope for auto-attach; empty = all
+++
Keep each commit small. Ticket: {{ticket}}
```

You can use `{{name}}` variables in a prompt. Write `\{{` for a literal `{{`. To use prompts:

```
neil prompts list | path
neil prompts show style --var ticket=ABC-1   # printed without a final newline
```

A paste never ends with a newline, so it never submits. Inside a terminal with bracketed
paste on, the paste is wrapped in paste brackets.

## Terminal history

A terminal host made with `PtyHost::with_history(data_dir)` keeps each terminal's raw output
in `<data dir>/term-history/`:

- Files are mode 0600, in a folder with mode 0700.
- Each terminal keeps at most 2 MiB, in two files that rotate.
- The raw bytes stay on your computer. Neil never logs them.

When you reopen a terminal, Neil shows its tail (`term_history::tail`).

## Command watchers

A command watcher (`neil_subscribe::watch_cmd`) has these rules:

- It runs a command as an argv list, never through a shell.
- Its environment is scrubbed.
- It runs at most every 15 s.
- It keeps at most 64 KiB of output.
- It fires only on a rising edge. The first run only sets the baseline.

A `neil plan` step (`watch_command`) or the project view adds a watcher. It is an activity of
kind command watcher; its spec is the newest `watch.spec` event
(`{"argv":[..],"every_secs":N}`, optional `when` and `cwd`).

The desktop runs them (`neil_subscribe::sched`, started with the subscriptions):

- It reads the specs every 5 s and runs each due watcher at once, then `every` after the
  last run ended, so a slow command never overlaps itself.
- At most 4 run at the same time. The work is off the UI thread.
- A spec below 15 s or with a bad argv is skipped, never run.
- A removed watcher stops. A changed spec starts again (new baseline).
- A rising edge stores a `watch.fired` event on the activity (secrets redacted) and
  refreshes the views.
