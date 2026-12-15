//! "Send feedback to Neil": the dialog state (pure, like [`crate::capabilities`]).
//!
//! The user picks a kind, types a title and text and sees the exact issue that will open on
//! GitHub (`neil_runner::feedback`). Enter on "Open on GitHub" yields a link for the shell to
//! hand to the browser; nothing is sent by Neil and no token is involved.
use crate::{keymap::KeyChord, view::Hint};
use neil_runner::feedback::{Built, Draft, EnvFacts, Kind, build};

/// The focusable parts of the dialog, in Tab order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Kind,
    Title,
    Text,
    Env,
    Send,
}

impl Field {
    const ORDER: [Field; 5] = [
        Field::Kind,
        Field::Title,
        Field::Text,
        Field::Env,
        Field::Send,
    ];

    fn step(self, back: bool) -> Field {
        let i = Self::ORDER.iter().position(|f| *f == self).unwrap_or(0);
        let n = Self::ORDER.len();
        Self::ORDER[if back { (i + n - 1) % n } else { (i + 1) % n }]
    }
}

/// What a key asks the shell to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedbackEvent {
    None,
    Close,
    /// Hand this link to the browser, then close.
    Open(String),
    /// Not ready to send (what is missing).
    Invalid(&'static str),
    /// Draft title and details with the AI: the shell runs it off the UI thread and answers
    /// with [`FeedbackUi::apply_draft`] or [`FeedbackUi::draft_failed`].
    Draft {
        kind: Kind,
        note: String,
    },
    /// Throw away the agent draft this dialog shows (its id), then close.
    Discard(String),
}

#[derive(Clone, Debug)]
pub struct FeedbackUi {
    pub kind: Kind,
    pub title: String,
    pub text: String,
    pub include_env: bool,
    pub focus: Field,
    pub env: EnvFacts,
    /// `$HOME` of this process, so its paths are hidden in the text.
    pub home: Option<String>,
    /// A drafting run is under way (keys that start another are ignored).
    pub busy: bool,
    /// Where the text came from: "Drafted by AI", "Plain template: ...", "Agent draft from X".
    pub note: Option<String>,
    /// The agent draft this dialog shows; opening the issue (or discarding) removes it.
    pub draft_id: Option<String>,
}

/// What the overlay draws.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedbackView {
    pub kind: Kind,
    pub title: String,
    pub text: String,
    pub include_env: bool,
    pub focus: Field,
    /// Exactly what the issue will contain.
    pub preview: Vec<String>,
    /// "hidden: 1 emails" or empty.
    pub hidden: String,
    pub truncated: bool,
    pub url_len: usize,
    pub can_send: bool,
    pub busy: bool,
    pub note: Option<String>,
    pub hints: Vec<Hint>,
}

impl FeedbackUi {
    pub fn new(kind: Kind, env: EnvFacts, home: Option<String>) -> Self {
        Self {
            kind,
            title: String::new(),
            text: String::new(),
            include_env: true,
            focus: Field::Title,
            env,
            home,
            busy: false,
            note: None,
            draft_id: None,
        }
    }

    /// The dialog for a draft an agent left: kind, title and text filled, ready to review.
    pub fn from_agent(
        d: &neil_runner::feedback::AgentDraft,
        env: EnvFacts,
        home: Option<String>,
    ) -> Self {
        let mut u = Self::new(d.kind, env, home);
        u.title = d.title.clone();
        u.text = d.body.clone();
        u.focus = Field::Send;
        u.note = Some(format!(
            "Draft from {}: review and edit it. Nothing is sent until you open it.",
            d.agent
        ));
        u.draft_id = Some(d.id.clone());
        u
    }

    /// Puts a drafted title and text into the dialog (the user can still edit both).
    pub fn apply_draft(&mut self, title: String, text: String, note: String) {
        self.title = title;
        self.text = text;
        self.note = Some(note);
        self.busy = false;
        self.focus = Field::Send;
    }

    /// The drafting run could not be started or failed; the dialog stays as it was.
    pub fn draft_failed(&mut self, why: String) {
        self.busy = false;
        self.note = Some(why);
    }

    pub fn built(&self) -> Built {
        build(
            &Draft {
                kind: self.kind,
                title: self.title.clone(),
                text: self.text.clone(),
                include_env: self.include_env,
            },
            &self.env,
            self.home.as_deref(),
        )
    }

    fn ready(&self) -> Result<(), &'static str> {
        if self.title.trim().is_empty() {
            Err("Add a short title first")
        } else if self.text.trim().is_empty() {
            Err("Describe it in a few words first")
        } else {
            Ok(())
        }
    }

    fn send(&self) -> FeedbackEvent {
        match self.ready() {
            Ok(()) => FeedbackEvent::Open(self.built().url),
            Err(m) => FeedbackEvent::Invalid(m),
        }
    }

    /// A key. `typed` is the text the key produced, when it is printable.
    pub fn key(&mut self, c: &KeyChord, typed: Option<&str>) -> FeedbackEvent {
        match c.key.as_str() {
            "esc" => return FeedbackEvent::Close,
            "tab" => {
                self.focus = self.focus.step(c.shift);
                return FeedbackEvent::None;
            }
            "enter" if c.ctrl => return self.send(),
            _ if crate::stage::keys::commit::is(&c.clone().normalized()) => return self.send(),
            "g" if c.ctrl => {
                if self.busy {
                    return FeedbackEvent::None;
                }
                self.busy = true;
                self.note = Some("Drafting with AI...".into());
                // The note is what the user typed so far: details, else the title.
                let note = if self.text.trim().is_empty() {
                    self.title.clone()
                } else {
                    self.text.clone()
                };
                return FeedbackEvent::Draft {
                    kind: self.kind,
                    note,
                };
            }
            "d" if c.ctrl => {
                if let Some(id) = self.draft_id.clone() {
                    return FeedbackEvent::Discard(id);
                }
            }
            _ => {}
        }
        match self.focus {
            Field::Kind => match c.key.as_str() {
                "left" | "h" => self.kind = self.kind.prev(),
                "right" | "l" => self.kind = self.kind.next(),
                "up" => self.focus = self.focus.step(true),
                "down" | "enter" => self.focus = self.focus.step(false),
                "b" => self.kind = Kind::Bug,
                "f" => self.kind = Kind::Feature,
                "i" => self.kind = Kind::Improvement,
                _ => {}
            },
            Field::Title | Field::Text => {
                let multi = self.focus == Field::Text;
                match c.key.as_str() {
                    "backspace" => {
                        self.buf().pop();
                    }
                    "enter" if multi => self.buf().push('\n'),
                    "enter" | "down" => self.focus = self.focus.step(false),
                    "up" => self.focus = self.focus.step(true),
                    _ => {
                        if let Some(t) = typed
                            .filter(|_| !c.ctrl && !c.alt)
                            .filter(|t| !t.chars().any(|ch| ch.is_control()))
                        {
                            self.buf().push_str(t);
                        }
                    }
                }
            }
            Field::Env => match c.key.as_str() {
                "space" | " " | "enter" => self.include_env = !self.include_env,
                "up" => self.focus = self.focus.step(true),
                "down" => self.focus = self.focus.step(false),
                _ => {}
            },
            Field::Send => match c.key.as_str() {
                "enter" | "space" | " " => return self.send(),
                "up" => self.focus = self.focus.step(true),
                _ => {}
            },
        }
        FeedbackEvent::None
    }

    fn buf(&mut self) -> &mut String {
        if self.focus == Field::Title {
            &mut self.title
        } else {
            &mut self.text
        }
    }

    pub fn view(&self) -> FeedbackView {
        let b = self.built();
        let hidden = b.scrubbed.summary();
        let mut hints = vec![
            Hint {
                keys: "Tab".into(),
                label: "next field".into(),
            },
            Hint {
                keys: "Ctrl+G".into(),
                label: if self.title.is_empty() && self.text.is_empty() {
                    "draft with AI".into()
                } else {
                    "redraft with AI".into()
                },
            },
            Hint {
                keys: crate::stage::keys::commit::words(),
                label: "open on GitHub".into(),
            },
            Hint {
                keys: "Esc".into(),
                label: "cancel".into(),
            },
        ];
        if self.draft_id.is_some() {
            hints.insert(
                3,
                Hint {
                    keys: "Ctrl+D".into(),
                    label: "discard draft".into(),
                },
            );
        }
        FeedbackView {
            kind: self.kind,
            title: self.title.clone(),
            text: self.text.clone(),
            include_env: self.include_env,
            focus: self.focus,
            preview: b.preview().lines().map(str::to_string).collect(),
            hidden: if hidden.is_empty() {
                hidden
            } else {
                format!("hidden before sending: {hidden}")
            },
            truncated: b.truncated,
            url_len: b.url.len(),
            can_send: self.ready().is_ok(),
            busy: self.busy,
            note: self.note.clone(),
            hints,
        }
    }
}
