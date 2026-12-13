//! Drawing the lanes: the three columns, the footer and the picker on top.

use super::rows::{AData, ASel, PData};
use super::{Lane, Mode, Msg, picker};
use crate::ui::scroll::ScrollView;
use crate::ui::tree::{Act, Tree};
use crate::ui::{Node, Role, col, row, text};
use crate::{App, Msg as Root};
use cascivo_tui::keys::Hint;
use cascivo_tui::widgets::{Seg, Statusline};
use neil_ui::stage::keys::lanes as hints;
use neil_ui::views::ledger::limits::Level;
use std::rc::Rc;

fn muted(s: impl Into<String>) -> Node<Root> {
    text(s.into()).class("text-muted wrap shrink-0").into()
}

fn line(s: impl Into<String>) -> Node<Root> {
    text(s.into()).class("truncate shrink-0").into()
}

/// A blank line between a block and the next.
fn gap() -> Node<Root> {
    text(String::new()).class("h-1 shrink-0").into()
}

/// A `label   value` fact row, labels in one column.
fn fact(label: &str, value: impl AsRef<str>) -> Node<Root> {
    line(format!("{label:<11}{}", value.as_ref()))
}

/// The status facts of `x` (state, CI, review, … or the command's last run), then a gap;
/// empty for a kind with no status.
fn status_facts(app: &App, x: &neil_storage::ActivityRow) -> Vec<Node<Root>> {
    let b = super::status::badge(app, x);
    if b.facts.is_empty() {
        return vec![];
    }
    let mut v: Vec<Node<Root>> = vec![];
    if let Some((words, blocked)) = &b.headline {
        v.push(
            text(words.clone())
                .class(if *blocked {
                    "text-warning bold truncate shrink-0"
                } else {
                    "text-success bold truncate shrink-0"
                })
                .into(),
        );
    }
    v.push(
        text(b.glyphs())
            .class(if b.needs {
                "text-warning truncate shrink-0"
            } else {
                "text-muted truncate shrink-0"
            })
            .into(),
    );
    v.extend(b.facts.iter().map(|(k, w)| fact(k, w)));
    v.push(gap());
    v
}

/// An empty state: what is (not) here, then what to press.
fn empty(what: &str, keys: &[(&str, &str)]) -> Vec<Node<Root>> {
    let mut v = vec![muted(what)];
    if !keys.is_empty() {
        v.push(gap());
    }
    let w = keys
        .iter()
        .map(|(k, _)| k.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    v.extend(keys.iter().map(|(k, d)| {
        text(format!("{k:<w$}{d}"))
            .class("text-muted truncate shrink-0")
            .into()
    }));
    v
}

fn title(app: &App, l: Lane, name: &str, n: Option<usize>) -> String {
    let n = n
        .filter(|n| *n > 0)
        .map_or(String::new(), |n| format!(" ({n})"));
    if app.lanes.focus == l {
        format!("▶ {name}{n}")
    } else {
        format!("{name}{n}")
    }
}

/// Whether the lanes have the keys: nothing (picker, menu, dialog, layer) draws over them.
pub fn active(app: &App) -> bool {
    app.lanes.picker.is_none()
        && app.lanes.local.is_none()
        && app.lanes.profiles.is_none()
        && app.lanes.ext.is_none()
        && app.lanes.grants.dialog.is_none()
        && app.lanes.handoff.card.is_none()
        && !app.lanes.instances.card
        && app.lanes.menu.is_none()
        && app.layers.is_empty()
        && app.dialogs.open.is_none()
        && app.host.st.stage_vm.layer.is_none()
}

/// The frame class of lane `l` (focused: heavy accent; idle: plain muted).
fn frame(app: &App, l: Lane) -> &'static str {
    crate::ui::theme::frame(app.lanes.focus == l && active(app))
}

/// Lane widths at `cols`: Projects, Activities (Details takes the rest).
pub fn widths(cols: u16) -> (u16, u16) {
    let p = (cols * 22 / 100).clamp(18, 36);
    let a = (cols * 30 / 100).clamp(24, 56);
    (p, a)
}

pub fn body(app: &App) -> Node<Root> {
    let (pw, aw) = widths(app.cols);
    let np = app.home.snap.projects.len();
    let na = super::project(app).map(|p| {
        if p == super::rows::LOOSE {
            app.home.snap.shown_loose()
        } else {
            app.home.snap.shown_in_project(p).count()
        }
    });
    // V1: the Projects title carries how many rows need the user, in all projects.
    // It comes before the count, which a narrow lane cuts first.
    let pt = match super::find::needs_total(app) {
        0 => title(app, Lane::Projects, "Projects", Some(np)),
        n => title(app, Lane::Projects, &format!("Projects ●{n}"), Some(np)),
    };
    let at =
        super::find::title(app).unwrap_or_else(|| title(app, Lane::Activities, "Activities", na));
    let width = |w: u16| {
        if app.lanes.zoom {
            "grow".to_string()
        } else {
            format!("w-{w} shrink-0")
        }
    };
    let lane = |l: Lane| -> Node<Root> {
        match l {
            Lane::Projects => col(
                &format!("{} {}", width(pw), frame(app, Lane::Projects)),
                projects(app),
            )
            .title(&pt),
            Lane::Activities => col(
                &format!("{} {}", width(aw), frame(app, Lane::Activities)),
                activities(app),
            )
            .title(&at),
            Lane::Details => col(&format!("grow {}", frame(app, Lane::Details)), details(app))
                .title(&title(app, Lane::Details, "Details", None)),
        }
    };
    // `z`: the focused lane has the whole width (V6).
    let lanes = if app.lanes.zoom {
        vec![lane(app.lanes.focus)]
    } else {
        vec![
            lane(Lane::Projects),
            lane(Lane::Activities),
            lane(Lane::Details),
        ]
    };
    let lanes = row("grow", lanes);
    match super::find::bar(app) {
        Some(b) => col("grow", [lanes, b]),
        None => lanes,
    }
}

fn tree_act(lane: Lane) -> Rc<dyn Fn(Act) -> Option<Root>> {
    Rc::new(move |a| {
        Some(Root::Lanes(match (a, lane) {
            (Act::Move(i), Lane::Projects) => super::Msg::SelProject(i),
            (Act::Move(i), _) => super::Msg::SelAct(i),
            (Act::Fold(i, o), l) => super::Msg::Fold(l, i, o),
            (Act::Activate(i), l) => super::Msg::Activate(l, i),
        }))
    })
}

fn projects(app: &App) -> Vec<Node<Root>> {
    let l = &app.lanes;
    let snap = &app.home.snap;
    let name_of = |id| {
        (snap.projects.iter())
            .find(|p| p.id == id)
            .map_or(String::new(), |p| p.name.clone())
    };
    let mut out = Vec::new();
    match &l.mode {
        Mode::Name {
            parent,
            rename,
            text,
        } => {
            let what = match (rename, parent) {
                (Some(_), _) => "Rename".to_string(),
                (None, Some(p)) => format!("New sub-project of {}", name_of(*p)),
                (None, None) => "New project".to_string(),
            };
            out.push(muted(format!("{what}:")));
            let field = format!("{text}▏");
            out.push(
                crate::ui::text(field)
                    .class("truncate shrink-0 text-accent")
                    .into(),
            );
            out.push(gap());
        }
        Mode::Delete(id) => {
            let parents: Vec<_> = snap.projects.iter().map(|p| (p.id, p.parent_id)).collect();
            let n = neil_core::project::subtree(&parents, *id)
                .len()
                .saturating_sub(1);
            let sub = match n {
                0 => String::new(),
                n => format!(" and {n} sub-project{}", if n == 1 { "" } else { "s" }),
            };
            out.push(
                text(format!(
                    "Delete project {}{sub}? {}",
                    name_of(*id),
                    hints::confirm_words("deletes")
                ))
                .class("text-warning bold wrap shrink-0")
                .into(),
            );
            out.push(muted("Its activities stay, unassigned."));
            out.push(gap());
        }
        Mode::Move(id) => {
            out.push(
                text(format!("Move {} under…", name_of(*id)))
                    .class("text-accent wrap shrink-0")
                    .into(),
            );
            out.push(gap());
        }
        Mode::MoveAct(a) => {
            let t = (snap.acts.iter())
                .find(|x| x.id == *a)
                .map_or(String::new(), |x| x.title.clone());
            out.push(
                text(format!("Move {t} into…"))
                    .class("text-accent wrap shrink-0")
                    .into(),
            );
            out.push(gap());
        }
        Mode::Archive(id) => {
            out.push(
                text(format!(
                    "Archive project {} with its sub-projects and activities? {}",
                    name_of(*id),
                    hints::confirm_words("archives")
                ))
                .class("text-warning bold wrap shrink-0")
                .into(),
            );
            out.push(muted("Running sessions stop."));
            out.push(gap());
        }
        Mode::Normal | Mode::Remind { .. } => {}
    }
    let (mut r, i) = super::project_rows(app);
    super::rows::rollup(&app.home.snap, &mut r, &|x| super::status::needs(app, x));
    if r.is_empty() {
        if app.home.loaded || app.home.store.is_none() {
            out.extend(empty(
                "No projects yet.",
                &[("n", "new project"), ("L", "new local session")],
            ));
        } else {
            out.push(muted("Reading…"));
        }
    } else {
        out.push(
            Node::leaf(
                "grow",
                Tree::new(
                    super::ID_P,
                    Rc::new(PData(r)),
                    i,
                    l.plist.clone(),
                    tree_act(Lane::Projects),
                ),
            )
            .id(super::ID_P),
        );
    }
    if !l.status.is_empty() {
        let err = l.status_err.as_deref() == Some(l.status.as_str());
        out.push(
            text(l.status.clone())
                .class(if err {
                    "text-danger truncate shrink-0"
                } else {
                    "text-muted truncate shrink-0"
                })
                .into(),
        );
    }
    out.extend(super::instances::status_line(app));
    out
}

fn activities(app: &App) -> Vec<Node<Root>> {
    let Mode::Remind { text, .. } = &app.lanes.mode else {
        return act_list(app);
    };
    let mut out = vec![
        muted("Remind me (1h, tomorrow 9am, then a note):"),
        crate::ui::text(format!("{text}▏"))
            .class("truncate shrink-0 text-accent")
            .into(),
        gap(),
    ];
    out.extend(act_list(app));
    out
}

fn act_list(app: &App) -> Vec<Node<Root>> {
    if let Some(v) = super::find::results(app) {
        return v;
    }
    if super::project(app).is_none() {
        return empty("Create a project first.", &[("n", "new project")]);
    }
    let (r, i) = super::act_rows(app);
    if r.is_empty() {
        return empty(
            "No activities in this project yet.",
            &[("a", "add activity"), ("L", "new local session")],
        );
    }
    let (mut badges, groups) = super::status::for_rows(app, &r);
    super::grants::mark_rows(app, &r, &mut badges);
    super::review::mark_rows(app, &r, &mut badges);
    super::handoff::mark_rows(app, &r, &mut badges);
    super::instances::mark_rows(app, &r, &mut badges);
    super::rows::fill(&r, &app.lanes.refs, &mut badges, &|i| {
        super::status::badge(app, &app.home.snap.acts[i])
    });
    vec![
        Node::leaf(
            "grow",
            Tree::new(
                super::ID_A,
                Rc::new(AData(r, app.home.snap.clone(), badges, groups)),
                i,
                app.lanes.alist.clone(),
                tree_act(Lane::Activities),
            ),
        )
        .id(super::ID_A),
    ]
}

fn details(app: &App) -> Vec<Node<Root>> {
    if let Some(v) = super::catchup::card(app) {
        return v;
    }
    if let Some(v) = super::review::view(app) {
        return v;
    }
    if app.lanes.usage.card {
        return usage_card(app);
    }
    let snap = &app.home.snap;
    let Some(sel) = super::selected(app) else {
        return match super::project(app) {
            Some(_) => empty("Nothing selected.", &[("a", "add an activity")]),
            None => empty(
                "Projects group your sessions, terminals, PRs and watches.",
                &[("n", "new project")],
            ),
        };
    };
    match sel {
        ASel::Group(g) => {
            let p = snap.projects.iter().find(|p| p.id == g);
            let n = snap.in_project(g).count();
            let v = vec![
                text(p.map_or("", |p| p.name.as_str()).to_string())
                    .class("text-accent truncate shrink-0")
                    .into(),
                muted("Sub-project"),
                gap(),
                fact("Activities", n.to_string()),
                gap(),
                muted(".  actions (open it in Projects, add to it)"),
            ];
            v
        }
        ASel::Act(a) => {
            if let Some(k) =
                (app.lanes.term.as_ref()).filter(|k| super::term_of(app, a).as_ref() == Some(*k))
            {
                return vec![term_pane(app, k)];
            }
            if let Some(id) = (app.lanes.opened.as_ref())
                .filter(|o| super::session_of(app, a).as_ref() == Some(*o))
            {
                let pane = crate::views::stage::session::pane(app, id, false);
                return match super::instances::banner(app, id) {
                    Some(b) => vec![col("grow", [b, pane])],
                    None => vec![pane],
                };
            }
            let Some(x) = snap.acts.iter().find(|x| x.id == a) else {
                return vec![muted("Gone")];
            };
            let kind = super::kinds::view_of(x.kind);
            if let Some(p) = kind.pane(app, x) {
                return p;
            }
            let mut v = vec![
                text(x.title.clone())
                    .class("text-accent truncate shrink-0")
                    .into(),
                muted(x.kind.label()),
                gap(),
            ];
            v.extend(status_facts(app, x));
            v.extend(super::instances::details(app, x));
            v.extend(super::grants::details(app, x));
            v.extend(super::handoff::details(app, x));
            v.extend([
                fact("Repository", x.repo.as_deref().unwrap_or("—")),
                fact("Account", x.account.as_deref().unwrap_or("default")),
                fact("Id", &x.key),
            ]);
            if let Some((_, at, note)) = snap.reminders.iter().find(|r| r.0 == x.id) {
                let m = (at - snap.now).max(0) / 60;
                let left = match m {
                    0 => "due".to_string(),
                    1..120 => format!("in {m} min"),
                    _ => format!("in {} h", m / 60),
                };
                v.push(fact("Reminder", format!("{left} {note}").trim_end()));
            }
            if let Some(t) = super::kinds::tokens_line(app, x) {
                v.push(fact("Tokens", t));
            }
            kind.details(app, x, &mut v);
            v
        }
        ASel::Branch(..) | ASel::Pr(..) => ref_details(app, sel),
        ASel::Title(k) => title_details(app, k),
    }
}

/// The tail of a session's Details when its pane is not here: the agent (local), then its
/// branches and PRs.
pub(super) fn session_details(
    app: &App,
    x: &neil_storage::ActivityRow,
    local: bool,
    v: &mut Vec<Node<Root>>,
) {
    if local {
        v.extend(agent_facts(app, x));
    }
    v.push(gap());
    v.push(muted(
        "The session is not running here; its pane shows when it does.",
    ));
    v.extend(refs_block(app, x.id));
}

/// A title group (S2): its members, each with its state glyph.
fn title_details(app: &App, k: u64) -> Vec<Node<Root>> {
    let (r, _) = super::act_rows(app);
    let Some(super::rows::ARow::Title { label, members, .. }) =
        r.iter().find(|x| x.sel() == ASel::Title(k))
    else {
        return vec![muted("Gone")];
    };
    let mut v = vec![
        text(label.clone())
            .class("text-accent truncate shrink-0")
            .into(),
        muted(format!(
            "Title group: {} activities whose titles start alike",
            members.len()
        )),
        gap(),
    ];
    for &i in members {
        let x = &app.home.snap.acts[i];
        let b = super::status::badge(app, x);
        let g = b.cells.get(1).map_or(" ", |c| c.0);
        v.push(line(format!("{g} {}", x.title)));
    }
    v.push(gap());
    v.push(muted("l  open · h  close · Enter  open or close"));
    v
}

/// The `%` card, drawn from [`super::usage::card_lines`].
fn usage_card(app: &App) -> Vec<Node<Root>> {
    use super::usage::CardLine;
    let snap = &app.home.snap;
    let title = |id: &str| {
        snap.acts
            .iter()
            .find(|a| a.key == id)
            .map(|a| a.title.clone())
    };
    let lines = super::usage::card_lines(
        app.lanes.usage.view.as_deref(),
        &app.host.st.profile,
        0,
        &title,
    );
    let mut v: Vec<Node<Root>> = lines
        .into_iter()
        .map(|l| match l {
            CardLine::Title(t) => text(t).class("text-accent truncate shrink-0").into(),
            CardLine::Muted(t) => muted(t),
            CardLine::Fact(a, b) => fact(&a, b),
            CardLine::Gap => gap(),
        })
        .collect();
    v.push(gap());
    v.push(muted("%  or Esc closes this card"));
    v
}

/// The Tokens fact of a codex or gemini session: `1.2k (in 900, out 300)`, `—` when the
/// agent has no reader or its file is not found (yet).
fn agent_tokens(reads: bool, u: Option<&neil_core::ledger::agents::AgentUsage>) -> String {
    match u {
        Some(u) if reads && u.records > 0 => format!(
            "{} (in {}, out {})",
            super::usage::tokens(u.io()),
            super::usage::tokens(u.input),
            super::usage::tokens(u.output)
        ),
        _ => "—".into(),
    }
}

/// A local session's agent and, for opencode, its limits in words; staged attachments.
fn agent_facts(app: &App, x: &neil_storage::ActivityRow) -> Vec<Node<Root>> {
    let mut v = vec![];
    let Ok(id) = x.key.parse::<neil_core::SessionId>() else {
        return v;
    };
    let ag = app.home.snap.agent_of(x.id);
    if ag == neil_core::Agent::Claude {
        v.push(fact("Agent", "Claude Code"));
    } else {
        let row = neil_core::agents::spec(&app.host.cfg, ag);
        v.push(fact(
            "Agent",
            row.as_ref()
                .map_or(ag.as_str().to_string(), |r| r.label.clone()),
        ));
        v.push(muted("no prompt detection (may be waiting)"));
        v.push(muted(
            if row.as_ref().is_some_and(|r| !r.resume_id.is_empty()) {
                "resume: its session, else the latest of its folder"
            } else if row.as_ref().is_some_and(|r| r.can_resume()) {
                "resume: the latest session of its folder"
            } else {
                "resume not supported"
            },
        ));
        if ag != neil_core::Agent::Opencode {
            let reads = row.as_ref().is_some_and(|r| r.usage.reads_files());
            let u = app.lanes.agent_use.get(&x.id).and_then(|u| u.1.as_ref());
            v.push(fact("Tokens", agent_tokens(reads, u)));
        }
    }
    let n = crate::views::dialogs::attach::staged_count(app, &id);
    if n > 0 {
        v.push(fact(
            "Attached",
            format!("{n} staged, sent with your next Enter"),
        ));
    }
    v
}

/// A session's branches and their PRs, one line each (what the Activities lane nests).
fn refs_block(app: &App, a: neil_core::project::ActivityId) -> Vec<Node<Root>> {
    let Some(r) = app.lanes.refs.get(&a) else {
        return match app.lanes.refs_busy.contains(&a) {
            true => vec![gap(), muted("Reading branches…")],
            false => vec![],
        };
    };
    if r.rows.is_empty() {
        return vec![gap(), muted("No branches or PRs found.")];
    }
    let mut v = vec![gap(), muted("Branches and PRs")];
    for b in &r.rows {
        v.push(line(format!("⎇ {}", super::rows::branch_label(b))));
        for p in &b.prs {
            v.push(line(format!(
                "  #{} {} · {}",
                p.pr.number,
                p.pr.title,
                super::rows::pr_state(&p.state)
            )));
        }
    }
    v
}

/// A branch or PR row: everything known about it, and its keys.
fn ref_details(app: &App, sel: ASel) -> Vec<Node<Root>> {
    let Some((b, pr)) = super::rows::ref_of(&app.lanes.refs, sel) else {
        return vec![muted("Gone")];
    };
    let session = (sel.act())
        .and_then(|a| app.home.snap.acts.iter().find(|x| x.id == a))
        .map_or(String::new(), |x| x.title.clone());
    let sync = if b.sync.is_empty() {
        "not in a folder here"
    } else {
        b.sync.as_str()
    };
    let link = super::open::ref_link(app, sel).map(|l| l.url());
    let mut v = match pr {
        Some(p) => vec![
            text(format!("#{} {}", p.pr.number, p.pr.title))
                .class("text-accent truncate shrink-0")
                .into(),
            muted("Pull request"),
            gap(),
            fact("State", super::rows::pr_state(&p.state)),
            fact("Branch", &b.name),
        ],
        None => vec![
            text(b.name.clone())
                .class("text-accent truncate shrink-0")
                .into(),
            muted("Branch"),
            gap(),
            fact("Upstream", sync),
            fact("PRs", b.prs.len().to_string()),
        ],
    };
    v.push(fact("Repository", b.repo.as_deref().unwrap_or("—")));
    v.push(fact("Session", session));
    if let Ok(u) = link {
        v.push(fact("Link", u));
    }
    v.push(gap());
    v.push(muted("o  open on GitHub · c  copy branch name · .  menu"));
    v
}

/// A command watch: the command, how its newest run stands, then its live output (stdout,
/// `! `-marked stderr, the exit status of each run), scrollable; it follows the newest line
/// until scrolled up.
pub(super) fn watch_pane(app: &App, x: &neil_storage::ActivityRow) -> Vec<Node<Root>> {
    let snap = &app.home.snap;
    let rows = snap.log(x.id);
    let all: std::sync::Arc<[String]> = super::watchlog::lines(rows).into();
    let l = &app.lanes;
    // Follow the end, unless the user scrolled up and has not come back to it.
    let (top, h) = (l.dlist.top(), usize::from(l.dlist.rows()));
    if l.log_pinned.get() && h > 0 && top + h >= all.len() {
        l.log_pinned.set(false);
    }
    if !l.log_pinned.get() {
        l.dlist.scroll(i32::MAX / 2);
    }
    let body: Node<Root> = if all.is_empty() {
        muted("No output yet.")
    } else {
        Node::leaf(
            "grow",
            ScrollView {
                id: super::ID_D.into(),
                lines: all,
                state: l.dlist.clone(),
                moved: Root::Lanes(Msg::Scroll(Lane::Details, 0)),
            },
        )
    };
    let mut v = vec![line(format!("$ {}", x.title))];
    v.extend(status_facts(app, x));
    v.extend([
        muted(super::watchlog::status(rows, snap.now)),
        muted("j/k PgUp/PgDn scroll · End follows"),
        body,
    ]);
    v
}

/// A terminal activity's shell: the strip, then the terminal (or why there is none yet).
fn term_pane(app: &App, k: &crate::term::TermKey) -> Node<Root> {
    let (s, class) =
        crate::views::stage::session::strip(app, k, crate::views::stage::session::idle_hint(app));
    let body = match crate::term::view(app, k) {
        Some(n) => n,
        None if app.lanes.starting.contains(k) => muted("Starting the shell…"),
        None => muted("No shell running — press Enter to start one"),
    };
    col(
        "grow",
        [text(s).class(&format!("{class} h-1 truncate")).into(), body],
    )
}

/// The footer: the keys of what has the focus (the Details terminal, the menu, an edit, a
/// lane), most useful first and cut whole from the end; the shell's keys on the right.
pub fn footer(app: &App) -> Node<Root> {
    let l = &app.lanes;
    let keys: Vec<&[(&str, &str)]> = if app.term.focus.is_some() {
        // The terminal has every key but the prefix's.
        vec![hints::TERMINAL]
    } else if l.menu.is_some() {
        vec![hints::MENU]
    } else if l.find.is_some() {
        vec![hints::FIND]
    } else if l.picker.is_some()
        || l.local.is_some()
        || l.subs.is_some()
        || l.profiles.is_some()
        || l.ext.is_some()
        || l.grants.dialog.is_some()
        || l.handoff.card.is_some()
        || l.brief.is_some()
        || l.slack.is_some()
        || l.instances.card
    {
        // The modal shows its own keys.
        vec![]
    } else {
        match (&l.mode, l.focus) {
            _ if super::review::hints(app).is_some() => {
                super::review::hints(app).into_iter().collect()
            }
            (Mode::Name { .. }, _) => vec![hints::NAME],
            (Mode::Remind { .. }, _) => vec![hints::REMIND],
            (Mode::Delete(_), _) => vec![hints::DELETE],
            (Mode::Archive(_), _) => vec![hints::ARCHIVE],
            (Mode::Move(_), _) => vec![hints::MOVE],
            (Mode::MoveAct(_), _) => vec![hints::MOVE_ACT],
            (_, Lane::Projects) => vec![hints::PROJECTS],
            (_, Lane::Activities) => vec![hints::ACTIVITIES],
            (_, Lane::Details) => vec![hints::DETAILS],
        }
    };
    let left: Vec<Hint> = (keys.iter().flat_map(|k| k.iter()))
        .map(|(k, v)| {
            let h = Hint::new(*k, *v);
            if k.starts_with("Esc") { h.pinned() } else { h }
        })
        .collect();
    let strip = super::usage::strip(app, app.cols).map(|s| {
        let role = match s.level {
            Level::Hot => Role::Danger,
            Level::Warn => Role::Warning,
            Level::Quiet | Level::Grey => Role::Muted,
        };
        (s.text, role)
    });
    bar(left, strip, usize::from(app.cols))
}

/// The footer line: the focused keys (an `Esc` hint stays while it fits), the usage strip
/// (pinned, in its colour) and the shell's keys. `Ctrl+Q quit` is never the one cut; the
/// shell's keys take at most two fifths, the focused keys get what is left.
fn bar(left: Vec<Hint>, strip: Option<(String, Role)>, cols: usize) -> Node<Root> {
    let mut segs: Vec<Seg> = Vec::new();
    let has_strip = strip.is_some();
    if let Some((text, role)) = strip {
        segs.push(Seg::new(text).pinned().fg(role));
    }
    let n = hints::ALWAYS.len();
    for (i, (k, v)) in hints::ALWAYS.iter().enumerate() {
        let mut g = Seg::new(format!("{k} {v}")).group("always");
        if i == n - 1 {
            g = g.pinned();
        }
        if i == 0 && has_strip {
            g = g.gap_before("  ");
        }
        segs.push(g);
    }
    Statusline::hints(left)
        .segs(segs)
        .separator(" · ")
        .lead_gap(1)
        .max_group("always", cols * 2 / 5)
        .class("text-muted px-1")
        .into()
}

/// What draws over the lanes: the new-local-session flow or the add-activity picker.
pub fn overlay(app: &App) -> Option<Node<Root>> {
    // V3: help opened from a modal (F1) is drawn alone; the modal comes back when it closes.
    if app.host.st.stage_vm.layer == Some(neil_ui::stage::answer::Layer::Help) {
        return None;
    }
    (super::menu::view(app))
        .or_else(|| super::instances::view(app))
        .or_else(|| super::subs::view(app))
        .or_else(|| super::profiles::view(app))
        .or_else(|| super::commands::view(app))
        .or_else(|| super::grants::view(app))
        .or_else(|| super::handoff::view(app))
        .or_else(|| super::kinds::note::view(app))
        .or_else(|| super::kinds::brief::view(app))
        .or_else(|| super::kinds::slack::view(app))
        .or_else(|| super::local::view(app))
        .or_else(|| super::kinds::ext::view(app))
        .or_else(|| picker::view(app))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shell's keys keep `Ctrl+Q quit` however narrow the terminal is (80 columns give
    /// them 32 cells; the probe waits for the words).
    #[test]
    fn the_shell_keys_keep_quit_at_every_width() {
        let line = |cols: u16| {
            let n: Node<Root> = bar(Vec::new(), None, usize::from(cols));
            cascivo_tui::prelude::render_to_string(&n, cols, 1).unwrap()
        };
        for w in [80u16, 100, 120, 200] {
            let s = line(w);
            let keys = s.trim();
            assert!(
                keys.ends_with("Ctrl+Q quit") && keys.chars().count() <= usize::from(w) * 2 / 5,
                "{w}: {s}"
            );
        }
        assert!(line(200).ends_with("Ctrl+K menu · ? help · Tab lane · Ctrl+Q quit"));
        assert!(line(80).ends_with("Ctrl+K menu · Ctrl+Q quit"));
    }

    #[test]
    fn agent_tokens_show_in_and_out_or_a_dash() {
        use neil_core::ledger::agents::AgentUsage;
        let u = AgentUsage {
            input: 1200,
            output: 300,
            records: 1,
            ..Default::default()
        };
        let s = agent_tokens(true, Some(&u));
        assert!(
            s.starts_with("1.5k") && s.contains("in 1.2k") && s.contains("out 300"),
            "{s}"
        );
        assert_eq!(agent_tokens(true, None), "—");
        assert_eq!(agent_tokens(false, Some(&u)), "—");
        let none = AgentUsage::default();
        assert_eq!(agent_tokens(true, Some(&none)), "—");
    }
}
