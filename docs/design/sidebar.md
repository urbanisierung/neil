> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# Left sidebar (session rail)

Scope: the left rail that lists sessions. The right sidebar (inspector) is out of scope.
Goals of the app apply here too: show the whole fleet at a glance, make "act now" easy to
see, cost nothing per frame that does not draw.

## 1. The rail before this work

* `gui/fleet.rs` draws `view::FleetWindow`: group headers (config rule `[group.*]`, e.g.
  by repo) and session rows (dot, title, second line, badges).
* No scroll API in Blitz: the rail is paged (`fleet_window_at`); only visible rows are
  built and annotated, so frame cost does not grow with the fleet.
* Grouping is derived only (repo / state / profile). A user cannot say "these four
  sessions are the auth epic".
* The filter (`/` in the rail, `filter_board`) matches title, repo and state, as a
  substring. Branch, PR, group and recent output are not searched; there is no ranking.
* A folded header shows "N need you"; nothing about how much work is running, done or how
  many tokens it cost.

## 2. Prior art

| Product | What is worth taking | What to avoid |
|---|---|---|
| VS Code explorer / Open Editors | Tree with twisties; drag into folders; `F2` rename; keyboard everywhere. | Deep trees: two levels are enough. |
| Zed project panel / tabs | Very fast fuzzy finder (`cmd-p`) that ranks by match quality and recency. | — |
| Linear sidebar + projects | Projects group issues; each shows a progress ring (done / total). Cmd-K finds anything. | Many nested teams/views. |
| Arc spaces, Chrome tab groups | User-named, coloured groups; collapse to a chip with a count; drag a tab onto a group. Chrome: "add to group" from the context menu = keyboard path. | Colour as the only signal. |
| tmux `choose-tree`, zellij session manager | One key opens a list of sessions with a live preview; type to filter. | — |
| Slack sidebar | Custom sections the user makes and drags channels into; unread bold; section collapse shows only unread/mentions. | — |
| Superhuman | "Split inbox": a few user-defined buckets, keyboard first, `/` search. | — |
| Raycast | One input, fuzzy, results ranked, actions on the result. | — |
| Things / OmniFocus | Areas → projects → tasks; project shows a progress pie; drag to move, keyboard `⌘⇧M` "move to". | Perspective configuration overhead. |
| Conductor, Cursor background agents | One row per agent with a state chip (running / needs input / done) and diff stats; group by repo/branch. | — |

Common patterns that hold across them:

1. **User-made sections** that sit above derived ones (Slack, Arc, Linear).
2. **Collapse that keeps the signal**: a collapsed group still shows what needs you (Slack
   shows unread mentions on a collapsed section).
3. **A tiny aggregate** per group: progress ring/pie (Linear, Things) or counts.
4. **Two paths for every move**: drag, and a keyboard "move to…" picker (Things, Chrome).
5. **One key to search**, fuzzy, ranked, with the match visible (Zed, Raycast, tmux).

## 3. Design

### 3.1 User groups

* A **user group** is a named bucket of sessions ("Auth epic"). A session is in at most one
  user group. User groups sit at the top of the rail, in the order the user put them;
  config groups (repo, …) follow with the sessions that are not in a user group.
* Inside a user group the order is the user's (dragged); config groups keep urgency order.
* A grouped child session is shown as a root of its group (its own subtree follows it).
* An empty user group stays visible: it is a drop target.
* Collapse is stored, so it survives a restart.
* `source = auto` marks groups made by automatic grouping (S44); the rail shows them the
  same way, with a quiet `auto` marker.

### 3.2 Aggregates and visualisation

Group header: stacked state bar (needs / working / done / other, widths by count), counts
"2 need you · 3 working · 5 done", and a 24-hour token sparkline. Session row: the status
dot (existing) and, when the session used tokens in the last 24 h, a small sparkline.
Charts use `chart.rs` (`Series`, `line_path`), computed off the UI thread with the board.
Token counts are LLM usage numbers from local transcripts (`usage_hour_session`) — never an
auth token.

**Implemented.** `Orchestrator::session_tokens_since` is read in `read_board` (24 h) into
`UiState.tokens`; `view::annotate_tokens` fills `FleetRow.tokens` / `spark` for the visible
window only (a header sums its sessions, subtrees included). A session row shows a 40x12
sparkline when it has usage and the title keeps 110 px; a user-group header adds a compact
label ("12.3k tok"). The state bar was done earlier.

### 3.3 Drag and drop

Blitz (blitz-dom 0.3 beta) dispatches `mousedown`, `mousemove`, `mouseenter`, `mouseup`
and `dragover`/`drop`, but **not** `dragstart`/`dragend`. So the rail runs its own drag:
`mousedown` on a row arms the drag, moving over another row/header after 4 px starts it
(drop indicator line), `mouseup` drops: on a header = into that group (end), on a row = before
that row in its group, on a config header = out of the user group. `Esc` cancels.

Keyboard equivalent: `m` on a session (or the marked ones) opens "Move to group…" (a
palette list: user groups, "New group…", "No group"); `Alt+↑/↓` moves the session (or a
selected group header) one place.

### 3.4 Search

`/` (rail) and `Ctrl+K` already exist. The rail filter becomes fuzzy (subsequence, ranked)
and matches title, repo, branch, PR (`#12`), group title, and the last screen line. Results
keep their group; matched characters are not highlighted (Blitz text runs cost layout).

**Implemented.** `rail_search.rs`: the index (title, repo, state, branch, `#PR`, group, last
screen line of live sessions) is built in `read_board` (blocking thread) and stored in
`UiState.search_idx`; a key press only scores prepared strings. A changed query selects the
top hit; `Enter` keeps the filter. `/` focuses it (`Ctrl+F` stays "search history" in the
terminal view). The field shows a placeholder.

### 3.5 Performance

Everything above is computed in the board / view model (`neil-ui` feature-free), off the
UI thread; per frame only the visible window is turned into elements. Storage reads are one
query per table (`groups_all`, `session_tokens_since`).

## 4. API (for automatic grouping, S44)

Storage (`neil-storage`, migration `0013_session_groups.sql`):

```rust
pub type GroupId = i64;
pub enum GroupSource { User, Auto }
pub struct GroupRow { id, title, ord, collapsed, source, created_at, members: Vec<SessionId> }

impl Db {
    fn groups_all(&self) -> Result<Vec<GroupRow>>;                         // rail order, members ordered
    fn create_group(&self, title: &str, source: GroupSource, now: i64) -> Result<GroupId>;
    fn rename_group(&self, id: GroupId, title: &str) -> Result<bool>;      // false = no such group
    fn set_group_collapsed(&self, id: GroupId, on: bool) -> Result<bool>;
    fn move_group(&self, id: GroupId, to: usize) -> Result<bool>;          // clamped
    fn delete_group(&self, id: GroupId) -> Result<bool>;                   // members become ungrouped
    fn assign_sessions(&self, s: &[SessionId], group: Option<GroupId>, at: Option<usize>) -> Result<bool>;
    fn session_tokens_since(&self, from: i64) -> Result<HashMap<SessionId, Vec<(i64, u64)>>>;
}
```

Orchestrator (`neil-orchestrator`), validated, local only (`Surface::Local`):

```rust
pub enum GroupEdit {
    Create { title: String, sessions: Vec<SessionId>, auto: bool },
    Rename { id, title }, Collapse { id, on }, Move { id, to }, Delete { id },
    Assign { sessions: Vec<SessionId>, group: Option<GroupId>, at: Option<usize> },
}
Orchestrator::edit_group(&self, GroupEdit, Surface) -> Result<Option<GroupId>, OrchError>;
Orchestrator::groups(&self) -> Vec<GroupRow>;
```

Titles: trimmed, 1..=80 chars, no control characters, stored redacted.

Board (`neil-board`, I/O-free): `BoardInput.user_groups: &[UserGroup]`; `GroupNode.user:
Option<i64>`, `GroupNode.stats: GroupStats { sessions, needs, working, done }`; rail key
`user_key(id) = "u:<id>"`. Desktop: `wire::user_groups(&db)`.

Rules for automatic grouping: create with `auto: true`; never move a session out of a
`User` group; a user edit of an `auto` group (rename, assign) is a signal to stop changing it.

## 5. Implemented keys

| Action | Key | Note |
|---|---|---|
| GroupNew | `ctrl+n` | from the marked sessions, or the selected one |
| GroupMoveTo | `shift+g` | `m` is mute |
| GroupRename | `f2` | |
| MoveUp / MoveDown | `alt+up` / `alt+down`, `alt+k` / `alt+j` | |
| Filter | `/` | rail search |
| Drag | pointer | mouse down, move, up on a row or header |

Drag has unit tests (`tests/groups.rs`); a scripted xdotool drag did not arm under Xvfb, so
there is no drag screenshot. Shots: `180-rail-groups`, `181-rail-search`,
`182-rail-move-to`, `184-rail-groups-light` (`ONLY=rail scripts/ui-shots.sh`).

## 6. Follow-ups

- "Move to group…": a click on a row of the picker moves the session(s), as Enter does
  (`PickChoice` is read by label in `Mode::MoveTo`).
- Subagent leaf rows drag like sessions: a press on a leaf arms a drag of the session it
  runs under (`Leaf::owner`); hovering a leaf drops before that session. The leaf shows the
  drag classes of its owner.
- Naming and "Organize sessions" share one daily cap, `organize.max_per_day`. The Organize
  window shows the runs left today. Both read a short redacted snippet of the session's first
  prompt (`session_prompt`, 200 characters at most, secrets, e-mails and URL credentials
  masked before it is stored).
- The cost-per-day chart is left out when `[ledger] show_usd = false`.
- Inspector Vitals: a legend under the activity strip names the three colours. Shot
  `190-inspector-vitals` predates the legend; re-render it as `200-inspector-vitals` where the GUI shots run (`ONLY=sidebar scripts/ui-shots.sh`).
