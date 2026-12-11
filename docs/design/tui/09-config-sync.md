# 09 Config sync (lane `stage/tui7-sync`)

Owner need: the config file, custom prompts and session profiles (`<config>/session-profiles/*.md`,
lane `stage/tui7-profiles`) live in an optional git repository of the user's, and the user
never commits by hand. Optional in onboarding, changeable later in Settings.

## Decisions

| # | Decision |
|---|---|
| C1 | **The config folder is the working tree** (`~/.config/neil`, the folder of the user-level `neil.toml`; `neil_core::config_sync::config_dir`). Not a separate clone that Neil links: every edit (Settings, `$EDITOR`, prompts, profiles, another lane) already lands in the working tree, so there is no copy step, no symlink and no second place that can drift. `git init -b main` runs only when the folder is not a repository yet. |
| C2 | **Allowlist** (`engine::allowed`): `neil.toml`, `.gitignore`, `prompts/*.md`, `session-profiles/*.md` (one level, no dot files). Neil stages exactly these paths (`git add -A -- <paths>`, never `git add .`) and writes a `.gitignore` (`/*` + re-includes) when there is none, as a second fence. Secrets stay in the keychain; the database, caches and logs live in the data folder, not here. |
| C3 | **Settings live in git itself**: `git config neil.sync true/false`, `remote.origin.url`, `neil.lastsync` (unix s). A paused conflict is `.git/neil-sync-conflict` (file list). No migration, no `neil.toml` key (that file is synced; the on/off switch is per machine). `onboarding.toml` gets `sync_offered` (serde default). |
| C4 | **A round** (`engine::sync`): commit allowlisted changes ("Update Neil config"; `commit.gpgsign=false` and a fallback identity only for this commit, so a background round never opens a pinentry or fails for a missing `user.email`) → `git fetch origin` → merge `origin/<branch>` (fast-forward, else a merge commit; `--allow-unrelated-histories` for a second machine) → `git push origin HEAD:<branch>` (never `--force`). A rejected push fetches, merges and pushes once more. Never rebase, never reset. |
| C5 | **Conflicts keep both**: the remote copy is written as `<file>.remote`, the merge is aborted (this machine's files stay exactly as they were), sync pauses. The UI offers *Keep mine* (`merge -X ours`; the remote copy stays as `.remote`) and *Take theirs* (`merge -X theirs`; this machine's copy is saved as `.local` first). Both create a merge commit and push normally. `.remote`/`.local` files are ignored by the `.gitignore`. |
| C6 | **Worker** (`config_sync::worker`, one thread, started by `neil_tui::app::launch`): looks at the allowlisted files' fingerprint every 2 s; 10 s after the last change → round; pull on start and every 5 min; after an offline/failed round retry in 60 s. Status is in memory (`worker::status`), changes wake the UI loop (`on_change`). Nothing runs on the UI thread; the layer's own git calls go through `App::spawn`. |
| C7 | **git/gh without prompts** (`git::run_prog`): stdin closed, `GIT_TERMINAL_PROMPT=0`, `GCM_INTERACTIVE=never`, `GH_PROMPT_DISABLED=1`, ssh `BatchMode=yes` (unless the user set `GIT_SSH_COMMAND`), 60 s deadline (killed). Credentials come from the user's git setup; Neil reads no token. A URL starting with `-` is refused. |
| C8 | **Repository choice**: `owner/name` → `https://github.com/owner/name.git` (gh's credential helper applies), any other text (ssh URL, path) as is. Suggestions: `gh repo list --limit 100`. *Create*: `gh repo create <name> --private` only after the explicit `y` on a confirm screen; default name `neil-config`. |
| C9 | **UI**: layer `Layer::Sync` (`views/layers/sync.rs`): Home (explanation, status line, actions by key), Pick (text field + filtered list, `↓` picks, typing returns to the text), Create (name field), Confirm (`y`/`n`), Busy. Opened from Settings (action row "Config sync..."), Ctrl+K "Settings: config sync (git)..." (`Action::OpenConfigSync`) and once after the first-run repository wizard (onboarding; "Skip for now"). The Line (row 0) shows a chip after the mode while sync is on: `⇅ now`/`⇅ 7m`, `⇅ waiting`, `⇅ syncing`, `⇅ offline`, `⇅ sync failed`, `⇅ sync paused`. |
| C10 | **Turn off** sets `neil.sync false`; the repository, history and remote stay (turning on again continues). |

## Multiple machines

Machine 1 turns sync on: its files are pushed. Machine 2 (fresh) turns sync on with the
same repository: it has no allowlisted files yet, so the merge is a fast-forward and it gets
machine 1's config. If machine 2 already had its own `neil.toml`, the two first commits are
unrelated: different files merge, the same file pauses as a conflict — choose *Take theirs*
to adopt the shared config (yours stays as `neil.toml.local`). From then on both converge:
each change is a commit, each round merges the other side.

## Tests

- `neil-core` `config_sync::tests` (local bare repo in a tempdir, demo data): allowlist,
  only allowlisted files reach the remote, two machines converge (add, edit, delete,
  concurrent different files → merge commit), conflict pauses + keeps both + never
  force-pushes, keep mine, take theirs, offline commit then push later, off keeps the repo,
  bad input, debounce/period/retry timer, URL forms.
- `neil-tui` `tests/config_sync.rs`: open from the palette action, link a typed path, pick
  from the list, create needs `y`, conflict shown and resolved, onboarding skip, Line chip;
  snapshots `tests/snapshots/layers/sync_*` (off, on, conflict, pick, confirm at 80x24 and
  120x40). `tests/typing.rs` covers both text fields.

## How to: keep my config in git

1. Settings (`Ctrl+,`) → the row "Config sync..." (after the sections), or Ctrl+K
   "config sync". First run offers it once after the repository wizard.
2. Press `c` and type `owner/name` (or a git URL), or press `↓` to pick one of your GitHub
   repositories; `Enter` links it. No repository yet: press `n`, keep `neil-config` or type
   a name, `Enter`, then `y` creates it private with `gh` and links it.
3. Done. Neil commits and pushes each change 10 s after it, and pulls every 5 min. The top
   line shows `⇅ now` / `⇅ 7m`. Offline is fine: changes wait and go up later.
4. Both machines changed the same file: the line shows `⇅ sync paused`. Open Config sync
   and press `m` (keep mine) or `t` (take theirs). The other version stays next to the file
   as `.remote` or `.local`.
5. `x` turns sync off; the repository stays.
