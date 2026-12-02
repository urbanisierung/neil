# CLI tools: let sessions use gh, kubectl, psql, your scripts

Register a CLI once; every new session gets told what it is for and may call it only within
the argument patterns you allow.

```sh
neil secret set gh-token                       # token from stdin into the OS keychain
neil tools add gh --bin gh \
  --purpose "GitHub: read pull requests, issues and CI runs of our repos" \
  --allow "pr view *" --allow "pr list *" --allow "run view *" \
  --deny "pr view * --web" \
  --env GH_TOKEN=keychain:gh-token --test "auth status"
neil tools add kctl --bin kubectl --purpose "Inspect the staging cluster" \
  --allow "get *" --allow "describe *" --pass-env KUBECONFIG --expose bash
neil tools list            # or Ctrl+K → "Tool: …" in the window
neil tools test            # health check: each tool's --version / auth status, with its auth
neil tools preview         # the exact Claude config a new session gets (no secret values)
neil tools remove kctl
```

The registry is `tools.toml` in `$NEIL_TOOLS_FILE`, else `$XDG_CONFIG_HOME/neil/` (`~/.config/neil/`,
`%APPDATA%\neil\` on Windows); `--file` overrides. It is separate from `neil.toml` and holds no
secret values.

## Fields (`[[tool]]`)

| Key | Meaning |
|---|---|
| `name` | `[a-z0-9_-]{1,32}`; also the MCP tool name |
| `bin` | program on `PATH` or absolute path; run without a shell |
| `purpose` | when Claude should use it (MCP description + system-prompt note) |
| `allow` / `deny` | argv patterns after `bin`: literal tokens, `*` = one argument, trailing `*` = any rest. Deny wins; no `allow` ⇒ every call refused. Shell characters (`; & \| $ \` < > ( ) \ " ' : { } !`) are rejected |
| `expose` | `mcp` (default) · `bash` · `both` — see below |
| `env` | `[[tool.env]] name = "GH_TOKEN"`, `from = "keychain:<entry>"` or `"env:<VAR>"`, optional `profile`. Literals are rejected; `HOME`, `PATH`, `CLAUDE_*`, `ANTHROPIC_*`, `NEIL_*` are reserved |
| `pass_env` | non-secret variables passed through from Neil (`KUBECONFIG`, `AWS_PROFILE`) |
| `cwd`, `timeout_secs` (60, max 3600), `test` (`["--version"]`) | working dir, per-call limit, health-check argv |
| `profiles` | offer only in these profiles (empty = all) |

## What a session gets

At spawn (`ToolingBackend` in `neil-desktop`), for the session's profile, passed as `claude` argv
— nothing is written to disk:

- `--settings` — `permissions.allow`: `mcp__neil-tools__<name>` for MCP tools; for Bash tools
  `Bash(<bin> <prefix>:*)` / `Bash(<bin> <exact>)` per allow pattern. A pattern with a `*` in
  the middle gets **no** Bash rule (a prefix rule would allow more); use MCP for it.
  `permissions.deny`: deny patterns as prefix rules (wider is safe), and for MCP-only tools
  `Bash(<bin>:*)` so the enforced wrapper is the only way in.
- `--mcp-config` — server `neil-tools`: `neil tools mcp --file <registry> --profile <p>` (stdio).
- `--append-system-prompt` — a short CLAUDE.md-style note: each tool, its purpose, how to call
  it, allowed / denied patterns.

`expose = "mcp"` (recommended): the MCP server checks allow/deny on every call before a process
starts, resolves the tool's secrets itself, runs it with a cleared environment and masks the
secret values in the output (stdout/stderr capped at 64 KiB each). Secrets never enter the
Claude process. `expose = "bash"`: the tool's `env` is resolved into the Claude process env (so
its Bash tool can use it) and Claude's own permission matching applies — weaker than MCP.

Any failure — invalid `tools.toml`, a keychain entry or env var that does not resolve — refuses
the spawn (`session.failed`) or the call. Keychain accounts follow profiles: service `neil`,
account `<profile>/<entry>` (bare `<entry>` for `default`), i.e. what
`neil --profile <p> secret set <entry>` writes.

## Caveats (unverified)

- Sessions are `claude --cloud`. Whether `--settings`, `--mcp-config` and
  `--append-system-prompt` take effect for a cloud session, and whether a local stdio MCP
  server is reachable from it, is not verified; they are standard `claude` flags and work for a
  local session.
- `neil tools test` runs with Neil's `HOME`; the MCP server inherits the session's (profile)
  `HOME`, so a CLI login stored under a profile `home` is seen by sessions but not by `test`.
