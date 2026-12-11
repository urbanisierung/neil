# 12 Activities round 2: evaluation (2026-12-11, lane stage/tui10-eval)

Base: [`12-activities-r1.md`](12-activities-r1.md) (findings F1–F9, candidates C1–C16, rules
N1–N5). This round scores the candidates, cuts the weak ones and specifies the survivors and
the shared abstraction. Round 3 plans the batch
([`12-activities-r3-plan.md`](12-activities-r3-plan.md)).

## 1. Scores

Each column 0–5, higher is better. Speed: time saved per use. Freq: uses per day. Fit:
Q1–Q9 served. Cost: 5 = small. Risk: 5 = known ground. Repo: 5 = no side effect possible
in a shared repository. Sum of 30.

| # | Candidate | Speed | Freq | Fit | Cost | Risk | Repo | Sum | Verdict |
|---|---|---|---|---|---|---|---|---|---|
| C3 | Review request | 4 | 4 | 4 | 5 | 5 | 5 | 27 | batch, as a subscription preset |
| C5 | Note (with C6 link) | 3 | 4 | 4 | 5 | 5 | 5 | 26 | batch |
| C1 | Issue | 5 | 4 | 5 | 3 | 4 | 5 | 26 | batch |
| C2 | Run (with C8 deploy workflows) | 4 | 4 | 4 | 3 | 4 | 5 | 24 | batch |
| C9 | External item (plugins) | 4 | 3 | 5 | 3 | 3 | 5 | 23 | batch, narrowed |
| C4 | Service (with C7 test run) | 4 | 5 | 4 | 3 | 3 | 4 | 23 | batch |
| C11 | Workflow / schedule row | 3 | 2 | 4 | 3 | 4 | 5 | 21 | next batch |
| C10 | Other agents | 4 | 3 | 3 | 2 | 1 | 5 | 18 | next batch, as an agent table |
| C13 | Notifications inbox | 2 | 4 | 2 | 3 | 3 | 5 | 19 | cut as a row; a Feed source later |
| C14 | Incident | 4 | 1 | 3 | — | — | 5 | — | plugin through C9 |
| C12 | Slack thread | 3 | 3 | 2 | 1 | 2 | 5 | 16 | plugin through C9; native stays removed |
| C8 | Deployments API, releases | 2 | 1 | 3 | 3 | 3 | 5 | 17 | later; deploy workflows are C2 |
| C15 | Cloud scheduled task | 3 | 1 | 4 | 1 | 1 | 5 | 15 | later, unverified |
| C16 | Worktree row | 1 | 2 | 2 | 4 | 4 | 5 | 18 | cut: the branch row covers it |

## 2. Critique that changed a candidate

| # | Finding | Change |
|---|---|---|
| C1 | An issue that nags ("assigned, no session") makes `g` useless. | An issue never needs you. A new comment is the unread dot `•` only. |
| C1 | The issue body is untrusted text that would enter a prompt. | The brief is shown in an editable field before the start, capped at 4,000 characters, and passes the redactor. No model writes it (H15). |
| C2 | A row per run floods the lane. | A row is a watch of (repository, workflow, branch) and shows the latest run. History of 5 is in Details. |
| C2 | Re-running a workflow is a write. | Read-only. `o` opens the run page; re-run stays in the browser. |
| C3 | A new kind would duplicate WatchPr. | A subscription condition "review requested from me" files WatchPr rows. They need you until you reviewed. |
| C4 | WatchCmd cannot hold it (60 s cap); a Terminal has no state. | New kind `service` on the Terminal's PTY host: argv without a shell, scrubbed environment as for a command watch. |
| C4 | Orphan processes and surprise starts break Q3 and Q7. | A service stops when its Neil instance exits (process group). It starts only by key, unless "start with Neil" is set for it. Restart on failure is off by default, at most 3 times. |
| C4 | Port scanning is slow and noisy. | The port is read from the service's own output (`localhost:5173` and the like). No scan, no `/proc`. |
| C5 | A note editor can grow into a product. | 4 KiB of plain text, title = first line, `- [ ]` lines count as a checklist. Nothing else. |
| C9 | A plugin that draws rows can break Q1 and Q3. | A plugin supplies data only: id, title, one of 8 states, a needs flag, one line of text, a URL. Neil draws. Plugin work stays on the plugin's thread and budget. |
| C9 | Real Linear or Jira plugins cannot be verified here. | The batch ships the kind and extends the demo plugin `acme-tracker`. Real plugins follow from users' accounts. |
| C10 | No agent CLI but `claude` can be run here; every flag is [I]. | Not in this batch. Round 3 lists it first under "later" with the design (agent table). |
| F6 | `slack` has no writer. | The kind stays parseable (stored strings are never removed) and is marked hidden: no picker row, no derive. |

## 3. The shared abstraction (lane `kind`)

Goal: a new kind is one table row and one file. Plugins use the same seam.

### 3.1 Core: `neil-core/src/kind.rs`

```rust
pub struct KindSpec {
    pub kind: ActivityKind,        // the enum stays; stored strings unchanged
    pub label: &'static str,
    pub mark: char,                // lead mark, unique (tested)
    pub add: Option<char>,         // letter after `a`, unique (tested)
    pub origin: Origin,            // Derived | Direct | Hidden
    pub polled: bool,              // has a remote state that changes on its own
    pub can_need: bool,            // may ever set "needs you"
    pub parent_of_sessions: bool,  // sessions started from it file under it
}
pub const KINDS: &[KindSpec];      // one row per kind; ActivityKind::spec()

pub enum State { Open, Running, Ok, Failed, Waiting, Done, Closed, Unknown }
pub struct ItemState { state: State, needs: bool, text: String, url: Option<String>,
                       facts: Vec<(String, String)>, read_at: i64 }
```

`State` glyphs, shared by all new kinds: `○ ◔ ✓ ✗ ? ● ⊘ …`. Existing kinds keep their
richer badges.

### 3.2 Storage: migration `0032`

| Table | Use |
|---|---|
| `activity_state(activity_id PRIMARY KEY, state, needs, text, url, facts, read_at)` | Last known state of a polled row. Written on a job; read with the snapshot. Survives a restart and is what a non-leader instance shows. |
| `activity_spec(activity_id PRIMARY KEY, spec)` | The JSON a kind needs to do its work (run: workflow and branch; service: argv and folder; note: text). No secret, no environment. |

One generic step `Step::AddItem { kind, key, title, repo, spec }` replaces a new step, a new
executor arm and a new allow-list entry per kind.

### 3.3 TUI: `views/lanes/kinds/`

```rust
pub trait KindView: Sync {
    fn badge(&self, app: &App, row: &ActivityRow) -> Badge;
    fn details(&self, app: &App, row: &ActivityRow, out: &mut Lines);
    fn target(&self, app: &App, row: &ActivityRow) -> Result<Target, &'static str>;
    fn keys(&self) -> &'static [KeyHint];                  // shown by `.` and `?`
    fn key(&self, app: &App, row: &ActivityRow, k: KeyEvent) -> Option<Msg>;
    fn add(&self, project: ProjectId) -> AddFlow;          // steps of the picker
    fn poll(&self, row: &ActivityRow) -> Option<PollReq>;  // a read for the job pool
}
pub fn view_of(kind: ActivityKind) -> &'static dyn KindView;   // the only match
```

- `kinds/poll.rs`: the F2 pattern made generic. One queue for all polled kinds: TTL 120 s
  (30 s while `Running`), batches of 8, one batch at a time, selected row first, last good
  value kept, `…` until the first read. No timer; it rides the snapshot load and the bus
  debounce as today. Only the leader instance polls; others read `activity_state`.
- The seven existing kinds move behind `KindView` with no snapshot change. The exhaustive
  matches of F1 become calls to `view_of` or `spec()`. `lanes/mod.rs` `key()` gets one arm:
  a key no global arm took goes to the selected row's `KindView::key`.
- Per-kind keys are lower-case and only act on that kind: `s` start a session from the
  row, `e` edit, `r` restart, `Space` toggle. Checked against `key()`: free in the
  Activities lane.
- Rows started from a parent (`parent_of_sessions`) nest under it: issue → session →
  branch → PR. Details of the parent show `Tokens 48.1k (2 sessions)` from the ledger's
  per-session sums, so cost per piece of work is visible (Q4) without a new column.

## 4. Specs of the survivors

### S1 Issue (`a i`, mark `⊙`) — native

| | |
|---|---|
| Source | New read-only shapes `GhIssueList` (`gh issue list -R … --state open --json …`, 50 rows) and `GhIssueView` (`number,title,state,stateReason,assignees,labels,updatedAt,comments,closedByPullRequestsReferences`). |
| Add | `a i`: repository of the project (skipped when there is one), then the open issues, yours first; typing filters; `acme/widgets#12` typed in full also works. |
| Status | `○` open, `●` closed as done, `⊘` closed as not planned, `•` new comment, then the tally of its sessions as for a title group. Never `!`. |
| Details | State in words, labels, assignees, linked PRs, comment count, first 20 lines of the body, tokens of its sessions. |
| Actions | `o` browser. `s` start a session: local or cloud, brief = title, URL, body (editable, usage preflight line shown). The session files under the issue. |
| Refresh | `kinds/poll.rs`. |
| Preset | Subscription condition "assigned to me" files Issue rows (in the `note` lane's subscription work, section S3). |

### S2 Run (`a r`, mark `≫`) — native

| | |
|---|---|
| Source | New shapes `GhWorkflowList` and `GhRunList` (`gh run list -R … --workflow … --branch … -L 5 --json databaseId,name,status,conclusion,headBranch,headSha,event,createdAt,url`). The failed log reuses `GhRunLogFailed`. |
| Add | `a r`: repository, workflow (from the list, or "all"), branch (default branch preselected). A deploy or nightly workflow is added the same way. |
| Status | `◷` queued, `◔` running, `✓` success, `✗` failed (needs you until seen or green), `⊘` cancelled or skipped. |
| Details | "Failed: job `test`, step `cargo test`" first, then the last 5 runs as glyphs with age, commit, event. `Enter` on a failed run loads the failed log (capped 64 KiB, redacted). |
| Actions | `o` run page. `s` start a session with the failed step and the log tail as the brief. One OS notification per new failure. |
| Refresh | `kinds/poll.rs`, 30 s while running. |

### S3 Review requests and assigned issues — presets, no kind

Subscription form (`S`, `n`) gains the conditions "review requested from me" (existing
`GhSearchPrs`) and "assigned to me" (issues, after S1). Rows are WatchPr and Issue. A
review-requested PR needs you until your review is on it. Baseline on first poll as today.

### S4 Service (`a d`, mark `⇄`) — native

| | |
|---|---|
| Source | A local process on the Terminal's PTY host. Spec: argv (no shell), folder (a repository folder of the project or a typed path), mode `keep` or `once`, restart `no` or `on-failure`, "start with Neil" off. |
| Add | `a d`: command field with suggestions from earlier services and command watches, folder, mode. `once` is the test-run preset (C7). |
| Status | `◦` stopped, `◔` starting, `▶` up, `✓` exited 0 (`once`), `✗` exited non-zero (needs you), `↻n` restarted n times. `⧉` when it runs in another instance. |
| Details | `$ cmd`, folder, state in words, `Port 5173` when the output named one, uptime, then the live output (5,000 lines kept, redacted before it is stored). |
| Actions | `Enter` output pane (scroll as for a command watch). `s` start or stop. `r` restart. `o` opens `http://localhost:<port>` when known. `x` archive stops it first. |
| Refresh | Bus events from the PTY host, same debounce as sessions. No poll. |
| Safety | Stops with its instance. Neil writes nothing in the folder. The environment is scrubbed and never stored. |

### S5 Note (`a n`, mark `✎`) — native

| | |
|---|---|
| Source | `activity_spec` text, at most 4 KiB. Local only, never synced. |
| Add | `a n`: a multi-line field; `Ctrl+S` saves. First line is the title. |
| Status | Checklist tally `2/5`, `✓` when all are ticked; empty for plain text. Never `!`. |
| Details | The text. `j` `k` move by line; `Space` ticks the line's box; `o` opens the URL on the line (or the first one). |
| Actions | `e` edit. Find (`/`) matches title and text. |
| Refresh | None. |

### S6 External item (`a e`, mark `⊞`) — plugin-provided, one native kind

| | |
|---|---|
| Source | A plugin with capability `activities` (API v2). Manifest: `[[activity]] kind = "acme-tracker.ticket"`, `label = "Ticket"`. The plugin answers `list-items(query)` for the picker and reports items in `poll` as `{id, title, state, needs, text, url}`. Secrets as today: keychain, injected by the broker, never seen by Neil's UI or the plugin. |
| Add | `a e`: the item kinds of enabled plugins (skipped when there is one), then a search field; the list arrives as a `Msg` from the plugin's thread. With no plugin: one line that names `docs/PLUGINS.md`. |
| Status | The 8 shared states. An unknown state string is `…`. A suspended or disabled plugin shows `…` and says so in Details. |
| Details | Plugin and kind label, state, the text line, URL, facts, tokens of its sessions. |
| Actions | `o` URL. `s` start a session from it (brief as S1). The plugin's `[[action]]` entries appear under `.`; writes stay behind `request-write` (not in this batch). |
| Refresh | The plugin's own `[poll]`; events update `activity_state`; the lane reloads on `data_changed`. |

## 5. Answers to round 1's questions

| # | Answer |
|---|---|
| 1 | Yes: `KINDS` + `KindView` + `Step::AddItem` + two generic tables. `mod.rs` gets one arm. |
| 2 | A new kind on the Terminal's PTY host. |
| 3 | Eight states and a needs flag. |
| 4 | One generic poll queue; the PR status read becomes its first user. |
| 5 | None. Agents wait for a verification round on real installs. |
| 6 | Hidden, still parseable. |

## 6. Keys after the batch

`a` + `l o c t p w s k q` as today, plus `i` issue, `r` run, `d` service, `n` note,
`e` external. `LANES.md` is corrected for `a k` (F7).
