//! A service: a local process Neil runs and keeps up (a dev server, a watcher, a test run).
//! docs/SERVICES.md, lane `tui10-service`. The host is the app's (`neil_orchestrator::
//! service::Host`); the rows read what it shows through the snapshot (`Snapshot::services`)
//! and act through the store (`Op::Service`). No poll: the host's bus events reload.

use super::super::open::Target;
use super::super::{Msg, Op};
use super::{AddRow, Flow, KindView};
use crate::ui::scroll::ScrollView;
use crate::ui::{Node, Role, text};
use crate::views::status::{self, Badge};
use crate::{App, Msg as Root};
use neil_core::plan::{MAX_ITEM_KEY, MAX_TITLE, Step};
use neil_core::project::ProjectId;
use neil_orchestrator::service::{Act, Mode, Spec, View};
use neil_storage::ActivityRow;
use ratatui::crossterm::event::{KeyCode, KeyEvent};

/// Suggestions shown under the field.
const SUGGESTIONS: usize = 5;

pub struct Service;

pub static VIEW: Service = Service;

/// What the service host shows of row `x` (`None`: not started by this Neil).
pub fn view<'a>(app: &'a App, x: &ActivityRow) -> Option<&'a View> {
    (app.home.snap.services.iter())
        .find(|(a, _)| *a == x.id)
        .map(|(_, v)| v)
}

/// The other instance that runs row `x`, by name.
fn elsewhere<'a>(app: &'a App, x: &ActivityRow) -> Option<&'a str> {
    let k = neil_orchestrator::service::registry_key(x.id);
    super::super::instances::live_in(app, &k)
}

fn act(x: &ActivityRow, a: Act) -> Root {
    Root::Lanes(Msg::Run(Op::Service(x.id, a)))
}

/// `s` `r` `b` `t` on a service row.
fn row_key(x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
    let a = match k.code {
        KeyCode::Char('s') => Act::Toggle,
        KeyCode::Char('r') => Act::Restart,
        KeyCode::Char('b') => Act::Browse,
        KeyCode::Char('t') => Act::Autostart,
        _ => return None,
    };
    Some(act(x, a))
}

fn muted(s: impl Into<String>) -> Node<Root> {
    text(s.into()).class("text-muted wrap shrink-0").into()
}

fn line(s: impl Into<String>) -> Node<Root> {
    text(s.into()).class("truncate shrink-0").into()
}

fn fact(label: &str, value: impl AsRef<str>) -> Node<Root> {
    line(format!("{label:<11}{}", value.as_ref()))
}

/// Keys the Details pane names under the facts.
pub const KEYS_LINE: &str = "s start/stop · r restart · b browser · t with Neil · j/k scroll";

impl KindView for Service {
    fn role(&self) -> Role {
        Role::Info
    }

    fn badge(&self, app: &App, x: &ActivityRow) -> Badge {
        let v = view(app, x);
        let mut b = status::service(v, elsewhere(app, x));
        // A watch shows its reading on the row: `pods · 3 pods · 2 ready · 1 Error`.
        if let Some(w) = v.and_then(|v| v.watch.as_ref())
            && !w.text.is_empty()
        {
            b.row = Some(format!("{} · {}", x.title, w.text));
        }
        b
    }

    fn pane(&self, app: &App, x: &ActivityRow) -> Option<Vec<Node<Root>>> {
        let v = view(app, x);
        let b = self.badge(app, x);
        let l = &app.lanes;
        // A saved command's row is titled by its name: Details show the command itself.
        let cmd = match v {
            Some(v) if v.name.is_some() && !v.line.is_empty() => v.line.clone(),
            _ => x.title.clone(),
        };
        let mut out = vec![line(format!("$ {cmd}"))];
        out.push(
            text(b.glyphs())
                .class(if b.needs {
                    "text-warning truncate shrink-0"
                } else {
                    "text-muted truncate shrink-0"
                })
                .into(),
        );
        out.extend(b.facts.iter().map(|(k, w)| fact(k, w)));
        let Some(v) = v else {
            out.push(muted("Not started here: s starts it."));
            out.push(muted(KEYS_LINE));
            return Some(out);
        };
        out.push(fact("Folder", &v.dir));
        if let Some(p) = v.port {
            out.push(fact("Port", format!("{p} (b opens it)")));
        }
        if let (true, Some(t)) = (v.running(), v.started_at) {
            out.push(fact(
                "Up for",
                super::super::watchlog::ago(app.home.snap.now - t),
            ));
        }
        out.push(fact(
            "Mode",
            match v.mode {
                Mode::Keep => "keep · up to 3 restarts",
                Mode::Once => "once",
            },
        ));
        if let Some(w) = &v.watch {
            out.extend(table(&w.head, &w.rows));
        }
        out.push(muted(KEYS_LINE));
        let all = v.lines.clone();
        // Follow the end, unless the user scrolled up and has not come back to it.
        let (top, h) = (l.dlist.top(), usize::from(l.dlist.rows()));
        if l.log_pinned.get() && h > 0 && top + h >= all.len() {
            l.log_pinned.set(false);
        }
        if !l.log_pinned.get() {
            l.dlist.scroll(i32::MAX / 2);
        }
        out.push(if all.is_empty() {
            muted("No output yet.")
        } else {
            Node::leaf(
                "grow",
                ScrollView {
                    id: super::super::ID_D.into(),
                    lines: all,
                    state: l.dlist.clone(),
                    moved: Root::Lanes(Msg::Scroll(super::super::Lane::Details, 0)),
                },
            )
        });
        Some(out)
    }

    fn target(&self, _app: &App, _x: &ActivityRow) -> Result<Target, &'static str> {
        Ok(Target::Pane("Showing the service's output"))
    }

    fn open_label(&self) -> &'static str {
        "Open output"
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        neil_ui::stage::keys::lanes::SERVICE
    }

    fn key(&self, _app: &App, x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
        row_key(x, k)
    }

    fn details_key(&self, app: &App, x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
        row_key(x, k).or_else(|| super::watch_cmd::VIEW.details_key(app, x, k))
    }

    fn adds(&self) -> &'static [AddRow] {
        &[AddRow {
            letter: 'd',
            label: "Run a service",
            mark: ("+", Role::Accent),
            flow: Flow::Field {
                label: "Command (once: … runs one time; … @ folder)",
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
        let spec = Spec::from_text(text, repo.clone())?;
        if spec.dir.is_none() && repo.is_none() {
            return Err("No repository here: add a folder as `@ <folder>`".into());
        }
        let title = cut(&spec.line(), MAX_TITLE);
        let at = spec.dir.clone().or(repo.clone()).unwrap_or_default();
        let mode = if spec.mode == Mode::Once {
            "once"
        } else {
            "keep"
        };
        let key = cut(&format!("{mode} {at} {}", spec.line()), MAX_ITEM_KEY);
        Ok(Op::Add(
            project,
            Step::AddItem {
                item: neil_core::kind::ActivityKind::Service.as_str().into(),
                key,
                title,
                repo,
                spec: Some(spec.to_json()),
            },
        ))
    }

    /// Earlier services and command watches, newest first, matched fuzzily (the snapshot).
    fn suggest(&self, app: &App, t: &str) -> Vec<String> {
        use neil_core::project::ActivityKind as K;
        let mut acts: Vec<_> = (app.home.snap.acts.iter())
            .filter(|a| a.kind == K::Service || a.kind == K::WatchCmd)
            .filter(|a| !a.title.trim().is_empty())
            .collect();
        acts.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        let mut seen: Vec<String> = vec![];
        for a in acts {
            let c = a.title.trim().to_string();
            if !seen.contains(&c) {
                seen.push(c);
            }
        }
        let mut v = neil_core::onboard::pick::fuzzy_filter(t, seen);
        v.truncate(SUGGESTIONS);
        v
    }
}

/// Rows of a watch's table Details show; more are counted.
pub const TABLE_ROWS: usize = 10;

/// A watch's table (`neil_core::watch::Summary`), columns padded, worst rows first.
fn table(head: &[String], rows: &[Vec<String>]) -> Vec<Node<Root>> {
    if head.is_empty() || rows.is_empty() {
        return vec![];
    }
    let shown = &rows[..rows.len().min(TABLE_ROWS)];
    let w: Vec<usize> = (0..head.len())
        .map(|i| {
            (shown
                .iter()
                .map(|r| r.get(i).map_or(0, |c| c.chars().count())))
            .chain([head[i].chars().count()])
            .max()
            .unwrap_or(0)
        })
        .collect();
    let fmt = |cells: &[String]| {
        let last = cells.len().saturating_sub(1);
        (cells.iter().enumerate())
            .map(|(i, c)| {
                if i == last {
                    c.clone()
                } else {
                    format!("{c:<width$}", width = w.get(i).copied().unwrap_or(0))
                }
            })
            .collect::<Vec<_>>()
            .join("  ")
    };
    let mut out: Vec<Node<Root>> =
        vec![text(fmt(head)).class("text-muted truncate shrink-0").into()];
    out.extend(shown.iter().map(|r| line(fmt(r))));
    if rows.len() > TABLE_ROWS {
        out.push(muted(format!("… {} more", rows.len() - TABLE_ROWS)));
    }
    out
}

/// `s` cut to `n` characters (one line).
fn cut(s: &str, n: usize) -> String {
    let one: String = s.chars().map(|c| if c == '\n' { ' ' } else { c }).collect();
    one.chars().take(n).collect()
}
