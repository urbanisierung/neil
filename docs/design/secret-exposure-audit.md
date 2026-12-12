# Secret exposure audit

Date: 2026-12-03. Scope: every path where a secret (API key, token, keychain value,
env value, webhook URL, config secret, PTY text with a token, `claude auth status`
output) can reach the web client, logs, events, storage, doctor or
setup output, or the GUI.

Rule: no secret in clear text on the web surface (HTML, JS, API), in logs, events,
storage dumps, doctor or setup output, screenshots or the GUI. Work that needs a secret
runs server side; only results go to the client.

The cloud environment id (`env_…`) is not in this list: it is an identifier, not a
credential (see finding 6).

## Web surface: binding and authentication

| Check | Result |
|---|---|
| Bind address | `127.0.0.1` only. `LoopbackAddr` is the sole constructor; no option picks another address. |
| Enabled by default | No. `[surface.web].enabled` defaults to `false`. |
| Authentication | Yes, fail closed. 256-bit per-launch token from the OS RNG. `/auth/<token>` sets an `HttpOnly; SameSite=Strict` per-port cookie, then redirects to `/`. Scripts send `X-Neil-Token`. Comparison is constant time. |
| DNS rebinding / CSRF | `Host` must be `127.0.0.1:<port>` or `localhost:<port>`. A POST with a foreign `Origin` gets 403. |
| Headers | `no-store`, `nosniff`, `no-referrer`, `DENY` framing, CSP `default-src 'none'; style-src 'self'`. No script on the pages. |
| Write actions | Only `POST /api/answer`, behind the `answer` verb and a single-use server-held guard nonce. No config or env write route. |
| Raw config / env | Never returned. `/api/setup` returns step states, "claude found" and the config source only. |
| Data shown | `/api/board` and `/view/*` pass through `Gate::redact` (per-surface field allowlist). `/api/session/{id}/info` hides repo, branch and PR unless the `repo` field is allowed, and never shows a local path. |

No change needed to binding or authentication.

## Findings and fixes

| # | Sev | Where | Issue | Status |
|---|---|---|---|---|
| 1 | High | `apps/neil-desktop/src/web.rs` | Web output was field-allowlisted but never passed a secret redactor. A token pasted into a prompt reached the session title, PR titles or view titles, then `/api/board`, `/view/*` and `/api/session/{id}/info` in clear text. | **Fixed.** `scrub()` runs `neil_runner::Redactor` over every string value of board and session-info JSON (keys are kept, so `tokens` counts survive). View titles are redacted before HTML escaping. Test: `web::tests::web_masks_secrets_in_titles_on_every_route`. |
| 2 | Medium | `apps/neil-desktop/src/source.rs` | Source events (`pr.poll_failed` error text, GitHub-derived fields) went to `db.append_event` and the bus directly, skipping `Orchestrator::emit`'s redaction. | **Fixed.** `redacted()` applies `redact_json` before storage and publish. Test: `source::tests::source_events_are_redacted_before_storage`. |
| 3 | Medium | `crates/neil-runner/src/redact.rs` | The web launch token (`/auth/<64 hex>`) matched no pattern. Any path that logs it would leak web access. | **Fixed.** New pattern masks `/auth/<64 hex>`. The cookie form was already caught by the `token=` rule. Test: `web_launch_token_redacted`. |
| 4 | Medium | `wire.rs` (tracing writer, orchestrator, notifier, plugin host) | Every runtime `Redactor` was pattern only, with no exact secrets. A keychain or env value with no known prefix (hex token, JWT, `glpat-`, `npm_`, `AIza…`) was not masked if it reached a log or event. | **Fixed.** Shared exact-secret set, see below. |
| 5 | Low | `web.rs` `serve` | The launch URL with the token is printed with `eprintln!` (not through tracing). It is the only way the user gets the URL. A redirected stderr or service journal keeps it. | Accepted by design (user decision). Token is per launch and loopback only. |
| 6 | Low | `crates/neil-backend/src/cloud_cli.rs:227,237` | `tracing::debug!` logs the cloud argv; a spawn error repeats the extra flags. The task text is **not** included (`<task>` placeholder); the flags hold `--settings` with the cloud environment id. | Accepted. Debug level only, redacting log writer, an environment id is an identifier, not a credential. |
| 7 | Low | `crates/neil-plugin/src/host.rs:89` | `HostCfg::default().redact` is identity. The app overrides it (`plugin.rs:262`). | Accepted; a footgun for other embedders. |
| 8 | Low | GUI copy of the PTY screen (`gui/app.rs`) | Raw screen text to the clipboard. | Accepted: local, user initiated; the terminal pane shows the same text. |
| 9 | Low | `neil config explain <key>` | Prints a config value. | Accepted: config load rejects secret-named keys. |
| 10 | Low | `source.rs` `upsert_pr` | PR snapshots (titles) are stored as GitHub returns them; only events are redacted before storage. | Accepted: GitHub data, not a local secret; every web output is masked at the boundary. |
| 11 | Medium | Session shell history (`hub/shell_history.rs`, `shell_commands`) | Command lines typed in a session's shells are stored. A secret in a command line (`export X=…`, `curl -H "Authorization: …"`) would reach the db. | **Mitigated.** `neil_runner::redact_command` (known values, patterns, secret-named assignments, auth headers, secret flags) runs before every insert; a leading space skips a line; no-echo input never reaches the hook; nonce-checked records; local db only, never the web surface or a prompt; per-row delete and clear. Residual: secrets < 8 chars or of unknown form (docs/SHELLS.md). Tests: `hub::shell_history::tests`, `redact_command` tests. |

## Checked and clean

- `Secret` (`neil-runner`): zeroized, no `Debug`/`Display`/`Clone`/`Serialize` (compile-fail tests).
- Config: no secret fields; secret-looking keys rejected on load.
- `LaunchExtras`, `ResolvedEnv`, `Masked`: `Debug` prints names or length only. Secret env goes on the PTY child, never into `CommandLine`.
- `claude auth status`: parsed into present / absent / unknown; no account or email printed by `neil doctor` or `neil init`.
- `neil connect` / `neil secret set`: secrets from stdin only, never argv.
- Orchestrator events, titles, decisions and notifications: redacted (title before truncation).
- Workflow runs: `RunRedactor` registers exact secrets.
- anu client: transport errors without URL, server text capped and cleaned.
- Storage backups: copy of already redacted rows; no PTY screen, env or prompt (only `prompt_sha`).
- Cloud environment id: shown in the local GUI Settings view and by `neil config` (identifier, user decision). Not on the web surface: the web has no config route and `/api/session/{id}/info` shows Neil's environment name only.
- Settings view (local GUI only): every section reads the user config, which holds no secret (secret-named keys are refused by the writer and on load); rule tables are shown as TOML. The test notification (`t`) goes through `Notifier` like any other. Workflow rows show file paths and validation messages only.

## Shared exact-secret redaction

`neil_runner::register_secret` adds a value to one process-wide set. Every `Redactor`
(log writer, orchestrator events and titles, notifier, plugin host, web boundary,
source events, GitHub runner) masks every value in the set, including redactors built
before the value was known.

Values join the set when they are resolved:

| Where | What |
|---|---|
| `Secret::from_stdin_line` / `from_reader_line` / `from_env` / `from_keychain` | Every `Secret` constructor (CLI `--token-stdin`, `neil secret set`, workflow secrets). |
| `init_tracing` (startup) | Values of process env vars whose name contains `token`, `secret`, `password`, `passwd` or `api_key` (`GH_TOKEN`, `ANTHROPIC_API_KEY`, ...). |
| `tools.rs` `Secrets::resolve` | Tool auth values from `env:` and `keychain:` refs. |
| `anu.rs` `cli_key`, `keychain_get` | anu API keys. |
| `neil-workflow` `RunRedactor::add` | Secrets a workflow run resolves. |
| `web.rs` `Web::new` | The web launch token. |

Values shorter than 8 characters are not registered: masking them would eat ordinary
words. Tests: `registered_secret_masked_by_every_redactor`,
`resolving_a_secret_registers_it`, `short_values_are_not_registered`,
`secret_named_env_vars_are_registered` (neil-runner) and
`web::tests::web_masks_registered_secrets`.

## Decisions

1. Exact-secret registration (finding 4): done, as above.
2. Launch URL on stderr (finding 5): kept as is.
