# Narro browser checks

Neil can run two browser checks against the app a session builds: a **screenshot** and a
**smoke UI test**. It uses [Narro](https://getnarro.com), a local CLI. The checks are off by
default. A check runs only when you start it on a session and type or confirm the URL.

Research date: 2026-12-02 (`@getnarro/cli` 0.16.3, `@getnarro/explore` 0.1.2).

## 1. What Narro is

| Fact | Status | Source |
|---|---|---|
| Open-source toolkit: React / Markdown decks, video, terminal casts, page recording, a browser explorer for agents. Footer: "@getnarro/core made by u11g". | verified | <https://getnarro.com> |
| CLI `narro` (npm `@getnarro/cli`, MIT, bin `narro`) | verified | `npm view @getnarro/cli` |
| No hosted service, no REST API, no account, no API key for Narro itself | verified (none documented; the only credentials are for the site under test, and `ANTHROPIC_API_KEY`/`OPENAI_API_KEY` for unrelated AI deck commands) | <https://getnarro.com/docs/explore>, <https://getnarro.com/cmdspec.json> (`environment`) |
| No pricing page; `/pricing` is 404. MIT licence (package `LICENSE`, "Copyright (c) Narro contributors") | verified | npm tarball of `@getnarro/explore` |
| Machine-readable command spec: every command, option, effect, exit code | verified | <https://getnarro.com/cmdspec.json>, `narro --cmdspec` |
| MCP server `@getnarro/mcp-server` (`npx -y @getnarro/mcp-server`), with `explore_start`, `explore_snapshot`, `explore_act`, `explore_ask`, `explore_stop` | verified (documented); stdio transport is assumed | <https://getnarro.com/docs/ai-integration>, <https://getnarro.com/llms-full.txt> |
| **Browser extension "Narro Recorder"** (Chrome / Edge, MV3): records the tab you use into a `.narrocast`. Not in the Chrome Web Store; load it unpacked from a build of the repo. Permissions: `activeTab`, `scripting`, `webRequest`, `webNavigation`, `storage`, `unlimitedStorage`, `downloads`, optional `<all_urls>` | verified (documented) | <https://getnarro.com/llms-full.txt> ("Record in your own browser") |
| The extension has no documented API: no external messaging, no native-messaging host. It is driven by a person (Start / Stop, `Alt+Shift+R`) | verified (nothing documented); a hidden API is not ruled out | same |

### Commands Neil uses

| Command | What it does | Status |
|---|---|---|
| `narro capture-website <url> --output <f> --width W --height H --delay MS [--full-page]` | One PNG of the page. Exit `0` ok, `1` failed. | verified (cmdspec) |
| `narro explore start <url> --json --viewport WxH --dialogs dismiss` | Starts a background headless browser on the page, waits for it to settle, prints `{"id", "dir", ...first step}` as JSON. Outputs go under `./.narro/explore/<id>/` (relative to the working directory). | verified (cmdspec + published CLI source, `chunk-KNN2DZ55.js`: `JSON.stringify({ id: hello.id, dir: hello.dir, ...hello.result })`; `EXPLORE_DIR = .narro/explore`) |
| `narro explore stop --session <id>` | Closes the browser, writes `findings.json`, `briefing.md`, `run.narrocast`. | verified (cmdspec) |
| `findings.json` | JSON array of `{rule, severity: "error"\|"warning"\|"info", step, ref?, selector?, url, evidence}`, errors first. Rules: `console-error`, `page-error`, `request-failed`, `auth-expired`, `step-error` (errors); `slow-step`, `dead-click`, `layout-shift` (warnings); `a11y:<axe rule>` (axe impact → severity). Secret values never appear in it. | verified (`@getnarro/explore` `index.d.ts` `interface Finding`, `writeFindings`; docs) |

**Not verified by running.** Installing and running the CLI in the build sandbox was not
permitted, so nothing above was executed. The JSON shape and the paths come from the
published package source (read, not run). The real adapter is covered by unit tests
(argv, JSON parsing, file checks), not by an end-to-end run against a real Narro.

## 2. Design

```
window (b / Shift+B / palette) ──URL typed or confirmed, Enter──▶ Orchestrator::narro_check
   │                                                    gate: local only · enabled · adapter
   │                                                    · session exists · host allowlist
   │                                                    · one check per session
   │                        ┌──────────── NarroClient ────────────┐
   │                        │ CliNarro: closed NarroShape argv     │  FakeNarro: tests, demo
   │                        │ no shell, env cleared, cwd = run dir │
   │                        └──────────────────────────────────────┘
   ▼
events narro.requested / narro.result (redacted, findings ≤ 20, screenshot *paths*)
files  <data_dir>/narro/<run>/shot-1.png  (+ Narro's own .narro/explore/<id>/ outputs)
inspector: "Browser checks" cards (verdict, counts, 3 findings, thumbnail) · timeline lines
```

- **Crate** `crates/neil-narro`: `TargetUrl` / `Viewport` validation, the closed
  `NarroShape` enum + `deny_scan`, `findings.json` parsing and the verdict, `check_shot`,
  the `NarroClient` trait, `CliNarro` (real) and `FakeNarro` (scripted).
- **UI test** = `explore start` → `explore stop` (the page loads, settles, is scanned) →
  `capture-website`. **Verdict**: `failed` if any finding has severity `error`, else
  `passed`; `error` if the check itself did not complete (no verdict on the app).
- **Screenshot** = `capture-website` only.
- The inspector shows the newest 3 runs. A request without a result after
  `3 × 900 s + 60 s` is shown as "interrupted".
- Not used: `explore act` / `ask` (an agent loop; sessions can already use Narro's MCP
  server themselves), `--headed`, `--connect`, `--auth`, `--secret` (logins), the extension.

## 3. Safety

| Rule | Where | Test |
|---|---|---|
| Off unless `integrations.narro.enabled`; a later config layer cannot introduce, enable, re-point `bin`, add hosts or lengthen the timeout; a `neil.toml` in the working directory (e.g. a cloned repo) cannot configure it at all; `bin` is `narro` or an absolute path | `neil-core::config::{narrow::merge_narro, load::load_layered, validate}` | `neil-core/tests/config_narro.rs` |
| Runs only on an explicit action in the local window; Neil never picks a URL (the prompt is empty or holds the URL you used last on that session) | `Orchestrator::narro_check` (`Surface::Local`), `Mode::Narro` + `Submit` | `neil-orchestrator/tests/narro.rs`, `neil-ui/tests/narro.rs` |
| Target: `https://` (plain `http` only for `localhost` / `127.0.0.1` / `[::1]`), host on `allowed_hosts` (exact or `*.domain.tld`; empty ⇒ nothing), no user info, no numeric last label (read as IPv4 by browsers), printable ASCII, ≤ 2048 bytes | `neil_narro::TargetUrl` | `neil-narro/tests/narro.rs` (incl. proptest) |
| Only closed command shapes; no shell; only known flags; never `--headed`, `--connect`, `--auth`, `--secret`, `ask` | `NarroShape::render`, `deny_scan` | `neil-narro/tests/narro.rs` |
| Child process: env cleared except `PATH`, `HOME`, `NARRO_CHROMIUM`, `PLAYWRIGHT_BROWSERS_PATH`, `CHROME_PATH`; stdin null; cwd = a new run dir (`create_dir`, UUIDv7 name, never reused); both pipes drained at once and bounded; pipes held by a background child dropped 2 s after exit; killed on drop; per-command and per-check timeouts | `CliNarro::exec`, `narro_check` | `cli.rs` stub-binary tests |
| No browser left behind: a failed, timed-out or unparsable `explore start`, a failed `stop`, and a check cut off by the overall timeout (`NarroClient::cleanup`) are followed by `explore stop` in the run dir | `CliNarro::explore`, `stop_left_over` | `failed_or_timed_out_start_is_followed_by_a_stop` |
| One browser check at a time per process | `narro_check` | `one_check_at_a_time` |
| The page left the allowlist (a finding's URL host is not allowed): an `off-allowlist` error finding, so the check fails | `neil_narro::off_allowlist`, `narro_check` | `leaving_the_allowlist_fails_the_check` |
| Fail closed: any refusal writes nothing and runs nothing; a started check always ends in a `narro.result` (`verdict = error` on failure) | `narro_check` | `refused_without_running_anything`, `adapter_failure_and_escaping_paths_end_as_error_results` |
| Screenshots: only regular files (no links) directly in the run dir, named `shot-<n>.png`, ≤ 20 MB, PNG magic; adapter output is re-checked; DB holds paths only | `neil_narro::check_shot` | same + `check_shot_keeps_only_pngs_inside_the_run_dir` |
| `findings.json`: resolved path must be exactly `<run>/.narro/explore/<id>/findings.json` (no link on the way), read through one handle, ≤ 2 MB, ≤ 500 findings, 20 kept; evidence and URLs redacted *before* they are cut; URLs stored without query / fragment (the target URL too); the adapter error is redacted; display redacted again | `read_findings`, `narro_check`, `narro::cards` | `findings_through_a_linked_dir_are_refused`, `secrets_are_redacted_before_the_cut_and_queries_dropped`, `cards_from_events_newest_first` |
| The renderer only gets `file://` URLs of `<…>/<run>/shot-<n>.png` | `neil_ui::narro::thumb_url` | `thumbnails_only_for_run_paths` |
| No secrets: Narro has no account. Neil does not pass logins. `bin`, hosts and viewport are not secret | — | `config_narro.rs` (`api_key` rejected) |

**Host allowlist.** Narro itself calls no Narro host: the CLI runs locally and its browser
opens only the target. So the allowlist is on the *targets* (`allowed_hosts`). Installing
Narro needs `registry.npmjs.org`; a first run may download Chromium (Playwright) unless
`NARRO_CHROMIUM` / `CHROME_PATH` points at one.

**The allowlist governs the entry URL, not the browser's traffic.** The page under test is
written by a cloud session, which may be prompt-injected. Once loaded, it can redirect or
load resources from any host the machine reaches, including the local network or
`localhost` services, and can send data out (blind requests). Narro's CLI has no flag to
restrict the browser's network, so Neil cannot block this. What Neil does: a fresh headless
profile (no cookies, no `--auth`, no `--connect`); `http` targets only on loopback; and an
`off-allowlist` error when any finding shows the page reached another host. That last
check is partial, because it sees only URLs that appear in findings. Check only previews
you would open yourself.

**Known limits.** `explore start` leaves a background browser process. Neil stops it on
every path above. If Neil itself is killed mid-check, that browser stays until it is
stopped by hand (`cd <data_dir>/narro/<run> && narro explore stop`). Pages behind a login are not supported
(no `--auth`). The check runs on your machine, so the session's preview URL must be
reachable from it.

## 4. What you configure

1. Install Narro and a browser: `npm i -g @getnarro/cli` (Node ≥ 18). Check:
   `narro --version`. If no Playwright Chromium is installed, set `NARRO_CHROMIUM` or
   `CHROME_PATH` in the environment Neil starts from.
2. In your user config (`~/.config/neil/neil.toml`, or `/etc/neil`, or `--config`; a
   `neil.toml` in the working directory is ignored for this section):

   ```toml
   [integrations.narro]
   enabled = true
   bin = "/usr/local/bin/narro"           # absolute path recommended
   allowed_hosts = ["localhost", "127.0.0.1", "*.preview.example.com"]
   viewport = "1280x800"
   timeout_secs = 120                      # per Narro command
   ```
3. In the window: select a session, press `b` (UI test) or `Shift+B` (screenshot), or use
   the palette ("Run UI test in a browser (Narro)…"). Type or confirm the URL, press Enter.
   The result appears under **Browser checks** in the inspector (`]` pages down to it).

`neil demo` shows the feature on the scripted adapter: the "Dark mode for settings" session
has a failing UI test with three findings and a screenshot
(`docs/screenshots/59-narro-prompt.png`: the URL field of `b` on that session).

**Profiles.** `[profiles.<name>] narro_hosts = ["localhost"]` limits checks for that
profile's sessions to those hosts of the global `allowed_hosts` (intersection). `[]` turns
checks off for the profile, and leaving it out keeps the global list. Later config layers
can only intersect it.
