---
name: neil-config
description: Configure Neil (the Claude Code fleet manager) by editing its config file and workflow files - settings, [[source]] feeds, [[subscription]] watches of GitHub repositories or Claude connectors, profiles, and workflows with schedules. Use when the user asks to set up, change or fix anything in neil.toml or a Neil workflow, or when `neil config check` reports errors.
---

# Neil config

Neil generates its config spec from the code. Read the spec, do not guess. The full guide
is docs/AGENTS-CONFIG.md in the Neil repository (the palette action "Copy agent config
guide" also gives it).

## Rules

- Never write a token, password or API key into any file. Ask the user to run
  `neil secret set <name>`. A workflow refers to a secret by name:
  `env = { GH_TOKEN = { secret = "gh_token" } }`.
- Edit only the user config (the "write target" of `neil config path`) and the files in
  `<config dir>/workflows/`. Never edit `/etc/neil/neil.toml`, a repository's
  `./neil.toml` or `.neil/workflows/`.
- Keep the user's comments and order. Change only what the task needs.

## Loop

1. Spec of each key you touch:
   `neil config explain <key>` (for example `subscription`, `subscription.events`,
   `source.kind`, `profiles.<p>.work_dirs`, `workflow.step`, `workflow.schedule`).
   Full JSON Schema: `neil config schema --format json-schema`.
2. Copy the user config to `candidate.toml`, then edit the copy. A workflow is its own
   file, `<name>.toml`.
3. `neil config check --file candidate.toml --json`. The candidate takes the place of the
   user config and nothing is written.
4. For each entry of `errors`, fix the key at `path` as `hint` says. Run
   `neil config explain <path>` when you need the type or the allowed values. Go back to
   step 3 until `"ok": true`.
5. Copy the candidate over the user config, or a workflow into `<config dir>/workflows/`.
   Then run `neil config check --json` again, and `neil wf show <name>` for a workflow.

For one key or entry, `neil config set <key> <value>` and
`neil config add <section> --id <id> key=value ...` check and write in one step.

## Minimal shapes

```toml
[[subscription]]
id = "acme-ci"
kind = "github"
repos = ["acme/api"]
events = ["ci_failed", "review_requested"]
```

```toml
name = "nightly-deps"
description = "Update dependencies of acme/api each night"

[schedule]
cron = "0 3 * * *"
timezone = "UTC"
profile = "work"

[[step]]
id = "update"
kind = "claude"
repo = "acme/api"
prompt = "Run cargo update, run the tests, and open a pull request if they pass."
```
