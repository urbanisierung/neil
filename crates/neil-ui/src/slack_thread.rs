//! "Post to Slack thread": a small form (channel, root text, thread text) that posts one root
//! message and, at once, a first reply in its thread (docs/SLACK_THREADS.md). It has no
//! Slack logic: the app posts through Claude's Slack connector; this module only edits the
//! fields, decides what a key does and what the dialog shows. Nothing is sent without
//! Enter on the thread field (or the commit key `Ctrl+S`). When the root is posted and the thread reply
//! fails, `r` retries the reply only.
use crate::{KeyChord, lineedit::LineEdit, lineedit::Outcome, view::Hint};

pub const ROOT_MAX: usize = 1_000;
pub const THREAD_MAX: usize = 8_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Channel,
    Root,
    Thread,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Editing,
    /// A background call is running: only Esc works.
    Posting,
    /// The root is in Slack, the thread reply is not.
    Partial {
        channel: String,
        ts: String,
        error: String,
    },
    Done {
        channel: String,
        ts: String,
    },
}

/// What the form starts with (from the selected session, or empty).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prefill {
    pub channel: String,
    pub root: String,
    pub thread: String,
}

#[derive(Clone, Debug)]
pub struct SlackThreadUi {
    pub channel: LineEdit,
    pub root: LineEdit,
    pub thread: LineEdit,
    pub focus: Field,
    pub phase: Phase,
    /// A problem or result, one line.
    pub note: Option<String>,
    /// Channel and ts of the root once it is in Slack (what a thread retry replies to).
    pub root_ref: Option<(String, String)>,
    pub closed: bool,
}

pub enum SlackEvent {
    Key(KeyChord, Option<String>),
    Paste(String),
    Result(SlackOutcome),
}

/// How a background post ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlackOutcome {
    Posted {
        channel: String,
        ts: String,
    },
    /// Root posted, thread reply failed.
    Partial {
        channel: String,
        ts: String,
        error: String,
    },
    /// The retry of the thread reply worked.
    ThreadRetried,
    Failed(String),
}

/// What the shell runs off the UI thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlackCmd {
    Post {
        channel: String,
        root: String,
        thread: String,
    },
    RetryThread {
        channel: String,
        ts: String,
        thread: String,
    },
}

impl SlackThreadUi {
    pub fn open(p: Prefill) -> Self {
        let mut channel = LineEdit::with_text(&p.channel, false);
        channel.max_chars = Some(80);
        let mut root = LineEdit::with_text(&p.root, false);
        root.max_chars = Some(ROOT_MAX);
        let mut thread = LineEdit::with_text(&p.thread, true);
        thread.max_chars = Some(THREAD_MAX);
        channel.set_layout(100, 1);
        root.set_layout(100, 1);
        thread.set_layout(100, 5);
        let focus = if p.channel.trim().is_empty() {
            Field::Channel
        } else {
            Field::Thread
        };
        Self {
            channel,
            root,
            thread,
            focus,
            phase: Phase::Editing,
            note: None,
            root_ref: None,
            closed: false,
        }
    }

    pub fn field_mut(&mut self, f: Field) -> &mut LineEdit {
        match f {
            Field::Channel => &mut self.channel,
            Field::Root => &mut self.root,
            Field::Thread => &mut self.thread,
        }
    }
}

fn next(f: Field, back: bool) -> Field {
    use Field::*;
    match (f, back) {
        (Channel, false) => Root,
        (Root, false) => Thread,
        (Thread, false) => Channel,
        (Channel, true) => Thread,
        (Root, true) => Channel,
        (Thread, true) => Root,
    }
}

pub fn reduce(u: &mut SlackThreadUi, ev: SlackEvent) -> Vec<SlackCmd> {
    match ev {
        SlackEvent::Result(o) => {
            result(u, o);
            vec![]
        }
        SlackEvent::Paste(t) => {
            if matches!(u.phase, Phase::Editing) {
                let f = u.focus;
                u.field_mut(f).paste(&t);
            }
            vec![]
        }
        SlackEvent::Key(c, typed) => key(u, &c, typed.as_deref()),
    }
}

fn result(u: &mut SlackThreadUi, o: SlackOutcome) {
    match o {
        SlackOutcome::Posted { channel, ts } => {
            u.note = Some("Posted the message and its thread reply".into());
            u.phase = Phase::Done { channel, ts };
        }
        SlackOutcome::ThreadRetried => {
            let (channel, ts) = u.root_ref.clone().unwrap_or_default();
            u.note = Some("Posted the thread reply".into());
            u.phase = Phase::Done { channel, ts };
        }
        SlackOutcome::Partial { channel, ts, error } => {
            u.note = None;
            u.root_ref = Some((channel.clone(), ts.clone()));
            u.phase = Phase::Partial { channel, ts, error };
        }
        SlackOutcome::Failed(error) => match u.root_ref.clone() {
            // A retry failed: the root is still in Slack, keep offering the retry.
            Some((channel, ts)) => {
                u.note = None;
                u.phase = Phase::Partial { channel, ts, error };
            }
            // Nothing is in Slack: back to the form with what was typed.
            None => {
                u.note = Some(error);
                u.phase = Phase::Editing;
            }
        },
    }
}

fn key(u: &mut SlackThreadUi, c: &KeyChord, typed: Option<&str>) -> Vec<SlackCmd> {
    if c.key == "esc" && !c.ctrl && !c.alt {
        u.closed = true;
        return vec![];
    }
    match u.phase.clone() {
        Phase::Posting => vec![],
        Phase::Done { .. } => {
            if c.key == "enter" {
                u.closed = true;
            }
            vec![]
        }
        Phase::Partial { channel, ts, .. } => {
            if !c.ctrl && !c.alt && c.key == "r" {
                u.phase = Phase::Posting;
                u.note = None;
                return vec![SlackCmd::RetryThread {
                    channel,
                    ts,
                    thread: u.thread.as_str().to_string(),
                }];
            }
            vec![]
        }
        Phase::Editing => edit(u, c, typed),
    }
}

fn edit(u: &mut SlackThreadUi, c: &KeyChord, typed: Option<&str>) -> Vec<SlackCmd> {
    let plain = !c.ctrl && !c.alt;
    if c.key == "tab" && plain {
        u.focus = next(u.focus, c.shift);
        return vec![];
    }
    if (c.key == "enter" && c.ctrl && !c.alt)
        || crate::stage::keys::commit::is(&c.clone().normalized())
    {
        return submit(u);
    }
    if let Some(t) = typed.filter(|t| plain && !t.is_empty() && !t.chars().any(char::is_control)) {
        let f = u.focus;
        u.field_mut(f).insert_text(t);
        u.note = None;
        return vec![];
    }
    let f = u.focus;
    let out = u.field_mut(f).handle(c);
    match out {
        Outcome::Commit if f == Field::Thread => submit(u),
        Outcome::Commit => {
            u.focus = next(f, false);
            vec![]
        }
        Outcome::Edited => {
            u.note = None;
            vec![]
        }
        _ => vec![],
    }
}

fn submit(u: &mut SlackThreadUi) -> Vec<SlackCmd> {
    let (ch, root, thread) = (
        u.channel.as_str().trim().to_string(),
        u.root.as_str().trim().to_string(),
        u.thread.as_str().trim().to_string(),
    );
    let missing = [
        (ch.is_empty(), Field::Channel, "Channel is empty"),
        (root.is_empty(), Field::Root, "Root message is empty"),
        (thread.is_empty(), Field::Thread, "Thread text is empty"),
    ]
    .into_iter()
    .find(|m| m.0);
    if let Some((_, f, msg)) = missing {
        u.focus = f;
        u.note = Some(msg.into());
        return vec![];
    }
    u.phase = Phase::Posting;
    u.note = None;
    vec![SlackCmd::Post {
        channel: ch,
        root,
        thread,
    }]
}

#[derive(Clone, PartialEq)]
pub struct FieldView {
    pub label: &'static str,
    pub lines: Vec<crate::lineedit::VisLine>,
    pub focus: bool,
    pub chars: String,
}

#[derive(Clone, PartialEq)]
pub struct SlackView {
    pub title: String,
    pub fields: Vec<FieldView>,
    /// The state in one line (posting, root posted, done).
    pub status: Option<String>,
    pub note: Option<String>,
    pub hints: Vec<Hint>,
}

pub fn view(u: &SlackThreadUi) -> SlackView {
    let editing = matches!(u.phase, Phase::Editing);
    let f = |label, e: &LineEdit, fld, max: usize| FieldView {
        label,
        lines: e.view(),
        focus: editing && u.focus == fld,
        chars: format!("{}/{max}", e.as_str().chars().count()),
    };
    let h = |k: &str, l: &str| Hint {
        keys: k.into(),
        label: l.into(),
    };
    let (status, hints) = match &u.phase {
        Phase::Editing => (
            None,
            vec![
                h("Tab", "next field"),
                h("Enter", "post (thread field)"),
                h("Shift+Enter", "new line"),
                h("Esc", "cancel"),
            ],
        ),
        Phase::Posting => (
            Some("Posting through Claude's Slack connector…".into()),
            vec![h("Esc", "close")],
        ),
        Phase::Partial { channel, ts, error } => (
            Some(format!(
                "Root posted ({channel} {ts}); thread reply failed: {error}"
            )),
            vec![h("r", "retry thread reply only"), h("Esc", "close")],
        ),
        Phase::Done { channel, ts } => (
            Some(format!("Posted to {channel} at {ts}")),
            vec![h("Enter", "close"), h("Esc", "close")],
        ),
    };
    SlackView {
        title: "Post to Slack thread".into(),
        fields: vec![
            f("Channel", &u.channel, Field::Channel, 80),
            f(
                "Root (short, e.g. @Claude …)",
                &u.root,
                Field::Root,
                ROOT_MAX,
            ),
            f(
                "Thread reply (details)",
                &u.thread,
                Field::Thread,
                THREAD_MAX,
            ),
        ],
        status,
        note: u.note.clone(),
        hints,
    }
}
