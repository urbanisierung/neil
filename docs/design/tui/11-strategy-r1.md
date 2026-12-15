# 11 Strategy round 1: study (2026-12-11, lane stage/tui9-eval)

Question from the owner: what else is interesting for Neil, what is needed now, what later,
so that a Neil user builds faster than a user of any other tool. This round collects facts
and candidate ideas. Round 2 scores them ([`11-strategy-r2.md`](11-strategy-r2.md)), round 3
plans one batch ([`11-strategy-r3-plan.md`](11-strategy-r3-plan.md)).

Sources: the code and docs of this branch (read by file listing, docs and greps; no build
was run), and a web scan of 2026-12-11. A fact marked [U] comes from one source or from
background knowledge and was not verified. All names below are demo names.

## 1. Hard requirements (the yardstick for every idea)

| # | Requirement |
|---|---|
| Q1 | Outstanding, easy UX. Keyboard first, every state readable without colour. |
| Q2 | Cloud sessions work seamlessly with local work. |
| Q3 | Best-in-class performance: small, fast, low memory. Nothing blocks the UI or a process. |
| Q4 | Token usage and limit forecasts are visible. |
| Q5 | Several instances per profile. |
| Q6 | Plugins connect more systems. |
| Q7 | Safe in a repository with many contributors: no side effect. |
| Q8 | Neil never reads a token. No secret in clear text anywhere. |
| Q9 | Session lists are human-scannable: similar titles grouped, at most 2 columns. |
| Q10 | Binary size work is deferred (the size gate stays, no new size project). |

## 2. What Neil has today

| Area | State | Where |
|---|---|---|
| Lanes UI (Projects, Activities, Details), `a`+letter add, find `/`, needs-you `g`, zoom, help | shipped | `crates/neil-tui/src/views/lanes/` |
| Local Claude sessions in a PTY, opencode as agent, shells, kept sessions (holder) | shipped | `neil-backend/src/{local_claude,local_opencode,shell,holder}.rs` |
| Cloud sessions: start, follow (60 s poll through headless `claude`), parent/child, routines list | shipped; uses internal claude requests that can break | `neil-core/src/cloud_api.rs`, `neil-orchestrator/src/cloud_follow.rs` |
| Cloud to local: teleport, "work on it here" in a worktree under Neil's data dir | shipped, one way | `neil-orchestrator/src/{branch_here,handoff}.rs` |
| Cloud asks for a local command: hand-off card | card shipped; return routes R1/R2 not built (copy only) | `docs/CLOUD_FOLLOW.md` |
| Local to cloud | missing | — |
| Cloud permission prompts | answered on claude.ai only (O5) | `10-eval-r3-plan.md` §7 |
| GitHub PRs: watch, lens, stage pane, diff, checks, fix-CI, address-review, guarded writes | shipped, all through `gh` | `neil-github/`, `neil-runner/src/shape.rs` |
| GitHub issues | missing (comment events only) | — |
| Review of a session's uncommitted or unpushed work | missing (only `GitStatus`, `GitRevParse` shapes; diff exists for PRs only) | `neil-runner/src/shape.rs` |
| Slack: post through Claude's connector, read a channel as a subscription | shipped; no inbound answer | `neil-bridge/src/slack.rs` |
| Ledger: tokens and estimated cost from local transcripts (counters only) | shipped; cloud and opencode `unknown` | `neil-core/src/ledger/` |
| Limits: 5h / 7d windows, colour steps, forecast line, `limit_*` notices, queue gate on a reached limit | shipped, but lives in the Ledger lens and `neil usage` | `neil-core/src/limits.rs`, `neil-ui/src/views/ledger/limits.rs` |
| Profiles, env allowlist, narrow-only layered config | shipped | `neil-core/src/config/` |
| Instances: `--instance NAME`, own data dir, try-lock, pinned to one profile | shipped; instances do not coordinate (the same workflow fires in each) | `apps/neil-desktop/src/main.rs`, `docs/PROFILES.md` |
| Plugins: wasmtime host, WIT v1/v2, capabilities bound to sha256, budgets | host shipped; app side of connectors, `plugin show/install`, inbox panel, `request-write` not done | `neil-plugin/`, `docs/PLUGINS.md` "Not yet" |
| Workflows, cron schedules, subscriptions, CEL rules, grants, notifications, config sync | shipped | `neil-workflow/`, `neil-subscribe/`, `neil-rules/` |
| Session rows | same-title sessions collapse in the sessions lens; lanes rows show title + status; no grouping of similar titles | `views/lanes/rows.rs` |
| Performance | key to frame p99 1.5 ms, first frame 60 ms, RSS 23 MB, idle CPU 0 % | `docs/PERFORMANCE.md` |

Known debts that matter here: O4 (find does not search transcripts), O5 (cloud prompts),
`O` open-failing-check cut (no check URL in `PrLink`), probe and size gate not run by two
tui8 lanes, performance open items (1 Hz fallback pass, output flood, no synchronized
output mode 2026).

## 3. Landscape (2026-12-11)

| Category | Product | What makes its users fast | Weak point |
|---|---|---|---|
| Agent IDE | Cursor 3.x | Agents window, worktree per agent, cloud agents, one click cloud branch to local | Desktop only (SSH users ask for a terminal view); cost multiplies; multitask bugs |
| Agent IDE | Copilot Agent HQ | One place for several vendors' agents, compare answers of several agents, agent identity and branch limits | GitHub and paid tiers only |
| Agent IDE | JetBrains Air [U], Antigravity 2 [U], Kiro [U], Zed (ACP) | Tasks in worktree or Docker, permission tiers, spec first, open agent protocol | Heavy IDE; single-source facts |
| Orchestrator | Claude Squad | tmux + worktrees in a terminal, review before a change lands | No cloud, no PR or Slack [U] |
| Orchestrator | Conductor | Polished diff review, worktree per agent | macOS only, closed |
| Orchestrator | Vibe Kanban, Nimbalyst | Kanban of issues sent to agents; iOS app, extensions | GUI weight; lighter review |
| Orchestrator | Gas Town | 10+ agents with roles, a merge role | Chaotic by its author's own words |
| Terminal hub | Warp | Agent panel, "needs input" notices, parent/child | Own app and account |
| Terminal hub | tmux, Zellij | Agent-agnostic | Cannot tell a blocked agent from an idle shell |
| Cloud console | Claude Code on the web | Sessions outlive the browser; `--teleport` to local | Teleport needs a clean tree, same repo, pushed branch; no local to cloud |
| Usage | ccusage, claude-monitor [U] | Burn rate, limit forecast | Separate tool, no session context |

Trends: (1) a worktree per agent is the default isolation; (2) the review queue replaces
live chat as the main loop; (3) cloud and local agents side by side with handoff; (4)
"needs input / done" notices are table stakes; (5) several vendors behind one manager
(ACP, MCP); (6) cost grows with parallel agents, so limit visibility hurts; (7) governance:
agent identity, branch limits, permission tiers; (8) spec-first and issue-driven dispatch;
(9) mobile control; (10) fast product churn and lock-in in closed desktop apps.

## 4. Gaps: where Neil is behind, level, ahead

| Topic | Verdict | Note |
|---|---|---|
| One list of local + cloud with states | ahead | Lanes, needs-you, find. |
| Speed, memory, SSH | ahead | No competitor publishes such budgets. |
| Safety (no token, guarded writes, grants) | ahead | Unique. |
| Limit forecast | level, hidden | The data exists; it is not on the main screen and not asked before a start. |
| Review of agent work before a PR | behind | Conductor, Claude Squad, Cursor have a diff queue. Neil reviews PRs only. |
| Local to cloud handoff | behind everyone equally | Nobody has it clean; first to do it wins Q2. |
| Parallel attempts and compare | behind | Agent HQ, Cursor. |
| Issues as a work source | behind | Vibe Kanban, Agent HQ. |
| Scannable rows | behind own requirement Q9 | Similar titles are not grouped in the lanes. |
| Instances per profile | partial | They run, but do not know of each other. |
| Plugins | partial | Host is strong, nothing a user can install end to end. |
| Collisions between sessions and teammates | nobody has it | Open field, fits Q7. |

## 5. Candidate ideas

Value: how much faster the user gets (H high, M, L). Cost: S (under a day of one lane),
M (one lane), L (more than one lane or unknown ground).

### Now

| # | Idea | Value | Cost |
|---|---|---|---|
| I1 | **Usage strip on the main screen.** One line: 5h and 7d percent, burn rate, forecast ("5h limit at 13:05"), always visible in the lanes. | H: no surprise stop | S |
| I2 | **Start preflight.** Before a session starts, one line says what the forecast becomes with one more session; a queued start waits when the forecast says the limit is hit before reset (extends `QueueGate`). | H | M |
| I3 | **Review lane for local work.** Read-only diff of a session's worktree against its base, file list, hunk moves, "send back" (a note on a hunk becomes the next prompt), "looks good" marks it ready. | H: the loop every rival sells | M |
| I4 | **Scannable rows.** Similar titles fold into one group row with the shared words once and a count; a row is title + one status column, nothing else. | H for Q9 | M |
| I5 | **Local to cloud handoff.** "Continue in cloud": checks read-only that the branch is pushed and the tree is clean, writes a brief from the session, starts a cloud session on that branch, links both rows. | H for Q2 | M |
| I6 | **Cloud to local without preconditions.** Teleport refuses a dirty tree; Neil offers the worktree route at once and says why, one key. | M | S |
| I7 | **Instance awareness.** Instances of one profile share a small registry: who runs schedules and subscriptions (one leader), which session is open where, jump or notice instead of a second attach. | H for Q5 | M |
| I8 | **Plugins end to end.** `neil plugin install/show`, subscription `kind = "plugin"` with Feed rows, keychain secret store, inbox panel, `request-write` as an approval card. | H for Q6 | M–L |
| I9 | **Collision radar.** Read-only: two sessions (or a session and an open PR of a teammate) change the same file or branch. A glyph on the row, the list in Details. | M–H, unique | M |
| I10 | **Catch-up card.** On focus after a pause: what finished, failed, waits, merged since you left, each with a jump key. | M | S |

### Next

| # | Idea | Value | Cost |
|---|---|---|---|
| I11 | **Issues as a source.** `a i`: pick an open issue of a project repository, start a session with it as the brief, the row links issue, session and PR. | H | M |
| I12 | **Race.** Start the same brief N times (worktrees or cloud), compare diffs side by side in the review lane, keep one, archive the rest. | M–H | M after I3 |
| I13 | **Cloud answer path** (O5, R1/R2): answer a cloud permission prompt and return a hand-off result from Neil. | H for Q2 | L, depends on unverified claude behaviour |
| I14 | **Transcript find** (O4): a local index of the user's own prompts and session titles, opt-in, counters-only stance kept for the ledger. | M | M, privacy review |
| I15 | **Cost per outcome.** Ledger by project and by merged PR: tokens per PR, per week; which kind of task burns the limit. | M | S–M |
| I16 | **Session health.** Loop and stall detection beyond the watchdog (same tool call repeated, context near full) with one suggested action: compact, hand over, stop. | M | M |
| I17 | **Port and resource leases.** Each local session gets `NEIL_SLOT` and a port base in its environment so parallel dev servers do not clash; nothing written to the repository. | M | S |
| I18 | **Performance debts.** Event-driven fallback pass, synchronized output (mode 2026), allocation budget per frame, probe in CI for every lane. | M for Q3 | M |

### Future

| # | Idea | Value | Cost |
|---|---|---|---|
| I19 | **More agents through ACP** (Codex, Gemini as session kinds). | M–H | L |
| I20 | **Merge train.** Ordered auto-merge of ready PRs with update-branch between them. | M | L, write risk |
| I21 | **Phone reach.** A notifier plugin (push service of the user's choice) and a read-only remote page behind the user's own tunnel. | M | L, security |
| I22 | **Team view without a server.** Which open PRs and branches of a repository are agent-driven by teammates, read from `gh` labels and branch names. | M | M |
| I23 | **Spec first.** A brief template with acceptance checks; the session is "done" only when its checks (watch commands) pass. | M | M |
| I24 | **Session timeline.** Turns, tool calls and checkpoints of a session as a scrubbable list; resume from a point. | M | L |

## 6. Questions for round 2

1. Which of I1–I10 fit one batch of 4–6 lanes with little file overlap?
2. I3 and I9 need new read-only `git` shapes. Are they provably side-effect free (no index
   refresh write, no fetch)?
3. I5 starts a cloud session on a pushed branch. Neil must not push. Is "the user or the
   session pushes, Neil only checks" good enough UX?
4. I7: a registry shared by instances must not become a lock that blocks a UI.
5. I8: which part of the plugin "Not yet" list gives an installable plugin first?
