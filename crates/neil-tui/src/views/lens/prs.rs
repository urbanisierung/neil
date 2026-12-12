//! PRs lens and the plumbing of the pull-request pane (3.2).
//!
//! All logic is `neil-ui`'s: the rows, groups and marks are the PRs view's (`views::prs`,
//! `views::screen`), the keys and gates are the stage reducer's (`stage::hub_lens`,
//! `stage::pr_pane`). This file paints the rows, loads the data off the loop thread and
//! holds the one guard of the TUI: an approval leaves only at the head commit the person
//! confirmed ([`guard`]).
//!
//! Data: `AppHandle::hub` (`HubHooks::load` for the list, `pr_detail` for the pane, `pr_write`
//! for the confirmed write) is called on the runtime ([`Jobs`]); the answers come back as
//! [`Msg`]. Nothing here reads a token or calls GitHub on the loop thread.

use super::Msg as LensMsg;
use super::host::{Host, ID, In};
use crate::app::Jobs;
use crate::ui::vlist::VList;
use crate::ui::{Node, RenderCx, Role, col, text};
use crate::views::status::{self, Badge};
use crate::{App, Msg as RootMsg};
use neil_core::pr_detail::PrDetail;
use neil_ui::stage::pane::{ActionRow, PaneVm, StageScreen};
use neil_ui::stage::pr_pane::{self, LensRead};
use neil_ui::stage::{self, LensId, ObjectRef};
use neil_ui::views::{self, ViewData, list::RowView, prs};
use neil_ui::{Action, Cmd, Keymap, Toast, registry::ViewId};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use std::collections::BTreeSet;
use std::rc::Rc;

/// What the loads and writes answer with.
#[derive(Clone, Debug)]
pub enum Msg {
    /// `HubHooks::load(Prs)`: the list data.
    Loaded(Box<prs::Data>),
    /// `HubHooks::pr_detail`: one pull request; `poll` is the `Data::now` it was asked under.
    Detail {
        id: String,
        read: Box<Result<PrDetail, String>>,
        poll: i64,
    },
}

/// The pages the host keeps for the lens and the pane (made after an event or a read, never
/// for a frame; H3).
#[derive(Default)]
pub struct Cache {
    /// Columns of the screen.
    pub cols: u16,
    /// Reads in flight.
    pub asked: BTreeSet<String>,
    /// The first load of the list was asked.
    pub requested: bool,
    /// The PRs view as the lens shows it.
    pub screen: Option<Rc<views::Screen>>,
    /// The action row and the confirm words of the lens.
    pub bar: Option<ActionRow>,
    pub confirm: Option<String>,
    /// The pane in focus, when it is a pull request.
    pub pane: Option<Rc<PaneVm>>,
    keymap: Option<Rc<Keymap>>,
}

fn short(s: &str) -> String {
    s.chars().take(7).collect()
}

/// The head the watch shows now for `repo#n`.
fn head_now(d: &prs::Data, repo: &str, n: u64) -> Option<String> {
    (d.watched.iter())
        .find(|w| w.repo == repo && w.number == n)
        .map(|w| w.head_sha.clone())
}

impl Host {
    /// The pull request in the pane in focus (no lens open).
    pub fn pr_id(&self) -> Option<String> {
        if self.lens().is_some() {
            return None;
        }
        match self.st.stage_vm.pane().map(|p| &p.object) {
            Some(ObjectRef::Pr(id)) => Some(id.clone()),
            _ => None,
        }
    }

    /// The pull request under the cursor of the PRs lens (`owner/name#N`).
    pub fn selected_pr(&self) -> Option<String> {
        prs::selected_pr(&self.st).map(|(r, n)| format!("{r}#{n}"))
    }

    /// A confirm is open on the pane in focus.
    pub fn confirm_open(&self) -> bool {
        (self.st.stage_vm.pane()).is_some_and(|p| p.input.confirm.is_some())
    }

    /// Opens the pane of pull request `id` (the lens stays under it; `Esc` goes back).
    pub fn open_pr(&mut self, id: &str) {
        stage::open(&mut self.st, ObjectRef::Pr(id.to_string()));
        self.remake();
    }

    /// Fresh data of the PRs view (a load): the queue's outside items follow it.
    pub fn set_prs(&mut self, d: prs::Data) {
        self.st.hub.set(ViewData::Prs(d));
        stage::pr_items::feed(&mut self.st);
        stage::queue::refresh(&mut self.st, &self.views, self.now);
        self.remake();
    }

    /// What the window read of pull request `id`; `poll` is the `Data::now` it was asked at.
    pub fn set_pr_detail(&mut self, id: &str, read: Result<PrDetail, String>, poll: i64) {
        self.prs.asked.remove(id);
        self.st.stage_vm.pr.finish(id, read, poll);
        pr_pane::arrived(&mut self.st);
        self.remake();
    }
}

/// Makes the lens page and the pane view-model again (called by [`Host::remake`]).
pub fn remake(h: &mut Host) {
    h.prs.screen = None;
    h.prs.bar = None;
    h.prs.confirm = None;
    h.prs.pane = None;
    let px = f32::from(h.prs.cols.max(80)) * 8.0;
    if h.lens() == Some(LensId::PullRequests) {
        let km = h
            .prs
            .keymap
            .get_or_insert_with(|| Rc::new(Keymap::defaults()))
            .clone();
        h.prs.screen = Some(Rc::new(views::screen(&h.st, ViewId::Prs, &km)));
        h.prs.bar = Some(h.read(|st, ctx| stage::pane::hub_lens_row(st, ctx, px)));
        h.prs.confirm = h.read(stage::commit::confirm_text);
        h.list.follow();
    } else if h.pr_id().is_some() {
        let now = h.now;
        let s = h.read(|st, ctx| stage::pane::screen(st, ctx, px, now));
        if let Some(StageScreen::Pane(p)) = s
            && p.pr.is_some()
        {
            h.prs.pane = Some(Rc::new(*p));
        }
    }
}

/// Without the kitty protocol `Ctrl+Enter` is `Enter`, which only closes a confirm (T2).
/// While a confirm is open `Ctrl+J` (a C0 byte every terminal sends) is `Ctrl+Enter`, a
/// silent alias of the commit key `Ctrl+S` (E1), which the confirm scope binds itself.
pub fn legacy_accept(h: &Host, k: &KeyEvent) -> KeyEvent {
    let plain_ctrl = k.modifiers == KeyModifiers::CONTROL;
    if plain_ctrl && k.code == KeyCode::Char('j') && h.confirm_open() {
        return KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL);
    }
    *k
}

/// The one guard on what leaves: an approval or an auto-merge is sent at the head commit
/// the person saw. When the head moved after the confirm nothing is sent; the pane says so
/// (`approve_refused_moved`) and `Shift+A` asks again at the head now.
pub fn guard(h: &mut Host, cmds: Vec<Cmd>) -> Vec<Cmd> {
    let mut out = Vec::with_capacity(cmds.len());
    for c in cmds {
        match &c {
            Cmd::ApprovePrs(items, _) => {
                let d = &h.st.hub.data.prs;
                let moved = items.iter().find_map(|t| {
                    let now = head_now(d, &t.repo, t.number)?;
                    (now != t.head)
                        .then(|| (format!("{}#{}", t.repo, t.number), t.head.clone(), now))
                });
                if let Some((id, was, now)) = moved {
                    pr_pane::approve_refused_moved(&mut h.st, &id, &was, &now);
                    h.st.toast = Some(Toast::warn(
                        "Not approved: the head moved. Nothing was sent.",
                    ));
                    h.remake();
                    continue;
                }
            }
            Cmd::AutoMergePr(t) => {
                let d = &h.st.hub.data.prs;
                if head_now(d, &t.repo, t.number).is_some_and(|now| now != t.head) {
                    h.st.toast = Some(Toast::warn(format!(
                        "Auto-merge not turned on: the head moved from {}. Nothing was sent.",
                        short(&t.head)
                    )));
                    h.remake();
                    continue;
                }
            }
            _ => {}
        }
        out.push(c);
    }
    out
}

/// A click on row `item` of the lens: the cursor goes there; a double click opens the
/// pull request. It never writes: the only way to a write is the confirm's `Ctrl+Enter`.
pub fn click(h: &mut Host, item: usize, count: u8) -> Vec<Cmd> {
    let Some(sc) = h.prs.screen.clone() else {
        return vec![];
    };
    let Some(at) = sc.rows.iter().position(|r| r.selected) else {
        return vec![];
    };
    if item != at {
        let by = item as i32 - at as i32;
        return h.action(Action::SelectBy(by));
    }
    if count >= 2 {
        open_selected(h);
    }
    vec![]
}

/// The keys of the PRs lens the reducer's stage scope has no chord for: `Enter` opens the
/// pane of the row; `Space` marks it and `Alt+A` approves the marked ones (the view's own
/// acts, `prs::Act`, with the view's own gate and confirm). `None`: not one of them.
pub fn key(h: &mut Host, ev: &KeyEvent) -> Option<Vec<Cmd>> {
    if !own_key(h, ev) {
        return None;
    }
    let act = match (ev.code, ev.modifiers) {
        (KeyCode::Enter, _) => {
            return open_selected(h).then(Vec::new);
        }
        (KeyCode::Char(' '), _) => prs::Act::ToggleMark,
        _ => prs::Act::ApproveSelected,
    };
    h.st.toast = None;
    let cmds = h.action(Action::Prs(act));
    // The view's own confirm (classic's `Mode::Confirm`) becomes the stage's confirm, as
    // the stage reducer does for the keys it binds (`hub_lens::settle`).
    if let neil_ui::Mode::Confirm(c) = std::mem::replace(&mut h.st.mode, neil_ui::Mode::Normal) {
        let confirm = match c.kind {
            neil_ui::ConfirmKind::ApprovePrs(i, s) => Some(stage::Confirm::ApprovePrs(i, s)),
            neil_ui::ConfirmKind::AutoMergePr(t) => Some(stage::Confirm::AutoMergePr(t)),
            _ => None,
        };
        let vm = &mut h.st.stage_vm;
        if let (Some(c), Some(p)) = (confirm, vm.panes.get_mut(vm.focus)) {
            p.input.confirm = Some(c);
        }
        h.remake();
    }
    Some(cmds)
}

/// Whether `ev` is one of [`key`]'s and the lens is free to take it (no layer, confirm or
/// field in edit).
pub fn own_key(h: &Host, ev: &KeyEvent) -> bool {
    let free = h.lens() == Some(LensId::PullRequests)
        && h.st.stage_vm.layer.is_none()
        && !h.confirm_open()
        && matches!(h.st.mode, neil_ui::Mode::Normal);
    let ours = match (ev.code, ev.modifiers) {
        (KeyCode::Enter | KeyCode::Char(' '), m) => m.is_empty(),
        (KeyCode::Char('a'), m) => m == KeyModifiers::ALT,
        _ => false,
    };
    free && ours
}

/// `Enter` on a pull request row opens its pane. `true`: it did.
pub fn open_selected(h: &mut Host) -> bool {
    let Some(id) = h.selected_pr() else {
        return false;
    };
    h.open_pr(&id);
    true
}

// ---------------------------------------------------------------------------------------
// Jobs: off the loop thread
// ---------------------------------------------------------------------------------------

impl Jobs {
    /// Reads the PRs view's data (`HubHooks::load`) on a blocking thread.
    pub fn load_prs(&self) {
        let Some(hub) = self.h.hub.clone() else {
            return;
        };
        let w = self.wake.clone();
        self.h.rt.spawn_blocking(neil_core::task::blocking(move || {
            if let Some(ViewData::Prs(d)) = (hub.load)(ViewId::Prs) {
                w.send(RootMsg::Lens(LensMsg::Prs(Msg::Loaded(Box::new(d)))));
            }
        }));
    }

    fn read_pr(&self, id: String, poll: i64) {
        let hub = self.h.hub.clone();
        let (w, rt) = (self.wake.clone(), self.h.rt.clone());
        let hook = hub.and_then(|x| x.pr_detail.clone());
        let Some((repo, n)) = pr_pane::split_id(&id).map(|(r, n)| (r.to_string(), n)) else {
            return;
        };
        rt.spawn(neil_core::task::boxed(async move {
            let read = match hook {
                Some(f) => f(repo, n).await,
                None => Err("no GitHub read here".into()),
            };
            w.send(RootMsg::Lens(LensMsg::Prs(Msg::Detail {
                id,
                read: Box::new(read),
                poll,
            })));
        }));
    }

    /// The Cmds of the PRs view: the confirmed write (`HubHooks::pr_write`, after the confirm
    /// and the head guard) and the reload. Returns the Cmd when it is not one of them.
    pub fn run_pr(&self, cmd: Cmd) -> Option<Cmd> {
        let Some(hub) = self.h.hub.clone() else {
            return Some(cmd);
        };
        let write = match cmd {
            Cmd::ReloadView(ViewId::Prs) => {
                self.load_prs();
                return None;
            }
            Cmd::ApprovePrs(v, _) => prs::PrWrite::Approve(v),
            Cmd::AutoMergePr(t) => prs::PrWrite::AutoMerge(t),
            other => return Some(other),
        };
        let (w, j) = (self.wake.clone(), self.clone());
        let task = self.h.rt.spawn((hub.pr_write)(write));
        self.h.rt.spawn(neil_core::task::boxed(async move {
            let t = match task.await {
                Ok(Ok(m)) => Toast::ok(m),
                Ok(Err(e)) => Toast::warn(e),
                Err(_) => Toast::error("The GitHub write did not finish"),
            };
            w.send(RootMsg::Lens(LensMsg::Done(Some(t))));
            j.load_prs();
        }));
        None
    }
}

pub fn update(app: &mut App, m: Msg) {
    match m {
        Msg::Loaded(d) => app.host.set_prs(*d),
        Msg::Detail { id, read, poll } => app.host.set_pr_detail(&id, *read, poll),
    }
}

/// After every message: the reads the reducer wants now (the pane on the stage and the next
/// item; the lens's selected row), each once, and the first load when the lens opens. Cheap
/// lookups, no I/O on the loop.
pub fn pump(app: &mut App) {
    let Some(j) = app.jobs.clone() else {
        return;
    };
    let host = &mut app.host;
    if host.lens() == Some(LensId::PullRequests) && !host.prs.requested {
        host.prs.requested = true;
        j.load_prs();
    }
    let mut want = pr_pane::wants(&host.st, &host.prs.asked);
    want.extend(pr_pane::lens_wants(&host.st, &host.prs.asked));
    let poll = host.st.hub.data.prs.now;
    for id in want {
        if host.prs.asked.insert(id.clone()) {
            j.read_pr(id, poll);
        }
    }
}

// ---------------------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------------------

fn paint(r: &RowView, badge: &Badge, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool) {
    let st = cx.style();
    let dim = if sel {
        st
    } else {
        st.fg(cx.theme.color(Role::Muted))
    };
    let w = usize::from(a.width);
    if r.row.header {
        let g = if r.folded { "▸ " } else { "▾ " };
        let x = b.set_stringn(a.x, a.y, g, 2, dim).0;
        b.set_stringn(
            x,
            a.y,
            &r.row.text,
            w.saturating_sub(2),
            st.add_modifier(ratatui::style::Modifier::BOLD),
        );
        return;
    }
    let ind = if r.row.group.is_some() { 2 } else { 0 };
    let detail_w = if w > 78 {
        r.row.detail.chars().count().min(w / 3)
    } else {
        0
    };
    let tw = w.saturating_sub(ind + detail_w + usize::from(detail_w > 0));
    // The state column of the lanes (`views::status`), in place of the row's own glyph:
    // state, CI, review, merge. A leading `[x] ` (marked) stays first.
    let (mark, rest) = match r.row.text.strip_prefix("[x] ") {
        Some(t) => ("[x] ", t),
        None => ("", r.row.text.as_str()),
    };
    let rest = rest.split_once(' ').map_or(rest, |(_, t)| t);
    let mut x = a.x + ind as u16;
    let end = a.x + tw as u16;
    x = b.set_stringn(x, a.y, mark, 4, st).0;
    for (g, t) in badge.cells.iter().skip(1).take(4) {
        if x >= end {
            break;
        }
        let cs = if sel { st } else { st.fg(cx.theme.color(*t)) };
        x = b.set_stringn(x, a.y, g, 1, cs).0;
    }
    x += 1;
    b.set_stringn(x, a.y, rest, usize::from(end.saturating_sub(x)), st);
    if detail_w > 0 {
        let x = a.x + a.width - detail_w as u16;
        b.set_stringn(x, a.y, &r.row.detail, detail_w, dim);
    }
}

fn line(s: String, class: &str) -> Node<RootMsg> {
    Node::from(text(s).class(class))
}

fn peek(host: &Host, sc: &views::Screen) -> Vec<String> {
    let mut v: Vec<String> = sc.detail.iter().take(3).map(|l| format!(" {l}")).collect();
    if let Some(id) = host.selected_pr() {
        let checks = match pr_pane::lens_read(&host.st, &id) {
            LensRead::Reading => "checks: reading…".to_string(),
            LensRead::Failed(why) => format!("checks: could not read — {why}"),
            LensRead::Known(d) => format!(
                "checks: {} · {} files",
                pr_pane::checks_words(&d.checks),
                d.files.len()
            ),
        };
        v.push(format!(" {checks}"));
    }
    v
}

/// The lens as a Stage content: the view's head, the groups and rows with their marks, the
/// peek of the selected pull request, the foot (the confirm, a word, or the keys).
pub fn view(app: &App) -> Node<RootMsg> {
    let host = &app.host;
    let Some(sc) = host.prs.screen.clone() else {
        return col("grow border", []).title("Pull requests");
    };
    let mut kids = vec![line(format!(" {}", sc.title), "truncate")];
    let f = match (&sc.filter, sc.editing) {
        (Some(f), true) => format!(" / {}▏", f.text),
        (Some(f), false) => format!(" / {}", f.text),
        (None, _) => " / filter".to_string(),
    };
    kids.push(line(
        f,
        if sc.editing {
            "truncate"
        } else {
            "truncate text-muted"
        },
    ));
    if let Some(e) = &sc.error {
        kids.push(line(format!(" {e}"), "truncate text-warning"));
    }
    if sc.rows.is_empty() {
        let t = sc.empty.as_ref().map_or_else(
            || "No pull requests".to_string(),
            |e| format!("{} {}", e.title, e.body),
        );
        kids.push(line(format!(" {t}"), "grow text-muted"));
    } else {
        let rows = Rc::new(sc.rows.clone());
        let selected = sc.rows.iter().position(|r| r.selected).unwrap_or(0);
        let badges: Rc<Vec<Badge>> = Rc::new(
            sc.rows
                .iter()
                .map(|r| match app.lanes.status_cache.pr.get(&r.row.key) {
                    Some((Some(s), _)) => status::pr(s, false),
                    _ => status::pr_unknown(),
                })
                .collect(),
        );
        let paint_row = Rc::new(
            move |i: usize, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool| {
                paint(&rows[i], &badges[i], a, b, cx, sel);
            },
        );
        let list = VList::new(
            ID,
            sc.rows.len(),
            selected,
            host.list.clone(),
            paint_row,
            Rc::new(|i| {
                RootMsg::Lens(LensMsg::Sessions(In::Click {
                    item: i,
                    count: 1,
                    shift: false,
                    x: 0,
                }))
            }),
        );
        kids.push(Node::leaf("grow", ListLeaf(list, host.list_x.clone())).id(ID));
        if host.prs.cols >= 100 || host.prs.cols == 0 || sc.rows.len() < 8 {
            for p in peek(host, &sc).into_iter().take(4) {
                kids.push(line(p, "truncate text-muted"));
            }
        }
    }
    kids.push(line(foot(host), "truncate text-muted"));
    col("grow border", kids).title("Pull requests")
}

fn foot(host: &Host) -> String {
    if let Some(c) = &host.prs.confirm {
        return format!(
            " {c} · {} confirms · any other key cancels",
            neil_ui::stage::keys::accept_key()
        );
    }
    if let Some(t) = &host.st.toast {
        return format!(" {}", t.text);
    }
    match &host.prs.bar {
        Some(b) => {
            let keys: Vec<String> = (b.chips.iter())
                .map(|c| format!("{} {}", c.cap, c.label))
                .collect();
            format!(" {}", keys.join(" · "))
        }
        None => String::new(),
    }
}

struct ListLeaf<M>(VList<M>, Rc<std::cell::Cell<u16>>);

impl<M> crate::ui::Widget<M> for ListLeaf<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        self.1.set(area.x);
        self.0.render(area, buf, cx);
    }
    fn intrinsic(&self, d: ratatui::layout::Direction) -> u16 {
        self.0.intrinsic(d)
    }
    fn focusable(&self) -> bool {
        true
    }
}
