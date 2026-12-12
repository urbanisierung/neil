//! Catch-up (docs/design/tui/11-strategy-r2.md S2, key `w`): a card in Details with what
//! changed since the lanes last had focus, `✓ done 3 · ✗ failed 1 · ? waiting 2 · ● merged 1`,
//! one line per activity; `Enter` jumps to it, `Esc` closes. It opens by itself once when
//! the terminal comes back after [`AWAY_S`] or more without focus (`ui.catch_up = false`
//! switches that off) and never when nothing changed.
//!
//! "Changed" compares each activity's state class now with the one it had when focus was
//! lost (or when the lanes first loaded): memory only, no event store and no model call.
//!
//! Also the kept fold state of title groups: read and written off the loop
//! ([`neil_ui::title_group::load`], [`save`]).

use super::find::{self, Target};
use super::rows::{ARow, ASel};
use super::{Mode, Msg as LMsg, root};
use crate::App;
use crate::rt::Fx;
use crate::ui::{Node, text};
use crate::views::status::Badge;
use crate::{Msg as Root, views::lanes::status};
use neil_core::project::ActivityId;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::{BTreeMap, BTreeSet};

/// Seconds without focus after which the card opens by itself.
pub const AWAY_S: i64 = 600;

/// What an activity's change is about, in the card's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Done,
    Failed,
    Waiting,
    Merged,
}

impl Class {
    pub fn glyph(self) -> &'static str {
        match self {
            Class::Done => "✓",
            Class::Failed => "✗",
            Class::Waiting => "?",
            Class::Merged => "●",
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Class::Done => "done",
            Class::Failed => "failed",
            Class::Waiting => "waiting",
            Class::Merged => "merged",
        }
    }
    /// The letter the kept file uses ([`neil_ui::catchup_keep`]).
    pub fn letter(self) -> char {
        match self {
            Class::Done => 'd',
            Class::Failed => 'f',
            Class::Waiting => 'w',
            Class::Merged => 'm',
        }
    }
    fn of_letter(c: char) -> Option<Class> {
        [Class::Done, Class::Failed, Class::Waiting, Class::Merged]
            .into_iter()
            .find(|x| x.letter() == c)
    }
    fn class(self) -> &'static str {
        match self {
            Class::Done => "text-success truncate shrink-0",
            Class::Failed => "text-danger truncate shrink-0",
            Class::Waiting => "text-warning truncate shrink-0",
            Class::Merged => "text-accent truncate shrink-0",
        }
    }
}

/// The class of a status badge (`None`: nothing to catch up on, e.g. working or idle).
pub fn class(b: &Badge) -> Option<Class> {
    let g = b.cells.get(1)?.0;
    // A PR's cell 2 is its CI.
    let ci_fail = b.cells.len() > 3 && b.cells[2].0 == "✗";
    Some(match g {
        "●" => Class::Merged,
        "✗" => Class::Failed,
        _ if ci_fail => Class::Failed,
        "✓" => Class::Done,
        "?" | "‼" | "‖" => Class::Waiting,
        _ if b.needs => Class::Waiting,
        _ => return None,
    })
}

/// The open card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// What it compares against: when focus was lost (unix seconds).
    pub since: i64,
    pub items: Vec<(Class, ActivityId)>,
    pub sel: usize,
}

#[derive(Debug, Default)]
pub struct State {
    /// `last_focus_at`: when the lanes last lost focus, or first loaded (unix seconds).
    pub since: Option<i64>,
    /// How each activity stood then.
    pub before: BTreeMap<ActivityId, Option<Class>>,
    /// Focus is lost and not back yet.
    pub away: bool,
    pub card: Option<Card>,
    /// `ui.catch_up = false` (tests; the app reads the config).
    pub off: bool,
    /// What the last run kept, read off the loop and not applied yet.
    pub kept: Option<neil_ui::catchup_keep::Kept>,
    /// The kept state was applied (or there was none): later reloads only baseline.
    pub restored: bool,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// `w`.
    Open,
    Close,
    Move(i32),
    /// `Enter`: jump to the selected line's activity.
    Go,
    /// The kept open title groups were read.
    Loaded(BTreeSet<u64>),
    /// What the last run kept (`None`: nothing).
    Kept(Option<neil_ui::catchup_keep::Kept>),
    /// The folded title groups of the Left column were read.
    LeftLoaded(BTreeSet<u64>),
    /// The Left column folded or opened a title group: keep the folds (off the loop).
    LeftSave,
}

/// The message the Left column sends when a title group folds or opens.
pub fn left_save() -> Root {
    wrap(Msg::LeftSave)
}

fn wrap(m: Msg) -> Root {
    root(LMsg::CatchUp(m))
}

fn now_s(app: &App) -> i64 {
    app.now_ms() / 1000
}

/// The automatic opening is on (`ui.catch_up`, default on).
pub fn enabled(app: &App) -> bool {
    !app.lanes.catchup.off && (app.jobs.as_ref()).is_none_or(|j| j.handle().cfg.ui.catch_up)
}

fn states(app: &App) -> BTreeMap<ActivityId, Option<Class>> {
    (app.home.snap.acts.iter())
        .map(|a| (a.id, class(&status::badge(app, a))))
        .collect()
}

/// What changed since `before`: activities whose class is set now and was not the same
/// then, grouped by class, in their order.
pub fn changes(app: &App) -> Vec<(Class, ActivityId)> {
    let before = &app.lanes.catchup.before;
    let mut v: Vec<(Class, ActivityId)> = (app.home.snap.acts.iter())
        .filter_map(|a| {
            let c = class(&status::badge(app, a))?;
            (before.get(&a.id) != Some(&Some(c))).then_some((c, a.id))
        })
        .collect();
    v.sort_by_key(|x| x.0);
    v
}

/// The summary line: `✓ done 3 · ✗ failed 1 · ? waiting 2 · ● merged 1`.
pub fn summary(items: &[(Class, ActivityId)]) -> String {
    let mut n: BTreeMap<Class, usize> = BTreeMap::new();
    for (c, _) in items {
        *n.entry(*c).or_default() += 1;
    }
    (n.iter())
        .map(|(c, n)| format!("{} {} {n}", c.glyph(), c.word()))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The first comparison point: the states when the lanes first loaded (a reload calls it).
pub fn baseline(app: &mut App) {
    restore(app);
    if app.lanes.catchup.since.is_none() && app.home.loaded {
        let (b, now) = (states(app), now_s(app));
        let c = &mut app.lanes.catchup;
        c.before = b;
        c.since = Some(now);
    }
}

/// Takes what the last run kept as the comparison point, once the lanes have loaded: what
/// changed while Neil was closed shows in the card, which opens by itself when the time
/// away was long (as after a focus loss). Then the current states are kept, so the next
/// start compares with this one.
fn restore(app: &mut App) {
    if app.lanes.catchup.restored || !app.home.loaded {
        return;
    }
    let Some(k) = app.lanes.catchup.kept.take() else {
        return;
    };
    let now = now_s(app);
    let c = &mut app.lanes.catchup;
    c.restored = true;
    c.before = (k.before.iter())
        .map(|(id, l)| (*id, l.and_then(Class::of_letter)))
        .collect();
    c.since = Some(k.since);
    if now - k.since >= AWAY_S && c.card.is_none() && enabled(app) {
        open(app, true);
    }
    keep(app, now, &states(app));
}

/// Keeps `before`, stamped `since` (a job; nothing without a job runner).
fn keep(app: &App, since: i64, before: &BTreeMap<ActivityId, Option<Class>>) {
    let (Some(j), Some(d)) = (app.jobs.as_ref(), dir(app)) else {
        return;
    };
    let k = neil_ui::catchup_keep::Kept {
        since,
        before: before
            .iter()
            .map(|(id, c)| (*id, c.map(Class::letter)))
            .collect(),
    };
    j.run(move |_| {
        let _ = neil_ui::catchup_keep::save(&d, &k);
    });
}

/// The terminal lost (`false`) or got back (`true`) focus at `now` (unix seconds).
pub fn focus(app: &mut App, gained: bool, now: i64) {
    if !app.lanes.on {
        return;
    }
    if !gained {
        let b = states(app);
        let c = &mut app.lanes.catchup;
        c.before = b;
        c.since = Some(now);
        c.away = true;
        keep(app, now, &app.lanes.catchup.before);
        return;
    }
    let c = &app.lanes.catchup;
    let long = c.since.is_some_and(|s| now - s >= AWAY_S);
    if c.away && long && c.card.is_none() && enabled(app) {
        open(app, true);
    }
    app.lanes.catchup.away = false;
}

/// Opens the card; when nothing changed it stays closed (`auto`: silently).
fn open(app: &mut App, auto: bool) {
    let items = changes(app);
    let now = now_s(app);
    let since = app.lanes.catchup.since.unwrap_or(now);
    if items.is_empty() {
        if !auto {
            app.lanes.status = format!(
                "Nothing changed since {} ago",
                super::watchlog::ago(now - since)
            );
        }
        return;
    }
    app.lanes.catchup.card = Some(Card {
        since,
        items,
        sel: 0,
    });
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Open => open(app, false),
        Msg::Close => app.lanes.catchup.card = None,
        Msg::Move(d) => {
            if let Some(c) = app.lanes.catchup.card.as_mut() {
                let n = c.items.len() as i64;
                c.sel = (c.sel as i64 + i64::from(d)).clamp(0, (n - 1).max(0)) as usize;
            }
        }
        Msg::Go => {
            let Some(c) = app.lanes.catchup.card.take() else {
                return;
            };
            if let Some((_, a)) = c.items.get(c.sel) {
                find::jump(app, Target::Act(*a), fx);
            }
        }
        Msg::Loaded(set) => {
            app.lanes.open_titles.extend(set);
        }
        Msg::LeftLoaded(set) => crate::views::left::set_folded_titles(app, set),
        Msg::LeftSave => save_left(app),
        Msg::Kept(k) => {
            // A first run, or an unreadable file: nothing to compare with.
            app.lanes.catchup.restored = k.is_none();
            app.lanes.catchup.kept = k;
            restore(app);
        }
    }
}

/// The keys of the card while it is open (`j`/`k` move, `Enter` jumps, `Esc`/`w` close),
/// and `w` that opens it. `None`: not ours.
pub fn key(app: &App, k: &KeyEvent) -> Option<Option<Root>> {
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
    {
        return None;
    }
    let l = &app.lanes;
    if l.mode != Mode::Normal || l.menu.is_some() || app.term.focus.is_some() {
        return None;
    }
    if l.catchup.card.is_some() {
        let m = match k.code {
            KeyCode::Esc | KeyCode::Char('w') => Msg::Close,
            KeyCode::Down | KeyCode::Char('j') => Msg::Move(1),
            KeyCode::Up | KeyCode::Char('k') => Msg::Move(-1),
            KeyCode::Enter => Msg::Go,
            _ => return None,
        };
        return Some(Some(wrap(m)));
    }
    (k.code == KeyCode::Char('w')).then(|| Some(wrap(Msg::Open)))
}

/// The card, drawn in Details while it is open.
pub fn card(app: &App) -> Option<Vec<Node<Root>>> {
    let c = app.lanes.catchup.card.as_ref()?;
    let snap = &app.home.snap;
    let ago = super::watchlog::ago(now_s(app) - c.since);
    let mut v: Vec<Node<Root>> = vec![
        text("Catch-up".to_string())
            .class("text-accent bold truncate shrink-0")
            .into(),
        text(format!("What changed in the last {ago}"))
            .class("text-muted truncate shrink-0")
            .into(),
        text(String::new()).class("h-1 shrink-0").into(),
        text(summary(&c.items))
            .class("bold truncate shrink-0")
            .into(),
        text(String::new()).class("h-1 shrink-0").into(),
    ];
    for (i, (cl, a)) in c.items.iter().enumerate() {
        let title = (snap.acts.iter())
            .find(|x| x.id == *a)
            .map_or("Gone", |x| x.title.as_str());
        let mark = if i == c.sel { "›" } else { " " };
        let class = if i == c.sel {
            "bold truncate shrink-0"
        } else {
            cl.class()
        };
        v.push(
            text(format!("{mark} {} {title}", cl.glyph()))
                .class(class)
                .into(),
        );
    }
    v.push(text(String::new()).class("h-1 shrink-0").into());
    v.push(
        text("j/k move · Enter jump · Esc close".to_string())
            .class("text-muted truncate shrink-0")
            .into(),
    );
    Some(v)
}

/// Opens (`true`) or closes title group `k`; a closed group takes the selection of a member
/// it hides. The new state is kept (off the loop).
pub fn fold_title(app: &mut App, k: u64, open: bool) {
    if open {
        app.lanes.open_titles.insert(k);
    } else {
        app.lanes.open_titles.remove(&k);
        let (r, _) = super::act_rows(app);
        if !r.iter().any(|x| Some(x.sel()) == app.lanes.act) {
            app.lanes.act = Some(ASel::Title(k));
        }
    }
    save(app);
}

/// Opens the title group of activity `a` (Find and `g` reach a member of a closed group).
pub fn reveal(app: &mut App, p: neil_core::project::ProjectId, a: ActivityId) {
    let Some(x) = app.home.snap.acts.iter().find(|x| x.id == a) else {
        return;
    };
    if let Some(k) = super::rows::title_key(p, x)
        && !app.lanes.open_titles.contains(&k)
        && grouped(app, p, k)
    {
        app.lanes.open_titles.insert(k);
        save(app);
    }
}

/// Whether project `p` shows title group `k` (closed).
fn grouped(app: &App, p: neil_core::project::ProjectId, k: u64) -> bool {
    let none = BTreeSet::new();
    super::rows::activities(
        &app.home.snap,
        p,
        &none,
        &none,
        &BTreeSet::new(),
        &|_| false,
        &Default::default(),
    )
    .iter()
    .any(|r| matches!(r, ARow::Title { key, .. } if *key == k))
}

fn dir(app: &App) -> Option<std::path::PathBuf> {
    app.jobs.as_ref()?.handle().prefs_dir.clone()
}

/// Reads the kept open title groups (a job; nothing without a job runner).
pub fn load(app: &App) {
    let (Some(j), Some(d)) = (app.jobs.as_ref(), dir(app)) else {
        return;
    };
    j.run(move |send| {
        send(wrap(Msg::Loaded(neil_ui::title_group::load(&d))));
        send(wrap(Msg::LeftLoaded(neil_ui::title_group::load_left(&d))));
        send(wrap(Msg::Kept(neil_ui::catchup_keep::load(&d))));
    });
}

/// Writes the open title groups (a job; nothing without a job runner).
pub fn save(app: &App) {
    let (Some(j), Some(d)) = (app.jobs.as_ref(), dir(app)) else {
        return;
    };
    let set = app.lanes.open_titles.clone();
    j.run(move |_| {
        let _ = neil_ui::title_group::save(&d, &set);
    });
}

/// Writes the folded title groups of the Left column (a job; nothing without a job runner).
fn save_left(app: &App) {
    let (Some(j), Some(d)) = (app.jobs.as_ref(), dir(app)) else {
        return;
    };
    let set = crate::views::left::folded_titles(app);
    j.run(move |_| {
        let _ = neil_ui::title_group::save_left(&d, &set);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Role;

    fn b(cells: &[&'static str], needs: bool) -> Badge {
        Badge {
            cells: cells.iter().map(|c| (*c, Role::Muted)).collect(),
            needs,
            ..Badge::default()
        }
    }

    #[test]
    fn classes_of_badges() {
        assert_eq!(class(&b(&[" ", "✓", " "], false)), Some(Class::Done));
        assert_eq!(class(&b(&["!", "✗"], true)), Some(Class::Failed));
        assert_eq!(class(&b(&["!", "?", " "], true)), Some(Class::Waiting));
        assert_eq!(
            class(&b(&[" ", "●", "·", "·", "·", " "], false)),
            Some(Class::Merged)
        );
        assert_eq!(
            class(&b(&["!", "○", "✗", "↺", "≠", " "], true)),
            Some(Class::Failed)
        );
        assert_eq!(
            class(&b(&["!", "○", "✓", "✔", "=", " "], true)),
            Some(Class::Waiting)
        );
        assert_eq!(class(&b(&[" ", "▶", " "], false)), None);
        assert_eq!(class(&Badge::default()), None);
    }

    #[test]
    fn summary_counts_by_class() {
        let v = [
            (Class::Done, 1),
            (Class::Done, 2),
            (Class::Failed, 3),
            (Class::Merged, 4),
        ];
        assert_eq!(summary(&v), "✓ done 2 · ✗ failed 1 · ● merged 1");
    }
}
