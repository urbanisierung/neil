# 08 Local session: pick the repositories (lane `stage/tui3-localrepo`)

Owner feedback: "+ New local Claude session" in the add-activity picker asked only for a
prompt; it must ask which repositories the session works in, get them on disk, and start
the session there.

## Flow (modal `views/lanes/local.rs`, opened from the picker or `L` / Ctrl+K)

1. **Repos**: one list, filled async in two answers (H3): config + scope + local checkouts
   (`Store::local_repos`), then the gh account (`Store::gh_repos`, gh CLI; Neil reads no
   token). Type to filter, `↑↓` move, `Space` marks (several), `Enter` continues (nothing
   marked: the selected row; a typed exact `owner/name` not in the list is taken as is and
   checked against the scope at start). `Esc` clears the filter, else closes.
   Title "Choose repositories · <project> · N marked"; rows `[x]`/`[ ]`, the highlighted
   row in the selection colour. Fix (lane `stage/tui4-repopick`, owner: "spaces are not
   working, where can I select a repo?"): the focused list ate `j`/`k`/`g`/`G` as
   navigation, so typing `acme/widgets` lost the `g` and matched nothing — the list is now
   arrows-only (`VList::arrows_only`), letters always type. Space (typed or pasted
   whitespace) never reaches the filter: in this step it is the mark. An empty list says
   so in its place: "Loading repositories…" while the reads run, else "No repositories
   found — type owner/name to add one, or run Setup (Ctrl+K)" (it used to be a cut-off
   status tail). No store: the reads answer empty at once (no endless loading). A typed
   local path is not a candidate (the start checks out `owner/name` only).
2. **Working folder** (only with 2+ marked): `↑↓` + `Enter` picks the repository the session
   runs in; the others go to `claude --add-dir`. `Esc` back.
3. **Prompt**: `Enter` starts, `Esc` back.
4. **Starting**: progress lines in the modal and the lanes status line; `Esc` hides the
   modal (the job goes on, the result lands in the status line). An error returns to the
   prompt step with the text.

## Checkout rules (`neil_core::checkout::plan_local`, pure)

| Case | Result |
|---|---|
| `[[repos]] path` set for the slug | used as is (never cloned) |
| `<work_dirs[0]>/<owner>/<name>` is a git checkout | reused; a background `git fetch` (never waits) |
| missing or empty folder | `git clone` there (`run_clone`: no token, `GIT_TERMINAL_PROMPT=0`; https unless the user's checkouts use ssh) |
| exists, not a checkout | refused, nothing touched |
| no work folder | refused: "add a work folder" |

Out of scope (`ScopeFilter` / `CheckoutCtx::in_scope`) is refused before anything runs.

## Session

`SpawnRequest.dir` = the chosen checkout, `SpawnRequest.add_dirs` = the others; each is
resolved and checked against the profile's roots like `dir`. Local claude gets
`--add-dir <p>` per folder; the list is saved in `session_resume.add_dirs` (migration 0027)
so `claude --resume` after a restart gets them again. The activity is filed in the project
(`spawn_planned` path); its repo is the working folder's.

## Decisions

| # | Decision |
|---|---|
| R1 | Strict layout `<work_dirs[0]>/<owner>/<name>`; other checkouts found by the scan are listed as candidates but not used as the target (predictable paths). |
| R2 | Candidates = exact entries of `profiles.<p>.repos`/`cloud_scope`, `[[repos]]`, the project's repos, checkouts under the work folders, gh repos; all filtered by the active profile's scope (local). Pattern entries (`acme/*`) only filter. |
| R3 | Picker change is one match arm (`Start::Local` opens this flow); everything else is in `local.rs`. |
| R4 | A prompt is required (as before). |
| R5 | Keys: `L` in the lanes = new local session for the selected project; Ctrl+K "lanes: new local session"; hints in `neil_ui::stage::keys::lanes::LOCAL_*`. |
