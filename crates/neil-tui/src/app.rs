//! The root model of the TUI and its jobs.
//!
//! [`App`] is the [`Program`] the loop drives. Data arrives as messages from [`Jobs`], which
//! run every `AppHandle` call on the app's runtime, never on the loop thread (H3).

use crate::msg::Msg;
use crate::rt::wake::Waker;
use crate::rt::{Fx, MouseIn, Program, RtMsg};
use crate::ui::Node;
use crate::ui::vlist::ListState;
use crate::views::stage::drive::{Clock, Src};
use crate::views::{self, layers::Layer};
use neil_board::Board;
use neil_core::Light;
use neil_ui::UiState;
use neil_ui::handle::AppHandle;
use neil_ui::stage::LensId;
use neil_ui::stage::fit::{Fit, fit_cols};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;
use std::sync::Arc;

/// One session row of the shell's list.
#[derive(Clone, Debug)]
pub struct FleetRow {
    pub title: String,
    pub repo: Option<String>,
    pub state: String,
    pub light: Light,
    /// Index into [`Fleet::groups`].
    pub group: usize,
}

/// One group of the Left column.
#[derive(Clone, Debug)]
pub struct GroupRow {
    pub title: String,
    pub sessions: usize,
    pub needs: usize,
}

/// What the shell shows of the fleet, flattened once per board read (not per view).
#[derive(Clone, Debug, Default)]
pub struct Fleet {
    pub rows: Vec<FleetRow>,
    pub groups: Vec<GroupRow>,
    pub needs: usize,
}

impl Fleet {
    pub fn from_board(b: &Board) -> Self {
        let mut f = Fleet {
            needs: b.needs_me.len(),
            ..Default::default()
        };
        for (gi, g) in b.groups.iter().enumerate() {
            f.groups.push(GroupRow {
                title: g.title.clone(),
                sessions: g.stats.sessions,
                needs: g.stats.needs,
            });
            let mut stack: Vec<&neil_board::TreeNode> = g.roots.iter().rev().collect();
            while let Some(n) = stack.pop() {
                f.rows.push(FleetRow {
                    title: n.title.clone(),
                    repo: n.repo.clone(),
                    state: n.state.clone(),
                    light: n.own_light,
                    group: gi,
                });
                stack.extend(n.children.iter().rev());
            }
        }
        f
    }

    /// A demo fleet of `n` sessions (tests and benches; demo data only).
    pub fn demo(n: usize) -> Self {
        const STATES: [(&str, Light); 4] = [
            ("running", Light::Green),
            ("waiting", Light::Red),
            ("done", Light::Grey),
            ("starting", Light::Pending),
        ];
        let groups: Vec<GroupRow> = (0..5)
            .map(|g| GroupRow {
                title: format!("acme/demo-{g}"),
                sessions: n / 5 + usize::from(g < n % 5),
                needs: 0,
            })
            .collect();
        let rows: Vec<FleetRow> = (0..n)
            .map(|i| FleetRow {
                title: format!("demo session {i:05}: refactor module {}", i % 97),
                repo: Some(format!("acme/demo-{}", i % 5)),
                state: STATES[i % 4].0.into(),
                light: STATES[i % 4].1,
                group: i % 5,
            })
            .collect();
        let needs = rows.iter().filter(|r| r.light == Light::Red).count();
        Fleet {
            rows,
            groups,
            needs,
        }
    }
}

/// Work off the loop thread: board reads and the bus watch, on the app's runtime.
#[derive(Clone)]
pub struct Jobs {
    pub(crate) h: Arc<AppHandle>,
    pub(crate) wake: Waker<Msg>,
    /// The notices the loop has seen (a read is sent only when they changed).
    notices: Arc<std::sync::Mutex<Vec<neil_ui::Notice>>>,
}

/// Boxed job closures: one task type per helper, not per call site (binary size).
type RunFn = Box<dyn FnOnce(&dyn Fn(Msg)) + Send>;
type BlockingFn = Box<dyn FnOnce(&AppHandle) -> Option<Msg> + Send>;

impl Jobs {
    pub fn new(h: Arc<AppHandle>, wake: Waker<Msg>) -> Self {
        Self {
            h,
            wake,
            notices: Default::default(),
        }
    }

    /// The handle, for hooks a job calls (`h.integrations`, `h.hub`...).
    pub fn handle(&self) -> &Arc<AppHandle> {
        &self.h
    }

    /// Runs `f` on a blocking thread; it sends any number of messages to the loop.
    pub fn run(&self, f: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) {
        // Boxed: one tokio task per helper, not one per call site (binary size).
        let f: RunFn = Box::new(f);
        let w = self.wake.clone();
        self.h.rt.spawn_blocking(neil_core::task::blocking(move || {
            f(&|m| {
                w.send(m);
            })
        }));
    }

    /// Sends `f()` to the loop after `d` (a timer; the loop itself never polls).
    pub fn after(&self, d: std::time::Duration, f: impl FnOnce() -> Msg + Send + 'static) {
        let f: Box<dyn FnOnce() -> Msg + Send> = Box::new(f);
        let w = self.wake.clone();
        self.h.rt.spawn(neil_core::task::boxed(async move {
            tokio::time::sleep(d).await;
            w.send(f());
        }));
    }

    /// Reads the notices off the loop; the loop hears of it only when they changed.
    pub fn read_notices(&self) {
        let (h, w, seen) = (self.h.clone(), self.wake.clone(), self.notices.clone());
        self.h.rt.spawn_blocking(neil_core::task::blocking(move || {
            let v = (h.notices)();
            let mut last = seen.lock().unwrap_or_else(|e| e.into_inner());
            if *last != v {
                last.clone_from(&v);
                w.send(Msg::Rt(RtMsg::Row(views::toasts::Msg::Notices(v))));
            }
        }));
    }

    /// Notices once a second (and on every bus burst, see [`Jobs::watch`]).
    pub fn watch_notices(&self) {
        let j = self.clone();
        self.h.rt.spawn(neil_core::task::boxed(async move {
            loop {
                j.read_notices();
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        }));
    }

    /// Takes the deep links `neil open` leaves in the data dir (`neil_core::deeplink`) once a
    /// second and hands them to the loop.
    pub fn watch_links(&self) {
        let (w, home) = (
            self.wake.clone(),
            std::env::var_os("HOME").map(std::path::PathBuf::from),
        );
        let dir = neil_core::config::expand_home(&self.h.cfg.global.data_dir, home.as_deref());
        self.h.rt.spawn(async move {
            loop {
                let d = dir.clone();
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |t| t.as_secs());
                let v = tokio::task::spawn_blocking(move || neil_core::deeplink::take(&d, now))
                    .await
                    .unwrap_or_default();
                if !v.is_empty() {
                    w.send(Msg::Rt(RtMsg::Links(v)));
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        });
    }

    pub fn wake(&self) -> &Waker<Msg> {
        &self.wake
    }

    /// Runs `f` on the app runtime's blocking pool (never on the loop thread) and sends the
    /// message it returns to the loop.
    pub fn spawn_blocking<F: FnOnce(&AppHandle) -> Msg + Send + 'static>(&self, f: F) {
        let f: Box<dyn FnOnce(&AppHandle) -> Msg + Send> = Box::new(f);
        let (h, w) = (self.h.clone(), self.wake.clone());
        self.h
            .rt
            .spawn_blocking(neil_core::task::blocking(move || w.send(f(&h))));
    }

    /// Reads the board on a blocking thread and sends it to the loop.
    pub fn read_board(&self) {
        let (h, w) = (self.h.clone(), self.wake.clone());
        self.h.rt.spawn_blocking(neil_core::task::blocking(move || {
            let r = views::stage::read::read(&h);
            w.send(Msg::Stage(views::stage::Msg::Read(Arc::new(r))));
        }));
    }

    /// Runs `f` with the handle on a blocking thread; its message (if any) goes to the loop.
    pub fn blocking(&self, f: impl FnOnce(&AppHandle) -> Option<Msg> + Send + 'static) {
        let f: BlockingFn = Box::new(f);
        let (h, w) = (self.h.clone(), self.wake.clone());
        self.h.rt.spawn_blocking(neil_core::task::blocking(move || {
            if let Some(m) = f(&h) {
                w.send(m);
            }
        }));
    }

    /// Runs one stage command on the orchestrator; the report comes back as a message.
    pub fn exec(&self, c: neil_ui::Cmd, label: Option<String>) {
        use views::stage::drive::{Done, exec};
        let (h, w) = (self.h.clone(), self.wake.clone());
        let types = neil_ui::view::cmd_types(&c);
        let answered = match &c {
            neil_ui::Cmd::Answer { guard, .. } => Some(guard.session_id.clone()),
            _ => None,
        };
        let attached = matches!(
            &c,
            neil_ui::Cmd::FollowCloud(_, neil_orchestrator::CloudFollow::Attach)
        );
        self.h.rt.spawn(neil_core::task::boxed(async move {
            let res = exec(h, c).await;
            let at = (views::stage::drive::wall())();
            let d = Done {
                label,
                types,
                answered,
                attached,
                res,
            };
            w.send(Msg::Stage(views::stage::Msg::Done(d, at)));
        }));
    }

    /// Sends one stage tick at `at_ms` (unix ms). A later tick replaces nothing: the loop
    /// drops a tick that is no longer armed.
    pub fn tick_at(&self, at_ms: i64) {
        let w = self.wake.clone();
        self.h.rt.spawn(neil_core::task::boxed(async move {
            let now = (views::stage::drive::wall())();
            let wait = u64::try_from(at_ms - now).unwrap_or(0);
            tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
            let at = (views::stage::drive::wall())().max(at_ms);
            w.send(Msg::Stage(views::stage::Msg::Tick(at)));
        }));
    }

    /// Re-reads the board when the bus reports changes (debounced, so a burst is one read).
    pub fn watch(&self) {
        let j = self.clone();
        let mut rx = self.h.bus.subscribe();
        self.h.rt.spawn(neil_core::task::boxed(async move {
            loop {
                // A fired command watch (`watch.fired` on the bus) is a toast line.
                let mut fired: Vec<String> = vec![];
                let mut out = false;
                let mut services = false;
                match rx.recv().await {
                    Ok(e) => {
                        out |= views::home::watch_out(&e);
                        services |= views::home::service_state(&e) || views::home::ext_state(&e);
                        fired.extend(views::home::fired(&e));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return,
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                while let Ok(e) = rx.try_recv() {
                    out |= views::home::watch_out(&e);
                    services |= views::home::service_state(&e) || views::home::ext_state(&e);
                    fired.extend(views::home::fired(&e));
                }
                if services {
                    j.wake.send(Msg::Home(views::home::Msg::Reload));
                } else if out {
                    j.wake.send(Msg::Home(views::home::Msg::WatchOut));
                }
                for t in fired {
                    j.wake.send(Msg::Home(views::home::Msg::Fired(t)));
                }
                j.read_board();
                j.read_notices();
            }
        }));
    }
}

/// The root model.
pub struct App {
    pub fleet: Arc<Fleet>,
    pub cols: u16,
    pub rows: u16,
    pub fit: Fit,
    /// The selected row of the Stage list.
    pub selected: usize,
    pub list: Rc<ListState>,
    pub group_sel: usize,
    pub groups: Rc<ListState>,
    /// Open layers, bottom first; `Esc` closes the last.
    pub layers: Vec<Layer>,
    /// State of the layers (menu, help, wizard, setup).
    pub lu: views::layers::LayerUi,
    /// Compact: the Left column as an overlay.
    pub left_open: bool,
    /// Compact and narrow: the Facts column as an overlay.
    pub facts_open: bool,
    /// The first board has arrived (or there is no handle).
    pub loaded: bool,
    /// State of the hub lenses (phase 3b); each lens owns its part.
    pub lenses: views::lens::Lenses,
    pub jobs: Option<Jobs>,
    /// The reducer behind the lenses (3.1) and the one stage state (`host.st`: queue,
    /// panes, layers, holds), shared with the stage driver (`views::stage::drive`).
    pub host: views::lens::host::Host,
    /// The Settings lens (4.5).
    pub settings: views::lens::settings::State,
    /// The dialogs (4.6, 4.7).
    pub dialogs: views::dialogs::State,
    /// Toasts and the perf overlay (4.8).
    pub row: views::toasts::State,
    /// The watch pane (3.3).
    pub watched: views::stage::watched::State,
    /// What the stage reducer reads besides its state.
    pub src: Src,
    /// The reducer's clock (unix ms).
    pub clock: Clock,
    /// The tick asked for last (`stage::next_clock`).
    pub armed: Option<i64>,
    /// The demo's first stage state, applied with the first board read.
    pub seed: Option<Arc<neil_ui::handle::StageSeedFn>>,
    /// The stage's own view state (pane widths after a drag; 1.4).
    pub stage_local: views::stage::Local,
    /// The Left column's own view state (cursor, folds, row cache; 1.3).
    pub left_local: Rc<views::left::Local>,
    /// Home pages: projects, activities, accounts, prompts (6.8-6.10).
    pub home: views::home::State,
    /// The three lanes, the main screen (docs/design/tui/05-lanes.md).
    pub lanes: views::lanes::State,
    /// The terminal panes (phase 2).
    pub term: crate::term::Terms,
    /// Stage screens built during the current view build ([`views::stage::drive::screen_at`]);
    /// `None` outside a view build (state may change between builds).
    pub view_memo: std::cell::RefCell<Option<Vec<(u32, views::stage::drive::Shared)>>>,
    /// Deep links taken from the inbox and not shown yet.
    links: Vec<neil_core::deeplink::Link>,
    sized: bool,
}

impl App {
    /// An app over a live handle: the first board read starts now.
    pub fn live(jobs: Jobs) -> Self {
        jobs.read_board();
        jobs.watch();
        jobs.watch_notices();
        jobs.watch_links();
        views::lanes::instances::watch(&jobs);
        let h = jobs.handle().clone();
        let mut a = Self::with_fleet(Fleet::default());
        a.host = views::lens::host::Host::new(h.cfg.clone());
        a.host.st = initial_ui(&h);
        let o = h.orch.clone();
        a.src = Src {
            cfg: h.cfg.clone(),
            views: Arc::new(Vec::new()),
            guard: Arc::new(move |id, state| o.issue_guard_as(id, state)),
            screen: crate::term::host::screen_memo(h.orch.clone()),
        };
        a.clock = views::stage::drive::wall();
        a.seed = h.stage_seed.clone();
        let w = jobs.wake().clone();
        a.term.feed = Some(crate::term::feed::Feed::start(&h.rt, move |o| {
            w.send(Msg::Term(crate::term::Msg::Out(o)));
        }));
        a.loaded = false;
        a.jobs = Some(jobs);
        a
    }

    /// An app over a fixed stage state (tests, benches): `ui` as a fixture built it,
    /// `src` with its views, and a clock.
    pub fn with_stage(ui: UiState, src: Src, clock: Clock) -> Self {
        let mut a = Self::with_fleet(Fleet::from_board(&ui.all));
        a.host = views::lens::host::Host::new(src.cfg.clone());
        a.host.st = ui;
        a.host.set_views(src.views.clone());
        a.host.now = clock() / 1000;
        a.src = src;
        a.clock = clock;
        a
    }

    /// The reducer's clock now.
    /// Shows the deep links waiting for the window, one at a time, once the first board read
    /// is in and no prompt is open; the rest wait and are tried again a second later.
    fn open_links(&mut self, v: Vec<neil_core::deeplink::Link>, fx: &mut Fx) {
        self.links.extend(v);
        while self.loaded && neil_ui::open_link::ready(&self.host.st) && !self.links.is_empty() {
            let link = self.links.remove(0);
            let own = neil_core::config::instance();
            if matches!(link.target, neil_core::deeplink::Target::Session(_)) {
                match neil_ui::open_link::session(&self.host.st, &link, own) {
                    Ok(id) => {
                        let at = self.now_ms();
                        views::stage::drive::feed(self, views::stage::drive::In::Link(id), at, fx);
                    }
                    Err(m) => {
                        let t = neil_ui::Toast::warn(format!("Link not opened — {m}"));
                        self.host.st.toast = Some(t);
                    }
                }
            } else if let neil_core::deeplink::Target::Project(id) = link.target {
                match neil_ui::open_link::own_instance(&link, own) {
                    Ok(()) => views::home::update(
                        self,
                        views::home::Msg::Open(views::home::Page::Project(id)),
                        fx,
                    ),
                    Err(m) => {
                        let t = neil_ui::Toast::warn(format!("Link not opened — {m}"));
                        self.host.st.toast = Some(t);
                    }
                }
            } else {
                self.host.open_nav_link(&link, own);
            }
        }
        if !self.links.is_empty()
            && let Some(j) = &self.jobs
        {
            j.after(std::time::Duration::from_secs(1), || {
                Msg::Rt(RtMsg::Links(Vec::new()))
            });
        }
    }

    pub fn now_ms(&self) -> i64 {
        (self.clock)()
    }

    /// An app over fixed data (tests, benches).
    pub fn with_fleet(fleet: Fleet) -> Self {
        Self {
            fleet: Arc::new(fleet),
            cols: 80,
            rows: 24,
            fit: fit_cols(80),
            selected: 0,
            list: ListState::new(),
            group_sel: 0,
            groups: ListState::new(),
            layers: Vec::new(),
            lu: Default::default(),
            left_open: false,
            facts_open: false,
            loaded: true,
            lenses: Default::default(),
            jobs: None,
            row: Default::default(),
            src: Src::default(),
            clock: views::stage::drive::wall(),
            armed: None,
            seed: None,
            stage_local: views::stage::Local::default(),
            left_local: Rc::default(),
            home: Default::default(),
            lanes: Default::default(),
            host: Default::default(),
            settings: Default::default(),
            dialogs: Default::default(),
            watched: Default::default(),
            term: Default::default(),
            view_memo: Default::default(),
            links: Vec::new(),
            sized: false,
        }
    }

    /// Runs `f` off the loop (live), or inline (no handle: tests); returns the messages the
    /// inline run produced, for the caller to apply. Live, the messages arrive on their own.
    pub fn spawn(&self, f: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) -> Vec<Msg> {
        if let Some(j) = &self.jobs {
            j.run(f);
            return Vec::new();
        }
        let out = std::cell::RefCell::new(Vec::new());
        f(&|m| out.borrow_mut().push(m));
        out.into_inner()
    }

    pub(crate) fn rt(&mut self, m: RtMsg, fx: &mut Fx) {
        match m {
            RtMsg::Quit => fx.quit = true,
            RtMsg::Board(b) => {
                self.fleet = Arc::new(Fleet::from_board(&b));
                self.host.feed_now(&b);
                self.loaded = true;
                self.selected = self.selected.min(self.fleet.rows.len().saturating_sub(1));
            }
            RtMsg::Row(m) => views::toasts::update(self, m, fx),
            RtMsg::Links(v) => self.open_links(v, fx),
            RtMsg::CloseLayer => {
                if std::mem::take(&mut self.row.perf) {
                } else if self.layers.pop().is_none() {
                    if self.left_open || self.facts_open {
                        (self.left_open, self.facts_open) = (false, false);
                    } else if views::lens::open_hub(self).is_some() {
                        views::lens::close(self, fx);
                    }
                }
            }
            RtMsg::OpenLayer(l) => {
                if self.layers.last() != Some(&l) {
                    self.layers.push(l);
                    views::layers::opened(self, l, fx);
                }
            }
            RtMsg::Resized(c, r) => {
                (self.cols, self.rows) = (c, r);
                self.fit = fit_cols(c);
                views::stage::drive::set_size(&mut self.host.st, c, r);
                self.host.resize(c, r);
                // The Left column's Projects section: read the snapshot once, off the loop.
                if self.home.store.is_some() && !self.home.loaded && !self.home.projects.asked {
                    self.home.projects.asked = true;
                    views::home::update(self, views::home::Msg::Reload, fx);
                }
                if !self.sized {
                    self.sized = true;
                    fx.focus = Some(views::stage::ID.into());
                }
            }
        }
    }
}

/// The stage state at start, as the GUI's window makes it: profiles, limits, the saved
/// preferences and stage state (`prefs.rs`; small files, read once before the first frame).
fn initial_ui(h: &AppHandle) -> UiState {
    let mut st = UiState {
        profiles: neil_ui::profiles::tags(&h.cfg),
        profile: h.orch.active_profile(),
        profile_pinned: neil_core::config::instance().is_some(),
        plugin_commands: h.plugins.commands.clone(),
        relevance: neil_ui::rail::Relevance::of(&h.cfg.rail),
        group_by: neil_ui::rail::GroupBy::of(&h.cfg.rail.group_by),
        ..UiState::default()
    };
    st.stage.set_limits(&h.cfg.ui);
    if let Some(dir) = h.prefs_dir.as_deref() {
        let earlier = neil_ui::prefs::path(dir).exists();
        neil_ui::prefs::load(dir).apply(&mut st);
        st.stage_vm.intro &= earlier;
        neil_ui::prefs::load_stage(dir).apply(&mut st);
        st.recent_repos = neil_ui::recents::load(dir);
    }
    st
}

fn plain(k: &KeyEvent) -> bool {
    !k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
}

impl Program for App {
    type Msg = Msg;

    fn update(&mut self, msg: Msg, fx: &mut Fx) {
        views::toasts::count_msg();
        views::update(self, msg, fx);
        views::lens::sync(self, fx);
        crate::term::sync(self, fx);
        // `Enter` on a notice asks for its session; the shell takes the request. The Stage
        // focus (S1) will show that session; until then the lens closes.
        // TODO(S1): `Msg::Stage(Select)` of the session (`FleetRow` has no id to match yet).
        if self.lenses.notices.goto.take().is_some() && views::lens::open_hub(self).is_some() {
            views::lens::close(self, fx);
        }
    }

    fn view(&self) -> Node<Msg> {
        views::toasts::timed_view(|| {
            if self.settings.open {
                return views::lens::settings::view(self);
            }
            views::view(self)
        })
    }

    fn typing(&self) -> bool {
        let h = &self.home;
        let lanes = views::lanes::typing(self);
        let home = h.page.is_some() && (h.prompts.form.is_some() || h.accounts.naming.is_some());
        self.layers.is_empty()
            && self.dialogs.open.is_none()
            && (views::typing(self)
                || crate::term::finding(self)
                || lanes
                || home
                || h.paste.picker.is_some())
    }

    fn text_key(&self, k: &KeyEvent) -> Option<Msg> {
        if !views::types(k)
            || !self.layers.is_empty()
            || self.dialogs.open.is_some()
            || self.term.menu.is_some()
        {
            return None;
        }
        views::lanes::text_key(self, k)
    }

    /// Every key goes to the stage reducer while the stage has the keyboard: no layer of the
    /// shell and no overlay column is open (those are modal and take keys themselves).
    /// `Ctrl+Q` always quits.
    fn intercept(&self, k: &KeyEvent, _kitty: bool, focus: Option<&str>) -> Option<Msg> {
        if k.code == KeyCode::Char('q') && k.modifiers == KeyModifiers::CONTROL {
            return Some(Msg::Rt(RtMsg::Quit));
        }
        // 6.7: the prompt picker, and Ctrl+P where a prompt can be pasted.
        if let Some(m) = views::home::paste::intercept(self, k) {
            return Some(m);
        }
        // 4.5/4.6/4.8: the settings lens and the dialogs are modal, F12 and the lens key are
        // the shell's own.
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if self.settings.open
            || (self.home.page.is_some() && self.layers.is_empty())
            || self.dialogs.open.is_some()
            || k.code == KeyCode::F(12)
            || (self.row.perf && k.code == KeyCode::Esc)
            || (ctrl && matches!(k.code, KeyCode::Char('6' | ',')))
        {
            return Program::key(self, k, false);
        }
        // A reducer layer with a field or a list (menu, help, profiles, groups) owns every
        // key, whatever widget the focus ring holds (the left column, a lens list): the
        // widgets must not eat `j`/`k`/digits/arrows before the layer sees them.
        if self.layers.is_empty()
            && !self.settings.open
            && (matches!(
                self.host.st.stage_vm.layer,
                Some(
                    neil_ui::stage::answer::Layer::Menu
                        | neil_ui::stage::answer::Layer::Help
                        | neil_ui::stage::answer::Layer::Profile
                        | neil_ui::stage::answer::Layer::GroupPick
                        | neil_ui::stage::answer::Layer::GroupName
                        | neil_ui::stage::answer::Layer::Find
                )
            ) | (self.host.st.stage_vm.layer == Some(neil_ui::stage::answer::Layer::Text)
                && views::stage::watched::shown(self).is_none()))
            && k.code != KeyCode::F(12)
        {
            return views::stage::key_msg(self, k);
        }
        if !self.layers.is_empty() || self.left_open || self.facts_open {
            return None;
        }
        // Terminal focus (phase 2): every key is the terminal's, except `Ctrl+Q` and the
        // `Ctrl+g` prefix's acts.
        if let Some(m) = crate::term::intercept(self, k) {
            return Some(m);
        }
        // The lanes, when they are the screen, take their keys; Ctrl chords go on (Ctrl+K).
        if let Some(m) = views::lanes::key(self, k) {
            return m;
        }
        // The Left column with the focus takes its own keys (Tab and Esc go back to the
        // stage: Tab through the reducer's pane order, Esc as the stage's back).
        if focus == Some(views::left::ID)
            && !matches!(k.code, KeyCode::Tab | KeyCode::BackTab | KeyCode::Esc)
            && !k
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        // Shell toggles the registry does not have yet (1.7 moves them there).
        if k.code == KeyCode::Char('0') && plain(k) && !views::typing(self) {
            return Some(Msg::Stage(views::stage::Msg::ToggleLeft));
        }
        if k.code == KeyCode::Char('b') && k.modifiers == KeyModifiers::ALT {
            return Some(Msg::Stage(views::stage::Msg::ToggleFacts));
        }
        // An open lens, pull-request pane or watch pane (3.1-3.3): its widgets and its
        // host take the keys first (the normal path: widget, then `key`); the same stage
        // state.
        if self.host.lens().is_some()
            || self.host.pr_id().is_some()
            || views::stage::watched::shown(self).is_some()
        {
            return None;
        }
        // A dialog's open key, unless a text field has the keyboard.
        if matches!(
            views::stage::drive::scope(self, self.now_ms()).focus(),
            neil_ui::ChordFocus::Object
        ) && let Some(m) = views::dialogs::open_key(self, k)
        {
            return Some(m);
        }
        views::stage::key_msg(self, k)
    }

    /// Keys no widget took: the watch pane and the lens host first, then the stage reducer;
    /// with a layer of the shell open, `Esc` closes it.
    fn key(&self, k: &KeyEvent, _kitty: bool) -> Option<Msg> {
        if k.code == KeyCode::Char('q') && k.modifiers == KeyModifiers::CONTROL {
            return Some(Msg::Rt(RtMsg::Quit));
        }
        // The terminal's context menu is modal: keys its list does not take are dropped.
        if self.term.menu.is_some() {
            return None;
        }
        // 6.7: also here, for a field the shell treats as modal (the reply field).
        if let Some(m) = views::home::paste::intercept(self, k) {
            return Some(m);
        }
        if let Some(m) = views::lens::settings::key(self, k) {
            return m;
        }
        if self.layers.is_empty()
            && !self.dialogs.open.is_some()
            && let Some(m) = views::home::key(self, k)
        {
            return m;
        }
        // V3: help opened over a lanes modal (F1) has the keys until it closes.
        if self.layers.is_empty()
            && self.host.st.stage_vm.layer == Some(neil_ui::stage::answer::Layer::Help)
        {
            return views::stage::key_msg(self, k);
        }
        // The lanes' picker is a modal: its keys come here, not through `intercept`.
        if self.layers.is_empty()
            && self.dialogs.open.is_none()
            && let Some(m) = views::lanes::key(self, k)
        {
            return m;
        }
        if k.code == KeyCode::F(12) {
            return Some(Msg::Rt(RtMsg::Row(views::toasts::Msg::Perf)));
        }
        if self.row.perf && k.code == KeyCode::Esc {
            return Some(Msg::Rt(RtMsg::CloseLayer));
        }
        // An open dialog owns the keyboard (modal); Esc is its own business too.
        if self.dialogs.open.is_some() {
            return views::dialogs::key(self, k);
        }
        if let Some(l) = self.layers.last()
            && let Some(m) = views::layers::key(self, *l, k)
        {
            return Some(m);
        }
        if !self.layers.is_empty() || self.left_open || self.facts_open {
            return match k.code {
                KeyCode::Esc if plain(k) => Some(Msg::Rt(RtMsg::CloseLayer)),
                _ => None,
            };
        }
        if let Some(m) = views::stage::watched::key(self, k) {
            return Some(m);
        }
        if let Some(m) = views::lens::host::key(self, k) {
            return Some(Msg::Lens(m));
        }
        if views::lens::open_hub(self).is_some() {
            if self.host.lens() == Some(LensId::Workflows)
                && let Some(m) = views::lens::workflows::key(k)
            {
                return Some(m);
            }
            // The menu is reachable from every page.
            if let Some(a) = crate::views::stage::drive::scope(self, self.now_ms()).resolve(
                &neil_ui::keymap::KeyChord::from_key_name(
                    &match k.code {
                        KeyCode::Char(c) => c.to_string(),
                        _ => String::new(),
                    },
                    k.modifiers.contains(KeyModifiers::CONTROL),
                    false,
                    false,
                ),
            ) && a.name == "menu"
            {
                return views::stage::key_msg(self, k);
            }
            // A hub lens has its own keys (its widgets); the reducer's stage keys are not
            // for it. `Esc` leaves it.
            return match k.code {
                KeyCode::Esc if plain(k) => Some(Msg::Rt(RtMsg::CloseLayer)),
                _ => None,
            };
        }
        views::stage::key_msg(self, k)
    }

    fn raw_mouse(
        &self,
        ev: &ratatui::crossterm::event::MouseEvent,
        under: Option<&crate::rt::Target>,
        now: std::time::Instant,
    ) -> Option<Msg> {
        if !self.layers.is_empty() {
            return None;
        }
        crate::term::raw_mouse(self, ev, under, now)
    }

    fn key_latency(&self) -> bool {
        self.term.focus.is_none()
    }

    fn paste(&self, text: String) -> Option<Msg> {
        if self.layers.is_empty()
            && let Some(m) = crate::term::paste(self, text.clone())
        {
            return Some(m);
        }
        if self.layers.is_empty()
            && self.dialogs.open.is_none()
            && let Some(m) = views::lanes::paste(self, text.clone())
        {
            return Some(m);
        }
        if self.settings.open {
            return views::lens::settings::paste(self, text);
        }
        if self.layers.is_empty()
            && self.dialogs.open.is_none()
            && let Some(m) = views::home::paste(self, text.clone())
        {
            return Some(m);
        }
        if self.dialogs.open.is_some() {
            return views::dialogs::paste(self, text);
        }
        match self.layers.last() {
            Some(l) => views::layers::paste(self, *l, text),
            None => match views::stage::watched::paste(self, text.clone()) {
                Some(m) => Some(m),
                None if views::layers::takes_paste(self) => {
                    Some(Msg::Layer(views::layers::Msg::Paste(text)))
                }
                None => None,
            },
        }
    }

    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        if self.settings.open {
            return views::lens::settings::mouse(self, ev);
        }
        if self.layers.is_empty()
            && self.home.page.is_some()
            && let Some(m) = views::home::mouse(self, ev)
        {
            return Some(m);
        }
        if self.layers.is_empty()
            && let Some(m) = views::stage::watched::mouse(self, ev)
        {
            return Some(m);
        }
        if self.layers.is_empty()
            && let Some(m) = views::lens::host::mouse(self, ev)
        {
            return Some(Msg::Lens(m));
        }
        let t = ev.target.as_ref()?;
        if !self.layers.is_empty() && !t.id.starts_with("layer.") {
            return None;
        }
        if let Some(m) = views::lens::open_hub(self).and_then(|w| views::lens::mouse(w, ev)) {
            return Some(m);
        }
        views::mouse(self, ev)
    }

    fn focus(&self, gained: bool) -> Option<Msg> {
        let ev = views::stage::drive::In::Focus(gained);
        Some(Msg::Stage(views::stage::Msg::In(ev, self.now_ms())))
    }

    fn resize(&self, cols: u16, rows: u16) -> Option<Msg> {
        Some(Msg::Rt(RtMsg::Resized(cols, rows)))
    }
}

fn join_us(it: impl Iterator<Item = std::time::Duration>) -> String {
    it.map(|d| d.as_micros().to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// Runs the TUI on this thread until the user quits: terminal modes on, panic hook, input
/// reader, the loop; everything restored on the way out (also after an error). `started`
/// gets a waker for the loop (to stop it from elsewhere, e.g. on SIGTERM).
pub fn launch(
    h: Arc<AppHandle>,
    store: Option<views::home::store::Shared>,
    started: impl FnOnce(Waker<Msg>),
) -> std::io::Result<crate::rt::Stats> {
    use crate::rt::{input::Input, loop_, suspend, wake};
    use std::io::Write as _;
    let mut out = std::io::stdout();
    let modes = suspend::enter(&mut out)?;
    let prev = std::panic::take_hook();
    loop_::install_panic_hook(modes);
    let (waker, rx) = wake::channel();
    let gate = wake::ReaderGate::default();
    let run = || -> std::io::Result<crate::rt::Stats> {
        let _reader = wake::spawn_reader(waker.clone(), gate.clone())?;
        started(waker.clone());
        crate::ui::icons::init_from_env();
        let theme = crate::ui::theme::from_env();
        let mut app = App::live(Jobs::new(h.clone(), waker.clone()));
        app.home.store = store;
        views::lanes::start(&mut app);
        views::layers::setup::attach(&mut app, &h, &waker);
        views::layers::scope::attach(&mut app, &h);
        if let Some(dir) = app.lu.sync.ops.dir.clone() {
            let w = waker.clone();
            neil_core::config_sync::worker::on_change(move || {
                w.send(views::layers::sync::wrap(views::layers::sync::Msg::Changed));
            });
            neil_core::config_sync::worker::start(dir);
        }
        app.lu.wizard.cfg = h.cfg.clone();
        // E1: the commit key (`keys.commit`), read once at start.
        if let Err(e) = neil_ui::stage::keys::commit::set(&h.cfg.keys.commit) {
            app.host.st.toast = Some(neil_ui::model::Toast::warn(e));
        }
        app.lu.wizard.hooks = Some(views::layers::wizard::Hooks::new(
            h.rt.clone(),
            waker.clone(),
        ));
        if let (Some(f), Some(hk)) = (&h.find_repos, app.lu.wizard.hooks.as_mut()) {
            hk.find = Some(f.clone());
        }
        let mut core = loop_::Core::new(app, theme);
        core.kitty = modes.kitty;
        let w = waker.clone();
        suspend::install(modes, gate.clone(), move || {
            if let Ok((c, r)) = ratatui::crossterm::terminal::size() {
                w.input(Input::Resize(c, r));
            }
        });
        // `NEIL_TUI_STATS=<file>`: the probe's in-process key -> flushed-bytes times.
        let stats_file = std::env::var_os("NEIL_TUI_STATS");
        if stats_file.is_some() {
            core.latency = Some(Vec::with_capacity(1024));
            neil_core::activity::probe_feeds();
        }
        let (cols, rows) = ratatui::crossterm::terminal::size()?;
        core.input(Input::Resize(cols, rows), std::time::Instant::now());
        let out = loop_::Deferred::new(std::io::BufWriter::with_capacity(
            64 * 1024,
            std::io::stdout(),
        ));
        let hold = out.hold.clone();
        let backend = ratatui::backend::CrosstermBackend::new(out);
        let mut screen = loop_::Synced(
            ratatui::Terminal::with_options(
                backend,
                ratatui::TerminalOptions {
                    viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(
                        0, 0, cols, rows,
                    )),
                },
            )?,
            hold,
        );
        let stats = loop_::run(&mut core, &mut screen, &rx);
        core.app.term.stop_shells();
        let stats = stats?;
        screen.0.backend_mut().flush()?;
        if let (Some(f), Some(v)) = (stats_file, core.latency.as_ref()) {
            let us: Vec<String> = v.iter().map(|d| d.as_micros().to_string()).collect();
            let _ = std::fs::write(
                f,
                format!(
                    "{{\"key_to_bytes_us\":[{}],\"term_frame_us\":[{}],\"out_to_frame_us\":[{}],\"views\":{},\"draws\":{},\"wakeups\":{}}}\n",
                    us.join(","),
                    join_us(core.term_frames.iter().map(|f| f.0)),
                    join_us(core.term_frames.iter().map(|f| f.1)),
                    stats.views,
                    stats.draws,
                    stats.wakeups
                ),
            );
        }
        Ok(stats)
    };
    let r = run();
    gate.stop();
    suspend::forget();
    suspend::leave(&mut out, modes);
    std::panic::set_hook(prev);
    r
}
