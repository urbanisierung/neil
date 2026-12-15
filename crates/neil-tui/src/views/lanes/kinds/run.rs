//! A workflow run row (`a r`, mark `≫`): the latest run of one workflow (or all) on one
//! branch of a repository (CI, nightly, deploy), read through the generic poll, read-only.
//! Details lead with the failure and list the last five runs; `Enter` in Details loads the
//! failed log (64 KiB, redacted by the runner) on a job; `o` opens the run page; `s` opens
//! the brief for a session (shown and editable first, H20). No write: no re-run, cancel or
//! dispatch. Spec: docs/design/tui/12-activities-r2.md S2; docs/RUNS.md.

use super::super::open::Target;
use super::super::{Lane, Msg as L, Op, root};
use super::poll::{PollReq, Polled};
use super::{AddRow, Flow, KindView};
use crate::rt::Fx;
use crate::ui::scroll::ScrollView;
use crate::ui::{Node, Role, text};
use crate::views::home::store::Store;
use crate::{App, Msg as Root};
use neil_core::kind::{ItemState, State};
use neil_core::plan::Step;
use neil_core::project::{ActivityId, ProjectId};
use neil_core::run::{self, RunRead};
use neil_storage::ActivityRow;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use std::collections::BTreeMap;
use std::sync::Arc;

pub struct Run;

pub static VIEW: Run = Run;

/// The hint a row that was never read shows.
const NEVER: &str = "not read yet (needs gh: run `gh auth login`)";

// -- the read (on a job) ------------------------------------------------------

/// The poll's read of one row: its latest runs as an item state. A failed read keeps the
/// last value, but a row that was never read says what to run. One OS notification per new
/// failure (not the first read of a row: that is the baseline).
fn read(s: &dyn Store, x: &ActivityRow) -> Polled {
    let now = (s.snapshot().map(|p| p.now)).unwrap_or_default();
    let prev = s.activity_state_get(x.id);
    let Some(repo) = x.repo.as_deref() else {
        return Polled::Item(Some(item(
            &RunRead::default(),
            None,
            Some("no repository"),
            now,
        )));
    };
    let got = match s.runs(x.id, repo) {
        Ok(r) => r,
        Err(why) => {
            // Keep what is known; a row never read says why.
            return Polled::Item(prev.is_none().then(|| {
                let text = if why.contains("gh") {
                    why
                } else {
                    NEVER.into()
                };
                ItemState {
                    state: State::Unknown,
                    text,
                    read_at: now,
                    ..Default::default()
                }
            }));
        }
    };
    let latest = got.runs.first();
    let failed = latest.filter(|r| r.state() == State::Failed).map(|r| r.id);
    let same_run = |p: &ItemState| fact(p, run::REV) == failed.map(|i| i.to_string()).as_deref();
    // The failed `job · step` is read once per failed run (a second call), then reused.
    let step = match (failed, prev.as_ref()) {
        (Some(_), Some(p)) if same_run(p) => fact(p, run::FAILED).map(str::to_string),
        (Some(id), _) => s.run_failed_step(repo, id),
        _ => None,
    };
    let st = item(&got, step.as_deref(), got.note.as_deref(), now);
    if let (Some(id), Some(p)) = (failed, prev.as_ref())
        && !same_run(p)
    {
        s.notify_failure(
            &format!("Run failed: {}", x.title),
            &format!("{} · run {id}", x.repo.as_deref().unwrap_or_default()),
        );
    }
    Polled::Item(Some(st))
}

fn item(got: &RunRead, step: Option<&str>, note: Option<&str>, now: i64) -> ItemState {
    run::item_state(&got.runs, step, note, now)
}

/// The value of fact `k` of a state.
fn fact<'a>(st: &'a ItemState, k: &str) -> Option<&'a str> {
    st.facts
        .iter()
        .find(|(a, _)| a == k)
        .map(|(_, v)| v.as_str())
}

/// The run ids a state lists, newest first, with their state, start and commit.
struct Line {
    state: State,
    at: i64,
    sha: String,
    event: String,
}

fn lines(st: &ItemState) -> Vec<Line> {
    (st.facts.iter())
        .filter(|(k, _)| k == run::RUN)
        .filter_map(|(_, v)| {
            let mut it = v.split('|');
            Some(Line {
                state: State::parse(it.next()?),
                at: it.next()?.parse().ok()?,
                sha: it.next()?.to_string(),
                event: it.next()?.to_string(),
            })
        })
        .collect()
}

/// The id of the run a row shows (its latest).
fn latest_id(st: &ItemState) -> Option<u64> {
    fact(st, run::REV)?.parse().ok()
}

// -- the failed log -----------------------------------------------------------

/// The loaded failed logs (in memory only), per row.
#[derive(Debug, Default)]
pub struct Logs {
    by: BTreeMap<ActivityId, Log>,
}

#[derive(Debug)]
struct Log {
    run: u64,
    lines: Arc<[String]>,
    loading: bool,
    err: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// `Enter` in Details: load the failed log of the row's latest run.
    Load(ActivityId),
    /// The log came back (or why not), for that run.
    Loaded(ActivityId, u64, Result<String, String>),
    /// `b` in Details: back to the list of runs.
    Close(ActivityId),
    /// `s`: open the brief for a session.
    Brief(ActivityId),
}

fn wrap(m: Msg) -> Root {
    Root::Lanes(L::RunKind(m))
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Load(a) => load(app, a, fx),
        Msg::Loaded(a, id, r) => {
            let Some(l) = app.lanes.run.by.get_mut(&a).filter(|l| l.run == id) else {
                return;
            };
            l.loading = false;
            match r {
                Ok(t) => {
                    l.lines = t.lines().map(str::to_string).collect();
                    if l.lines.is_empty() {
                        l.err = Some(
                            "The run has no failed step log (still running, or expired)".into(),
                        );
                    }
                    app.lanes.dlist.scroll(i32::MIN / 2);
                }
                Err(e) => l.err = Some(e),
            }
        }
        Msg::Close(a) => {
            app.lanes.run.by.remove(&a);
        }
        Msg::Brief(a) => brief(app, a, fx),
    }
}

fn row(app: &App, a: ActivityId) -> Option<&ActivityRow> {
    app.home.snap.acts.iter().find(|x| x.id == a)
}

fn load(app: &mut App, a: ActivityId, fx: &mut Fx) {
    let Some((x, st)) = row(app, a).and_then(|x| Some((x.clone(), super::state(app, x)?.clone())))
    else {
        return;
    };
    let (Some(repo), Some(id)) = (x.repo.clone(), latest_id(&st)) else {
        app.lanes.status = "This row has no run to read yet".into();
        return;
    };
    if st.state != State::Failed {
        app.lanes.status = "The latest run did not fail: no failed log".into();
        return;
    }
    let Some(s) = app.home.store.clone() else {
        return;
    };
    if app.lanes.run.by.get(&a).is_some_and(|l| l.loading) {
        return;
    }
    app.lanes.run.by.insert(
        a,
        Log {
            run: id,
            lines: Arc::default(),
            loading: true,
            err: None,
        },
    );
    match app.jobs.clone() {
        Some(j) => j.run(move |send| send(wrap(Msg::Loaded(a, id, s.run_log(&repo, id))))),
        // No job runner (the tests have none): the read runs here.
        None => {
            let r = s.run_log(&repo, id);
            update(app, Msg::Loaded(a, id, r), fx);
        }
    }
}

/// The brief of a session for a failed run: what failed, where, and the end of its log when
/// it is loaded. One line (the field is one line), at most [`BRIEF_CAP`] characters; the log
/// went through the runner's redactor. Nothing is sent: the field opens for editing.
pub const BRIEF_CAP: usize = 1800;

fn brief_text(app: &App, x: &ActivityRow, st: &ItemState) -> String {
    let mut t = format!(
        "Fix the failing workflow run {} in {}.",
        x.title,
        x.repo.as_deref().unwrap_or("the repository")
    );
    if let Some(f) = fact(st, run::FAILED) {
        t.push_str(&format!(" Failed: {f}."));
    }
    if let Some(u) = &st.url {
        t.push_str(&format!(" Run: {u}."));
    }
    if let Some(l) = app.lanes.run.by.get(&x.id)
        && !l.lines.is_empty()
    {
        let n = l.lines.len();
        let tail: Vec<&str> = l.lines[n.saturating_sub(12)..]
            .iter()
            .map(String::as_str)
            .collect();
        t.push_str(&format!(" End of the log: {}", tail.join(" | ")));
    }
    t.chars().take(BRIEF_CAP).collect()
}

/// `s`: the picker's cloud-session prompt opens with the brief in it (the usage line shows
/// under it); `Enter` starts, `Esc` cancels. The one place the issue lane's brief form will
/// replace.
fn brief(app: &mut App, a: ActivityId, _fx: &mut Fx) {
    let Some(x) = row(app, a).cloned() else {
        return;
    };
    let Some(project) = x.project_id else {
        app.lanes.status = "File this row in a project first".into();
        return;
    };
    let Some(st) = super::state(app, &x).cloned() else {
        return;
    };
    if st.state != State::Failed {
        app.lanes.status = "The latest run did not fail: nothing to brief".into();
        return;
    }
    let text = brief_text(app, &x, &st);
    let mut p = super::super::picker::State::new(project);
    p.input = Some((
        super::super::picker::Start::Kind(neil_core::project::ActivityKind::Cloud, 'c'),
        text,
    ));
    app.lanes.picker = Some(p);
}

// -- the view -------------------------------------------------------------------

fn line(s: String) -> Node<Root> {
    text(s).class("truncate shrink-0").into()
}

fn muted(s: impl Into<String>) -> Node<Root> {
    text(s.into()).class("text-muted wrap shrink-0").into()
}

impl KindView for Run {
    fn role(&self) -> Role {
        Role::Info
    }

    /// With the failed log loaded: a short head and the log, scrolling like a command's.
    fn pane(&self, app: &App, x: &ActivityRow) -> Option<Vec<Node<Root>>> {
        let l = app.lanes.run.by.get(&x.id)?;
        let st = super::state(app, x);
        let mut v = vec![
            text(x.title.clone())
                .class("text-accent truncate shrink-0")
                .into(),
            line(format!(
                "Failed log of run {}{}",
                l.run,
                fact_line(st, run::FAILED).map_or(String::new(), |f| format!(" · {f}"))
            )),
            muted("j/k PgUp/PgDn scroll · Enter reloads · b back to the runs"),
        ];
        v.push(if l.loading {
            muted("Loading the failed log…")
        } else if let Some(e) = &l.err {
            muted(e.clone())
        } else {
            Node::leaf(
                "grow",
                ScrollView {
                    id: super::super::ID_D.into(),
                    lines: l.lines.clone(),
                    state: app.lanes.dlist.clone(),
                    moved: root(L::Scroll(Lane::Details, 0)),
                },
            )
        });
        Some(v)
    }

    fn details(&self, app: &App, x: &ActivityRow, out: &mut Vec<Node<Root>>) {
        out.push(line(String::new()));
        let Some(st) = super::state(app, x) else {
            out.push(muted(NEVER));
            return;
        };
        if st.state == State::Unknown {
            out.push(muted(if st.text.is_empty() { NEVER } else { &st.text }));
            return;
        }
        if let Some(f) = fact(st, run::FAILED) {
            out.push(
                text(format!("Failed     {f}"))
                    .class("text-danger truncate shrink-0")
                    .into(),
            );
        } else if st.state == State::Failed {
            out.push(
                text("Failed     (the step is not known yet)".to_string())
                    .class("text-danger truncate shrink-0")
                    .into(),
            );
        }
        out.push(line("Last runs".into()));
        let now = app.home.snap.now;
        for r in lines(st) {
            let age = if r.at > 0 {
                format!("{} ago", super::super::watchlog::ago(now - r.at))
            } else {
                String::new()
            };
            out.push(line(format!(
                "  {} {:<10} {:<8} {}",
                r.state.glyph(),
                age,
                r.sha,
                r.event
            )));
        }
        let mut keys = vec!["o run page"];
        if st.state == State::Failed {
            keys.insert(0, "Enter loads the failed log");
            keys.push("s starts a session with a brief");
        }
        out.push(muted(keys.join(" · ")));
    }

    fn target(&self, app: &App, x: &ActivityRow) -> Result<Target, &'static str> {
        let id = super::state(app, x).and_then(latest_id);
        let link = (x.repo.as_deref().zip(id)).and_then(|(r, i)| neil_ui::RunLink::new(r, i));
        Ok(match link {
            Some(l) => Target::Link(neil_ui::BrowserLink::Run(l)),
            None => Target::Nothing("No run to open yet: it shows in Details"),
        })
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("s", "brief a session")]
    }

    fn key(&self, _app: &App, x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
        match k.code {
            KeyCode::Char('s') => Some(wrap(Msg::Brief(x.id))),
            _ => None,
        }
    }

    /// In Details: `Enter` loads the failed log, `b` closes it, the log scrolls.
    fn details_key(&self, app: &App, x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
        let open = app.lanes.run.by.contains_key(&x.id);
        let page = i32::from(app.lanes.dlist.rows().max(2) - 1);
        let d = match k.code {
            KeyCode::Enter => return Some(wrap(Msg::Load(x.id))),
            KeyCode::Char('s') => return Some(wrap(Msg::Brief(x.id))),
            KeyCode::Char('b') if open => return Some(wrap(Msg::Close(x.id))),
            _ if !open => return None,
            KeyCode::Up | KeyCode::Char('k') => -1,
            KeyCode::Down | KeyCode::Char('j') => 1,
            KeyCode::PageUp => -page,
            KeyCode::PageDown | KeyCode::Char(' ') => page,
            KeyCode::Home | KeyCode::Char('g') => i32::MIN / 2,
            KeyCode::End | KeyCode::Char('G') => i32::MAX / 2,
            _ => return None,
        };
        Some(root(L::Scroll(Lane::Details, d)))
    }

    fn adds(&self) -> &'static [AddRow] {
        &[AddRow {
            letter: 'r',
            label: "Watch a workflow run",
            mark: ("+", Role::Accent),
            flow: Flow::Field {
                label: "owner/name  workflow@branch  (acme/widgets CI@main)",
                preflight: false,
            },
        }]
    }

    fn add_op(
        &self,
        project: ProjectId,
        _letter: char,
        text: &str,
        repo: Option<String>,
    ) -> Result<Op, String> {
        // One repository in the project: `CI@main` alone is enough.
        let typed = match (repo, text.split_whitespace().next()) {
            (Some(r), Some(first)) if !first.contains('/') => format!("{r} {}", text.trim()),
            _ => text.trim().to_string(),
        };
        let (repo, spec) = run::parse_add(&typed)?;
        Ok(Op::Add(
            project,
            Step::AddItem {
                item: "run".into(),
                key: spec.key(&repo),
                title: spec.title(),
                repo: Some(repo),
                spec: Some(spec.to_json()),
            },
        ))
    }

    /// The workflows and branches watched before, as `owner/name workflow@branch`.
    fn suggest(&self, app: &App, t: &str) -> Vec<String> {
        let mut seen: Vec<String> = vec![];
        for a in app
            .home
            .snap
            .acts
            .iter()
            .filter(|a| a.kind == neil_core::project::ActivityKind::Run)
        {
            let (Some(r), Some((w, b))) = (a.repo.as_deref(), a.title.split_once(" · ")) else {
                continue;
            };
            let w = if w == "all workflows" { "all" } else { w };
            let s = format!("{r} {w}@{b}");
            if !seen.contains(&s) {
                seen.push(s);
            }
        }
        let mut v = neil_core::onboard::pick::fuzzy_filter(t, seen);
        v.truncate(5);
        v
    }

    fn poll(&self, app: &App, x: &ActivityRow) -> Option<PollReq> {
        x.repo.as_ref()?;
        Some(PollReq {
            fast: super::poll::running(app, x),
            ..PollReq::new(read)
        })
    }
}

fn fact_line<'a>(st: Option<&'a ItemState>, k: &str) -> Option<&'a str> {
    fact(st?, k)
}
