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
3. **Prompt**: saved prompts (`Store::prompts`) are listed under the field, fuzzy-matched
   to what is typed; `↑↓` picks one, `→` takes it, `Enter` on an empty field starts with
   the selected one. `Enter` starts, `Esc` back. (`Tab` is the modal's focus ring.)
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
| R6 | (lane `stage/tui5-flows`) Suggestions are ordered: checked out (`RepoKind::Checkout`, tagged "checked out"), then preferred (exact config entries, then the repositories Neil already knows that a wildcard entry like `acme/*` matches; `!` entries excluded), then GitHub's. The filter is fuzzy (`neil_core::onboard::pick::fuzzy_score`, in memory on the loop). This replaces R2's sorted list. |
| R7 | The work-folder scan looks two levels deep (`<work_dir>/<name>` and `<work_dir>/<owner>/<name>`): checkouts in the owner layout Neil itself clones into were missed ("No repositories found"). |
| R8 | Starts ran `Handle::try_current()` on the TUI's job threads, which have no runtime context ("no runtime to start sessions"); `DesktopStore` now captures the app's runtime handle when it is made. |
| R9 | "Watch a pull request" uses this flow (`Purpose::WatchPr`): one repository from the same suggestions, then that repository's open pull requests (`Store::open_prs`: `gh pr list`, async, "Loading…" while it runs; titles fuzzy, digits match the number; a typed number works when gh is missing). Picking adds the watch like the old `owner/name#12` field did. |
| R5 | Keys: `L` in the lanes = new local session for the selected project; Ctrl+K "lanes: new local session"; hints in `neil_ui::stage::keys::lanes::LOCAL_*`. |
