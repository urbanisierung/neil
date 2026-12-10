//! The root model of the TUI and its jobs.
//!
//! [`App`] is the [`Program`] the loop drives. Data arrives as messages from [`Jobs`], which
//! run every `AppHandle` call on the app's runtime, never on the loop thread (H3).

use crate::msg::Msg;
use crate::rt::wake::Waker;
use crate::rt::{Fx, MouseAct, MouseIn, Program, RtMsg};
use crate::ui::Node;
use crate::ui::vlist::ListState;
use crate::views::{self, layers::Layer};
use neil_board::{Board, BoardFilter};
use neil_core::Light;
use neil_ui::handle::AppHandle;
use neil_ui::stage::fit::{Fit, fit_cols};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;
use std::sync::Arc;

/// One session row of the shell's list.
#[derive(Clone, Debug)]
pub struct FleetRow {
    /// `None` for rows that are no session (none today; demo rows of benches).
    pub id: Option<neil_core::SessionId>,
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
                    id: Some(n.id.clone()),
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
                id: None,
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
}

impl Jobs {
    pub fn new(h: Arc<AppHandle>, wake: Waker<Msg>) -> Self {
        Self { h, wake }
    }

    pub fn handle(&self) -> &Arc<AppHandle> {
        &self.h
    }

    pub fn wake(&self) -> &Waker<Msg> {
        &self.wake
    }

    /// Reads the board on a blocking thread and sends it to the loop.
    pub fn read_board(&self) {
        let (h, w) = (self.h.clone(), self.wake.clone());
        self.h.rt.spawn_blocking(move || {
            let views = (h.views)();
            let b = (h.build)(&views, BoardFilter::default());
            w.send(Msg::Lens(views::lens::Msg::Views(Arc::new(views))));
            w.send(Msg::Rt(RtMsg::Board(Arc::new(b))));
        });
    }

    /// Re-reads the board when the bus reports changes (debounced, so a burst is one read).
    pub fn watch(&self) {
        let j = self.clone();
        let mut rx = self.h.bus.subscribe();
        self.h.rt.spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return,
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                while rx.try_recv().is_ok() {}
                j.read_board();
            }
        });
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
    /// Compact: the Left column as an overlay.
    pub left_open: bool,
    /// Compact and narrow: the Facts column as an overlay.
    pub facts_open: bool,
    /// The first board has arrived (or there is no handle).
    pub loaded: bool,
    pub jobs: Option<Jobs>,
    /// The terminal panes (phase 2).
    pub term: crate::term::Terms,
    /// The reducer behind the lenses (3.1).
    pub host: views::lens::host::Host,
    /// The Settings lens (4.5).
    pub settings: views::lens::settings::State,
    /// The dialogs (4.6, 4.7).
    pub dialogs: views::dialogs::State,
    /// The watch pane (3.3).
    pub watched: views::stage::watched::State,
    sized: bool,
}

impl App {
    /// An app over a live handle: the first board read starts now.
    pub fn live(jobs: Jobs) -> Self {
        jobs.read_board();
        jobs.watch();
        let mut a = Self::with_fleet(Fleet::default());
        let w = jobs.wake().clone();
        a.term.feed = Some(crate::term::feed::Feed::start(
            &jobs.handle().rt,
            move |o| {
                w.send(Msg::Term(crate::term::Msg::Out(o)));
            },
        ));
        a.loaded = false;
        a.host = views::lens::host::Host::new(jobs.h.cfg.clone());
        a.jobs = Some(jobs);
        a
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
            left_open: false,
            facts_open: false,
            loaded: true,
            jobs: None,
            term: Default::default(),
            host: Default::default(),
            settings: Default::default(),
            dialogs: Default::default(),
            watched: Default::default(),
            sized: false,
        }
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
            RtMsg::CloseLayer => {
                if self.layers.pop().is_none() {
                    self.left_open = false;
                    self.facts_open = false;
                }
            }
            RtMsg::OpenLayer(l) => {
                if self.layers.last() != Some(&l) {
                    self.layers.push(l);
                }
            }
            RtMsg::Resized(c, r) => {
                (self.cols, self.rows) = (c, r);
                self.fit = fit_cols(c);
                self.host.resize(c, r);
                if !self.sized {
                    self.sized = true;
                    fx.focus = Some(views::stage::ID.into());
                }
            }
        }
    }
}

fn plain(k: &KeyEvent) -> bool {
    !k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
}

impl Program for App {
    type Msg = Msg;

    fn update(&mut self, msg: Msg, fx: &mut Fx) {
        views::update(self, msg, fx);
    }

    fn view(&self) -> Node<Msg> {
        views::view(self)
    }

    /// Shell keys of phase 0 (the registry wiring and E4 defaults land in 1.6/1.7).
    fn key(&self, k: &KeyEvent, _kitty: bool) -> Option<Msg> {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let rt = |m| Some(Msg::Rt(m));
        if self.layers.is_empty()
            && let Some(m) = views::stage::watched::key(self, k)
        {
            return Some(m);
        }
        if self.layers.is_empty()
            && let Some(m) = views::lens::host::key(self, k)
        {
            return Some(Msg::Lens(m));
        }
        let lens = |l| Some(Msg::Lens(views::lens::Msg::Open(l)));
        let session = |m| Some(Msg::Term(crate::term::Msg::Session(m)));
        use crate::views::stage::session::SMsg;
        let pane_open = self.term.sessions.open.is_some() && self.layers.is_empty();
        match k.code {
            KeyCode::Char('q') if ctrl => rt(RtMsg::Quit),
            KeyCode::Esc if plain(k) && self.term.full.is_some() => {
                Some(Msg::Term(crate::term::Msg::Full(None)))
            }
            KeyCode::Esc if plain(k) && pane_open => session(SMsg::Close),
            KeyCode::Enter if plain(k) && self.layers.is_empty() && !pane_open => self
                .fleet
                .rows
                .get(self.selected)
                .and_then(|r| r.id.clone())
                .and_then(|id| session(SMsg::Open(id))),
            KeyCode::Esc if plain(k) => rt(RtMsg::CloseLayer),
            KeyCode::Char('q') if plain(k) && self.layers.is_empty() => rt(RtMsg::Quit),
            KeyCode::Char('k') if ctrl => rt(RtMsg::OpenLayer(Layer::Menu)),
            KeyCode::Char(',') if plain(k) => rt(RtMsg::OpenLayer(Layer::Menu)),
            KeyCode::Char('?') if !ctrl && !alt => rt(RtMsg::OpenLayer(Layer::Help)),
            KeyCode::Char('b') if alt => Some(Msg::Stage(views::stage::Msg::ToggleFacts)),
            KeyCode::Char('s') if alt && self.layers.is_empty() => {
                lens(neil_ui::stage::LensId::Sessions)
            }
            KeyCode::Char('g') if alt && self.layers.is_empty() => {
                lens(neil_ui::stage::LensId::Queue)
            }
            KeyCode::Char('r') if alt && self.layers.is_empty() => {
                lens(neil_ui::stage::LensId::PullRequests)
            }
            KeyCode::Char('0') if plain(k) => Some(Msg::Stage(views::stage::Msg::ToggleLeft)),
            _ => None,
        }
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

    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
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
        if let Some(m) = crate::views::stage::session::mouse(self, ev) {
            return Some(m);
        }
        let t = ev.target.as_ref()?;
        if !self.layers.is_empty() && !t.id.starts_with("layer.") {
            return None;
        }
        match (t.id.as_ref(), &ev.act, t.item) {
            (views::stage::ID, MouseAct::Click { .. }, Some(i)) => {
                Some(Msg::Stage(views::stage::Msg::Select(i)))
            }
            (views::stage::ID, MouseAct::Wheel(n), _) => {
                Some(Msg::Stage(views::stage::Msg::Scroll(i32::from(*n) * 3)))
            }
            (views::left::ID, MouseAct::Click { .. }, Some(i)) => {
                Some(Msg::Stage(views::stage::Msg::Group(i)))
            }
            (views::left::ID, MouseAct::Wheel(n), _) => Some(Msg::Stage(
                views::stage::Msg::ScrollGroups(i32::from(*n) * 3),
            )),
            _ => None,
        }
    }

    fn paste(&self, s: String) -> Option<Msg> {
        if self.term.focus.is_some() {
            return crate::term::paste(self, s);
        }
        views::stage::watched::paste(self, s)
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
    started: impl FnOnce(Waker<Msg>),
) -> std::io::Result<crate::rt::Stats> {
    use crate::rt::{input::Input, loop_, suspend, wake};
    use crate::ui::{ColorDepth, Theme};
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
        let theme = Theme::default().quantize(ColorDepth::from_env());
        let mut core = loop_::Core::new(App::live(Jobs::new(h, waker.clone())), theme);
        core.kitty = modes.kitty;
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
    suspend::leave(&mut out, modes);
    std::panic::set_hook(prev);
    r
}
