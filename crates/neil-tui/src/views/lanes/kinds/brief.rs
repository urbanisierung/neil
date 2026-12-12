//! The brief form (H20): a session started from a row (an issue's `s`; runs and plugin
//! rows call it too). The brief is shown and editable before anything is sent: text from
//! outside (an issue body, a log) is loaded on a job, capped and redacted there, and the
//! whole brief passes the redactor again at `Ctrl+S`. `Ctrl+T` picks local or cloud; the usage
//! preflight line shows under it. The session files under the row (`Op::StartUnder`).
//! Nothing spends tokens before `Ctrl+S`.

use super::super::{Msg as Lanes, Op};
use crate::ui::textarea::{Edit, TextArea};
use crate::ui::{Node, col, modal, text};
use crate::views::home::store::Store;
use crate::{App, Msg as Root};
use neil_core::project::{ActivityId, ProjectId};
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Hit id of the brief field.
pub const ID: &str = "lanes.brief";

/// The longest brief sent (title, address and a body of at most 4,000 characters).
pub const MAX_BRIEF: usize = 4_400;

/// Reads the brief of a row (on a job): the row's key -> the text, or why not.
pub type Load = fn(&dyn Store, &str) -> Result<String, String>;

/// What the form is for.
#[derive(Clone, Debug)]
pub struct Req {
    /// The row the session files under.
    pub parent: ActivityId,
    pub project: ProjectId,
    /// The row's title (the form's title).
    pub title: String,
    /// The row's key (what [`Load`] reads).
    pub key: String,
    /// `None`: the brief starts empty.
    pub load: Option<Load>,
}

#[derive(Debug)]
pub struct State {
    pub req: Req,
    /// Start in the cloud (`false`: on this machine).
    pub cloud: bool,
    /// The brief (`None`: loading).
    pub field: Option<TextArea>,
    pub error: Option<String>,
    /// Jobs not yet handed to a runner (tests drain them).
    pub pending: Vec<(Load, String)>,
}

impl State {
    pub fn new(req: Req) -> Self {
        let mut s = Self {
            pending: vec![],
            cloud: false,
            field: None,
            error: None,
            req,
        };
        match s.req.load {
            Some(l) => s.pending.push((l, s.req.key.clone())),
            None => s.field = Some(TextArea::default()),
        }
        s
    }

    /// The brief as the field holds it.
    pub fn text(&self) -> Option<String> {
        self.field.as_ref().map(TextArea::text)
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Open(Req),
    /// The brief of row key `.0` was read.
    Loaded(String, Result<String, String>),
    Key(KeyEvent),
    Paste(String),
    /// Local or cloud.
    Toggle,
    Start,
    Back,
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Brief(m))
}

/// The brief as it may be sent, or why not: not empty, at most [`MAX_BRIEF`] characters,
/// redacted.
pub fn finish(t: &str) -> Result<String, String> {
    let t = t.trim();
    if t.is_empty() {
        return Err("The brief is empty".into());
    }
    let n = t.chars().count();
    if n > MAX_BRIEF {
        return Err(format!(
            "The brief has {n} characters; at most {MAX_BRIEF} are sent"
        ));
    }
    Ok(neil_runner::Redactor::default().redact(t))
}

fn run_pending(app: &mut App) {
    let Some(st) = app.lanes.brief.as_mut() else {
        return;
    };
    let Some(s) = app.home.store.clone() else {
        // Nothing to read from: the brief starts empty, and says why.
        for (_, k) in std::mem::take(&mut st.pending) {
            apply(st, Msg::Loaded(k, Err("no store to read from".into())));
        }
        return;
    };
    let Some(j) = app.jobs.as_ref() else {
        return;
    };
    for (load, key) in std::mem::take(&mut st.pending) {
        let s = s.clone();
        j.run(move |send| {
            let r = load(s.as_ref(), &key);
            send(wrap(Msg::Loaded(key, r)));
        });
    }
}

fn apply(st: &mut State, m: Msg) {
    match m {
        Msg::Loaded(k, r) if k == st.req.key && st.field.is_none() => match r {
            Ok(t) => st.field = Some(TextArea::with_text(&t)),
            Err(e) => {
                // The form stays usable: the user writes the brief.
                st.error = Some(format!("Could not read it: {e}"));
                st.field = Some(TextArea::default());
            }
        },
        Msg::Key(k) => {
            if let Some(f) = st.field.as_mut() {
                f.key(&k);
            }
        }
        Msg::Paste(t) => {
            if let Some(f) = st.field.as_mut() {
                f.paste(&t);
            }
        }
        Msg::Toggle => st.cloud = !st.cloud,
        _ => {}
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut crate::rt::Fx) {
    match m {
        Msg::Open(req) => {
            app.lanes.brief = Some(State::new(req));
        }
        Msg::Back => {
            app.lanes.brief = None;
            return;
        }
        Msg::Key(k) if app.lanes.brief.as_ref().is_some_and(|s| s.field.is_some()) => {
            let edit = (app.lanes.brief.as_mut())
                .and_then(|s| s.field.as_mut())
                .map(|f| f.key(&k));
            match edit {
                Some(Edit::Send) => return update(app, Msg::Start, fx),
                Some(Edit::Cancel) => app.lanes.brief = None,
                _ => {}
            }
            return;
        }
        Msg::Start => {
            let Some(st) = app.lanes.brief.as_mut() else {
                return;
            };
            let Some(t) = st.text() else {
                st.error = Some("The brief is still loading".into());
                return;
            };
            match finish(&t) {
                Ok(prompt) => {
                    let op = Op::StartUnder {
                        parent: st.req.parent,
                        project: st.req.project,
                        prompt,
                        cloud: st.cloud,
                    };
                    app.lanes.brief = None;
                    app.lanes.status = "Starting the session…".into();
                    super::super::update(app, Lanes::Run(op), fx);
                }
                Err(e) => st.error = Some(e),
            }
            return;
        }
        m => {
            if let Some(st) = app.lanes.brief.as_mut() {
                apply(st, m);
            }
        }
    }
    run_pending(app);
}

/// Whether the brief field has the keyboard.
pub fn typing(app: &App) -> bool {
    app.lanes.brief.as_ref().is_some_and(|s| s.field.is_some())
}

/// Keys while the form is open.
pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = app.lanes.brief.as_ref()?;
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl && k.code == KeyCode::Char('s') {
        return Some(wrap(Msg::Start));
    }
    // `Tab` moves the focus between widgets before the lanes see it: `Ctrl+T` toggles.
    if ctrl && k.code == KeyCode::Char('t') {
        return Some(wrap(Msg::Toggle));
    }
    if s.field.is_some() {
        return Some(wrap(Msg::Key(*k)));
    }
    (k.code == KeyCode::Esc).then(|| wrap(Msg::Back))
}

/// A paste while the brief field is open.
pub fn paste(app: &App, t: String) -> Option<Root> {
    typing(app).then(|| wrap(Msg::Paste(t)))
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let s = app.lanes.brief.as_ref()?;
    let muted = |t: String| -> Node<Root> { text(t).class("text-muted truncate shrink-0").into() };
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    let h = app.rows.saturating_sub(4).clamp(10, 28);
    let (l, c) = if s.cloud {
        ("( )", "(•)")
    } else {
        ("(•)", "( )")
    };
    let mut body: Vec<Node<Root>> = vec![
        text(format!("Where: {l} this machine  {c} cloud"))
            .class("text-info truncate shrink-0")
            .into(),
    ];
    if let Some(t) = super::super::usage::preflight_line(app) {
        body.push(muted(t));
    }
    match &s.field {
        None => body.push(muted("Reading the brief…".into())),
        Some(f) => {
            body.push(muted(
                "Brief (nothing is sent before Ctrl+S; redacted on start):".into(),
            ));
            let rows = h.saturating_sub(9).max(3);
            body.push(Node::leaf(
                &format!("h-{rows} shrink-0"),
                f.view(ID, "What the session should do", true),
            ));
        }
    }
    if let Some(e) = &s.error {
        body.push(text(e.clone()).class("text-danger wrap shrink-0").into());
    }
    body.push(muted(hints::fit(
        &[hints::BRIEF],
        usize::from(wd.saturating_sub(4)),
    )));
    Some(modal(
        &format!("Start a session · {}", s.req.title),
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Back),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brief_is_capped_and_redacted() {
        assert!(finish("  ").is_err());
        assert!(finish(&"x".repeat(MAX_BRIEF + 1)).is_err());
        let tok = format!("ghp_{}", "a1B2".repeat(9));
        let out = finish(&format!("fix it, token {tok}")).unwrap();
        assert!(!out.contains(&tok), "{out}");
        assert_eq!(finish("Fix the login").unwrap(), "Fix the login");
    }

    #[test]
    fn a_form_without_a_loader_starts_empty() {
        let s = State::new(Req {
            parent: 1,
            project: 2,
            title: "t".into(),
            key: "k".into(),
            load: None,
        });
        assert_eq!(s.text().as_deref(), Some(""));
        assert!(s.pending.is_empty());
    }
}
