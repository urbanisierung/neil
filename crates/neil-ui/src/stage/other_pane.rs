//! The panes of a workflow run, a config change by Claude and a Neil item (stage-spec §6.1
//! rows "Workflow run", "Config change" and "Neil item", §12.3, §14.1 column "PR · run ·
//! config", §17 rows 8, 9 and 17; PLAN task 14.8). Feature-free and pure: the GUI
//! (`gui/stage_other.rs`) only maps an [`OtherPaneVm`].
//!
//! - **Run** — main: the step list and the output; right: the run's facts and the
//!   sessions it started. Keys: `Shift+R` rerun… (a confirm, [`Confirm::RerunRun`];
//!   `Ctrl+Enter` is `Cmd::RunWorkflow`, the command the palette and classic use), `l` the
//!   log (the output in full, paged by `PgUp` `PgDn`), `f` start a session on it… (the
//!   general rule), `o` open the Workflows lens. `Shift+O` (the session it started
//!   beside) is a key of the run only while a pane beside can open and a session was
//!   started ([`can_act`]).
//! - **Config change** — main: the diff Claude's session left (read off the UI thread by
//!   the shell, `StageData::config_diff`; classic's bar shows the same text); right: the
//!   keep or discard card. `k` keep is `Cmd::Config(Keep)`: the shell does what classic's
//!   Keep button does. It is inside Neil, so a typed word may do it, and `Ctrl+Z` asks for
//!   the decision again ([`unkeep`]). `Shift+X` discard… is a confirm
//!   ([`Confirm::DiscardConfig`]); `Ctrl+Enter` is `Cmd::Config(Discard)`, classic's Undo
//!   (the file goes back to how it was). `d` turns the compact diff into the whole diff,
//!   paged by `PgUp` `PgDn`. There is no write path here: the keys only say which of the
//!   shell's three acts the person chose.
//! - **Neil item** — main: what is wrong, the other Neil items, "{n} others wait" with the
//!   five rows of up next, the last-known fleet; right: the fix as one act. `o` opens the
//!   fix by the existing action of the reason (`Cmd::OpenSetupPage`, `OpenSetup`,
//!   `OpenIntegrations`, the Ledger lens, the Sessions lens). The head `1 of 2 Neil items`
//!   is the pane head's (`pane::head`).
//! - **No answer key acts here** (§6 rule 3, I7): `y` `n` `1`–`9` lock the pane like any
//!   stray text key, `Enter` does nothing, no key of these panes leaves Neil without its
//!   own key and `Ctrl+Enter` in its confirm (T1); every other key closes the confirm.
//!   A held key opens no confirm and keeps nothing (F5).
//!
//! Readings (the choice that keeps the rules):
//! - Every sentence is made of fixed words and of numbers, names from a fixed list
//!   (`other_items`), the person's own workflow name as the run item shows it, and the
//!   redacted output the loader stored. No text from outside is drawn as an act (I10).
//! - A run that is no longer in the list of runs, a config change that is decided and a
//!   Neil item that is solved say so in one line; `Down` moves on (§17 row 17).
//! - The compact diff is the first [`DIFF_COMPACT`] lines; the whole diff has pages of
//!   [`DIFF_PAGE`] lines. The reducer knows no height.
use super::{
    ActKind, Confirm, LensId, ObjectRef, Press, StageAction, act,
    age::age_text,
    other_items::{self, NeilWhy},
    pr_pane::{CardTone, DiffKind, DiffLine},
    queue::{ItemKey, ItemKind, Queue, QueueItem},
    recover,
};
use crate::{Cmd, ReduceCtx, UiState, updates::RunResult};
use neil_core::integrations::Status;

/// Lines of the compact diff of a config change.
pub const DIFF_COMPACT: usize = 14;
/// Lines of a page of the whole diff and of the log.
pub const DIFF_PAGE: usize = 24;
/// Lines of output a run shows before `l`.
const OUTPUT_LINES: usize = 6;
/// Rows of up next on a Neil item (§6.1: five).
pub const WAIT_ROWS: usize = 5;
/// Longest line of the diff, in characters.
const LINE_MAX: usize = 160;

/// What the shell does with a change Claude made to the config: the three acts of classic's
/// bar (`gui/configure.rs`), by the same functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigEdit {
    /// Keep it: the snapshot is dropped (the bar goes). Inside Neil.
    Keep,
    /// `Ctrl+Z` after a keep: the snapshot is back and the decision waits again.
    Unkeep,
    /// Discard: the file is put back as it was before the session (classic's Undo). It
    /// writes the config file, so it only comes from the confirm.
    Discard,
}

/// The view state of one pane of these kinds. A pane is new for each object (`Pane::new`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OtherView {
    /// `d` on a config change, `l` on a run: the whole diff, the whole log.
    pub wide: bool,
    /// The page of the whole diff or log, from 0.
    pub page: usize,
}

/// What the stage keeps between a `k` and its `Ctrl+Z`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OtherState {
    /// `Told::config` as it was when the change was kept.
    pub kept: Option<i64>,
}

/// The diff of the change as the shell read it off the UI thread
/// (`StageData::config_diff`). Demo data seeds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffRead {
    /// The unified diff, secrets masked by the reader.
    pub text: String,
    /// Why the last read failed; the text is then the last known.
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------------------
// The view-model
// ---------------------------------------------------------------------------------------

/// One row of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OtherRow {
    Text(String),
    Dim(String),
    Warn(String),
    Fact(String, String),
    /// A step of a run: its id and how it ended (`ok`, `failed`, `running`, `skipped`).
    Step {
        name: String,
        status: String,
    },
    /// A row of up next or of the other Neil items: tag, title, wait.
    Item {
        tag: &'static str,
        title: String,
        wait: String,
    },
    /// The last-known fleet: `moving`, `review` or `quiet`, its word and its number.
    Fleet {
        class: &'static str,
        word: &'static str,
        n: String,
    },
}

/// A captioned list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListBlock {
    pub title: String,
    /// Right of the caption: `after the Neil items`, `as of 12s ago`.
    pub note: String,
    pub rows: Vec<OtherRow>,
}

/// The diff of a config change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffBlock {
    pub head: String,
    pub path: String,
    pub add: u64,
    pub del: u64,
    pub lines: Vec<DiffLine>,
    pub foot: String,
}

/// The card of the right column: what it is and what the keys do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherCard {
    pub tone: CardTone,
    pub head: String,
    /// `since 20m`.
    pub age: String,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OtherBlock {
    List(ListBlock),
    Diff(DiffBlock),
    Card(OtherCard),
}

/// The body of a pane of a run, a config change or a Neil item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherPaneVm {
    pub id: String,
    pub main: Vec<OtherBlock>,
    pub side: Vec<OtherBlock>,
}

fn list(title: &str, rows: Vec<OtherRow>) -> OtherBlock {
    OtherBlock::List(ListBlock {
        title: title.into(),
        note: String::new(),
        rows,
    })
}

fn state(text: &str, warn: bool) -> Vec<OtherBlock> {
    let row = if warn {
        OtherRow::Warn(text.into())
    } else {
        OtherRow::Dim(text.into())
    };
    vec![list("", vec![row])]
}

/// A cleaned line: no control characters, clipped.
fn clean(s: &str) -> String {
    let t: String = s.chars().filter(|c| !c.is_control()).collect();
    crate::view::clip(t.trim_end(), LINE_MAX)
}

fn dur(secs: i64) -> String {
    match secs.max(0) {
        s @ 0..=59 => format!("{s}s"),
        s @ 60..=3599 => format!("{}m {:02}s", s / 60, s % 60),
        s => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
    }
}

/// The pane in focus, when it shows a run, a config change or a Neil item.
pub fn vm(st: &UiState, ctx: &ReduceCtx, now: i64) -> Option<OtherPaneVm> {
    let p = st.stage_vm.pane()?;
    let (id, main, side) = match &p.object {
        ObjectRef::Run(id) => {
            let (m, s) = run_vm(st, ctx, id, &p.other, now);
            (id, m, s)
        }
        ObjectRef::ConfigChange(id) => {
            let (m, s) = config_vm(st, &p.other, now);
            (id, m, s)
        }
        ObjectRef::NeilItem(id) => {
            let (m, s) = neil_vm(st, id, now);
            (id, m, s)
        }
        _ => return None,
    };
    Some(OtherPaneVm {
        id: id.clone(),
        main,
        side,
    })
}

// --- run ---------------------------------------------------------------------------------

fn run_of<'a>(st: &'a UiState, id: &str) -> Option<&'a RunResult> {
    st.hub.data.feed.runs.iter().find(|r| r.id == id)
}

/// The steps of a run, one per step id, as the last attempt ended.
fn steps_of(r: &RunResult) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for s in &r.steps {
        match out.iter_mut().find(|(n, _)| *n == s.id) {
            Some(x) => x.1.clone_from(&s.status),
            None => out.push((s.id.clone(), s.status.clone())),
        }
    }
    out
}

/// The lines of the output of a run: its error first, then what the last step printed.
fn output_of(r: &RunResult) -> Vec<OtherRow> {
    let mut rows = vec![];
    if let Some(e) = r.error.as_deref().filter(|e| !e.is_empty()) {
        for l in e.lines().take(8) {
            rows.push(OtherRow::Warn(clean(l)));
        }
    }
    rows.extend((r.summary.lines()).map(|l| OtherRow::Text(clean(l))));
    rows
}

fn run_vm(
    st: &UiState,
    ctx: &ReduceCtx,
    id: &str,
    v: &OtherView,
    now: i64,
) -> (Vec<OtherBlock>, Vec<OtherBlock>) {
    let Some(r) = run_of(st, id) else {
        let t = "This run is not in the list of runs any more. Down moves on.";
        return (state(t, false), vec![]);
    };
    // Main: the steps, then the output (or, with `l`, the log in pages).
    let steps = steps_of(r);
    let rows = if steps.is_empty() {
        vec![OtherRow::Dim("No step was recorded for this run.".into())]
    } else {
        (steps.into_iter())
            .map(|(name, status)| OtherRow::Step { name, status })
            .collect()
    };
    let mut main = vec![list(&format!("Steps · {}", rows.len().min(99)), rows)];
    let mut out = output_of(r);
    if out.is_empty() {
        let t = match r.status.as_str() {
            "running" => "It has not printed anything yet.",
            "dry-run" => "A dry run ran nothing, so there is no output.",
            _ => "The run printed no output.",
        };
        out.push(OtherRow::Dim(t.into()));
    }
    let n = out.len();
    if v.wide {
        let pages = n.div_ceil(DIFF_PAGE).max(1);
        let page = v.page.min(pages - 1);
        let mut rows: Vec<OtherRow> = (out.into_iter())
            .skip(page * DIFF_PAGE)
            .take(DIFF_PAGE)
            .collect();
        rows.push(OtherRow::Dim(format!(
            "Log · page {} of {pages} · l back{}",
            page + 1,
            if pages > 1 { " · PgUp PgDn" } else { "" }
        )));
        main.push(list("Log", rows));
    } else {
        let more = n.saturating_sub(OUTPUT_LINES);
        let mut rows: Vec<OtherRow> = out.into_iter().take(OUTPUT_LINES).collect();
        if more > 0 {
            rows.push(OtherRow::Dim(format!("{more} more lines · l log")));
        }
        main.push(list("Output", rows));
    }
    // Right: the card, the facts, the sessions the run started.
    let at = r.ended.unwrap_or(r.started);
    let (tone, head, line) = match r.status.as_str() {
        "failed" => (
            CardTone::Warn,
            "Failed",
            "Shift+R runs it again, after a confirm.",
        ),
        "dry-run" => (
            CardTone::Warn,
            "Dry run to review",
            "Nothing ran. Shift+R runs it for real, after a confirm.",
        ),
        "running" => (CardTone::Ready, "Running", "It has not ended yet."),
        _ => (
            CardTone::Ready,
            "Done",
            "Shift+R runs it again, after a confirm.",
        ),
    };
    let mut side = vec![OtherBlock::Card(OtherCard {
        tone,
        head: head.into(),
        age: format!("{} ago", age_text(at, now)),
        lines: vec![line.into()],
    })];
    let mut facts = vec![
        OtherRow::Fact("Workflow".into(), clean(&r.workflow)),
        OtherRow::Fact("Trigger".into(), clean(&r.trigger)),
        OtherRow::Fact("Status".into(), clean(&r.status)),
        OtherRow::Fact(
            "Started".into(),
            format!("{} ago", age_text(r.started, now)),
        ),
    ];
    if let Some(e) = r.ended {
        facts.push(OtherRow::Fact("Took".into(), dur(e - r.started)));
    }
    side.push(list("Run facts", facts));
    let sess: Vec<OtherRow> = (r.sessions.iter())
        .map(|s| {
            let title = s
                .parse::<neil_core::SessionId>()
                .ok()
                .and_then(|id| (ctx.view)(&id))
                .map(|v| crate::rail::clean_title(&v.title));
            OtherRow::Text(title.unwrap_or_else(|| clean(s)))
        })
        .collect();
    let sess = if sess.is_empty() {
        vec![OtherRow::Dim("It started no session.".into())]
    } else {
        sess
    };
    side.push(list(
        &format!("Sessions started · {}", r.sessions.len()),
        sess,
    ));
    (main, side)
}

/// Whether `Shift+R` can rerun the run: it is in the list and has ended.
fn can_rerun(st: &UiState, id: &str) -> bool {
    run_of(st, id).is_some_and(|r| r.status != "running" && !r.workflow.is_empty())
}

// --- config change -----------------------------------------------------------------------

fn diff_kind(l: &str) -> DiffKind {
    super::pr_pane::diff_kind(l)
}

fn config_vm(st: &UiState, v: &OtherView, now: i64) -> (Vec<OtherBlock>, Vec<OtherBlock>) {
    let Some(since) = st.stage.told.config else {
        let t = "No change by Claude waits. There is nothing to keep or discard.";
        return (state(t, false), vec![]);
    };
    let read = st.stage.config_diff.as_ref();
    let all: Vec<&str> = read.map_or(vec![], |d| d.text.lines().collect());
    let (add, del) = all
        .iter()
        .fold((0u64, 0u64), |(a, d), l| match diff_kind(l) {
            DiffKind::Add => (a + 1, d),
            DiffKind::Del => (a, d + 1),
            _ => (a, d),
        });
    let mut main = vec![];
    match read {
        None => main.extend(state("Reading the change…", false)),
        Some(d) => {
            if let Some(e) = d.error.as_deref() {
                let shown = if d.text.is_empty() {
                    ""
                } else {
                    " Shown: last known."
                };
                let t = format!("Could not load the change — {e}.{shown}");
                main.extend(state(&t, true));
            }
            if !d.text.is_empty() {
                let pages = all.len().div_ceil(DIFF_PAGE).max(1);
                let page = v.page.min(pages - 1);
                let lines: Vec<DiffLine> = if v.wide {
                    (all.iter().skip(page * DIFF_PAGE).take(DIFF_PAGE))
                        .map(|l| line(l))
                        .collect()
                } else {
                    all.iter().take(DIFF_COMPACT).map(|l| line(l)).collect()
                };
                let foot = if v.wide {
                    format!(
                        "Page {} of {pages}{} · d compact",
                        page + 1,
                        if pages > 1 { " · PgUp PgDn" } else { "" }
                    )
                } else if all.len() > DIFF_COMPACT {
                    format!("{} more lines · d the whole diff", all.len() - DIFF_COMPACT)
                } else {
                    "That is the whole change.".to_string()
                };
                main.push(OtherBlock::Diff(DiffBlock {
                    head: "Config".into(),
                    path: "neil.toml".into(),
                    add,
                    del,
                    lines,
                    foot,
                }));
            } else if d.error.is_none() {
                main.extend(state("The file differs, but no line changed.", false));
            }
        }
    }
    let mut lines = vec![
        format!("+{add} −{del} lines in the config file."),
        "Keep leaves the file as Claude wrote it.".to_string(),
        "Discard puts it back as it was before the session.".to_string(),
    ];
    if st.stage.told.restart.is_some() {
        lines.push("Restart Neil to apply it.".to_string());
    }
    let card = OtherBlock::Card(OtherCard {
        tone: CardTone::Warn,
        head: "Keep or discard".into(),
        age: format!("since {} ago", age_text(since, now)),
        lines,
    });
    (main, vec![card])
}

fn line(l: &str) -> DiffLine {
    DiffLine {
        kind: diff_kind(l),
        text: clean(l),
        hit: false,
    }
}

// --- Neil item ---------------------------------------------------------------------------

/// The name of an integration for the pane, from the fixed list.
fn integration_word(id: &str) -> Option<&'static str> {
    other_items::integration_of(id).map(other_items::integration_name)
}

/// What is wrong, in fixed words (§6.1).
fn wrong(st: &UiState, id: &str, why: NeilWhy) -> (&'static str, Vec<OtherRow>) {
    let t = |s: &str| OtherRow::Text(s.to_string());
    let d = |s: &str| OtherRow::Dim(s.to_string());
    match why {
        NeilWhy::SafeMode => {
            let n = st.safe_mode.as_ref().map_or(0, |s| s.problems.len());
            let mut rows = vec![
                t("Config has a problem — Neil started in safe mode."),
                d("Sessions cannot start until it is fixed. Everything else keeps working."),
            ];
            if let Some(p) = st.safe_mode.as_ref().and_then(|s| s.problems.first()) {
                let more = if n > 1 {
                    format!(" ({n} problems)")
                } else {
                    String::new()
                };
                rows.push(OtherRow::Warn(format!("{}{more}", clean(&p.to_string()))));
            }
            ("What is wrong", rows)
        }
        NeilWhy::Restart => (
            "What is wrong",
            vec![
                t("The config file changed after Neil started."),
                d("Until Neil restarts it runs on the config it started with."),
            ],
        ),
        NeilWhy::Integration => {
            let name = integration_word(id).unwrap_or("An integration");
            let status = other_items::integration_of(id)
                .and_then(|i| st.integrations.as_ref().and_then(|h| h.status(i)));
            let what = match status {
                Some(Status::Error) => "its last check failed",
                _ => "it needs a token or a setup step",
            };
            (
                "What is wrong",
                vec![
                    t(&format!("{name} is turned on, but {what}.")),
                    d(
                        "What depends on it does not work until it is fixed. Neil never reads the token.",
                    ),
                ],
            )
        }
        NeilWhy::Limit => {
            let limits = crate::view::usage_limits(st);
            let hit = (limits.lines.iter())
                .find(|l| l.info == "rejected" || l.pct.is_some_and(|p| p >= 100.0));
            let first = match hit {
                Some(l) => format!(
                    "The {} usage window is {}.",
                    clean(&l.label),
                    if l.info == "rejected" {
                        "refused".to_string()
                    } else {
                        format!("at {:.0} %", l.pct.unwrap_or(100.0))
                    }
                ),
                None => "A usage window is full.".to_string(),
            };
            (
                "What is wrong",
                vec![
                    t(&first),
                    d("New work may be refused until the window resets."),
                ],
            )
        }
        NeilWhy::Resume => {
            let n = st.resumable.len();
            (
                "What is wrong",
                vec![
                    t(&format!(
                        "{n} session{} left by the last run can be resumed.",
                        if n == 1 { "" } else { "s" }
                    )),
                    d("They stay as they were until you resume them."),
                ],
            )
        }
        NeilWhy::Storage => {
            let why = st
                .stage
                .told
                .storage
                .map_or("a write failed", |(_, w)| w.words());
            (
                "What is wrong",
                vec![
                    t("Neil could not write to its database. Data may not be saved."),
                    OtherRow::Warn(format!("Reason: {why}.")),
                    d(
                        "Sessions keep running. New events and states may be lost until it is fixed and Neil restarts.",
                    ),
                ],
            )
        }
        NeilWhy::Untested => {
            let v = st.stage.told.untested.map(|(_, v)| v.to_string());
            let first = match v {
                Some(v) => {
                    format!("Claude {v} is not a version Neil's screen reading was tested with.")
                }
                None => {
                    "A claude version Neil's screen reading was not tested with is running.".into()
                }
            };
            (
                "What is wrong",
                vec![
                    t(&first),
                    d(
                        "Neil may miss a question. A session whose screen Neil cannot read waits in the queue and says so.",
                    ),
                ],
            )
        }
    }
}

/// The fix as one act (right column).
fn fix(id: &str, why: NeilWhy) -> (String, String) {
    match why {
        NeilWhy::SafeMode => (
            "Repair the config.".into(),
            "Opens setup on the config page, where each problem has its fix.".into(),
        ),
        NeilWhy::Restart => (
            "Restart Neil.".into(),
            "Opens setup, which says what the restart applies. Nothing is changed.".into(),
        ),
        NeilWhy::Integration => {
            let name = integration_word(id).unwrap_or("the integration");
            (
                format!("Give {name} what it needs."),
                "Opens the integrations hub on its card. Nothing is changed until you save there."
                    .into(),
            )
        }
        NeilWhy::Limit => (
            "See the usage windows.".into(),
            "Opens the Ledger, with each window, its reset and the spend.".into(),
        ),
        NeilWhy::Resume => (
            "Resume the sessions.".into(),
            "Opens the Sessions list. Nothing starts until you choose.".into(),
        ),
        NeilWhy::Storage => (
            "See where Neil keeps its data.".into(),
            "Shows the paths of the config and the data, to free space or fix the rights. Nothing is changed."
                .into(),
        ),
        NeilWhy::Untested => (
            "Look over the sessions.".into(),
            "Opens the Sessions list, to check a session that looks stuck. Nothing is changed."
                .into(),
        ),
    }
}

fn neil_vm(st: &UiState, id: &str, now: i64) -> (Vec<OtherBlock>, Vec<OtherBlock>) {
    let q: &Queue = &st.stage.queue;
    let at = q
        .items
        .iter()
        .position(|i| i.kind == ItemKind::Neil && i.key.id == id);
    let why = NeilWhy::of_id(id);
    let (Some(at), Some(why)) = (at, why) else {
        let t = "Neil does not need you for this any more. Down moves on.";
        return (state(t, false), vec![]);
    };
    let item = &q.items[at];
    let (caption, rows) = wrong(st, id, why);
    let mut main = vec![list(caption, rows)];
    // The other Neil items, in queue order.
    let others: Vec<&QueueItem> = (q.items.iter())
        .filter(|i| i.kind == ItemKind::Neil && i.key.id != id)
        .collect();
    if !others.is_empty() {
        let rows = (others.iter())
            .map(|i| OtherRow::Item {
                tag: "Neil",
                title: i.title.clone(),
                wait: super::age::wait_text(i.since, now, false),
            })
            .chain(std::iter::once(OtherRow::Dim("Down goes to it.".into())))
            .collect();
        main.push(list(
            if others.len() == 1 {
                "The other Neil item"
            } else {
                "The other Neil items"
            },
            rows,
        ));
    }
    // "75 others wait", with five rows of up next and the last-known fleet.
    let n = other_items::others_wait(q);
    if n > 0 {
        let rows = (q.items.iter().filter(|i| i.kind != ItemKind::Neil))
            .take(WAIT_ROWS)
            .map(|i| OtherRow::Item {
                tag: super::line::kind_tag(i.kind),
                title: i.title.clone(),
                wait: super::age::wait_text(i.since, now, i.wait_at_least),
            })
            .collect();
        main.push(OtherBlock::List(ListBlock {
            title: format!("{n} others wait"),
            note: "after the Neil items".into(),
            rows,
        }));
    } else {
        main.push(list(
            "Nothing else waits",
            vec![OtherRow::Dim(
                "Neil items come first; the queue has no other.".into(),
            )],
        ));
    }
    let c = &q.all;
    let as_of = (st.source_as_of.cloud.or(st.source_as_of.github))
        .map(|t| format!("as of {} ago · ", age_text(t, now)))
        .unwrap_or_default();
    main.push(OtherBlock::List(ListBlock {
        title: "Last-known fleet".into(),
        note: format!("{as_of}{} sessions", super::line::group_digits(c.sessions)),
        rows: [
            ("moving", "moving", c.moving),
            ("review", "review", c.review),
            ("quiet", "quiet", c.quiet),
        ]
        .into_iter()
        .map(|(class, word, n)| OtherRow::Fleet {
            class,
            word,
            n: super::line::group_digits(n),
        })
        .collect(),
    }));
    let (head, line) = fix(id, why);
    let side = vec![OtherBlock::Card(OtherCard {
        tone: CardTone::Warn,
        head: "Neil needs a fix".into(),
        age: format!("since {} ago", age_text(item.since, now)),
        lines: vec![head, line],
    })];
    (main, side)
}

// ---------------------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------------------

/// Whether the key of `a` acts on object `o` (§2.1 key rule); `None`: not decided here.
pub(super) fn can_act(st: &UiState, a: &StageAction, o: &ObjectRef) -> Option<bool> {
    match o {
        ObjectRef::Run(id) => {
            if *a == act::RERUN {
                Some(can_rerun(st, id))
            } else if *a == act::RELATED {
                // The session a run started, beside (§12.3).
                Some(started_session(st, id).is_some())
            } else if *a == act::LOG || *a == act::OPEN_PAGE {
                Some(run_of(st, id).is_some())
            } else {
                None
            }
        }
        // A config change and a Neil item have no related object: no `Shift+O` (§12.3).
        ObjectRef::ConfigChange(_) => {
            let pending = st.stage.told.config.is_some();
            if *a == act::RELATED {
                Some(false)
            } else {
                [&act::KEEP, &act::DISCARD, &act::DIFF]
                    .into_iter()
                    .any(|x| a == x)
                    .then_some(pending)
            }
        }
        ObjectRef::NeilItem(id) => match a {
            a if *a == act::OPEN_FIX => Some(NeilWhy::of_id(id).is_some()),
            a if *a == act::RELATED => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// The first session a run started.
pub fn started_session(st: &UiState, id: &str) -> Option<neil_core::SessionId> {
    (run_of(st, id)?.sessions.iter()).find_map(|s| s.parse().ok())
}

/// A key of the pane of a run, a config change or a Neil item in focus
/// ([`super::answer::on_pane`]). `None`: not a key of this pane that is decided here (the
/// general rules go on).
pub(super) fn key(
    st: &mut UiState,
    action: &'static StageAction,
    k: &Press,
    ctx: &ReduceCtx,
) -> Option<Vec<Cmd>> {
    let object = st.stage_vm.pane()?.object.clone();
    let is = |a: &StageAction| action == a;
    match &object {
        ObjectRef::Run(id) => {
            if is(&act::RERUN) {
                // Only a key-down of the person opens a confirm (F5).
                if !k.repeat && can_rerun(st, id) {
                    let name = run_of(st, id).map(|r| r.workflow.clone())?;
                    set_confirm(st, Confirm::RerunRun(name));
                }
                Some(vec![])
            } else if is(&act::LOG) {
                toggle_wide(st);
                Some(vec![])
            } else if is(&act::OPEN_PAGE) {
                // The Workflows lens holds the runs of every workflow.
                super::open(st, ObjectRef::Lens(LensId::Workflows));
                Some(vec![])
            } else {
                paging(st, action)
            }
        }
        ObjectRef::ConfigChange(_) => {
            if is(&act::KEEP) {
                Some(keep(st, k, ctx))
            } else if is(&act::DISCARD) {
                if !k.repeat && st.stage.told.config.is_some() {
                    set_confirm(st, Confirm::DiscardConfig);
                }
                Some(vec![])
            } else if is(&act::DIFF) {
                toggle_wide(st);
                Some(vec![])
            } else {
                paging(st, action)
            }
        }
        ObjectRef::NeilItem(id) => is(&act::OPEN_FIX).then(|| open_fix(st, id)),
        _ => None,
    }
}

fn set_confirm(st: &mut UiState, c: Confirm) {
    if let Some(p) = st.stage_vm.pane_mut() {
        p.input.confirm = Some(c);
    }
}

fn toggle_wide(st: &mut UiState) {
    if let Some(p) = st.stage_vm.pane_mut() {
        p.other.wide = !p.other.wide;
        p.other.page = 0;
    }
}

/// `PgUp` and `PgDn` page the whole diff and the log; in the compact view they do nothing.
fn paging(st: &mut UiState, action: &StageAction) -> Option<Vec<Cmd>> {
    let down = *action == act::PAGE_DOWN;
    if !down && *action != act::PAGE_UP {
        return None;
    }
    let p = st.stage_vm.pane_mut()?;
    if p.other.wide {
        p.other.page = if down {
            p.other.page.saturating_add(1)
        } else {
            p.other.page.saturating_sub(1)
        };
    }
    Some(vec![])
}

/// The pages of the whole diff or log of stage pane `at` (`d` or `l` on): `None` in the
/// compact view, where nothing pages. As [`run_vm`] and [`config_vm`] count them.
fn wide_pages(st: &UiState, at: usize) -> Option<usize> {
    let p = st.stage_vm.panes.get(at).filter(|p| p.other.wide)?;
    let lines = match &p.object {
        ObjectRef::Run(id) => output_of(run_of(st, id)?).len().max(1),
        ObjectRef::ConfigChange(_) => {
            st.stage.told.config?;
            st.stage.config_diff.as_ref()?.text.lines().count()
        }
        _ => return None,
    };
    Some(lines.div_ceil(DIFF_PAGE).max(1))
}

/// Stage pane `at` shows the whole diff or log in more than one page: the wheel pages it.
pub(super) fn pages_more_than_one(st: &UiState, at: usize) -> bool {
    wide_pages(st, at).is_some_and(|n| n > 1)
}

/// One page down or up in stage pane `at`, as `PgDn` `PgUp` there (the wheel over it,
/// §4.3), clamped to the last page. Returns whether the page changed. Neither the focus
/// nor a selection moves.
pub(super) fn page_at(st: &mut UiState, at: usize, down: bool) -> bool {
    let Some(n) = wide_pages(st, at) else {
        return false;
    };
    let Some(p) = st.stage_vm.panes.get_mut(at) else {
        return false;
    };
    let shown = p.other.page.min(n - 1);
    let to = if down {
        (shown + 1).min(n - 1)
    } else {
        shown.saturating_sub(1)
    };
    let moved = to != p.other.page;
    p.other.page = to;
    moved
}

/// `k`: the change stays as Claude wrote it. The shell drops its snapshot (classic's
/// Keep); here the item leaves the queue at the next board read, the act is one entry of
/// Handled and of `Ctrl+Z`, and the stage moves on (§6.5 rule 1).
fn keep(st: &mut UiState, k: &Press, ctx: &ReduceCtx) -> Vec<Cmd> {
    let Some(at) = st.stage.told.config.filter(|_| !k.repeat) else {
        return vec![];
    };
    let before = st.stage_vm.snapshot(false);
    st.stage.told.config = None;
    st.stage_vm.other.kept = Some(at);
    let key = ItemKey::new(ItemKind::Config, other_items::CONFIG_ID);
    recover::did_on(st, key, ActKind::Kept, Some(before), None, ctx);
    super::visit::put_away(st);
    vec![Cmd::Config(ConfigEdit::Keep)]
}

/// `Ctrl+Z` on a keep: the change waits for its decision again.
pub(super) fn unkeep(st: &mut UiState) -> Vec<Cmd> {
    match st.stage_vm.other.kept.take() {
        Some(at) => {
            st.stage.told.config = Some(at);
            vec![Cmd::Config(ConfigEdit::Unkeep)]
        }
        None => vec![],
    }
}

/// `o` on a Neil item: the existing screen of the fix. Nothing is changed by opening it.
fn open_fix(st: &mut UiState, id: &str) -> Vec<Cmd> {
    use neil_core::onboard::Page;
    match NeilWhy::of_id(id) {
        Some(NeilWhy::SafeMode) => vec![Cmd::OpenSetupPage(Page::Config)],
        Some(NeilWhy::Restart) => vec![Cmd::OpenSetup(None)],
        Some(NeilWhy::Integration) => vec![Cmd::OpenIntegrations(other_items::integration_of(id))],
        Some(NeilWhy::Limit) => {
            super::open(st, ObjectRef::Lens(LensId::Ledger));
            vec![]
        }
        Some(NeilWhy::Resume | NeilWhy::Untested) => {
            super::open(st, ObjectRef::Lens(LensId::Sessions));
            vec![]
        }
        Some(NeilWhy::Storage) => vec![Cmd::ShowPaths],
        None => vec![],
    }
}

/// `Ctrl+Enter` in the confirm of a run or a config change (T1): the confirm is closed
/// already; its act is done when the item still waits for it.
pub(super) fn accept(st: &mut UiState, c: Confirm, ctx: &ReduceCtx) -> Vec<Cmd> {
    let object = st.stage_vm.pane().map(|p| p.object.clone());
    match (c, object) {
        (Confirm::RerunRun(name), Some(ObjectRef::Run(id))) => {
            // The run is still there, and its workflow is the one the confirm named.
            if !can_rerun(st, &id) || run_of(st, &id).is_none_or(|r| r.workflow != name) {
                return vec![];
            }
            recover::did_on(
                st,
                ItemKey::new(ItemKind::Run, id.as_str()),
                ActKind::Started,
                None,
                None,
                ctx,
            );
            vec![Cmd::RunWorkflow(name)]
        }
        (Confirm::DiscardConfig, Some(ObjectRef::ConfigChange(_))) => {
            if st.stage.told.config.take().is_none() {
                return vec![];
            }
            st.stage_vm.other.kept = None;
            let key = ItemKey::new(ItemKind::Config, other_items::CONFIG_ID);
            recover::did_on(st, key, ActKind::Discarded, None, None, ctx);
            super::visit::put_away(st);
            vec![Cmd::Config(ConfigEdit::Discard)]
        }
        _ => vec![],
    }
}

/// The words of the confirm (§9.7): what will happen and to which object. `None`: not one
/// of these confirms.
pub(super) fn confirm_text(st: &UiState, c: &Confirm) -> Option<String> {
    Some(match c {
        Confirm::RerunRun(name) => {
            let name = clean(name);
            let _ = st;
            format!(
                "Run {name} again? It starts now and may change what it works on. Ctrl+Z does not stop it."
            )
        }
        Confirm::DiscardConfig => "Discard the change Claude made to the config? The file goes back to how it was before the session. Ctrl+Z does not bring the change back.".to_string(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        KeyChord,
        stage::{
            self, Input, Pane, StageKind,
            queue::{self, ExtItem},
            reach::SourceAsOf,
        },
        updates::RunStep,
    };
    use neil_core::config::Config;

    const NOW: i64 = 2_000_000_000;

    fn cfg() -> Config {
        neil_core::config::load_str(include_str!("../../../../examples/neil.toml")).unwrap()
    }

    fn run(id: &str, wf: &str, status: &str) -> RunResult {
        RunResult {
            id: id.into(),
            workflow: wf.into(),
            trigger: "schedule".into(),
            status: status.into(),
            started: NOW - 900,
            ended: (status != "running").then_some(NOW - 600),
            error: (status == "failed").then(|| "step publish: exit 1".into()),
            summary: "pages: 12\nbroken: 0".into(),
            sessions: vec![],
            steps: vec![
                RunStep {
                    id: "build".into(),
                    status: "ok".into(),
                },
                RunStep {
                    id: "publish".into(),
                    status: "failed".into(),
                },
            ],
        }
    }

    /// A stage with a failed run, a config change and two Neil items, and a session-free
    /// fleet; the pane shows `o`.
    fn world() -> UiState {
        let mut st = UiState {
            layout: crate::model::LayoutKind::Stage,
            source_as_of: SourceAsOf {
                cloud: Some(NOW - 30),
                github: Some(NOW - 30),
            },
            stage_clock: NOW,
            ..Default::default()
        };
        st.hub.data.feed.runs = vec![run("r1", "release-notes", "failed")];
        st.stage.told.config = Some(NOW - 1200);
        st.stage.told.restart = Some(NOW - 3600);
        st.resumable = vec![("s-left".parse().unwrap(), "left".into())];
        st.stage.config_diff = Some(DiffRead {
            text: "--- a/neil.toml\n+++ b/neil.toml\n@@ -1,2 +1,3 @@\n [ui]\n-advance = \"auto\"\n+advance = \"manual\"\n+stuck_after_h = 3\n".into(),
            error: None,
        });
        assert!(other_items::feed(&mut st, NOW));
        queue::refresh(&mut st, &[], NOW);
        st
    }

    fn show(st: &mut UiState, o: ObjectRef) {
        st.stage_vm.panes = vec![Pane::new(o, StageKind::Triage)];
        st.stage_vm.focus = 0;
    }

    fn feed_key(st: &mut UiState, name: &str) -> Vec<Cmd> {
        let c: KeyChord = name.parse().unwrap();
        let cfg = cfg();
        let ctx = ReduceCtx {
            cfg: &cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &|_| None,
            screen: &|_| None,
            now: NOW,
        };
        let typed = (name.chars().count() == 1).then_some(name);
        let input = Input::Key {
            chord: &c,
            typed,
            repeat: false,
        };
        stage::event(st, input, &ctx, NOW * 1000)
    }

    fn ctx_vm(st: &UiState) -> Option<OtherPaneVm> {
        let cfg = cfg();
        let ctx = ReduceCtx {
            cfg: &cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &|_| None,
            screen: &|_| None,
            now: NOW,
        };
        vm(st, &ctx, NOW)
    }

    fn texts(b: &[OtherBlock]) -> String {
        format!("{b:?}")
    }

    /// B19, §4.3: the wheel pages the whole diff of a config change out of the focus, as
    /// `PgDn` `PgUp`, within its pages; the compact view has nothing to page.
    #[test]
    fn the_wheel_pages_the_whole_diff_and_never_the_compact_view() {
        use crate::stage::panes::{WHEEL_PAGE_ROWS, Wheel, wheel_pane, wheel_target};
        let mut st = world();
        st.win_w = 302.0;
        let long: String = (0..60).map(|i| format!("+line {i}\n")).collect();
        st.stage.config_diff = Some(DiffRead {
            text: long,
            error: None,
        });
        show(&mut st, ObjectRef::ConfigChange("c".into()));
        let lens = ObjectRef::Lens(LensId::Queue);
        st.stage_vm
            .panes
            .insert(0, Pane::new(lens, StageKind::Focus));
        st.stage_vm.focus = 0;
        assert_eq!(wheel_target(&st, 250.0, None), Wheel::None, "compact");
        assert!(!wheel_pane(&mut st, 1, WHEEL_PAGE_ROWS));
        st.stage_vm.panes[1].other.wide = true;
        assert_eq!(wheel_target(&st, 250.0, None), Wheel::Pages(1));
        assert!(wheel_pane(&mut st, 1, 10 * WHEEL_PAGE_ROWS));
        // 60 lines in pages of 24: the third page is the last.
        assert_eq!(st.stage_vm.panes[1].other.page, 2);
        assert!(wheel_pane(&mut st, 1, -WHEEL_PAGE_ROWS));
        assert_eq!(st.stage_vm.panes[1].other.page, 1);
        assert_eq!(st.stage_vm.focus, 0);
    }

    #[test]
    fn a_run_has_its_steps_and_output_in_main_and_its_facts_in_the_right_column() {
        let mut st = world();
        show(&mut st, ObjectRef::Run("r1".into()));
        let v = ctx_vm(&st).unwrap();
        let main = texts(&v.main);
        assert!(
            main.contains("Steps · 2") && main.contains("publish"),
            "{main}"
        );
        assert!(main.contains("step publish: exit 1") && main.contains("pages: 12"));
        let side = texts(&v.side);
        assert!(
            side.contains("Failed") && side.contains("release-notes"),
            "{side}"
        );
        assert!(
            side.contains("Sessions started · 0") && side.contains("Took"),
            "{side}"
        );
        // `l` shows the log in full, `l` again the output.
        feed_key(&mut st, "l");
        let v = ctx_vm(&st).unwrap();
        assert!(texts(&v.main).contains("Log · page 1 of 1"));
        feed_key(&mut st, "l");
        assert!(texts(&ctx_vm(&st).unwrap().main).contains("Output"));
    }

    #[test]
    fn a_run_that_left_the_list_says_so() {
        let mut st = world();
        show(&mut st, ObjectRef::Run("gone".into()));
        let v = ctx_vm(&st).unwrap();
        assert!(texts(&v.main).contains("not in the list of runs any more"));
        assert!(v.side.is_empty());
        // Nothing to rerun: Shift+R does nothing.
        feed_key(&mut st, "Shift+R");
        assert!(st.stage_vm.pane().unwrap().input.confirm.is_none());
    }

    #[test]
    fn shift_r_opens_the_rerun_confirm_and_only_ctrl_enter_runs_it() {
        let mut st = world();
        show(&mut st, ObjectRef::Run("r1".into()));
        assert!(feed_key(&mut st, "Shift+R").is_empty());
        let c = st.stage_vm.pane().unwrap().input.confirm.clone();
        assert_eq!(c, Some(Confirm::RerunRun("release-notes".into())));
        let words = confirm_text(&st, c.as_ref().unwrap()).unwrap();
        assert!(words.starts_with("Run release-notes again?"), "{words}");
        // Enter, a letter and Esc close it and start nothing.
        for k in ["Enter", "y", "Esc", "Ctrl+Z"] {
            feed_key(&mut st, "Shift+R");
            let out = feed_key(&mut st, k);
            assert!(out.iter().all(|c| !matches!(c, Cmd::RunWorkflow(_))), "{k}");
            assert!(st.stage_vm.pane().unwrap().input.confirm.is_none(), "{k}");
        }
        feed_key(&mut st, "Shift+R");
        let out = feed_key(&mut st, "Ctrl+Enter");
        assert!(matches!(out.as_slice(), [Cmd::RunWorkflow(n)] if n == "release-notes"));
        assert!(st.stage_vm.pane().unwrap().input.confirm.is_none());
        // A running run cannot be rerun.
        st.hub.data.feed.runs[0].status = "running".into();
        feed_key(&mut st, "Shift+R");
        assert!(st.stage_vm.pane().unwrap().input.confirm.is_none());
    }

    #[test]
    fn k_keeps_the_change_and_ctrl_z_asks_again() {
        let mut st = world();
        show(&mut st, ObjectRef::ConfigChange("config".into()));
        let out = feed_key(&mut st, "k");
        assert!(
            matches!(out.as_slice(), [Cmd::Config(ConfigEdit::Keep)]),
            "{out:?}"
        );
        assert!(st.stage.told.config.is_none());
        assert_eq!(st.stage_vm.handled[0].act, ActKind::Kept);
        assert!(st.stage_vm.undo.iter().any(|u| u.act == ActKind::Kept));
        // The next feed takes the item out of the queue.
        assert!(other_items::feed(&mut st, NOW));
        queue::refresh(&mut st, &[], NOW);
        assert!(
            st.stage
                .queue
                .items
                .iter()
                .all(|i| i.kind != ItemKind::Config)
        );
        let out = feed_key(&mut st, "Ctrl+Z");
        assert!(
            matches!(out.as_slice(), [Cmd::Config(ConfigEdit::Unkeep)]),
            "{out:?}"
        );
        assert!(st.stage.told.config.is_some());
        assert!(st.stage_vm.handled.iter().all(|h| h.act != ActKind::Kept));
    }

    #[test]
    fn shift_x_discards_only_after_the_confirm_and_ctrl_enter() {
        let mut st = world();
        show(&mut st, ObjectRef::ConfigChange("config".into()));
        assert!(feed_key(&mut st, "Shift+X").is_empty());
        assert_eq!(
            st.stage_vm.pane().unwrap().input.confirm,
            Some(Confirm::DiscardConfig)
        );
        // Any other key closes it and discards nothing.
        for k in ["Enter", "k", "y", "Esc"] {
            let out = feed_key(&mut st, k);
            assert!(out.is_empty(), "{k}: {out:?}");
            assert!(st.stage_vm.pane().unwrap().input.confirm.is_none(), "{k}");
            assert!(st.stage.told.config.is_some(), "{k}");
            feed_key(&mut st, "Shift+X");
        }
        let out = feed_key(&mut st, "Ctrl+Enter");
        assert!(
            matches!(out.as_slice(), [Cmd::Config(ConfigEdit::Discard)]),
            "{out:?}"
        );
        assert!(st.stage.told.config.is_none());
        assert_eq!(st.stage_vm.handled[0].act, ActKind::Discarded);
        // Decided: a second Shift+X has nothing to discard.
        feed_key(&mut st, "Shift+X");
        assert!(st.stage_vm.pane().is_none_or(|p| p.input.confirm.is_none()));
    }

    #[test]
    fn the_config_pane_has_the_diff_and_the_card_and_d_widens_it() {
        let mut st = world();
        show(&mut st, ObjectRef::ConfigChange("config".into()));
        let v = ctx_vm(&st).unwrap();
        let [OtherBlock::Diff(d)] = v.main.as_slice() else {
            panic!("{:?}", v.main)
        };
        assert_eq!((d.add, d.del), (2, 1));
        assert!(d.foot.contains("whole change"), "{}", d.foot);
        assert!(d.lines.iter().any(|l| l.kind == DiffKind::Add));
        let side = texts(&v.side);
        assert!(
            side.contains("Keep or discard") && side.contains("Restart Neil"),
            "{side}"
        );
        feed_key(&mut st, "d");
        let v = ctx_vm(&st).unwrap();
        let [OtherBlock::Diff(d)] = v.main.as_slice() else {
            panic!()
        };
        assert!(d.foot.starts_with("Page 1 of 1"), "{}", d.foot);
    }

    #[test]
    fn the_config_pane_says_when_it_is_loading_failed_or_decided() {
        let mut st = world();
        show(&mut st, ObjectRef::ConfigChange("config".into()));
        st.stage.config_diff = None;
        assert!(texts(&ctx_vm(&st).unwrap().main).contains("Reading the change"));
        // §17 row 17: the last read failed; the text read before is shown.
        st.stage.config_diff = Some(DiffRead {
            text: "+a = 1\n".into(),
            error: Some("the file could not be read".into()),
        });
        let m = texts(&ctx_vm(&st).unwrap().main);
        assert!(
            m.contains(
                "Could not load the change — the file could not be read. Shown: last known."
            ),
            "{m}"
        );
        assert!(m.contains("+a = 1"));
        st.stage.config_diff = Some(DiffRead {
            text: String::new(),
            error: Some("gone".into()),
        });
        let m = texts(&ctx_vm(&st).unwrap().main);
        assert!(
            m.contains("Could not load the change — gone.") && !m.contains("last known"),
            "{m}"
        );
        st.stage.told.config = None;
        let v = ctx_vm(&st).unwrap();
        assert!(texts(&v.main).contains("No change by Claude waits") && v.side.is_empty());
        // Nothing waits: no key of the pane acts.
        assert!(feed_key(&mut st, "k").is_empty());
        assert!(st.stage_vm.undo.is_empty());
    }

    #[test]
    fn a_neil_item_says_what_is_wrong_how_many_others_wait_and_the_fleet() {
        let mut st = world();
        // Ten sessions' worth of other items so the five rows are full.
        st.stage.extra.extend((0..8).map(|i| ExtItem {
            kind: ItemKind::Pr,
            id: format!("acme/api#{}", 400 + i),
            since: NOW - 100 * (i + 1),
            pinned: false,
            profile: "default".into(),
            title: format!("pr {i}"),
            repo: "acme/api".into(),
            pr: Some(crate::stage::pr_items::PrWhy::Review),
            why: None,
        }));
        queue::refresh(&mut st, &[], NOW);
        show(&mut st, ObjectRef::NeilItem("restart".into()));
        let v = ctx_vm(&st).unwrap();
        let main = texts(&v.main);
        assert!(
            main.contains("The config file changed after Neil started."),
            "{main}"
        );
        assert!(main.contains("The other Neil item"), "two Neil items");
        let others = st.stage.queue.counts.total - st.stage.queue.counts.neil;
        assert!(main.contains(&format!("{others} others wait")), "{main}");
        let waits = v
            .main
            .iter()
            .find_map(|b| match b {
                OtherBlock::List(l) if l.title.ends_with("others wait") => Some(l),
                _ => None,
            })
            .unwrap();
        assert_eq!(waits.rows.len(), WAIT_ROWS);
        assert!(
            waits
                .rows
                .iter()
                .all(|r| !matches!(r, OtherRow::Item { tag: "Neil", .. }))
        );
        assert!(
            main.contains("Last-known fleet") && main.contains("as of 30s ago"),
            "{main}"
        );
        let side = texts(&v.side);
        assert!(
            side.contains("Neil needs a fix") && side.contains("Restart Neil."),
            "{side}"
        );
        // A Neil item that is solved says so.
        show(&mut st, ObjectRef::NeilItem("limit".into()));
        let v = ctx_vm(&st).unwrap();
        assert!(
            texts(&v.main).contains("does not need you for this any more") && v.side.is_empty()
        );
    }

    #[test]
    fn o_opens_the_fix_by_the_existing_action_of_each_reason() {
        let mut st = world();
        st.safe_mode = Some(Default::default());
        let id = |w: &str| ObjectRef::NeilItem(w.into());
        show(&mut st, id("safe-mode"));
        let out = feed_key(&mut st, "o");
        assert!(
            matches!(
                out.as_slice(),
                [Cmd::OpenSetupPage(neil_core::onboard::Page::Config)]
            ),
            "{out:?}"
        );
        show(&mut st, id("restart"));
        assert!(matches!(
            feed_key(&mut st, "o").as_slice(),
            [Cmd::OpenSetup(None)]
        ));
        show(&mut st, id("integration:github"));
        let out = feed_key(&mut st, "o");
        assert!(
            matches!(out.as_slice(), [Cmd::OpenIntegrations(Some(i))] if i.as_str() == "github"),
            "{out:?}"
        );
        show(&mut st, id("limit"));
        assert!(feed_key(&mut st, "o").is_empty());
        assert_eq!(
            st.stage_vm.pane().map(|p| p.object.clone()),
            Some(ObjectRef::Lens(LensId::Ledger))
        );
        show(&mut st, id("resume"));
        assert!(feed_key(&mut st, "o").is_empty());
        assert_eq!(
            st.stage_vm.pane().map(|p| p.object.clone()),
            Some(ObjectRef::Lens(LensId::Sessions))
        );
        // An id Neil does not know: nothing opens.
        show(&mut st, id("neil-demo-0"));
        assert!(feed_key(&mut st, "o").is_empty());
        assert!(
            st.stage_vm
                .pane()
                .is_some_and(|p| p.object == id("neil-demo-0"))
        );
    }

    #[test]
    fn no_answer_key_and_no_enter_acts_on_these_panes() {
        for o in [
            ObjectRef::Run("r1".into()),
            ObjectRef::ConfigChange("config".into()),
            ObjectRef::NeilItem("restart".into()),
        ] {
            for k in ["y", "n", "1", "Enter", "i"] {
                let mut st = world();
                show(&mut st, o.clone());
                let out = feed_key(&mut st, k);
                assert!(out.is_empty(), "{o:?} {k}: {out:?}");
                assert!(st.stage.told.config.is_some(), "{o:?} {k}");
                assert!(
                    st.stage_vm
                        .pane()
                        .is_some_and(|p| p.input.confirm.is_none()),
                    "{o:?} {k}"
                );
            }
        }
    }

    #[test]
    fn a_held_key_opens_no_confirm_and_keeps_nothing() {
        let mut st = world();
        let cfg = cfg();
        let ctx = ReduceCtx {
            cfg: &cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &|_| None,
            screen: &|_| None,
            now: NOW,
        };
        for (o, k) in [
            (ObjectRef::Run("r1".into()), "Shift+R"),
            (ObjectRef::ConfigChange("config".into()), "Shift+X"),
            (ObjectRef::ConfigChange("config".into()), "k"),
        ] {
            show(&mut st, o);
            let c: KeyChord = k.parse().unwrap();
            let input = Input::Key {
                chord: &c,
                typed: None,
                repeat: true,
            };
            let out = stage::event(&mut st, input, &ctx, NOW * 1000);
            assert!(out.is_empty(), "{k}: {out:?}");
            assert!(st.stage_vm.pane().unwrap().input.confirm.is_none(), "{k}");
            assert!(st.stage.told.config.is_some(), "{k}");
        }
    }

    #[test]
    fn the_keys_of_each_kind_are_drawn_only_when_they_can_act() {
        let mut st = world();
        let run = ObjectRef::Run("r1".into());
        assert_eq!(can_act(&st, &act::RERUN, &run), Some(true));
        assert_eq!(
            can_act(&st, &act::RELATED, &run),
            Some(false),
            "no session, no pane beside"
        );
        st.hub.data.feed.runs[0].status = "running".into();
        assert_eq!(can_act(&st, &act::RERUN, &run), Some(false));
        let cfg = ObjectRef::ConfigChange("config".into());
        assert_eq!(can_act(&st, &act::KEEP, &cfg), Some(true));
        st.stage.told.config = None;
        assert_eq!(can_act(&st, &act::KEEP, &cfg), Some(false));
        assert_eq!(can_act(&st, &act::DISCARD, &cfg), Some(false));
        assert_eq!(
            can_act(&st, &act::OPEN_FIX, &ObjectRef::NeilItem("restart".into())),
            Some(true)
        );
        assert_eq!(
            can_act(&st, &act::OPEN_FIX, &ObjectRef::NeilItem("x".into())),
            Some(false)
        );
        // No related object on a config change or a Neil item: no Shift+O chip.
        assert_eq!(can_act(&st, &act::RELATED, &cfg), Some(false));
        assert_eq!(
            can_act(&st, &act::RELATED, &ObjectRef::NeilItem("restart".into())),
            Some(false)
        );
        assert_eq!(can_act(&st, &act::APPROVE, &run), None);
    }
}
