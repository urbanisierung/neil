# Security model

| Invariant | Enforced in | Test |
|---|---|---|
| Config can only narrow guards | `neil-core::config::narrow` | `config_narrow.rs` |
| No writes outside compiled shapes | `neil-runner::shape` (closed enum, no string exec) | `shape.rs` |
| Fresh PTY guard (session+pid+state+vt generation, ≤30 s) | `neil-runner::guard` | `guard.rs` |
| PR to session actions (`f` fix CI, `a` address review in the PRs view): read-only shapes (`gh_pr_checks_links`, `gh_run_log_failed` of a run linked from the same repository only, `gh_pr_threads` one fixed GraphQL query, no mutation); only your own PRs; GitHub text is cleaned, redacted, clipped and marked as data; the user reads and edits the text in the wizard before a session starts; no GitHub write | `neil-github::pr_task`, `neil-ui::views::prs` | `neil-github/tests/pr_task.rs`, `neil-runner/tests/shape.rs`, `neil-ui/tests/prs_view.rs` |
| Never `--force`, `--delete-branch`, direct merge, tags, release | no such shape + `deny_scan` | `shape.rs`, `policy.rs` |
| Fail closed | guards/gates/verify errors deny; `Gate::default()` denies | `gate.rs`, `write_cas.rs` |
| `checking` writes never auto-retried | `neil-runner::write` | `write_cas.rs` |
| Secrets only stdin/keychain; never logged/stored | `Secret` (no Debug/Serialize), `Redactor` on events, logs, bridge text | `redact.rs` |
| Cloud hand-off command text (`local_request.*`, inbox, feed, card, pre-fill) is redacted in `handoff::classify` before it is cut or stored, and again when the card is built | `neil-orchestrator::handoff`, `neil-ui::view` | `handoff.rs` tests, `neil-ui/tests/cloud_loop.rs` |
| Plugin secrets are scoped per plugin: keychain account `neil-plugin/<plugin id>/<item>`, built only by `scoped_secret_account` (ids/items must be plain identifiers: no `/`, `..`, empty), so a plugin never reaches another plugin's or Neil's own entries; plugins never receive a value (the broker injects it) | `neil-plugin::broker` (`scoped_secret_account`, `SecretStore`), `neil-desktop::plugin::KeychainSecrets` | `neil-plugin/tests/secret_scope.rs` |
| Plugins never write; capabilities granted per sha256 | `neil-plugin` (closed `Capability` enum, grant bound to component sha256, `request-write` only queues an effect) | `neil-plugin/tests/{registry,host}.rs` |
| Plugins never block the app | `PluginHost::dispatch` = `try_send` to a bounded queue; fuel + epoch budget per call; suspend after repeated failures | `neil-plugin/tests/host.rs`, `benches/budgets.rs` |
| Browser checks (Narro): local window only, explicit URL, host allowlist, closed CLI shapes, screenshots only as checked files under the data dir | `neil-narro`, `Orchestrator::narro_check` | `neil-narro/tests/narro.rs`, `neil-orchestrator/tests/narro.rs`, [NARRO.md](NARRO.md) |
| Local web needs the per-launch token on every route; guards are server-side, single use, ≤30 s | `neil-desktop::web` (`/auth/<single-use code>` → session cookie; link printed to a terminal only) | `web.rs` tests |
| Session prompt: no control characters, passed as one argument (paste only via a Windows `.cmd` shim) | `Orchestrator::spawn`, `neil-backend::cloud_cli::prompt_arg` | `neil-backend/tests/cloud_cli.rs`, `e2e_fake.rs` |
| Session environment: allowlist of inherited variables + the profile's own | `neil-core::config::process_env` | `neil-core/tests/profiles.rs` |
| Data directory 0700, database and lock files 0600, no symlinked database (Unix) | `neil-storage::db` | `neil-storage/tests/db_perms.rs` |
| Local web binds 127.0.0.1 only | `neil-desktop::web::LoopbackAddr` (sole ctor) | `web.rs` tests |
| Workflows: only from your own dirs (a repository's `.neil/workflows` is never loaded); project `./neil.toml` may not set `[notify]`, `[[attention]]` or subscriptions; `run` steps argv only (no implicit shell, no templating into a shell script, cleared env + baseline); secrets only `NEIL_SECRET_*`/keychain refs, redacted everywhere; GitHub writes only via compiled shapes + repo policy + persistent CAS journal, never retried; answers only into the run's own sessions via the guarded path; invalid ⇒ nothing runs | `neil-workflow` (`discover`, `validate`, `kinds`, `proc`, `engine`), `neil-desktop::workflows` | `neil-workflow/tests/*`, `neil-desktop/tests/wf_cli.rs` |
| Registered CLI tools: argv only within allow patterns (deny wins, none ⇒ denied), no shell, cleared env; auth only as `keychain:`/`env:` refs; MCP-only tools' secrets never in the Claude process; values masked in output; unresolvable ⇒ spawn/call refused | `neil-tools` (`pattern`, `registry`, `run`, `mcp`), `neil-desktop::tools::ToolingBackend` | `neil-tools/tests/*`, `neil-desktop/tests/tools_cli.rs` |

## Safe mode and setup

- **Safe mode (invalid config).** If any config layer fails to parse or validate, Neil still starts instead of exiting, so you can still see and answer sessions that are already running. Everything that could act on a bad config is off: spawning sessions, workflows, bridges (Slack), the web surface and plugins. Reason: a half-read config could widen a guard or point at the wrong target, so the only safe reading is "nothing new runs". Fix the file and Neil leaves safe mode (the GUI may need a restart). `neil config check` lists every problem.
- **Leftover sessions are never killed.** After a restart Neil only offers to resume a local session (`neil sessions resume`, `claude --resume`); it stores the old pid with its start time to see whether that process still runs and then refuses the resume, but never signals it (a pid may belong to another program by now). Details: [UX.md](UX.md#sessions-left-after-a-restart).
- **Setup never handles secrets.** `neil init` and the GUI setup write no tokens, passwords or keys, and offer no field for one. Secrets stay stdin/keychain only (`neil secret set`).
- **The web status page is read-only.** `/api/setup` reports setup state only; it takes no input and changes nothing. `/api/session/{id}/info` is GET only and follows `[surface.web].fields` (no repository, branch or PR without `repo`; never a local path). It needs the per-launch token like every route.

## Threat notes

- Session output and PR text are untrusted data. Inbound text maps only to `y`/`n`/Enter or a sanitized single line (no control chars), always through `Gate(Remote)` and a fresh guard.
- Child processes run without a shell, with a cleared environment. `gh` / `git` children inherit only `GH_*`, `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `XDG_STATE_HOME`, `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`, the proxy variables (`HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY`, `ALL_PROXY`, also lowercase) and `SSL_CERT_FILE` / `SSL_CERT_DIR`, plus the usual system variables on Windows (`KEEP_ENV` in `crates/neil-runner/src/exec.rs` is the list). `GITHUB_TOKEN` is not passed. Neil uses no token itself: `gh` and `claude` use their own stored logins. The values of secret-named environment variables (`GH_TOKEN`, `ANTHROPIC_API_KEY`, …) are read into memory for one purpose only, to mask them in logs and events; they are never stored or shown. The prompt is passed as a single argv entry (no shell), so it is visible to same-user processes in the process list; it is never passed through the environment. A local session started through a Windows `.cmd` shim gets it pasted into the PTY instead.
- Web surface: fields not allowlisted are absent from JSON; verbs default to none; no bind-address setting exists.
- Remote surface has no listening socket in this release (no inbound transport ships).
- The `gui` build pulls pre-release dependencies; treat it as experimental.
- Plugins are untrusted code: wasm sandbox with an empty WASI context (no files, env, args, sockets), memory cap, fuel and wall-clock budgets. Their text output is redacted, cut and rate limited. See [PLUGINS.md](PLUGINS.md).
- Narro browser checks: the host allowlist covers the URL a check starts on. A page that is opened can still reach other hosts; this is reported (`off-allowlist`) but not blocked. See [NARRO.md](NARRO.md).
- Releases are signed (minisign) and `neil update` checks the signature with the public key compiled in from `crates/neil-update/release-key.pub` before it installs; see [RELEASING.md](RELEASING.md). OS code signing / notarization is not part of this release.
- Auto-merge is only turned on for a pull request that is approved and has all checks green, read again right before the write (`Precondition::ApprovedAndGreen` in `crates/neil-runner/src/write.rs`; the writer refuses an auto-merge without it). `repos.review_flow.auto_merge_without_review` skips the approval test only.
- Status refs (`claude/neil-status/<id>`) in a shared repository: Neil deletes one only when `<id>` is a cloud session row of a profile it serves. Other people's refs are listed (read-only) and never deleted.

The last full review, with every finding and its fix, is in [SECURITY-REVIEW.md](SECURITY-REVIEW.md). The December 2026 audit and its open items are in [SECURITY-AUDIT-2026-12.md](SECURITY-AUDIT-2026-12.md).
