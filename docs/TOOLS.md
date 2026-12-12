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
  --allow "get **" --allow "describe **" --pass-env KUBECONFIG --expose bash
neil tools list            # or Ctrl+K → "Tool: …" in the window
neil tools test            # health check: each tool's --version / auth status, with its auth
neil tools preview         # the exact Claude config a new session gets (no secret values)
neil tools remove kctl
```

The hub does the same: `Ctrl+P` → "Tools: add a tool" (or `a` on the CLI tools row of the
integrations hub) is a form with these flags as fields, and `neil connect tools --set name=…
--set bin=… --set purpose=…` is its scripted form; all three write the same entry.

The registry is `tools.toml` in `$NEIL_TOOLS_FILE`, else `$XDG_CONFIG_HOME/neil/` (`~/.config/neil/`,
`%APPDATA%\neil\` on Windows); `--file` overrides. It is separate from `neil.toml` and holds no
secret values.

## Fields (`[[tool]]`)

| Key | Meaning |
|---|---|
| `name` | `[a-z0-9_-]{1,32}`; also the MCP tool name |
| `bin` | program on `PATH` or absolute path; run without a shell |
| `purpose` | when Claude should use it (MCP description + system-prompt note) |
| `allow` / `deny` | argv patterns after `bin` — see [Patterns](#patterns). Deny wins; no `allow` ⇒ every call refused. Shell characters (`; & \| $ \` < > ( ) \ " ' : { } !`) are rejected |
| `expose` | `mcp` (default) · `bash` · `both` — see below |
| `env` | `[[tool.env]] name = "GH_TOKEN"`, `from = "keychain:<entry>"` or `"env:<VAR>"`, optional `profile`. Literals are rejected; `HOME`, `PATH`, `CLAUDE_*`, `ANTHROPIC_*`, `NEIL_*` are reserved. `env:` refs only for `expose = "bash"` (see below) |
| `pass_env` | non-secret variables passed through from Neil (`KUBECONFIG`, `AWS_PROFILE`) |
| `cwd`, `timeout_secs` (60, max 3600), `test` (`["--version"]`) | working dir, per-call limit, health-check argv |
| `profiles` | offer only in these profiles (empty = all) |

## Patterns

A pattern is whitespace-separated tokens matched against the argv after `bin`. A *flag* is
an argument that starts with `-` and is longer than one character (`-w`, `--web`, `--`); a
lone `-` is an ordinary argument.

**Allow** (positional):

| Token | Matches |
|---|---|
| literal (`pr`, `--json`) | exactly that argument |
| `*` | exactly one argument that is **not** a flag |
| trailing `*` | zero or more remaining arguments, none of them a flag |
| trailing `**` (last token only) | zero or more remaining arguments, flags included |

So `pr view *` allows `pr view 42` but not `pr view 42 --web`, `pr view 42 -w` or
`git log --output=/tmp/x` for `log *`. Flags are allowed only where the pattern names them
(`pr view * --json *`) or with an explicit `**`. Arguments after a literal `--` argument are
operands: there `*` also matches values that start with `-` (`grep * -- *` allows
`grep foo -- -x`); `--` itself is matched only by a literal `--` or by `**`.

**Deny**:

- Without flag tokens, positional as above, except that `*` matches any one argument
  (flags too) and a trailing `*` / `**` any rest: `pr merge *` denies every `pr merge …`.
- With flag tokens (`pr view * --web`): the leading literal words (`pr view`, up to the
  first `*`, `**` or flag) must be the first arguments, and every flag named must appear
  **anywhere** in argv — as `--web`, `--web=<v>`, an abbreviation (`--we`, which
  getopt-style parsers accept), and, for a one-letter flag `-w`, also inside a short
  cluster (`-cw`). A literal right after a flag is its value: `get * -n kube-system` also
  denies `-nkube-system`, `-n=kube-system` and `get -n kube-system pods`. Flags after `--`
  count too (wider deny is safe). A deny pattern that is only flags (`--deny=--output`)
  applies to every invocation. Pass a pattern that starts with `-` as `--deny=<pattern>`.
- Deny cannot know a tool's aliases (`-w` for `--web`, `--namespace` for `-n`) or flags
  hidden in other arguments. **Prefer narrow allow patterns**; use deny as a second line.
  With the documented example, `pr view 42 -w` is refused by the allow pattern (no flags),
  and `--web` in any position or form by the deny.

## What a session gets

At spawn (`ToolingBackend` in `neil-desktop`), for the session's profile, passed as `claude` argv
— nothing is written to disk:

- `--settings` — `permissions.allow`: `mcp__neil-tools__<name>` for MCP tools; for Bash tools
  `Bash(<bin> <exact>)` for a pattern without wildcards and `Bash(<bin> <prefix>:*)` for
  `<prefix> **`. A pattern with any `*` (middle or trailing: `*` admits no flags) gets **no**
  Bash rule (a prefix rule would allow more); use MCP for it, or `**` if any flags are fine.
  `permissions.deny`: each deny pattern as a prefix rule on its leading literal words (wider
  is safe — a deny that starts with a flag therefore blocks all Bash use of the tool), and
  for MCP-only tools `Bash(<bin>:*)` so the enforced wrapper is the only way in.
- `--mcp-config` — server `neil-tools`: `neil tools mcp --file <registry> --profile <p>` (stdio).
- `--append-system-prompt` — a short CLAUDE.md-style note: each tool, its purpose, how to call
  it, allowed / denied patterns.

`expose = "mcp"` (recommended): the MCP server checks allow/deny on every call before a process
starts, resolves the tool's secrets itself, runs it with a cleared environment and masks the
secret values in the output. Output is read as it arrives: at most 64 KiB (plus the length of
the longest secret) of stdout and of stderr is kept, the rest is read and dropped; secrets are
masked first, then the text is cut at 64 KiB, so a secret straddling the cut is masked whole.
Secrets never enter the Claude process.

The MCP server is started **by the session** (`claude` runs `neil tools mcp …` as its child),
so its environment is the session's, not Neil's. An `env:` ref resolved there would have to
be in the Claude process env — exactly where an MCP tool's secrets must not be (and the
session's environment is reduced to an allowlist anyway). So tools with `expose = "mcp"` or
`"both"` accept **only `keychain:` refs**: an `env:` ref on such a tool makes `tools.toml`
invalid (`neil tools add` refuses it; a hand-edited file refuses every spawn, like any
invalid registry), and the MCP server never resolves `env:` refs (defence in depth).
`expose = "bash"`: the tool's `env` (`keychain:` or `env:` from Neil's environment) is
resolved by Neil at spawn into the Claude process env (so its Bash tool can use it) and
Claude's own permission matching applies — weaker than MCP.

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

## anu.network

The anu MCP server (read tech signals and hiring intents; posting stays with `neil anu post`) is added to the same `--mcp-config` per profile, opt-in: see [ANU.md](ANU.md).
