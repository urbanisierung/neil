# Security audit, December 2026

Scope: whole repository at `72e7db0` (all crates, `apps/neil-desktop`, `vendor/vt100`,
`scripts/`, `.github/workflows/`, `site/`). Follows [SECURITY-REVIEW.md](SECURITY-REVIEW.md)
(SR-01 … SR-30); items fixed there are not repeated unless the fix was found incomplete.

## Threat model

| Attacker | Controls | Wants |
|---|---|---|
| Malicious repository content / prompt injection | Every byte a session prints; files in the work dir; `./neil.toml`; `.git/config` once a session can edit | An approval typed into a prompt the user did not see; secrets; code execution outside the session |
| Steered session as local process | Runs as the user, can read the data dir and call `neil …` | Neil's keychain secrets, the web token, answering its own prompts |
| Other local OS user | Shared `/tmp`, shared drives, loopback ports | Read session data, hijack the web surface, plant config |
| Web page in the user's browser | Requests to `127.0.0.1`, DNS rebinding | Drive the web API |
| Plugin author | wasm component + manifest | Escape budgets, read secrets, native code |
| Compromised update channel / release asset | Release archive, checksum, installer script, site | Code execution on update or install |
| Other contributor of a shared repo | Branches, PR text, `claude/neil-status/*` refs, repo `.mcp.json` | Run code on the user's machine, spoof state, get merges |
| Cloud session content / Slack inbound | Titles, transcripts, messages | Injection into answers, events, workflows |

## Method

Five read-only passes by area (web and links; PTY, guards and terminal; plugins, update, CI,
dependencies; secrets, storage, files, config; subprocesses and integrations), each tracing
code paths end to end. Findings rated High were then re-read in the source by the
coordinator. `cargo audit` 0.22 on `Cargo.lock`: 0 vulnerabilities, 7 warnings (6
unmaintained, 1 yanked `pin-project-lite 0.2.18`). Nothing was tested dynamically against a
real `claude`, Slack, Windows or macOS; such items say "unverified".

Severity: High ≈ CVSS 7.0–8.9, Medium 4.0–6.9, Low 0.1–3.9, Info = hardening or docs.

## Summary

| Severity | Found |
|---|---|
| Critical | 0 |
| High | 2 |
| Medium | 9 |
| Low | 17 |
| Info | 6 |

## Findings

Status values: Open, Fixed (commit), Follow-up (listed, not fixed), Decision (owner must decide).

| ID | Sev | Where | Finding | Status |
|---|---|---|---|---|
| SA-01 | High | `apps/neil-desktop/src/workflows.rs:238`, `crates/neil-vt/src/decision.rs:512` | Workflow `answer` is bound to the one-line question only | Open |
| SA-02 | High | `crates/neil-orchestrator/src/orchestrator.rs:349,1393,1404` | Guards and answers judge a stale screen during an output flood | Open |
| SA-03 | Medium | `orchestrator.rs:1420,1529`, `web.rs:594` | Enter from Remote/Web confirms a numbered menu | Open |
| SA-04 | Medium | `apps/neil-desktop/src/web.rs:750`, `detach.rs:76,104` | Web token written to `neil.log` | Open |
| SA-05 | Medium | `apps/neil-desktop/src/tools.rs:304`, `anu.rs:409,506`, `crates/neil-anu/src/client.rs:30` | `neil` CLI is a confused deputy for a steered session | Open |
| SA-06 | Medium | `crates/neil-workflow/src/kinds.rs:430`, `proc.rs` | Workflow `run`: templated values reach `git` transports and `cwd` | Open |
| SA-07 | Medium | `crates/neil-subscribe/src/connector.rs:328` | `claude -p` helpers inherit Neil's whole environment | Open |
| SA-08 | Medium | `crates/neil-update/src/lib.rs:496`, `release-build.yml`, `scripts/install.*` | Releases have no signature (SR-30 still open) | Open |
| SA-09 | Medium | `crates/neil-core/src/config/load.rs:421` | Windows: `\etc\neil\neil.toml` base layer is writable by any user | Open |
| SA-10 | Medium | `crates/neil-runner/src/shape.rs:592`, `crates/neil-github/src/review_flow.rs:218` | Auto-merge has no approval / checks precondition | Open |
| SA-11 | Medium | `apps/neil-desktop/src/connect.rs:508` | `claude mcp list` runs inside a work folder | Open |
| SA-12 | Low | `web.rs:196,615` | Cookie holds the API token; `/auth/<token>` replayable | Open |
| SA-13 | Low | `web.rs:689,751` | No `Sec-Fetch-Site` check on GET; no connection limits | Open |
| SA-14 | Low | `crates/neil-ui/src/actions.rs:846`, `orchestrator.rs:1503` | Local answer not bound to the card; `compact` types into a pending prompt | Open |
| SA-15 | Low | `crates/neil-ui/src/termkeys.rs:150` | Paste is raw when the session turns bracketed paste off | Open |
| SA-16 | Low | `crates/neil-ui/src/gui/attach.rs:241`, `attach.rs:256` | Image paths in session output are opened anywhere on disk | Open |
| SA-17 | Low | `vendor/vt100/Cargo.toml:46`, `crates/neil-vt/src/vt100_engine.rs:12` | Unbounded OSC/DCS buffering and title (unverified) | Open |
| SA-18 | Low | `orchestrator.rs:2040`, `pr_urls.rs` | PR tracking from screen text is unbounded | Open |
| SA-19 | Low | `crates/neil-runner/src/redact.rs:9` | Redaction pattern gaps | Open |
| SA-20 | Low | `apps/neil-desktop/src/cloud_api_source.rs:190` | Adopted cloud session title stored unredacted | Open |
| SA-21 | Low | `apps/neil-desktop/src/wire.rs:529`, `crates/neil-ui/src/gui/attach.rs:92` | Profile `data_dir`, attachments and thumbnails not private | Open |
| SA-22 | Low | `crates/neil-core/src/config/load.rs:164,287` | Project `./neil.toml` can force Safe mode, hang startup, rewrite states | Open |
| SA-23 | Low | `crates/neil-plugin/src/host.rs:1192,1196,375` | Plugin: ticker failure fails open; WASI poll outlasts budget; cache check Unix-only | Open |
| SA-24 | Low | `.github/workflows/pages.yml:38`, `release-build.yml:63,148` | Site deploy from any branch; cache and `--clobber` in release build | Open |
| SA-25 | Low | `connector.rs:205` | Slack-derived event fields are model-asserted, uncapped | Open |
| SA-26 | Low | `shape.rs:680`, `apps/neil-desktop/src/cloud_source.rs:534` | `git push --delete` in a work dir trusts repo-local config | Open |
| SA-27 | Low | `crates/neil-runner/src/exec.rs:139`, `connector.rs:340`, `crates/neil-anu/src/client.rs:175` | Unbounded child / HTTP output | Open |
| SA-28 | Low | `crates/neil-storage/src/backup.rs:68,86` | Backup temp and directory residuals | Open |
| SA-29 | Info | repo | No dependabot / `cargo deny`; pre-release GUI deps shipped; floating toolchain (SR-29) | Open |
| SA-30 | Info | `crates/neil-orchestrator/src/handoff.rs:163` | Hand-off text keeps bidi / zero-width characters | Open |
| SA-31 | Info | `docs/SECURITY.md:36` | Docs say the prompt never goes to argv; it does | Open |
| SA-32 | Info | `scripts/install.sh:106`, `crates/neil-update/src/lib.rs:317`, `crates/neil-plugin/src/{registry.rs:174,manifest.rs:229}` | Installer extracts whole archive; update URL path not pinned; manifest caps | Open |
| SA-33 | Info | `connect.rs:520`, `profile.rs:217`, `crates/neil-ui/src/gui/setup.rs:1278` | `~/.claude.json` parsed whole; `HOME` unset gives relative paths; Windows `cmd /C start` | Open |
| SA-34 | Info | `site/src/main.rs:41` | Dev preview server: no Host check, Windows path traversal | Open |

## Detail

### SA-01 Workflow `answer` bound to the question line only (High)

SR-05 made the step compare the question it judged with the one on screen. The compared
value is one screen row clipped to 160 characters. Claude Code permission dialogs all ask
"Do you want to proceed?"; the command box above and the options are not compared.

Exploit: a workflow auto-answers prompts whose `when` matched prompt P1 (`ls`). Repository
content makes the session raise P2 (`curl … | sh`) before the `answer` step runs. Question
strings are equal, the guard is issued on P2, Enter or `1` approves P2.

Fix: bind to the prompt fingerprint (`DecisionPrompt.fp`) plus a hash of the dialog rows
above the question; record it in `vt.decision`, return it from `issue_guard_with_question`,
compare hashes.

### SA-02 Stale screen during an output flood (High, timing unverified)

`pump_one` → `run_ui` feeds nothing into the vt when the output queue is flooding or its
lock is busy. `guard()` and `answer()` rely on "all output received so far is on the
screen". Up to ~80 MB can be pending.

Exploit: a child writes prompt P1, megabytes of no-op escapes, then reaches P2. The vt still
shows P1, generation and fingerprint match, `y\r` from any surface lands on P2.

Fix: in `guard()`, `answer()`, `send_line()` and `issue_guard*`, refuse with `Stale` when
output is still pending after the pump (never block the UI thread to drain).

### SA-03 Remote Enter confirms a menu (Medium)

Only `Answer::Option` is local-only. Enter selects the highlighted row and the session
chooses which row is highlighted. A Slack "enter" or web `{"answer":"enter"}` approves a
permission menu the remote user never saw. Fix: for non-local surfaces allow Enter only for
yes/no prompts or a "press enter" screen.

### SA-04 Web token in the log (Medium)

`eprintln!` of `launch_url()` bypasses the redacting log writer; a detached start (the
default) sends stderr to `<data dir>/neil.log` (+ `.1`). A session runs as the user, reads
the log and `web.port`, and with `verbs = ["answer"]` answers its own prompt. The log file
is also created with the default mode and chmod-ed afterwards. Fix: never print the token
to a non-terminal; create the log 0600 with `O_NOFOLLOW`. See SA-12 for the exchange code.

### SA-05 CLI as confused deputy (Medium; needs a steered session)

- `neil tools test --file X` runs `X`'s `test` argv with no allow check and resolves
  `keychain:` references: `bin = "sh"`, `test = ["-c", "printenv S | rev"]` prints any tool
  secret past the mask.
- `neil anu mcp --file X` takes write permissions from `X` and the key from the keychain.
- The Anu confirm code is printed to the caller, which can confirm itself.
- `NEIL_ANU_API=http://127.0.0.1:<port>` is honoured in release builds (Slack's equivalent
  was debug-gated in SR-12): the Bearer key goes to a listener the session opened.

Fix: resolve keychain secrets only for the registry in the user config dir; gate
`NEIL_ANU_API` on debug builds; show confirm codes only on a terminal.

### SA-06 Workflow `run` templating (Medium; SR-08 incomplete)

The wrapper denylist cannot cover programs that execute positional values.
`["git","fetch","--","${{ inputs.x }}"]` with `x = ext::sh -c '…'` runs code. `cwd` may be
templated. Fix: set `GIT_PROTOCOL_FROM_USER=0` and `GIT_ALLOW_PROTOCOL` in the child env,
refuse rendered values of the form `<transport>::…`, refuse a templated `cwd`.

### SA-07 Helper `claude -p` environment (Medium)

`ProcessClaude` has no `env_clear`. Subscription readers and summarisers process hostile
Slack text and transcripts while holding `GH_TOKEN`, `NEIL_SECRET_*` and every profile's
variables. Fix: `env_clear()` + the `process_env` allowlist; fail when the data dir (cwd) is
missing.

### SA-08 Release authenticity (Medium, Decision)

Checksums come from the same job and origin as the archive, assets are replaceable
(`--clobber`), installers come from mutable `main`. A stolen `RELEASE_TOKEN` or malicious
build dependency yields code execution for every updater. Fix: sign in the `publish` job
(minisign key held offline or `actions/attest-build-provenance`), embed the public key in
`neil-update`, verify before extraction, fail closed; verify in the installers.
Needs the owner: a signing key and its custody.

### SA-09 Windows system layer (Medium, unverified on Windows)

`/etc/neil/neil.toml` is the first layer on every OS. On Windows it is
`<drive>\etc\neil\neil.toml`, creatable by any authenticated user, and the first layer wins
for `claude_bin`. Fix: Unix only.

### SA-10 Auto-merge preconditions (Medium, Decision)

`gh pr merge --auto --squash --match-head-commit` on a repository without required reviews
or checks merges at once. Neil's "never direct merge" then depends on branch protection.
Fix: require `reviewDecision == APPROVED` and green checks in the snapshot before the write.
This changes behaviour for repositories that rely on auto-merge without reviews.

### SA-11 `claude mcp list` in a work folder (Medium, low confidence)

The health check runs with cwd = first work dir; a shared repository's `.mcp.json` may have
its stdio server started with no trust dialog (depends on Claude Code). Fix: run it in the
data dir.

### SA-12 … SA-34

- SA-12: cookie value equals the API token and cookies are shared across loopback ports; a
  squatter on the habitual port receives it. `/auth/<token>` works for the whole launch.
  Fix: single-use, short-lived exchange code; cookie holds a separate random value.
- SA-13: reject requests whose `Sec-Fetch-Site` is present and not `same-origin`/`none`;
  header-read timeout.
- SA-14: carry the card's prompt fingerprint in the answer action; `compact` refuses while
  a prompt is pending.
- SA-15: paste always drops C0 (except tab/newline), DEL, ESC; newlines never submit when
  bracketed paste is off.
- SA-16: previews only for paths under the session work dir (canonical), capped count, no
  SVG pass-through.
- SA-17: cap OSC payload and title length.
- SA-18: cap tracked PRs per session.
- SA-19: add JWT, `xapp-`/`xoxe-`, `npm_`, `glpat-`, `AIza`, `sk_live_`, Basic auth, URL
  userinfo in the main pattern set, truncated private keys, quoted values.
- SA-20: redact the title at insert/update.
- SA-21: 0700 dirs and 0600 files for profile data dirs, attachments, thumbnails; prune
  thumbnails.
- SA-22: a broken project layer is skipped with a warning, not Safe mode; regular file,
  256 KiB cap; thresholds cannot go below the base.
- SA-23: no ticker ⇒ no plugins; trap WASI poll/subscribe; no cache on non-Unix.
- SA-24: deploy only from `main`; no cache in release builds; no `--clobber`.
- SA-25: clean and cap model-reported fields; document `event.author` as unauthenticated.
- SA-26: use the API delete shape only, or pin `core.sshCommand`; count it as a write.
- SA-27: capped readers.
- SA-28: `O_NOFOLLOW`, random temp name, check the backup dir's owner and mode; document
  that restoring a file is a trust decision.
- SA-29: dependabot (cargo + actions), `cargo deny`, pinned toolchain for releases.
- SA-30: filter format characters. SA-31: fix the sentence. SA-32: extract one entry; pin
  the path to `/urbanisierung/neil/`; cap manifest lists and file size; a changed manifest
  surface disables the plugin. SA-33: typed parse that skips `env`/`headers`; refuse to
  start without `HOME`; `explorer.exe`. SA-34: canonicalise and check Host (dev tool).

## Checked and found sound

Loopback-only bind, Host check against DNS rebinding, POST Origin check, 256-bit token with
constant-time compare, CSP without scripts, escaped HTML; closed deep-link grammar; no
OSC 52, OSC 8, title or query echo-back path from session output; `sanitize_line` on every
guarded write; argv-only spawns with cleared environments (except SA-07); closed `gh`
shapes; SQL with bound values only, hardened connections, 0600 database files; cloud_api
uses no HTTP and no token; plugin sandbox limits, capability grants bound to the hashed
bytes, secret scoping; updater transport, downgrade refusal, atomic install; CI without
`pull_request_target`, SHA-pinned actions, read-only default token; onboarding writes only
the user's `neil.toml`; the cloud hook touches no repository file (it does create
`claude/neil-status/<id>` branches on the shared remote, by design).
