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

| Severity | Found | Fixed | Fixed, residual risk accepted | Owner decision | Follow-up |
|---|---|---|---|---|---|
| Critical | 0 | 0 | 0 | 0 | 0 |
| High | 2 | 2 | 0 | 0 | 0 |
| Medium | 9 | 8 | 1 | 0 | 0 |
| Low | 17 | 13 | 4 | 0 | 0 |
| Info | 6 | 5 | 1 | 0 | 0 |

No finding is open. "Residual risk accepted" items list what is left and why under "Open
items". The SA-08 public key is set; keeping the secret key is an owner duty, not an open finding.

Gates after the fixes, on the merged tree: `cargo fmt --check`, `cargo clippy --workspace
--all-targets -- -D warnings`, `cargo clippy -p neil-desktop --features gui --all-targets --
-D warnings`, `cargo test --workspace`, `cargo audit` (0 vulnerabilities, 7 warnings:
unmaintained or yanked transitive crates, no fixed version available).

## Findings

Status values: Fixed (commit), Partly fixed, Follow-up (listed, not fixed), Decision (owner must
decide), residual accepted (the rest is a documented, accepted risk). What is left of each item is under "Open items" below.

| ID | Sev | Where | Finding | Status |
|---|---|---|---|---|
| SA-01 | High | `apps/neil-desktop/src/workflows.rs:238`, `crates/neil-vt/src/decision.rs:512` | Workflow `answer` is bound to the one-line question only | Fixed (5b0cff6) |
| SA-02 | High | `crates/neil-orchestrator/src/orchestrator.rs:349,1393,1404` | Guards and answers judge a stale screen during an output flood | Fixed (5b0cff6) |
| SA-03 | Medium | `orchestrator.rs:1420,1529`, `web.rs:594` | Enter from Remote/Web confirms a numbered menu | Fixed (5b0cff6) |
| SA-04 | Medium | `apps/neil-desktop/src/web.rs:750`, `detach.rs:76,104` | Web token written to `neil.log` | Fixed (98f9aa8) |
| SA-05 | Medium | `apps/neil-desktop/src/tools.rs:304`, `anu.rs:409,506`, `crates/neil-anu/src/client.rs:30` | `neil` CLI is a confused deputy for a steered session | Fixed (ef45fd5, 98f9aa8, 1f0eddc); residual accepted |
| SA-06 | Medium | `crates/neil-workflow/src/kinds.rs:430`, `proc.rs` | Workflow `run`: templated values reach `git` transports and `cwd` | Fixed (cd919ff) |
| SA-07 | Medium | `crates/neil-subscribe/src/connector.rs:328` | `claude -p` helpers inherit Neil's whole environment | Fixed (cd919ff, 98f9aa8) |
| SA-08 | Medium | `crates/neil-update/src/lib.rs:496`, `release-build.yml`, `scripts/install.*` | Releases have no signature (SR-30 still open) | Fixed (minisign + provenance; public key set, docs/RELEASING.md) |
| SA-09 | Medium | `crates/neil-core/src/config/load.rs:421` | Windows: `\etc\neil\neil.toml` base layer is writable by any user | Fixed (d0a7c66), not run on Windows |
| SA-10 | Medium | `crates/neil-runner/src/shape.rs:592`, `crates/neil-github/src/review_flow.rs:218` | Auto-merge has no approval / checks precondition | Fixed (6cbd649); reopened and closed 2026-12-08 |
| SA-11 | Medium | `apps/neil-desktop/src/connect.rs:508` | `claude mcp list` runs inside a work folder | Fixed (98f9aa8, f9b2345) |
| SA-12 | Low | `web.rs:196,615` | Cookie holds the API token; `/auth/<token>` replayable | Fixed (98f9aa8) |
| SA-13 | Low | `web.rs:689,751` | No `Sec-Fetch-Site` check on GET; no connection limits | Fixed (98f9aa8, 87abbe9); residual accepted |
| SA-14 | Low | `crates/neil-ui/src/actions.rs:846`, `orchestrator.rs:1503` | Local answer not bound to the card; `compact` types into a pending prompt | Fixed (5b0cff6); residual accepted |
| SA-15 | Low | `crates/neil-ui/src/termkeys.rs:150` | Paste is raw when the session turns bracketed paste off | Fixed (d943e84) |
| SA-16 | Low | `crates/neil-ui/src/gui/attach.rs:241`, `attach.rs:256` | Image paths in session output are opened anywhere on disk | Fixed (d943e84) |
| SA-17 | Low | `vendor/vt100/Cargo.toml:46`, `crates/neil-vt/src/vt100_engine.rs:12` | Unbounded OSC/DCS buffering and title (unverified) | Fixed (6e478d4) |
| SA-18 | Low | `orchestrator.rs:2040`, `pr_urls.rs` | PR tracking from screen text is unbounded | Fixed (5b0cff6) |
| SA-19 | Low | `crates/neil-runner/src/redact.rs:9` | Redaction pattern gaps | Fixed (d0a7c66) |
| SA-20 | Low | `apps/neil-desktop/src/cloud_api_source.rs:190` | Adopted cloud session title stored unredacted | Fixed (98f9aa8) |
| SA-21 | Low | `apps/neil-desktop/src/wire.rs:529`, `crates/neil-ui/src/gui/attach.rs:92` | Profile `data_dir`, attachments and thumbnails not private | Fixed (d943e84, 98f9aa8, a2fe02e) |
| SA-22 | Low | `crates/neil-core/src/config/load.rs:164,287` | Project `./neil.toml` can force Safe mode, hang startup, rewrite states | Fixed (d0a7c66, 98f9aa8) |
| SA-23 | Low | `crates/neil-plugin/src/host.rs:1192,1196,375` | Plugin: ticker failure fails open; WASI poll outlasts budget; cache check Unix-only | Fixed (fcc051d) |
| SA-24 | Low | `.github/workflows/pages.yml:38`, `release-build.yml:63,148` | Site deploy from any branch; cache and `--clobber` in release build | Fixed (939ef04; `--clobber` removed with SA-08) |
| SA-25 | Low | `connector.rs:205` | Slack-derived event fields are model-asserted, uncapped | Fixed (cd919ff) |
| SA-26 | Low | `shape.rs:680`, `apps/neil-desktop/src/cloud_source.rs:534` | `git push --delete` in a work dir trusts repo-local config | Fixed (74ee0b7); ownership check added 2026-12-08; residual accepted |
| SA-27 | Low | `crates/neil-runner/src/exec.rs:139`, `connector.rs:340`, `crates/neil-anu/src/client.rs:175` | Unbounded child / HTTP output | Fixed (cd919ff, 6e46cc0) |
| SA-28 | Low | `crates/neil-storage/src/backup.rs:68,86` | Backup temp and directory residuals | Fixed (b8adb13); residual accepted |
| SA-29 | Info | repo | No dependabot / `cargo deny`; pre-release GUI deps shipped; floating toolchain (SR-29) | Fixed (939ef04, 352cacb); residual accepted |
| SA-30 | Info | `crates/neil-orchestrator/src/handoff.rs:163` | Hand-off text keeps bidi / zero-width characters | Fixed (5b0cff6) |
| SA-31 | Info | `docs/SECURITY.md:36` | Docs say the prompt never goes to argv; it does | Fixed (939ef04) |
| SA-32 | Info | `scripts/install.sh:106`, `crates/neil-update/src/lib.rs:317`, `crates/neil-plugin/src/{registry.rs:174,manifest.rs:229}` | Installer extracts whole archive; update URL path not pinned; manifest caps | Fixed (939ef04, fcc051d; URL path pinned with SA-08) |
| SA-33 | Info | `connect.rs:520`, `profile.rs:217`, `crates/neil-ui/src/gui/setup.rs:1278` | `~/.claude.json` parsed whole; `HOME` unset gives relative paths; Windows `cmd /C start` | Fixed (f9b2345), Windows part not run |
| SA-34 | Info | `site/src/main.rs:41` | Dev preview server: no Host check, Windows path traversal | Fixed (2d021c7) |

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

### SA-08 Release authenticity (Medium, fixed)

Checksums come from the same job and origin as the archive, assets are replaceable
(`--clobber`), installers come from mutable `main`. A stolen `RELEASE_TOKEN` or malicious
build dependency yields code execution for every updater. Fix: sign in the `publish` job
(minisign key held offline or `actions/attest-build-provenance`), embed the public key in
`neil-update`, verify before extraction, fail closed; verify in the installers.
Needs the owner: a signing key and its custody.

Done (owner decision): minisign signatures made in a separate `sign` job of
`release-build.yml` that runs in the GitHub environment `release` (required reviewer: the
owner) and holds the only secret (`MINISIGN_SECRET_KEY`, `MINISIGN_PASSWORD`). It checks
out no code, signs only files whose sha256 matches the build job outputs, and uses
minisign 0.12 from a pinned URL and sha256. `publish` checks the signatures against the
key at the tag, adds `actions/attest-build-provenance`, and never replaces an asset (no
`--clobber`; a release with assets is refused). The public key lives only in
`crates/neil-update/release-key.pub`: `neil-update` compiles it in and checks the
signature (pure-Rust `minisign-verify`, no dependencies; prehashed only; the trusted
comment must name the archive) before extraction, fail closed; the installers are stamped
with it, released and signed with the binaries, fetched from the release (not `main`),
verify with `minisign`, and refuse without it unless `--insecure-skip-signature` (loud
warning). The owner has replaced the placeholder key (docs/RELEASING.md); a build that
still holds the placeholder refuses to install.

### SA-09 Windows system layer (Medium, unverified on Windows)

`/etc/neil/neil.toml` is the first layer on every OS. On Windows it is
`<drive>\etc\neil\neil.toml`, creatable by any authenticated user, and the first layer wins
for `claude_bin`. Fix: Unix only.

### SA-10 Auto-merge preconditions (Medium, fixed)

`gh pr merge --auto --squash --match-head-commit` on a repository without required reviews
or checks merges at once. Neil's "never direct merge" then depends on branch protection.
Fix: require `reviewDecision == APPROVED` and green checks in the snapshot before the write.
This changes behaviour for repositories that rely on auto-merge without reviews.

Done (owner decision): the `enable_auto_merge` step is denied unless the snapshot shows
`reviewDecision == APPROVED` and all checks green (`gh pr checks`: success; none, pending
or failing is not green). Per-repo opt-out `repos.review_flow.auto_merge_without_review =
true` skips the approval test only; a later config layer cannot turn it on
(docs/CONFIG.md).

Reopened 2026-12-08: that test lived only in `review_flow::advance`, which no shipped code
calls. The two live paths (the PR view's auto-merge action in
`apps/neil-desktop/src/hub/mod.rs` and the workflow `gh` step in
`apps/neil-desktop/src/workflows.rs`) checked the head pin and "auto-merge still off" only.
Closed the same day: the test is now the write's compare-and-set precondition
(`Precondition::ApprovedAndGreen` in `crates/neil-runner/src/write.rs`), read again right
before the write (`gh pr view` + `gh pr checks`; no check, a pending, failing or unreadable
check is not green). The writer refuses an auto-merge op with any other precondition, and
all three callers build the op with `neil_github::auto_merge_op`. Tests:
`neil-runner/tests/write_cas.rs` (`auto_merge_refused_when_not_approved`,
`auto_merge_refused_when_checks_red`, `auto_merge_without_gate_precondition_is_refused`),
`neil-github/tests/review_flow.rs` (`auto_merge_op_always_carries_the_gate`).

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
- SA-24: deploy only from `main`; no cache in release builds; no `--clobber` (done with SA-08).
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

## Open items

Owner actions:

- **SA-08 release signing key.** The public key in `crates/neil-update/release-key.pub` is
  the real one (no longer the placeholder), so `neil update` checks releases with it. The
  owner keeps the secret key and its password in the `release` environment only, and keeps
  immutable releases on (docs/RELEASING.md). A build that still holds the placeholder
  refuses to install.

Closed in the follow-up pass (2026-12-05):

- SA-13: the web surface caps requests in flight at 64 (503 beyond), times out a handler
  after 30 s (408) and limits request bodies to 64 KiB (413).
- SA-21: thumbnails older than 30 days are pruned, then oldest first down to 64 MiB, once
  per run on a blocking thread; only regular files directly in Neil's thumbnail folder.
- SA-26: the `git push --delete` shape is gone; leftover `claude/neil-status/<id>` branches
  are deleted with the fixed `gh api -X DELETE …/git/refs/heads/claude/neil-status/<id>`
  shape, so no repository-local git config, hook or URL rewrite runs.
- SA-27: Anu API bodies are capped at 1 MiB and MCP bodies at 4 MiB (Content-Length checked
  first, then a chunked read); errors carry no URL or key.
- SA-28: backup and restore temp files get a random name and are created with
  `create_new` and 0600, so a planted file or symlink is refused; a group- or world-writable
  backup folder, or one owned by another user (Linux), is refused.
- SA-29: `deny.toml` + a `cargo deny --locked check` CI job (licenses allow list, MPL-2.0
  only for the stylo family, advisories with no ignores, yanked = deny, crates.io only);
  release builds pin the Rust toolchain; yanked `pin-project-lite` bumped to 0.2.19.
- SA-33: `~/.claude.json` is read with a 4 MiB cap into typed structs that skip `env`,
  `headers` and every other field; Neil refuses to start (unix) when `HOME` is unset or
  relative; the desktop data dir never becomes a relative path; Windows opens files with
  `explorer.exe` instead of `cmd /C start`.
- SA-34: the dev preview server answers 403 unless Host is localhost/127.0.0.1/[::1], and
  refuses backslashes, NUL, `:`, dot segments and any canonical path outside the root.
- SA-05: on unix the "own file" base comes from `/etc/passwd` by uid, not `HOME` /
  `XDG_CONFIG_HOME`.
- SA-11: `claude auth status` runs in the Claude config dir, never in a work folder.

Residual risk accepted:

- SA-05: without a passwd entry for the uid (macOS directory service, LDAP) and on Windows
  the environment is still used, so a session can still move the "own file" check there.
  Reading the directory service needs `unsafe` FFI, which the binary forbids. `neil anu post
  --auto --workflow <name>` stays self-asserted: `--auto` posts only where the workflow's
  configured permission allows it, the confirm code, daily limit and ledger still apply,
  and a steered session already holds the same rights through its own Anu tools.
- SA-13: no header-read timeout. The listener is loopback-only and every request needs a
  token or cookie, so a local slowloris only holds sockets, bounded by the OS fd limit.
- SA-14: the local answer is bound to the PTY guard issued at key press (generation, pid,
  state, fingerprint of the decision on screen, max age); the orchestrator re-probes under
  one lock and refuses stale or answered prompts. Left: one render tick between the drawn
  card and the key press, local keyboard only; remote surfaces cannot send numbered
  answers. Carrying `DecisionPrompt.fp` from the card touches the view, keymap, `Cmd`,
  `PtyGuard` and ~79 `answer` call sites; not worth it for this window.
- SA-26: the API delete is not counted as a write: the shape is fixed to the
  `claude/neil-status/<id>` prefix, and counting it would disable the cleanup unless a
  write grant is configured. The shape alone does not tell whose branch it is (a shared
  repository holds other people's status branches too), so since 2026-12-08 both callers
  check ownership: `clean_leftovers` and the status sweep delete a ref only when `<id>` is
  a cloud session row for that repository, and `clean_leftovers` also only for a profile
  this source serves (test `foreign_status_ref_is_never_deleted`).
- SA-28: the owner check needs `/proc/self` (Linux); other unixes only check go-w. Random
  `create_new` temp names hold everywhere. Restoring a backup is a trust decision.
- SA-29: the GUI uses pre-release `dioxus` / `dioxus-native` `=0.8.0-alpha.4` and `blitz-*`
  `0.3.0-beta.6` (exact pins, locked). They render only Neil-built local content, no remote
  web content or scripts; `cargo deny` and dependabot flag advisories; move to stable when
  upstream ships.

Not verified:

- No fix was run on Windows or macOS (SA-09, SA-23 cache stub, `.cmd` paths, SA-33
  `explorer.exe`, SA-28 owner check off Linux).
- SA-29's `cargo deny` job ran locally (cargo-deny 0.22.3: all four checks ok), not yet in CI.
- SA-02 is covered by tests with queued output, not by a real flood from a live `claude`.
- SA-11 rests on how Claude Code treats a repository's MCP config; the fix is the
  conservative reading.
- `vendor/vt100`'s own test suite does not run standalone here; `neil-vt` conformance tests
  cover the changed feature flag.
- The new in-app feedback feature (landed during the audit) was read once and found sound:
  fixed GitHub URL, full percent-encoding, user-initiated, fixed environment fields, text
  passed through the redactor.

Behaviour changes users will notice:

- Web: the sign-in link is printed only on a terminal (`neil --foreground`); it is single
  use; scripts keep the cookie instead of sending a token taken from the link.
- Enter from Slack or the web no longer confirms a numbered menu. `/compact` is refused
  while a prompt waits. Guarded input during heavy output answers "stale"; retry.
- A paste into a program without bracketed paste arrives as one line.
- Image previews from session output only for files inside the work folder; no SVG.
- A repository `./neil.toml` can no longer set `[thresholds]`; a broken one is skipped.
- `neil tools test|mcp --file` and `neil anu mcp --file` resolve secrets only for your own
  files; posting to Anu needs a terminal; `NEIL_ANU_API` works in debug builds only.
- A project-local Slack MCP server shows "not checked" instead of a health result.
- A plugin re-installed with changed events, steps or rules must be enabled again.
