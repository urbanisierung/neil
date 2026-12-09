//! What a watched session said, read from what Neil has stored (stage-spec §7, §7.1, §7.2,
//! §7.6, §17 row 18; PLAN task 8.2): its last message, the question of the away card, its
//! recap with the time, and the status detail as the reason of a failed session.
//!
//! Pure and feature-free: no I/O, no clock, no network. The reader reads the session's
//! events the window already loaded (`SessionDetail::events`) and nothing else. Built on
//! data change (a detail load, a board read), never per frame. A time is unix seconds;
//! the GUI makes the text with [`super::activity::time_text`].
//!
//! **Stage only (I10).** Everything here is text of the session: it is shown in the stage
//! pane and nowhere else. The Line, the strip, a notice, a peek and a lens row never call
//! this module (`tests/stage_safety.rs` checks the sources and the view-models).
//!
//! What is stored: the cloud source writes one `session.cloud_status` event per change of
//! a session's state or detail. Its data is the session's row of that check:
//!
//! | Field | Content |
//! |-------|---------|
//! | `state` | `cloud_waiting`, `cloud_failed`, … |
//! | `detail` | what the session says it waits for, or why it failed (`summary.status_detail`) |
//! | `pending_action` | the tool call that waits for a permission |
//! | `recap` | the session's own summary |
//! | `last_message` | the text of its last message, when a source stores it |
//! | `last_message_at` | unix seconds of that message, when known |
//!
//! Every text is masked by the source before it is stored and is masked again here.
//!
//! Readings (the spec names the blocks; these are the rules on today's data):
//! - **The newest status event is the session's row now.** The last message, the question
//!   and the failure reason are read from it and from no older event: an older text would
//!   be shown as today's. The recap is the newest one stored (as the classic brief reads
//!   it), with the time of its event.
//! - **`last_message` is not in the session list of claude.ai**, and Neil makes no extra
//!   call for it. A source that has the text stores it in the status event; until then
//!   the read fails with [`Unread::NotReported`] and the block is left out (§7.2).
//! - **`read {time}`** is the time Neil stored the text: `last_message_at` when the event
//!   has one, else the time of the event.
//! - **The question of the away card**, in this order: the pending action (a permission
//!   ask); the last sentence of the last message that ends with `?` ("From its last
//!   message"); the status detail of a waiting session ("From its status on claude.ai").
//!   A status detail is used only when the event's state is `cloud_waiting`, and as the
//!   failure reason only when it is `cloud_failed`.
//! - **A cut text** ends at a word with " …" and is never longer than its limit.
use super::pane::PaneSrc;
use neil_core::Event;
use neil_runner::Redactor;

/// Most characters of the last message on the stage (§7).
pub const MESSAGE_CHARS: usize = 500;
/// Most characters of the question on the away card.
pub const QUESTION_CHARS: usize = 200;
/// Most characters of a status detail shown as a reason.
pub const REASON_CHARS: usize = 300;

/// The card head of an ask on claude.ai (§7.2).
pub const HEAD_ANSWER: &str = "ANSWER ON CLAUDE.AI";
/// The card head of a permission ask on claude.ai.
pub const HEAD_PERMISSION: &str = "PERMISSION · ON CLAUDE.AI";
/// The card head of a failed watched session (§7.6).
pub const HEAD_FAILED: &str = "FAILED ON CLAUDE.AI";
/// The away card when the question is unknown (§17 row 18).
pub const QUESTION_UNKNOWN: &str = "It waits for you. Neil could not read what it asks.";
/// The first line of the card of a failed watched session.
pub const FAILED_TITLE: &str = "It stopped with an error.";

/// The card of a session with no claude.ai link (§7.6, §17 row 20).
pub const NO_LINK: &str = "Neil found this session on GitHub only. It has no claude.ai link.";

const STATUS: &str = "session.cloud_status";

/// Why a read gave no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unread {
    /// The window has not loaded the session's record yet.
    NotLoaded,
    /// No status event is stored for the session.
    NoStatus,
    /// The status is stored; the text is not in it.
    NotReported,
    /// The last message is stored; no sentence of it asks.
    NoQuestion,
}

impl Unread {
    /// The reason under [`QUESTION_UNKNOWN`] on the away card.
    pub fn question_reason(self) -> &'static str {
        match self {
            Unread::NotLoaded => {
                "Neil has not read this session's record yet. The question is on claude.ai."
            }
            Unread::NoStatus => {
                "Neil has no status from claude.ai for this session yet. The question is on claude.ai."
            }
            Unread::NotReported => {
                "claude.ai reported the state but not the question. The question is on claude.ai."
            }
            Unread::NoQuestion => {
                "Neil found no question in its last message. The question is on claude.ai."
            }
        }
    }

    /// Why the block "Its last message" is left out.
    pub fn message_reason(self) -> &'static str {
        match self {
            Unread::NotLoaded => "Neil has not read this session's record yet.",
            Unread::NoStatus => "Neil has no status from claude.ai for this session yet.",
            Unread::NotReported | Unread::NoQuestion => {
                "claude.ai reported the state but not the last message."
            }
        }
    }
}

/// One line of the session's own text: masked, controls out, white space folded.
fn clean(red: &Redactor, s: &str) -> String {
    let plain: String = (s.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let one_line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    red.redact(&one_line)
}

/// At most `max` characters: a longer text is cut at a word and ends with " …".
pub fn cut(s: &str, max: usize) -> String {
    const MARK: &str = " …";
    if s.chars().count() <= max {
        return s.to_string();
    }
    let room = max.saturating_sub(MARK.chars().count());
    // One character more than the room: a word that ends at the room is whole.
    let head: Vec<char> = s.chars().take(room + 1).collect();
    let end = match head.iter().rposition(|c| c.is_whitespace()) {
        Some(i) if i > 0 => i,
        _ => room,
    };
    let kept: String = head[..end].iter().collect();
    format!("{}{MARK}", kept.trim_end())
}

/// The field of the event as cleaned text; `None` when it is absent or empty.
fn field(e: &Event, key: &str, red: &Redactor) -> Option<String> {
    let t = clean(red, e.data[key].as_str()?);
    (!t.is_empty()).then_some(t)
}

/// The newest status event: the session's row at its last change.
fn newest_status(events: Option<&[Event]>) -> Result<&Event, Unread> {
    let events = events.ok_or(Unread::NotLoaded)?;
    (events.iter().rev())
        .find(|e| e.kind == STATUS)
        .ok_or(Unread::NoStatus)
}

/// The stored last message of a watched session, for the block "Its last message".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastMessage {
    /// Masked, one paragraph, at most [`MESSAGE_CHARS`] characters.
    pub text: String,
    /// Unix seconds Neil read it.
    pub read_at: i64,
}

impl LastMessage {
    /// The right side of the block head: `read Tue 14:03 · the rest is on claude.ai`.
    /// `time`: the clock time of a unix second ([`super::activity::time_text`]).
    pub fn head(&self, time: &dyn Fn(i64) -> String) -> String {
        format!("read {} · the rest is on claude.ai", time(self.read_at))
    }
}

/// The whole stored message and its time, before the cut.
fn full_message(events: Option<&[Event]>, red: &Redactor) -> Result<(String, i64), Unread> {
    let e = newest_status(events)?;
    let text = field(e, "last_message", red).ok_or(Unread::NotReported)?;
    let at = (e.data["last_message_at"].as_i64())
        .filter(|t| *t > 0)
        .unwrap_or_else(|| e.ts.unix_timestamp());
    Ok((text, at))
}

/// The stored last message. `events`: the session's events, oldest first; `None` while
/// the record is not loaded. `Err`: the read failed and the block is left out (§7.2).
pub fn last_message(events: Option<&[Event]>) -> Result<LastMessage, Unread> {
    let (text, read_at) = full_message(events, &Redactor::default())?;
    Ok(LastMessage {
        text: cut(&text, MESSAGE_CHARS),
        read_at,
    })
}

/// The newest recap of a watched session, for the block "What it did".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recap {
    /// The recap in sentences ([`crate::brief::recap_of`]), masked.
    pub lines: Vec<String>,
    /// Unix seconds of the status event that carried it.
    pub at: i64,
}

impl Recap {
    /// The right side of the block head: `claude.ai · Tue 14:03`.
    pub fn head(&self, time: &dyn Fn(i64) -> String) -> String {
        format!("claude.ai · {}", time(self.at))
    }
}

/// The newest stored recap with its time; `None` when the session has none.
pub fn recap(events: &[Event]) -> Option<Recap> {
    let red = Redactor::default();
    (events.iter().rev())
        .filter(|e| e.kind == STATUS)
        .find_map(|e| {
            let lines: Vec<String> = (crate::brief::recap_of(std::slice::from_ref(e)).iter())
                .map(|l| red.redact(l))
                .collect();
            (!lines.is_empty()).then(|| Recap {
                lines,
                at: e.ts.unix_timestamp(),
            })
        })
}

/// The status detail of the session's row now: what claude.ai says about its state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusDetail {
    /// The state of the status event (`cloud_waiting`, `cloud_failed`, …).
    pub state: String,
    /// Masked, at most [`REASON_CHARS`] characters.
    pub text: String,
    /// Unix seconds of the status event.
    pub at: i64,
}

/// The detail of the newest status event; `None` when there is none or it is empty.
pub fn status_detail(events: &[Event]) -> Option<StatusDetail> {
    let e = newest_status(Some(events)).ok()?;
    let text = field(e, "detail", &Redactor::default())?;
    Some(StatusDetail {
        state: e.data["state"].as_str().unwrap_or_default().to_string(),
        text: cut(&text, REASON_CHARS),
        at: e.ts.unix_timestamp(),
    })
}

/// Where the question of the away card is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuestionFrom {
    /// A sentence of the stored last message.
    LastMessage,
    /// The status detail of a waiting session.
    Status,
    /// The pending action of a permission ask.
    Permission,
}

/// The question of the away card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Masked, at most [`QUESTION_CHARS`] characters.
    pub text: String,
    pub from: QuestionFrom,
    /// Unix seconds Neil read it.
    pub read_at: i64,
}

/// The away card's question part (§7.2): the head, the question or the words for an
/// unknown one, and the line under it. The buttons and the wait are the pane's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwayAsk {
    /// The session asks for a permission: the card head is [`HEAD_PERMISSION`].
    pub permission: bool,
    /// `Err`: the question text is unknown (§17 row 18).
    pub question: Result<Question, Unread>,
}

impl AwayAsk {
    /// The card head: [`HEAD_ANSWER`] or [`HEAD_PERMISSION`].
    pub fn head(&self) -> &'static str {
        if self.permission {
            HEAD_PERMISSION
        } else {
            HEAD_ANSWER
        }
    }

    /// The question, or [`QUESTION_UNKNOWN`].
    pub fn title(&self) -> &str {
        match &self.question {
            Ok(q) => &q.text,
            Err(_) => QUESTION_UNKNOWN,
        }
    }

    /// The line under the question: where it is from and when it was read, or the reason
    /// it is unknown.
    pub fn note(&self, time: &dyn Fn(i64) -> String) -> String {
        match &self.question {
            Ok(q) => {
                let at = time(q.read_at);
                match q.from {
                    QuestionFrom::LastMessage => {
                        format!("From its last message, read {at}. The options are on claude.ai.")
                    }
                    QuestionFrom::Status => format!(
                        "From its status on claude.ai, read {at}. The options are on claude.ai."
                    ),
                    QuestionFrom::Permission => {
                        format!("It asks to run this, read {at}. Allow or deny it on claude.ai.")
                    }
                }
            }
            Err(why) => why.question_reason().into(),
        }
    }
}

/// The last sentence of `text` that ends with `?`. A sentence ends at `.`, `!` or `?`
/// before white space, or at the end.
fn question_sentence(text: &str) -> Option<&str> {
    let mut found = None;
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let ends = matches!(c, '.' | '!' | '?')
            && chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if ends {
            let s = text[start..i + c.len_utf8()].trim();
            if c == '?' && s.chars().count() > 1 {
                found = Some(s);
            }
            start = i + c.len_utf8();
        }
    }
    found
}

/// The away card's question part for a watched ask. `events`: the session's events,
/// oldest first; `None` while the record is not loaded.
pub fn away_ask(events: Option<&[Event]>) -> AwayAsk {
    let red = Redactor::default();
    let e = match newest_status(events) {
        Ok(e) => e,
        Err(why) => {
            return AwayAsk {
                permission: false,
                question: Err(why),
            };
        }
    };
    let at = e.ts.unix_timestamp();
    let ask = |text: &str, from, read_at| AwayAsk {
        permission: from == QuestionFrom::Permission,
        question: Ok(Question {
            text: cut(text, QUESTION_CHARS),
            from,
            read_at,
        }),
    };
    if let Some(p) = field(e, "pending_action", &red) {
        return ask(&p, QuestionFrom::Permission, at);
    }
    let message = full_message(events, &red);
    if let Ok((text, read_at)) = &message
        && let Some(q) = question_sentence(text)
    {
        return ask(q, QuestionFrom::LastMessage, *read_at);
    }
    if e.data["state"].as_str() == Some("cloud_waiting")
        && let Some(d) = field(e, "detail", &red)
    {
        return ask(&d, QuestionFrom::Status, at);
    }
    AwayAsk {
        permission: false,
        question: Err(match message {
            Ok(_) => Unread::NoQuestion,
            Err(_) => Unread::NotReported,
        }),
    }
}

/// The reason card of a failed watched session (§7.6): the status detail as the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// What claude.ai gives as the reason. `None`: it gave none, or it is not read yet.
    pub reason: Option<StatusDetail>,
}

impl Failure {
    /// The lines of the card under [`HEAD_FAILED`]: [`FAILED_TITLE`], then the reason
    /// with its lead-in, or the one line that says there is none.
    pub fn lines(&self) -> Vec<String> {
        match &self.reason {
            Some(r) => vec![
                FAILED_TITLE.into(),
                "claude.ai gives this reason:".into(),
                r.text.clone(),
            ],
            None => vec![
                FAILED_TITLE.into(),
                "claude.ai gives no reason. The details are on claude.ai.".into(),
            ],
        }
    }
}

/// The failure of a watched session whose state is `cloud_failed`; `None` for every other
/// state. The reason is the detail of the newest status event when that event says
/// `cloud_failed` too.
pub fn failure(state: &str, events: Option<&[Event]>) -> Option<Failure> {
    (state == "cloud_failed").then(|| Failure {
        reason: events
            .and_then(status_detail)
            .filter(|d| d.state == "cloud_failed"),
    })
}

/// Everything the watched pane shows of the session's own text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchedRead {
    /// "What it did"; `None`: no recap stored.
    pub recap: Option<Recap>,
    /// "Its last message"; `None`: the read failed, the block is left out (§7.2).
    pub last_message: Option<LastMessage>,
    /// Why `last_message` is `None`.
    pub message_unread: Option<Unread>,
    /// The away card's question part; `None` when the session does not wait for the person.
    pub ask: Option<AwayAsk>,
    /// The reason card of a failed session; `None` when it did not fail.
    pub failure: Option<Failure>,
}

/// [`WatchedRead`] of the session of a pane. `state`: the session's state now
/// (`SessionFacts::state`). `src`: what the window loaded for it.
pub fn watched_read(state: &str, src: &PaneSrc) -> WatchedRead {
    let events = src.detail.map(|d| d.events.as_slice());
    let message = last_message(events);
    WatchedRead {
        recap: events.and_then(recap),
        message_unread: message.as_ref().err().copied(),
        last_message: message.ok(),
        ask: (state == "cloud_waiting").then(|| away_ask(events)),
        failure: failure(state, events),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::SessionDetail, stage::activity::time_text};
    use serde_json::{Value, json};

    /// 2033-05-18 03:33:20 UTC, a Wednesday.
    const NOW: i64 = 2_000_000_000;

    fn ev(kind: &str, at: i64, data: Value) -> Event {
        Event {
            id: at,
            session_id: "s1".parse().unwrap(),
            ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
            kind: kind.into(),
            data,
        }
    }

    fn status(at: i64, data: Value) -> Event {
        ev(STATUS, at, data)
    }

    fn time(at: i64) -> String {
        time_text(at, 0)
    }

    const MESSAGE: &str = "Every active token now reads from tokens_v2. Dropping the old table cannot be undone from the branch. Drop the legacy token table? The options and the diff are on claude.ai.";

    #[test]
    fn the_last_message_is_read_from_the_newest_status_event() {
        let events = [
            ev("session.discovered", NOW - 900, json!({})),
            status(
                NOW - 800,
                json!({"state": "cloud_busy", "last_message": "An older message."}),
            ),
            status(
                NOW - 300,
                json!({"state": "cloud_waiting", "last_message": MESSAGE}),
            ),
            ev("pr.pushed", NOW - 100, json!({"number": 482})),
        ];
        let m = last_message(Some(&events)).unwrap();
        assert_eq!(m.text, MESSAGE);
        assert_eq!(m.read_at, NOW - 300);
        assert_eq!(
            m.head(&time),
            format!("read {} · the rest is on claude.ai", time(NOW - 300))
        );
        assert!(m.head(&time).starts_with("read Wed 03:28"));
        // Its own time, when the event has one.
        let events = [status(
            NOW - 300,
            json!({"last_message": MESSAGE, "last_message_at": NOW - 420}),
        )];
        assert_eq!(last_message(Some(&events)).unwrap().read_at, NOW - 420);
    }

    #[test]
    fn an_older_message_is_never_shown_as_the_last_one() {
        let events = [
            status(
                NOW - 800,
                json!({"state": "cloud_waiting", "last_message": MESSAGE}),
            ),
            status(NOW - 300, json!({"state": "cloud_busy"})),
        ];
        assert_eq!(last_message(Some(&events)), Err(Unread::NotReported));
    }

    #[test]
    fn a_failed_read_says_why() {
        assert_eq!(last_message(None), Err(Unread::NotLoaded));
        assert_eq!(last_message(Some(&[])), Err(Unread::NoStatus));
        let no_status = [ev("session.discovered", NOW, json!({}))];
        assert_eq!(last_message(Some(&no_status)), Err(Unread::NoStatus));
        for data in [
            json!({"state": "cloud_waiting"}),
            json!({"last_message": ""}),
            json!({"last_message": "  \n "}),
            json!({"last_message": 5}),
        ] {
            let events = [status(NOW, data)];
            assert_eq!(last_message(Some(&events)), Err(Unread::NotReported));
        }
        for why in [
            Unread::NotLoaded,
            Unread::NoStatus,
            Unread::NotReported,
            Unread::NoQuestion,
        ] {
            assert!(
                why.question_reason()
                    .ends_with("The question is on claude.ai.")
            );
            assert!(!why.message_reason().is_empty());
        }
        assert_eq!(
            Unread::NotReported.question_reason(),
            "claude.ai reported the state but not the question. The question is on claude.ai."
        );
    }

    #[test]
    fn the_message_is_masked_and_one_paragraph() {
        let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let raw = format!("I used the token {secret}\n\nto push.\tDone\u{7}.");
        let events = [status(NOW, json!({"last_message": raw}))];
        let m = last_message(Some(&events)).unwrap();
        assert!(!m.text.contains(secret), "{}", m.text);
        assert!(!m.text.contains(['\n', '\t', '\u{7}']), "{:?}", m.text);
        assert!(m.text.starts_with("I used the token "));
        assert!(m.text.ends_with("to push. Done ."));
    }

    #[test]
    fn a_long_message_is_cut_at_a_word_within_500_characters() {
        let long = "word ".repeat(300);
        let events = [status(NOW, json!({"last_message": long}))];
        let m = last_message(Some(&events)).unwrap();
        assert!(m.text.chars().count() <= MESSAGE_CHARS, "{}", m.text.len());
        assert!(
            m.text.ends_with("word …"),
            "{:?}",
            &m.text[m.text.len() - 12..]
        );
        assert!(m.text.chars().count() > MESSAGE_CHARS - 8);
        // Exactly the limit: whole. One more: cut.
        let exact = "é".repeat(MESSAGE_CHARS);
        assert_eq!(cut(&exact, MESSAGE_CHARS), exact);
        let over = "é".repeat(MESSAGE_CHARS + 1);
        let c = cut(&over, MESSAGE_CHARS);
        assert_eq!(c.chars().count(), MESSAGE_CHARS);
        assert!(c.ends_with(" …"));
        // A word that ends at the room is kept whole.
        assert_eq!(cut("abcd efgh ijkl", 11), "abcd efgh …");
        assert_eq!(cut("abcd efgh ijkl", 10), "abcd …");
        assert_eq!(cut("abcd", 4), "abcd");
    }

    #[test]
    fn the_question_is_the_last_asking_sentence_of_the_last_message() {
        let events = [status(
            NOW - 300,
            json!({"state": "cloud_waiting", "last_message": MESSAGE, "detail": "Waits for a decision"}),
        )];
        let a = away_ask(Some(&events));
        assert_eq!(a.head(), HEAD_ANSWER);
        assert_eq!(a.title(), "Drop the legacy token table?");
        assert_eq!(
            a.note(&time),
            format!(
                "From its last message, read {}. The options are on claude.ai.",
                time(NOW - 300)
            )
        );
        assert_eq!(
            question_sentence("Is 1.5 enough? Yes."),
            Some("Is 1.5 enough?")
        );
        assert_eq!(question_sentence("One? Two? Three."), Some("Two?"));
        assert_eq!(question_sentence("No question here."), None);
        assert_eq!(question_sentence("?"), None);
        assert_eq!(question_sentence(""), None);
    }

    #[test]
    fn without_a_message_the_question_is_the_status_detail_of_a_waiting_session() {
        let events = [status(
            NOW - 300,
            json!({"state": "cloud_waiting", "detail": "Which palette for the charts?"}),
        )];
        let a = away_ask(Some(&events));
        assert_eq!(a.title(), "Which palette for the charts?");
        assert!(
            a.note(&time)
                .starts_with("From its status on claude.ai, read ")
        );
        // The detail of another state is not a question.
        let events = [status(
            NOW - 300,
            json!({"state": "cloud_failed", "detail": "git push rejected"}),
        )];
        assert_eq!(away_ask(Some(&events)).question, Err(Unread::NotReported));
    }

    #[test]
    fn a_pending_action_is_a_permission_ask() {
        let events = [status(
            NOW - 60,
            json!({"state": "cloud_waiting", "pending_action": "Bash: npm ci", "last_message": MESSAGE}),
        )];
        let a = away_ask(Some(&events));
        assert!(a.permission);
        assert_eq!(a.head(), HEAD_PERMISSION);
        assert_eq!(a.title(), "Bash: npm ci");
        assert!(a.note(&time).ends_with("Allow or deny it on claude.ai."));
    }

    #[test]
    fn an_unknown_question_has_its_words_and_a_reason() {
        let cases: [(Option<&[Event]>, Unread); 2] =
            [(None, Unread::NotLoaded), (Some(&[]), Unread::NoStatus)];
        for (events, why) in cases {
            let a = away_ask(events);
            assert_eq!(a.question, Err(why));
            assert_eq!(a.title(), QUESTION_UNKNOWN);
            assert_eq!(a.head(), HEAD_ANSWER);
            assert_eq!(a.note(&time), why.question_reason());
        }
        let bare = [status(NOW, json!({"state": "cloud_waiting"}))];
        let a = away_ask(Some(&bare));
        assert_eq!(a.question, Err(Unread::NotReported));
        assert_eq!(
            a.note(&time),
            "claude.ai reported the state but not the question. The question is on claude.ai."
        );
        let told = [status(
            NOW,
            json!({"state": "cloud_waiting", "last_message": "I am done with the plan."}),
        )];
        assert_eq!(away_ask(Some(&told)).question, Err(Unread::NoQuestion));
    }

    #[test]
    fn a_long_question_is_cut() {
        let q = format!("Should I {}now?", "really ".repeat(60));
        let events = [status(NOW, json!({"state": "cloud_waiting", "detail": q}))];
        let a = away_ask(Some(&events));
        assert!(a.title().chars().count() <= QUESTION_CHARS);
        assert!(a.title().ends_with(" …"));
    }

    #[test]
    fn the_recap_is_the_newest_stored_one_with_its_time() {
        let events = [
            status(NOW - 900, json!({"recap": "Old recap of the work so far."})),
            status(
                NOW - 300,
                json!({"recap": "Moved token issuance to the new table. It stopped before the cleanup step."}),
            ),
            status(NOW - 10, json!({"state": "cloud_waiting", "recap": ""})),
        ];
        let r = recap(&events).unwrap();
        assert_eq!(
            r.lines,
            [
                "Moved token issuance to the new table.",
                "It stopped before the cleanup step."
            ]
        );
        assert_eq!(r.at, NOW - 300);
        assert_eq!(r.head(&time), format!("claude.ai · {}", time(NOW - 300)));
        assert_eq!(recap(&[]), None);
        assert_eq!(recap(&[status(NOW, json!({"state": "cloud_busy"}))]), None);
        // Masked like every other text of the session.
        let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let events = [status(
            NOW,
            json!({"recap": format!("Pushed with {secret} today.")}),
        )];
        assert!(!recap(&events).unwrap().lines.concat().contains(secret));
    }

    #[test]
    fn the_status_detail_is_the_reason_of_a_failed_session() {
        let reason = "git push rejected: non-fast-forward on claude/port-retry-queue. Fetch first.";
        let events = [
            status(
                NOW - 900,
                json!({"state": "cloud_busy", "detail": "Working"}),
            ),
            status(
                NOW - 300,
                json!({"state": "cloud_failed", "detail": reason}),
            ),
        ];
        let d = status_detail(&events).unwrap();
        assert_eq!(
            (d.state.as_str(), d.text.as_str(), d.at),
            ("cloud_failed", reason, NOW - 300)
        );
        let f = failure("cloud_failed", Some(&events)).unwrap();
        assert_eq!(
            f.lines(),
            [FAILED_TITLE, "claude.ai gives this reason:", reason]
        );
        // Not failed: no card.
        assert_eq!(failure("cloud_waiting", Some(&events)), None);
        // Failed by the board, the stored status is of another state: no reason is made up.
        let f = failure("cloud_failed", Some(&events[..1])).unwrap();
        assert_eq!(f.reason, None);
        assert_eq!(
            f.lines(),
            [
                FAILED_TITLE,
                "claude.ai gives no reason. The details are on claude.ai."
            ]
        );
        assert_eq!(failure("cloud_failed", None).unwrap().reason, None);
        // A long reason is cut.
        let long = [status(
            NOW,
            json!({"state": "cloud_failed", "detail": "x ".repeat(400)}),
        )];
        let d = status_detail(&long).unwrap();
        assert!(d.text.chars().count() <= REASON_CHARS && d.text.ends_with(" …"));
        assert_eq!(status_detail(&[]), None);
    }

    #[test]
    fn the_pane_read_has_each_block_or_leaves_it_out() {
        let d = SessionDetail {
            events: vec![
                ev("session.discovered", NOW - 900, json!({})),
                status(
                    NOW - 300,
                    json!({"state": "cloud_waiting", "last_message": MESSAGE, "recap": "Moved token issuance to the new table."}),
                ),
            ],
            ..Default::default()
        };
        let src = PaneSrc {
            detail: Some(&d),
            lists: None,
            snaps: None,
        };
        let r = watched_read("cloud_waiting", &src);
        assert_eq!(r.last_message.as_ref().unwrap().text, MESSAGE);
        assert_eq!(r.message_unread, None);
        assert_eq!(r.recap.as_ref().unwrap().at, NOW - 300);
        assert_eq!(
            r.ask.as_ref().unwrap().title(),
            "Drop the legacy token table?"
        );
        assert_eq!(r.failure, None);
        // A session that works shows its message and no card.
        let r = watched_read("cloud_busy", &src);
        assert!(r.last_message.is_some() && r.ask.is_none() && r.failure.is_none());
        // Nothing loaded: the message block is left out, the card says it cannot read.
        let r = watched_read("cloud_waiting", &PaneSrc::default());
        assert_eq!((r.last_message, r.recap), (None, None));
        assert_eq!(r.message_unread, Some(Unread::NotLoaded));
        assert_eq!(r.ask.unwrap().title(), QUESTION_UNKNOWN);
        let r = watched_read("cloud_failed", &PaneSrc::default());
        assert!(r.ask.is_none() && r.failure.is_some());
    }

    #[test]
    fn no_text_says_a_word_a_watched_object_never_says() {
        let mut texts: Vec<String> = vec![
            HEAD_ANSWER.into(),
            HEAD_PERMISSION.into(),
            HEAD_FAILED.into(),
            NO_LINK.into(),
            QUESTION_UNKNOWN.into(),
            FAILED_TITLE.into(),
        ];
        for why in [
            Unread::NotLoaded,
            Unread::NoStatus,
            Unread::NotReported,
            Unread::NoQuestion,
        ] {
            texts.push(why.question_reason().into());
            texts.push(why.message_reason().into());
        }
        for from in [
            QuestionFrom::LastMessage,
            QuestionFrom::Status,
            QuestionFrom::Permission,
        ] {
            let a = AwayAsk {
                permission: from == QuestionFrom::Permission,
                question: Ok(Question {
                    text: "q?".into(),
                    from,
                    read_at: NOW,
                }),
            };
            texts.push(a.note(&time));
        }
        texts.extend(Failure { reason: None }.lines());
        for t in texts {
            let low = t.to_lowercase();
            for word in ["terminal", "tail", "live", "sent", "delivered"] {
                assert!(
                    !low.split(|c: char| !c.is_alphabetic()).any(|w| w == word),
                    "{t:?} says {word}"
                );
            }
        }
    }
}
