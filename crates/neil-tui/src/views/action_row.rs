//! The action row: the keys that work now (plan E5). Phase 0: fixed hints; phase 1 (1.6)
//! reads them from the live registry. "Ctrl+Q quit" is always shown (the probe waits for
//! it as the end of the first frame).
//!
//! Also here (4.8): the toast stack of the shell and the `F12` perf overlay. Notices come
//! from `AppHandle::notices` (read by a job, never on the loop thread) and become toasts:
//! the newest first, duplicates coalesced, at most [`MAX_PER_WINDOW`] new ones per
//! [`WINDOW`] (the rest are counted, not shown), each gone after [`TTL`]. OS notifications
//! are not touched.

use crate::rt::{Fx, RtMsg};
use crate::ui::popup::Popup;
use crate::ui::{Kind, Node, Placement, Text, row, text, toasts};
use crate::{App, Msg as RootMsg};
use ratatui::layout::Rect;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// How long a toast stays.
pub const TTL: Duration = Duration::from_secs(6);
/// The rate cap: at most this many new toasts ...
pub const MAX_PER_WINDOW: usize = 4;
/// ... per this much time.
pub const WINDOW: Duration = Duration::from_secs(10);

pub fn view(app: &App) -> Node<RootMsg> {
    let hints = if !app.layers.is_empty() || app.dialogs.open.is_some() {
        " Esc close · Ctrl+Q quit"
    } else {
        " j/k move · Tab focus · Ctrl+K menu · ? help · Ctrl+Q quit"
    };
    let t: Text = text(hints).class("truncate text-muted");
    row("h-1", [Node::from(t)])
}

/// One toast on screen.
#[derive(Clone, Debug)]
pub struct Toast {
    pub kind: Kind,
    pub text: String,
    pub at: Instant,
    /// How many times the same text arrived while it was shown.
    pub n: u32,
}

/// What the loop keeps of toasts and the overlay.
#[derive(Default)]
pub struct State {
    pub toasts: Vec<Toast>,
    /// When the toasts inside the current rate window were accepted.
    stamps: VecDeque<Instant>,
    /// New toasts the cap held back since the stack was last empty.
    pub held: u32,
    /// The `at` of the newest notice seen (`None`: not read yet; the first read only primes).
    seen: Option<i64>,
    pub perf: bool,
    pub sample: Option<Sample>,
    prev: Option<(Instant, u64, u64)>,
}

impl State {
    /// Shows a toast; true when a new one appeared (the caller then arms the expiry).
    /// The same text again only refreshes the shown one; past the cap it is only counted.
    pub fn push(&mut self, kind: Kind, text: &str, now: Instant) -> bool {
        if let Some(t) = self.toasts.iter_mut().find(|t| t.text == text) {
            t.at = now;
            t.n += 1;
            return false;
        }
        while self
            .stamps
            .front()
            .is_some_and(|s| now.duration_since(*s) >= WINDOW)
        {
            self.stamps.pop_front();
        }
        if self.stamps.len() >= MAX_PER_WINDOW {
            self.held += 1;
            return false;
        }
        self.stamps.push_back(now);
        self.toasts.push(Toast {
            kind,
            text: text.into(),
            at: now,
            n: 1,
        });
        true
    }

    /// Drops what is older than [`TTL`]; the time to the next expiry, if any is left.
    pub fn expire(&mut self, now: Instant) -> Option<Duration> {
        self.toasts.retain(|t| now.duration_since(t.at) < TTL);
        if self.toasts.is_empty() {
            self.held = 0;
        }
        self.toasts
            .iter()
            .map(|t| TTL.saturating_sub(now.duration_since(t.at)))
            .min()
    }

    /// The lines the stack shows: the newest toasts, then "+n more" when the cap held some.
    pub fn lines(&self) -> Vec<(Kind, String)> {
        let mut v: Vec<(Kind, String)> = self
            .toasts
            .iter()
            .map(|t| match t.n {
                1 => (t.kind, t.text.clone()),
                n => (t.kind, format!("{} (x{n})", t.text)),
            })
            .collect();
        if self.held > 0 {
            v.push((
                Kind::Info,
                format!("+{} more in the notices lens", self.held),
            ));
        }
        v
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// A fresh read of `AppHandle::notices` (a job sends it only when it changed).
    Notices(Vec<neil_ui::Notice>),
    /// A toast from anywhere (a dialog's result, a hook's answer).
    Toast(Kind, String),
    /// The expiry timer fired at this time.
    Expire(Instant),
    /// `F12`.
    Perf,
    /// The overlay's once-a-second tick with the process size (read off the loop).
    PerfTick(Option<f32>),
}

/// Shows a toast and arms its expiry (without a live handle, tests send `Msg::Expire`).
pub fn toast(app: &mut App, kind: Kind, text: &str) {
    if app.row.push(kind, text, Instant::now())
        && let Some(j) = &app.jobs
    {
        j.after(TTL, || RootMsg::Rt(RtMsg::Row(Msg::Expire(Instant::now()))));
    }
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    match m {
        Msg::Notices(v) => {
            let newest = v.iter().map(|n| n.at).max();
            if let (Some(seen), Some(_)) = (app.row.seen, newest) {
                let mut fresh: Vec<_> = v.iter().filter(|n| n.at > seen).collect();
                fresh.sort_by_key(|n| n.at);
                for n in fresh {
                    let id = n.session.to_string();
                    let short: String = id.chars().take(8).collect();
                    toast(app, Kind::Info, &format!("{} (session {short})", n.reason));
                }
            }
            app.row.seen = newest.or(app.row.seen).or(Some(0));
        }
        Msg::Toast(k, t) => toast(app, k, &t),
        Msg::Expire(now) => {
            if let (Some(d), Some(j)) = (app.row.expire(now), &app.jobs) {
                j.after(d, || RootMsg::Rt(RtMsg::Row(Msg::Expire(Instant::now()))));
            }
        }
        Msg::Perf => {
            app.row.perf = !app.row.perf;
            app.row.prev = None;
            if app.row.perf {
                arm_tick(app);
            }
        }
        Msg::PerfTick(rss) => {
            let now = Instant::now();
            let (views, msgs) = (VIEWS.load(Relaxed), MSGS.load(Relaxed));
            if let Some((t0, v0, m0)) = app.row.prev {
                let dt = now.duration_since(t0).as_secs_f32().max(0.001);
                app.row.sample = Some(Sample {
                    views_s: (views - v0) as f32 / dt,
                    msgs_s: (msgs - m0) as f32 / dt,
                    rss_mb: rss,
                });
            }
            app.row.prev = Some((now, views, msgs));
            if app.row.perf {
                arm_tick(app);
            }
        }
    }
}

fn arm_tick(app: &App) {
    if let Some(j) = &app.jobs {
        j.after(Duration::from_secs(1), || {
            RootMsg::Rt(RtMsg::Row(Msg::PerfTick(neil_ui::perf::rss_mb())))
        });
    }
}

/// The toast stack, last in the root (drawn over everything).
pub fn toast_view(app: &App) -> Option<Node<RootMsg>> {
    let lines = app.row.lines();
    (!lines.is_empty()).then(|| toasts(&lines))
}

// --- perf overlay (F12) -----------------------------------------------------------------

static VIEWS: AtomicU64 = AtomicU64::new(0);
static MSGS: AtomicU64 = AtomicU64::new(0);
static VIEW_LAST_US: AtomicU64 = AtomicU64::new(0);
static VIEW_MAX_US: AtomicU64 = AtomicU64::new(0);

/// One message reduced (called by the root `update`).
pub fn count_msg() {
    MSGS.fetch_add(1, Relaxed);
}

/// Runs a view build and records its time (called by the root `view`).
pub fn timed_view<T>(f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    let us = t.elapsed().as_micros() as u64;
    VIEWS.fetch_add(1, Relaxed);
    VIEW_LAST_US.store(us, Relaxed);
    VIEW_MAX_US.fetch_max(us, Relaxed);
    r
}

/// Rates over the last second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub views_s: f32,
    pub msgs_s: f32,
    pub rss_mb: Option<f32>,
}

/// The overlay's lines (plain text, no secrets): view build time against its budget
/// (docs/PERFORMANCE.md#terminal-ui-budgets), rates, size of the process and the screen.
pub fn perf_lines(app: &App) -> Vec<String> {
    let (last, max) = (VIEW_LAST_US.load(Relaxed), VIEW_MAX_US.load(Relaxed));
    let mut v = vec![
        format!("view build  {last} us (max {max} us, budget 200 us)"),
        format!("views       {} total", VIEWS.load(Relaxed)),
        format!("messages    {} total", MSGS.load(Relaxed)),
        format!("screen      {}x{} cells", app.cols, app.rows),
    ];
    v.push(match app.row.sample {
        Some(s) => format!(
            "rates       {:.0} views/s · {:.0} msgs/s · RSS {}",
            s.views_s,
            s.msgs_s,
            s.rss_mb
                .map_or("n/a".into(), |m| format!("{m:.0} MB (budget 120)")),
        ),
        None => "rates       measuring ...".into(),
    });
    v.push("F12 or Esc closes".into());
    v
}

/// The overlay: a framed box at the top right, over everything, not modal.
pub fn perf_view(app: &App) -> Option<Node<RootMsg>> {
    if !app.row.perf {
        return None;
    }
    let lines = std::rc::Rc::new(perf_lines(app));
    let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16 + 2;
    let h = lines.len() as u16 + 2;
    let at = Rect::new(app.cols, 1, 1, 1);
    let body = {
        let lines = lines.clone();
        std::rc::Rc::new(
            move |r: Rect, buf: &mut ratatui::buffer::Buffer, cx: &crate::ui::RenderCx<'_>| {
                for (i, l) in lines.iter().enumerate().take(usize::from(r.height)) {
                    buf.set_stringn(r.x, r.y + i as u16, l, usize::from(r.width), cx.style());
                }
            },
        )
    };
    let p = Popup {
        id: "perf".into(),
        anchor: at,
        size: (w, h),
        title: " Perf ".into(),
        layer: 1,
        body,
    };
    Some(Node::leaf("w-full h-full", p).overlay(Placement::Center))
}

/// A pointer event on the action row (1.6: a chip is the stage's `drive::In::Chip`).
pub fn mouse(_app: &App, _ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    None
}

/// The `.` list (`Layer::DotList`; 1.6 fills it from `neil_ui::stage::dot_rows`).
pub fn dot_list(app: &App) -> Node<RootMsg> {
    let t: Text = text("All actions (1.6). Esc closes.").class("wrap");
    crate::ui::modal(
        "Actions",
        crate::ui::col("w-44 py-1", [Node::from(t)]),
        RootMsg::Stage(crate::views::stage::Msg::In(
            crate::views::stage::drive::In::Key {
                chord: "esc".parse().expect("esc"),
                typed: None,
                repeat: false,
            },
            app.now_ms(),
        )),
    )
}

/// A pointer event on the `.` list (`layer.dot*` ids; 1.6).
pub fn dot_mouse(_app: &App, _ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    None
}
