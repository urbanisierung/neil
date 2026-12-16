# Plan: neil plugin for the `magic` command palette

Goal. In magic palette: (1) new local session in project/sub-project, (2) manage projects
(tree, new, new-under, rename, archive, delete, move), (3) open Neil on a project.
Install: `magic palette plugin add urbanisierung/neil` (one plugin in index → no `:name`).
Refs: magic `docs/plugins/{AGENT,manifest,protocol,testing,publishing}.md`; neil
`crates/neil-storage/src/projects.rs`, `apps/neil-desktop/src/{cli,projects_cmd,open_cmd}.rs`,
`crates/neil-core/src/deeplink.rs`, `docs/{PROJECTS,LOCAL,DEEPLINKS,PROFILES}.md`.

## Decisions (made, not open)

| # | decision | why |
|---|---|---|
| D1 | runtime `exec`; `exec = ["sh", "./neil-palette.sh"]`; shim finds `neil`, runs `neil palette serve` | argv0 must be sh/bash/python3/node/deno/bun or in-dir path. neil binary = no python dep, typed serde, cargo tests |
| D2 | `neil palette serve` (hidden subcmd) answers the contract below **in-process** from neil storage (`palette/store.rs`: same functions as the CLI cmds, DB opened lazily in a worker, 5 s budget, no data-dir lock taken, WAL + busy timeouts so a running UI is unaffected); fallback `CliNeil` (subprocess `current_exe()` + `--instance`) via `NEIL_PALETTE_BACKEND=cli` or when the DB/config/instance cannot be had in-process | no process per request; contract and fake-`NEIL_BIN` tests unchanged |
| D3 | plugin name `neil`, version = neil crate version. Modes: `projects` prefix `np`, `new` prefix `nn` | not in RESERVED `a c h i k m n o s t u v w y z`; not kaihuman `b p r g gw f x d q j id`; not `gh cr dk` |
| D4 | start session = **post request file** to running instance inbox `<data dir>/spawn-requests/`; no instance → plugin opens terminal running `neil` (TUI consumes queued request) | nothing blocks: CLI only writes a file. `neil spawn` w/o detach hosts session till exit = blocks |
| D5 | consumer lives in app services (not TUI view) → works in TUI and `--headless` | |
| D6 | new deeplink `neil://project/<id>` (navigation only, keeps deeplink "no actions" rule) | feature 3 |
| D7 | "open new instance in project" = start Neil TUI in a terminal if data dir free, else navigate running one. One TUI per data dir (lock); a named instance has its own DB → own projects | can't open project of DB A in instance B |
| D8 | instance target: env `NEIL_INSTANCE` of daemon, else optional `<hello.dirs.config>/instance` (one line), else default. Multi-instance UI = v2 | keep v1 small |
| D9 | ids everywhere in contract (never names) | names not unique |
| D10 | every subprocess: timeout 5 s, kill on timeout → error row/toast | 10 s soft timeout of host |
| D11 | plugin dir holds only `plugin.toml` + `neil-palette.sh` (hash churn minimal); docs in `docs/MAGIC.md`; `palette-index.toml` at repo root | publishing.md |
| D12 | v1: task required (non-empty), agent/model/title = profile defaults; profile = `--profile` else project's `account` else default | |

## Contract N ↔ P (CLI, stable; P relies only on this)

Global: `neil [--instance NAME] …`. Errors: exit ≠ 0, last stderr line = message (P strips
leading `Error: `). JSON on stdout, one doc, UTF-8.

**C1 `neil project list --json`** (extend existing; keep old keys). Flat array, **tree order**
(parent before children, siblings by `ord,id`), archived included:
```json
[{"id":3,"name":"api","parent_id":1,"depth":1,"path":"Billing / api","note":"","account":"work",
  "repos":["acme/api"],"archived":false,"children":0,"activities":4}]
```
`depth` 0 = top. `path` = ancestor names joined ` / `. `children` = direct sub-project count.

**C2 `neil project new NAME [--parent ID] …`** → stdout `<id>\n`. Errors: no parent, depth > MAX_DEPTH, bad name.

**C3 `neil project move ID [PARENT_ID]`** (new; no parent = top level). Uses `project_set_parent`. Exit 1 on loop/depth/missing; exit 3 when ID missing.

**C4 existing, unchanged:** `neil project rename ID NAME`, `neil project archive ID [--undo]`,
`neil project rm ID` (deletes subtree, activities → Unsorted).

**C5 `neil project dirs ID --json`** (new) candidate working dirs for a local session, best first, ≤ 20, all inside the
effective profile's `work_dirs`, canonical, existing:
```json
[{"path":"/home/u/src/acme/api","label":"acme/api","source":"repo"}]
```
`source`: `recent` (cwd of the project's local sessions, newest first, if stored), `repo` (git checkout ≤ 2 levels
under a work_dir whose `origin` slug matches project repos/patterns), `work_dir` (the roots). Dedup by path.

**C6 `neil spawn --local --detach --project ID --dir PATH --task TEXT --json`** (new flags `--project`,
`--detach`, `--json`). `--detach` only with local. Validates dir (work_dirs rule) + project exists, writes request,
returns at once (no wire build, no claude):
```json
{"queued":true,"running":true,"instance":"main","request":"1765800000-4242-0"}
```
`running` = data-dir lock held. `running:false` → exit 0 too; request waits 5 min. Validation fail → exit 1.
Non-detach `--project` = spawn then file (reuse `projects_cmd::spawn_into`).

**C7 `neil open LINK --no-start --json`** (new `--json`): `{"delivered":true,"running":true}`;
not running → `{"delivered":false,"running":false}` exit 1 (link left waiting, as today).

**C8 `neil://project/<id>[?instance=NAME]`** deeplink; TUI shows that project page. `neil open` accepts it.

**C9 `neil` (no args, tty)** starts TUI; on start it takes queued `spawn-requests` + `open-requests`.

Spawn request file (N internal, documented): `<data dir>/spawn-requests/<ts>-<pid>-<n>.json`, mode 0600,
≤ 64 KiB, write tmp + rename: `{"v":1,"project":3,"dir":"/abs","task":"…","profile":null,"created":1765800000}`.
Consumer: every 1 s, take oldest-first, delete on read, drop if > 5 min old, not 0600, other uid, bad JSON;
re-check dir vs work_dirs; `spawn_into(SpawnRequest{location:Local,dir,task,profile}, Some(project))`;
log + notify/toast. Never for another instance's data dir.

## Plugin UX (P)

`plugin.toml`: `name="neil"`, `runtime="exec"`, `exec=["sh","./neil-palette.sh"]`, `idle_secs=300`,
`[permissions] run=["neil"]`, `fs=["$HOME/.local/share/neil"]`.

Mode `projects` (`np`, title "Neil projects", `history=true`, `preview=true`, `main=true`):
- query: C1 (cached 2 s, dropped after any mutation). `main=true` + text < 2 chars → empty items.
- row: id `p:<id>`, title `name`, subtitle `path` (+ ` · N activities`), icon by depth (`▸`/`·`),
  badge `archived` (warn) for archived (listed last, section "Archived"). Empty text → `score` = tree order;
  text → no `score` (host fuzzy on title+subtitle). `children:true` when `children>0` → `children` = subtree rows.
- Enter (`default`) = Open in Neil (feature 3). Actions:

| id | title | key | flow |
|---|---|---|---|
| `session` | New local session… | `ctrl+n` | C5 → prompt `dir` choice (+ `other` "Type a path…") + `task` text → C6 (`other` → 2nd prompt `path`) |
| `sub` | New sub-project… | `ctrl+shift+n` | prompt `name` → C2 `--parent` |
| `rename` | Rename… | `ctrl+r` | prompt `name` (value=current) → C4 |
| `move` | Move… | `ctrl+m` | prompt choice: `top` + projects not in own subtree (by `path`) → C3 |
| `archive` | Archive / Unarchive | `alt+a` | C4 (`--undo` when archived) |
| `delete` | Delete (with sub-projects) | `ctrl+d` | `destructive`, `confirm` (cap) else prompt `confirm` word `delete` → C4 `rm` |

- preview kv: path, id, repos, account, activities, sub-projects, archived.
- Global `[[action]]`: `new-session` "Neil: new local session" (mode `new`), `new-project` "Neil: new project"
  (prompt `name` + choice `parent` incl. `top`), `open` "Neil: open" (`neil` / `neil open neil://view/sessions`).

Mode `new` (`nn`, "Neil: new local session in…", `history=true`): rows = non-archived projects (same row
shape, no actions) → Enter = `session` flow. Fast path for feature 1.

Start/open logic (both features):
1. run C6 / C7 (`--no-start`), ≤ 5 s.
2. `running:true` → `done{toast:"started in <path>"}` / `done` (palette hides).
3. `running:false` + cap `terminal` → effect `run_terminal argv=[<neil abs path>,(--instance N)]` → TUI starts, takes
   queued request/link → `done{toast:"starting Neil…"}`. No cap → `done{toast:"queued; run neil within 5 min"}` + `copy` `neil`.

Pending multi-step state (dir=`other`): in-memory map token → {project, task}, prompt `item`=`s:<token>`, drop after 10 min.

Protocol musts: `ready` before any neil call (lazy); every id one terminal msg; unknown → `done`; `cancel` →
drop; exit on `shutdown`/EOF; stdout JSON only; logs stderr.

Shim `neil-palette.sh`: candidates `$NEIL_BIN`, `command -v neil`, `$HOME/.cargo/bin/neil`, `$HOME/.local/bin/neil`,
`/opt/homebrew/bin/neil`, `/usr/local/bin/neil`. First executable: run `"$c" palette serve`; exit code 2 (clap:
unknown subcmd = too-old neil; stdin unread) → fallback. Else `exit $rc`. Fallback (stamp.sh style): answer
`hello`→`ready`, every request id → `error` "neil not found / too old (need ≥ X): install or set NEIL_BIN",
`shutdown` → exit. `serve` never exits 2. Exports `NEIL_BIN` (abs path) to serve; P uses it for C* and `run_terminal`.

## Lane N (neil CLI/IPC) — files

- `apps/neil-desktop/src/cli.rs`: ProjectCmd `New --parent`, `Move`, `Dirs --json`; Spawn `--project --detach --json`; Open `--json`.
- `apps/neil-desktop/src/projects_cmd.rs`: C1 fields + tree order, C2, C3, C5.
- `apps/neil-desktop/src/main.rs`: Spawn detach branch (before `build_wire_cfg`), Open json.
- `apps/neil-desktop/src/open_cmd.rs`: json result.
- `crates/neil-core/src/deeplink.rs`: `Target::Project(i64)` + parse/url + refusal tests.
- new `crates/neil-core/src/spawn_inbox.rs`: `post`, `take` (mirror deeplink inbox; perms/TTL/size).
- new `apps/neil-desktop/src/spawn_inbox.rs` consumer; wire in `services.rs`.
- `crates/neil-tui/src/app.rs` (+ link handler): Project link → project page.
- docs: `PROJECTS.md` (new cmds, JSON), `LOCAL.md` (detach + inbox trust: same as `neil spawn`, dir re-checked),
  `DEEPLINKS.md` (project link).
- tests: `apps/neil-desktop/tests/project_cli_json.rs` (C1 tree/depth/path, C2 parent, C3 loop refusal, C5 with temp
  work_dir + fake git checkout), `apps/neil-desktop/tests/spawn_detach_cli.rs` (C6 writes file, `running:false`,
  bad dir exit 1, returns < 1 s), deeplink unit tests, inbox unit tests (old/bad/0644 dropped, order), consumer
  test with mock backend (`tools.rs` mock) asserting spawn + filed into project.

Order: C1 → C2/C3 → C8 → inbox+C6 → consumer → C5 → C7.

## Lane P (plugin) — files

- new `apps/neil-desktop/src/palette/{mod.rs,proto.rs,backend.rs,ui.rs}`: proto = serde msgs (subset of magic
  protocol v1); backend = `trait Neil { list, new, move_, rename, archive, rm, dirs, spawn_detach, open }` + `CliNeil`
  (subprocess `$NEIL_BIN`/`current_exe`, 5 s timeout, parses C*); ui = rows/actions/prompts; `serve(r, w, &dyn Neil)`.
- `apps/neil-desktop/src/cli.rs`: one hidden variant `Palette { #[command(subcommand)] cmd: palette::PaletteCmd }`
  appended at enum end. `main.rs`: one match arm. (Only overlap with N: append-only, merge trivially.)
- new `plugins/magic-palette/{plugin.toml,neil-palette.sh}`, root `palette-index.toml` (`name="neil"`,
  `path="plugins/magic-palette"`, sha256), `scripts/palette-hash.sh` (dir sha256 per publishing.md),
  `docs/MAGIC.md` (install, modes, keys, troubleshooting), README link.
- release: bump plugin `version` with neil version via `release-plz`/`scripts`; re-hash; CI step: hash matches
  (`scripts/palette-hash.sh --check`; `magic palette plugin lint .` when `magic` present).

Until N lands, P builds against `FakeNeil` only; `CliNeil` coded to the contract above.

## Tests

P:
- unit (`palette/` `#[cfg(test)]`): `serve` over in-memory pipes with `FakeNeil`; JSONL goldens in
  `apps/neil-desktop/tests/fixtures/palette/*.jsonl`: hello→ready; query empty/text/main-short; children; preview;
  each action → prompt → inputs → backend call + `done`; delete confirm path w/ and w/o cap; `running:false` →
  `run_terminal` effect / no-cap toast; `other` dir two-step; unknown type → `done`; cancel; timeout → error row;
  one terminal msg per id (assert helper).
- `CliNeil` vs fake script `NEIL_BIN` (sh printing canned C* JSON, exit codes, sleep for timeout).
- shim: `sh plugins/magic-palette/neil-palette.sh` with `NEIL_BIN=/nonexistent PATH=/usr/bin:/bin` → ready + error
  rows; with fake bin exiting 2 → fallback.
- after merge: `apps/neil-desktop/tests/palette_e2e.rs`: real binary, temp config/data, `neil palette serve`,
  create/move/list round trip; spawn_detach writes request.
- manual (testing.md lvl 3): local marketplace from this repo, `magic palette query --plugins=all --mode np`.

N: see lane N tests. `cargo nextest run -p neil-desktop -p neil-core -p neil-storage`; clippy; fmt.

## Out of scope v1

Multi-instance picker (D8), cloud sessions, activities list/filing in palette, task templates/prompts,
`[cli]` commands, editor views.

## Lane N — deviations (as built)

- C6 `instance` is `"main"` for the default instance.
- C5 `repo`: origin read from `<dir>/.git/config` (no `git` subprocess); worktrees (`.git` file) skipped.
- Inbox uid check: file owner must equal the inbox dir owner (neil-core has no libc).
- `spawn --detach` requires `--local --project --dir` (clap); `--json` requires `--detach`.
- Consumer notifies only on refusal (`SessionFailed`); success is logged.
- `neil://project/<id>`: TUI opens Home project page; classic/GUI reducer refuses with a toast.
- New commands take numeric ids only (`move`, `dirs`, `new --parent`, `spawn --project`); C4 still accepts name or id.

## Lane P notes (deviations)

- `score`: magic ranks higher = better, so empty-query rows get `score = total - position` (tree order kept).
- `children` returns the full subtree (descendants, tree order), as planned.
- Item ids: `p:<id>` (projects mode), `n:<id>` (new mode, Enter = session flow), `s:<token>` (pending dir step).
- Delete: with cap `confirm` the action carries `confirm` and runs `rm` directly; else a `confirm` prompt.
- Hidden `Palette` subcommand appended to `Cmd`; `palette::run` runs blocking in the async arm.
- `scripts/palette-hash.sh --write|--check` re-hashes; `--bump` syncs plugin/shim versions with Cargo.toml (manual, plugin releases). `--check` does not compare to Cargo.toml (release-plz bumps it alone), only NEED ≤ workspace.
- `magic palette plugin lint .` (magic 0.1.17) → `ok`, exit 0. `magic-palette query` unverified: its build needs system xkbcommon headers (smithay-client-toolkit build script fails here).
