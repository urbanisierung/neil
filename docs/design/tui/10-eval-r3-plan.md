# 10 Evaluation round 3: implementation plan (2026-12-11, lane stage/tui8-eval)

Base: [`10-eval-r1.md`](10-eval-r1.md) (study), [`10-eval-r2.md`](10-eval-r2.md)
(decisions E1–E10, V1–V9, keymap table). This note splits the work into six lanes that run
in parallel. A lane reads its section here, the decisions it names in round 2, and
[`05-lanes.md`](05-lanes.md) / [`07-best-practices.md`](07-best-practices.md) §5.

## 1. Rules every lane carries

| # | Rule |
|---|---|
| H1 | Nothing blocks the UI thread. I/O (storage, `gh`, `git`, clipboard helpers, sockets, file reads) runs on a job and returns as a `Msg`. Storage panics in debug on the loop thread. |
| H2 | Safe for several contributors: no side effect in a repository or worktree (no file written, no fetch, no push, no `CLAUDE.md`, no settings file). Read-only `git`/`gh` only. |
| H3 | No secrets. Neil never reads a token. `gh` and `claude` use their own logins. Nothing secret in config, logs, events, snapshots or the setup of a hook. |
| H4 | Public repository: demo data only in tests, snapshots, docs and the site (`acme/widgets`, `demo-a`, `demo-b`). |
| H5 | Tests first. A new view starts with snapshots at 80x24, 120x40, 200x60 in its own area under `crates/neil-tui/tests/snapshots/<area>/`. A new text field gets a row in `crates/neil-tui/tests/typing.rs`. A changed chord updates the goldens (`neil-tui/tests/golden/keys.txt`, `neil-ui/tests/golden/{stage_keys,registry,howto}.txt`). |
| H6 | The input rule (`07` §5): in a text field every printable key types. Only Esc, Enter, Tab, arrows, Backspace/Delete, Home/End and Ctrl/Alt chords act. |
| H7 | Every action has a key that works without the kitty protocol. Every clickable thing has a key. A click never answers a session. |
| H8 | Colour is never the only carrier; each state has its glyph or word. Views name roles or `ui::theme` styles, never a colour literal. |
| H9 | cascivo only through `neil_tui::ui`. A kit gap is worked around in `neil_tui`; a vendored patch gets a row in `vendor/cascivo-tui/PATCH.md`. Text for the upstream issue (cascivo/cascivo#352) is generic, has no project detail, and goes to the parent session, which posts it. |
| H10 | Gates per lane: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `scripts/tui-probe.sh`, `scripts/size-gate.sh` (gate 20,971,520 B, never raised). Report the size delta in the handoff. |
| H11 | Branch `stage/tui8-<x>` from `stage/tui2` (after this lane is merged). Push only there. Never force-push or rebase; to take newer work, merge `stage/tui2` in. |
| H12 | Own your files (section 3). In a shared file add only the lines listed for you. No lane restructures `lanes/mod.rs` `key()`. |
| H13 | Each lane ends with `docs/design/tui/10-<x>-handoff.md`: what shipped, what was cut, verified facts for every [I] it depended on, size delta, kit gaps. |

## 2. The lanes

| Lane | Scope | Decisions | Model |
|---|---|---|---|
| `tui8-look` | Settings never empty and complete; GitHub colours and unique glyphs; lane status, zoom, PR "blocked by" line. | E2, E4, V5, V6, V7 | sonnet |
| `tui8-keys` | `Ctrl+S` commit key everywhere, old chords as silent aliases; lanes keys in help; F1 in modals; confirms in words; Esc rule. | E1, V2, V3, V4, V8 | opus |
| `tui8-add` | `a` + letter for every activity kind; opencode sessions from the lanes; attach file / clipboard image from the lanes. | E8, E6, E5 | sonnet |
| `tui8-find` | `/` find across all projects with jump; needs-you roll-up and `g`. | E3, V1 | opus |
| `tui8-grants` | Session grants: scoped, expiring auto-allow for MCP tool prompts of local Claude sessions. | E9 | opus + second review |
| `tui8-site` | Landing and docs describe the lanes product; every page in a nav group. | E7, V9 docs | sonnet |

### 2.1 `tui8-look` (sonnet)

Owns: `crates/neil-tui/src/views/status.rs`, `ui/theme.rs`, `ui/tone.rs`,
`views/lens/settings.rs`, `views/stage/pr.rs` (state rendering), `views/lens/prs.rs` (row
state column), the mark tables in `views/stage/mod.rs` and `stage/triage.rs`,
`crates/neil-ui/src/prefs.rs` (read/write API for the "This device" section),
`crates/neil-core/src/config/docs.rs` (rows for `bridges.*`), `tests/settings.rs`,
`tests/lanes_status.rs`, snapshot areas `lanes_status`, `lens` (settings, prs), `stage`
(pr, triage marks).

Steps:
1. Reproduce "Settings opens empty" in a live run and in `neil demo`; write the cause down.
2. E2: model from `Data::default()` on `Open`; "Reading settings…"; error state with `r`
   retry. Sections "Bridges" and "This device". Schema guard test.
3. E4: `ui::theme::merged()` with the four depths; the state table in `views::status` as
   the single source; idle → `Muted`; new glyphs (`‼`, `▲`, `◆`, subscription states);
   PRs lens rows use the lanes state column; uniqueness test per column.
4. V5 (status kind), V7 (PR "Blocked by / Ready to merge" first line, `O` opens the
   failing check), V6 (`z` zoom). V6 and V7 are cut first if the size gate fails.

Acceptance:
- Settings opened with no loader, a failing loader and a slow loader shows all 37+
  sections; no state shows only the three action rows.
- Every key in `docs/neil.schema.json` has a row or an exempt entry (test).
- Merged is purple at truecolor and 256, magenta at 16, and distinct by glyph under
  `NO_COLOR` (snapshots `status_nocolor_80x24`, `status_16_80x24`).
- No two states of one column share a glyph (unit test).
- `lanes_status` snapshots at the three sizes are regenerated and reviewed.

### 2.2 `tui8-keys` (opus)

Owns: `crates/neil-ui/src/stage/keys.rs` (scopes `CONFIRM`, `FIELD_*`, the `held` rows),
`registry.rs` (`LocalResult` binding), hint text in `stage/{commit,strip,pane,menu,
slash_pick,hub_lens,allow_lens,lens}.rs`, `feedback.rs`, `actions.rs`, `view.rs`,
`termkeys.rs`, `lineedit/mod.rs` (docs); `crates/neil-tui/src/views/layers/confirm.rs`,
`layers/help.rs`, `ui/textarea.rs`, `views/dialogs/{mod,feedback}.rs`, the confirm/hint
lines of `views/lens/prs.rs` and `views/stage/pr.rs`; config key `keys.commit`
(`config/schema.rs`, `docs.rs`, one Settings row in the existing "Keys" section);
all four golden files; `docs/UX.md`, `docs/FEEDBACK.md`, `docs/SECURITY.md` (key names
only).

Steps:
1. E1: add `ctrl+s` to `CONFIRM` and every sending field scope and to `textarea.rs`;
   keep `ctrl+enter`, `ctrl+j`, `alt+enter` bound; replace every shown "Ctrl+Enter" by
   the configured commit key; `LocalResult` → `alt+u`; `keys.commit`.
2. `stage_safety`: `Ctrl+S` outside a confirm or field is inert; in terminal focus it
   reaches the PTY; a confirm still ignores Enter, `y`, Space.
3. V2: `?` shows the focused lane's hint table from `keys::lanes`, then global keys.
   V3: F1 in picker, local, subs, profiles; their footers through `keys::lanes::fit`.
   V4: lanes confirms in words, `warning` bold, "cancelled" on another key. V8: the Esc
   sentence in help; remove `q` as back from the picker top level.

Acceptance:
- `grep -ri "ctrl+enter\|Ctrl+Enter"` over `crates/*/src`, `docs/` (outside
  `docs/design/`) and `site/` finds only binding rows and tests, no user-facing text.
- Every confirm and every sending field works with `Ctrl+S` in a legacy terminal
  (`keys.txt` golden) and still with the old chords (existing tests untouched and green).
- `keys.commit = "alt+s"` changes behaviour and every hint (test).
- `tests/layers_help.rs`: help in each lane lists that lane's keys.
- Snapshots of confirms and dialogs regenerated; `typing.rs` unchanged and green.

### 2.3 `tui8-add` (sonnet)

Owns: `crates/neil-tui/src/views/lanes/{picker,local,menu,open}.rs`,
`views/dialogs/attach.rs`, `crates/neil-ui/src/attach.rs` (token per agent),
the attach hook in `crates/neil-tui/src/term/mod.rs`, `views/lanes/rows.rs` `mark()` only,
`docs/ATTACHMENTS.md`, `docs/OPENCODE.md`, tests `lanes_local.rs`, `layers_menu.rs`,
a new `lanes_add.rs`, snapshot area `lanes_add`.

Steps:
1. E8: letters on the picker's start rows (`l o c t p w s k q`), shown on each row;
   the `.` menu shows the two-key form.
2. E6: opencode row and Agent step (only with more than one agent installed; the check
   runs on a job); `mark()` per agent; Details words for the limits; check
   `opencode --help` for a resume flag and wire or record.
3. E5: `@` and `Ctrl+V` in the Activities lane; `Ctrl+g @` / `Ctrl+g v` in terminal
   focus; chip count on the row; agent-aware token; messages for "no clipboard helper",
   cloud, opencode images.

Acceptance:
- From a selected project, each kind starts with at most two keys plus its own form:
  `a l`, `a o`, `a c`, `a t`, `a p`, `a w`, `a s`, `a k`, `a q` (one test each).
- With one agent installed no Agent step shows; with two, the step preselects
  `default_agent`.
- An opencode session row differs from a Claude row by glyph and by word in Details.
- A staged file reaches the PTY as one bracketed paste before the Enter (existing test
  extended per agent); nothing is written outside `<data_dir>/attachments/`.
- The attach path field has a `typing.rs` row.

### 2.4 `tui8-find` (opus)

Owns: new `crates/neil-tui/src/views/lanes/find.rs`, the index build in
`views/home/store.rs` (`Snapshot.find`), `views/lanes/rows.rs` roll-up count only,
`docs/FIND.md`, new `tests/lanes_find.rs`, snapshot area `lanes_find`, a bench row in
`crates/neil-tui/benches/frame.rs`.

Steps:
1. Index on the snapshot job (corpus and cap as E3). Decide the session-prompt question:
   include only if it is one column in the existing snapshot read; record the answer.
2. Find bar, result rows, scope toggle, archived toggle, jump with unfold, restore on Esc.
3. V1: `●N` on every project row, total in the Projects title, `g` to the next needs-you
   row across projects.

Acceptance:
- On demo data, `/` + at most 4 characters + Enter reaches any activity, branch or PR
  (table test over all demo rows).
- Words in any order match; `#41` and `41` find the PR; a repository name finds its
  project and its activities.
- Jump selects the row in a folded sub-project (unfolds it) and in another project.
- Esc restores project, activity and fold state exactly (snapshot equality before/after).
- 5,000 indexed rows: scan under 200 µs per key (bench); no storage call on the loop.
- The find field has a `typing.rs` row (ASCII, `äé€`, paste); `/` typed inside the field
  is text.
- `g` visits needs-you rows of all projects and wraps.

### 2.5 `tui8-grants` (opus, second opus review before merge)

Owns: new `crates/neil-orchestrator/src/grants.rs`, changes in
`crates/neil-orchestrator/src/hooks.rs` (request/reply on the session socket) and
`claude_hooks.rs` (one hook entry), the `hook-grant` subcommand in
`apps/neil-desktop/src/cli.rs`, migration `0031_session_grant.sql` (+ down) and
`crates/neil-storage/src/grants.rs`, `Verb::Grant` in the gate, new
`crates/neil-tui/src/views/lanes/grants.rs` (dialog, Details list), one section in
`views/lens/allow.rs`, config `grants.max_minutes` / `grants.enabled`, `docs/GRANTS.md`,
`docs/SECURITY.md` (new invariant paragraph), `docs/CAPABILITIES.md` entry, tests
`crates/neil-orchestrator/tests/grants.rs`, `crates/neil-tui/tests/lanes_grants.rs`,
snapshot area `lanes_grants`.

Steps (stop after step 1 if it fails, and report):
1. Verify with a real `claude`: a `PermissionRequest` hook in a `--settings` file runs for
   an MCP tool prompt and its `allow` is honoured; else the `PreToolUse` form. Verify a
   user `deny`/`ask` rule still wins. Record versions and results.
2. Engine: grant type, exact matching on JSON pointers, expiry, use limit, redactor check,
   storage, events `grant.created|used|expired|revoked`.
3. Hook path: `neil hook-grant`, 300 ms cap, silent on every failure.
4. UI: `G` dialog on a waiting session, Details list with `d` revoke, row glyph, status
   chip, Allow lens section, Ctrl+K "grants: revoke all".

Acceptance:
- A matching call is allowed without a prompt; a call that differs in one pinned value,
  comes from another session, or comes after expiry or revoke gets the normal prompt
  (integration test with a fake hook client for each case).
- Neil down, socket missing, wrong nonce, reply slower than 300 ms: the hook prints
  nothing and exits 0.
- The hook never prints `deny`, never changes `tool_input`.
- No grant without a pinned argument; no wildcard tool; cap 8 h enforced; config can only
  lower the cap.
- Creating a grant from the web or remote surface is refused (`Verb::Grant` gate test).
- A grant ends with its session; a Neil restart shows live grants and deletes dead ones.
- Stored rows and events hold no unpinned argument and no redactor-flagged value (test
  with a token-shaped value).
- Nothing is written under `~/.claude`, the repository or the worktree (shape test).
- The dialog's duration and use-limit fields have `typing.rs` rows if they take text.
- Cloud and opencode sessions: `G` explains why not.

### 2.6 `tui8-site` (sonnet)

Owns: `site/**`, new `docs/LANES.md` (user how-tos moved from `05-lanes.md`, which keeps
the decisions), nav placement of every doc, `README.md` feature list.

Steps: E7 as written. Start with nav groups and `LANES.md` (independent of the others);
write the feature sections last, from the handoffs of the merged lanes. A section whose
lane did not land is left out.

Acceptance:
- `cargo test --manifest-path site/Cargo.toml` green with the new tests: "More" is empty;
  landing anchors `#lanes #activities #find #prs #sessions #safety #keyboard #install`;
  no page contains "Ctrl+Enter"; `keyboard.md` names every key of the round 2 keymap
  table.
- The strict CSP test stays green; demo names only.

## 3. Shared touch points

| File | Who adds what |
|---|---|
| `crates/neil-tui/src/views/lanes/mod.rs` `key()` | find: `/`, `g`. add: `@`, `Ctrl+V`. grants: `G`. look: `z`, `O`. keys: confirm text, F1 pass-through. One arm each, next to the existing arms; state fields appended to `Lanes`. |
| `crates/neil-ui/src/stage/keys.rs` `keys::lanes` hint tables | One hint row per new key, by the lane that owns the key. `keys` owns the rest of the file. |
| `crates/neil-tui/src/views/lanes/rows.rs` | look: PR row colour. add: `mark()`. find: roll-up count. grants: one call that appends the grant glyph. Separate functions. |
| `crates/neil-tui/src/views/lanes/view.rs` (Details) | look: PR first line. add: chip count and footer hint. grants: one call to `grants::details`. |
| `crates/neil-tui/src/views/status.rs` | look owns. grants asks look's table for the `⚿` entry (look adds it in step 3). |
| `crates/neil-tui/tests/typing.rs` | Rows appended at the end of `rows()`: find, add, grants. |
| `crates/neil-core/src/config/{schema,docs}.rs`, `docs/neil.schema.json`, `docs/CONFIG.md` generated block | keys (`keys.commit`), grants (`grants.*`), look (`bridges.*` rows). The generated files are regenerated after each merge, never merged by hand. |
| `crates/neil-core/src/capabilities.rs`, `docs/CAPABILITIES.md` | One entry per new feature (find, grants); generated doc regenerated after merge. |
| `views/lens/settings.rs` | look owns; keys and grants add rows only through `docs::FIELDS`. |
| `views/lens/prs.rs`, `views/stage/pr.rs` | look: state rendering. keys: hint strings. Different lines. |
| `CHANGELOG.md` | One line per lane under "Unreleased", at the end. |
| Snapshots | A lane writes only its own areas. Shared areas changed by a merge are regenerated with `UPDATE_SNAPSHOTS=1` by the lane that merges later, and the diff is read. |

## 4. Merge order into `stage/tui2`

1. `tui8-look` (changes the role layer of many snapshots; first so the others regenerate once).
2. `tui8-keys` (changes footers, hints, goldens).
3. `tui8-add`.
4. `tui8-find`.
5. `tui8-grants` (after its second review).
6. `tui8-site` (last; describes what landed).

Lanes 3 to 5 are independent of each other and may land in any order. Before its merge
each lane merges `stage/tui2` into itself, regenerates generated files and its own
snapshots, and runs the gates of H10 again. A lane that is late does not block the ones
after it, except that the site waits for all.

## 5. Tests summary

| Kind | Where | Lanes |
|---|---|---|
| Input rule | `crates/neil-tui/tests/typing.rs` (new rows) | find, add, grants |
| Chord reachability | `neil-tui/tests/golden/keys.txt`, `neil-ui/tests/golden/{stage_keys,registry,howto}.txt` | keys (all), others if a chord is added to a table |
| Safety | `neil-ui/tests/stage_safety.rs` (new cases, none removed) | keys, grants |
| Snapshots 80x24 / 120x40 / 200x60 | `tests/snapshots/{lanes_find,lanes_add,lanes_grants,lanes_status,lens,stage}` | all TUI lanes |
| `NO_COLOR` and 16 colours | `lanes_status` | look |
| Performance | `benches/frame.rs`, `scripts/tui-probe.sh` | find |
| Orchestrator integration | `neil-orchestrator/tests/grants.rs`, `tests/opencode.rs` | grants, add |
| Site | `site/tests/site.rs` | site |

## 6. Kit gaps for cascivo/cascivo#352

The generic comment text is in round 2, section 6 (closed role set, filter input,
key sequences). Lanes append to it in their handoff only if they meet a new gap; the
parent posts.

## 7. Open points for the owner (defaults chosen, change by telling the lane)

| # | Default | Alternative |
|---|---|---|
| O1 | Commit key `Ctrl+S`. | Any legacy-reachable chord through `keys.commit`. |
| O2 | Grants: at least one pinned argument, default 60 min, cap 8 h, MCP tools only. | Longer cap; Bash grants (not advised: allow rules exist). |
| O3 | opencode stays an agent of a Local session, not a new kind. | A separate kind (costs a migration and every list). |
| O4 | Find does not search terminal scrollback or transcripts. | A later lane with a storage index. |
| O5 | Cloud permission prompts are answered on claude.ai. | Build the cloud answer path first (`CLOUD_FOLLOW.md` R1/R2). |
