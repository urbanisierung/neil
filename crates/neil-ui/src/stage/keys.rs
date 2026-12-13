//! The Stage key registry (stage-spec §12): data only, no reducer behaviour.
//!
//! One chord table says, for every scope that can have the keyboard, which chord does
//! which action; every action carries its verb, its risk, what it needs from the object,
//! whether a held key repeats it, and, for an act with an outside effect, which of the
//! ways of §10 reaches it. The classic registry (`crate::registry`) and `[[bind]] view=`
//! are not touched.
//!
//! All chords are written in this file and nowhere else, so a row of the key probe
//! (§13.2) that moves a letter is corrected here.
//!
//! How a scope resolves a chord: its layers are asked in order and the first that has the
//! chord wins ([`Scope::layers`], [`Scope::bindings`]). A chord may be reserved with no
//! action ([`Binding::action`] is `None`): `Ctrl+Enter` outside a confirm or a field is
//! held back and does nothing.
//!
//! E1 (tui8): the commit key is `Ctrl+S` ([`commit`]), first in every confirm and sending
//! field, so every hint names it. `Ctrl+J`, `Ctrl+Enter` and `Alt+Enter` stay bound there
//! as silent aliases. `keys.commit` moves it to another legacy-reachable chord.
//!
//! Not in this table yet (the phase that builds the screen adds them): dialogs (new
//! session…, profile…), the keys of single lenses outside §12.4 (ledger period, settings
//! discard), `,` closing the menu while its field is empty (a state of the field, not a
//! binding), and the handled item's "the act's own key undoes it".
use crate::keymap::{ChordFocus, ChordScope, GoMod, KeyChord};
use std::collections::HashMap;
use std::sync::LazyLock;

// --- Key classes (§12) ---

/// What kind of act a chord is, read from its modifier (§12, the class table).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyClass {
    /// Acts on the object in focus; reversible, or opens a view, a field or a confirm.
    Plain,
    /// Queue order.
    ShiftArrow,
    /// `Shift` + letter that opens a confirm for an act outside Neil.
    ShiftOutside,
    /// `Shift` + letter that stays inside Neil.
    ShiftInside,
    /// Goes somewhere or arranges what is shown.
    Alt,
    /// App commands.
    Ctrl,
    /// Neil's keys while a terminal has the keyboard.
    CtrlShift,
    /// The same with `Alt` for `Ctrl`: the twins a terminal without the kitty protocol can
    /// send (TUI plan E4).
    AltShift,
}

const SHIFT_OUTSIDE: &str = "amrxdsl";
const SHIFT_INSIDE: &str = "opjkgfn";

impl KeyClass {
    pub const ALL: [KeyClass; 8] = [
        KeyClass::Plain,
        KeyClass::ShiftArrow,
        KeyClass::ShiftOutside,
        KeyClass::ShiftInside,
        KeyClass::Alt,
        KeyClass::Ctrl,
        KeyClass::CtrlShift,
        KeyClass::AltShift,
    ];

    /// Whether the chord has the shape of this class. A `Shift` chord on a key that is
    /// neither an arrow nor a letter (`Shift+Tab`, `Shift+Enter`) is a plain key.
    pub fn contains(self, c: &KeyChord) -> bool {
        let one = c.key.chars().count() == 1;
        let letter = one && c.key.starts_with(|k: char| k.is_ascii_lowercase());
        let within = |set: &str| one && set.contains(c.key.as_str());
        let arrow = matches!(c.key.as_str(), "up" | "down" | "left" | "right");
        let bare = !c.ctrl && !c.alt && !c.meta;
        match self {
            KeyClass::Plain => bare && !(c.shift && (arrow || letter)),
            KeyClass::ShiftArrow => bare && c.shift && arrow,
            KeyClass::ShiftOutside => bare && c.shift && within(SHIFT_OUTSIDE),
            KeyClass::ShiftInside => bare && c.shift && within(SHIFT_INSIDE),
            KeyClass::Alt => c.alt && !c.ctrl && !c.shift && !c.meta,
            KeyClass::Ctrl => c.ctrl && !c.shift && !c.alt && !c.meta,
            KeyClass::CtrlShift => c.ctrl && c.shift && !c.alt && !c.meta,
            KeyClass::AltShift => c.alt && c.shift && !c.ctrl && !c.meta,
        }
    }

    /// The members the class table of §12 names. `None` for the plain class, whose
    /// members are the tables of §12.3 and §12.4.
    pub fn members(self) -> Option<Vec<KeyChord>> {
        let list = |prefix: &str, keys: &str| {
            keys.split(' ')
                .map(|k| chord(&format!("{prefix}{k}")))
                .collect()
        };
        Some(match self {
            KeyClass::Plain => return None,
            KeyClass::ShiftArrow => list("shift+", "down up right"),
            KeyClass::ShiftOutside => list("shift+", "a m r x d s l"),
            KeyClass::ShiftInside => list("shift+", "o p j k g f n"),
            KeyClass::Alt => list("alt+", "g s r o f l d v c b t x h 1 2 3 4 5 j k enter ,"),
            KeyClass::Ctrl => list("ctrl+", "k p z t n , r o j s enter"),
            KeyClass::CtrlShift => list("ctrl+shift+", "t space l n c v p a"),
            KeyClass::AltShift => list("alt+shift+", "t l n c v p a"),
        })
    }
}

/// Every class the chord has the shape of. For a chord of the table this is one class.
pub fn classes_of(c: &KeyChord) -> Vec<KeyClass> {
    KeyClass::ALL
        .into_iter()
        .filter(|k| k.contains(c))
        .collect()
}

/// The class of the chord: `None` when it is in no class (`Ctrl+Alt`, a `Shift` letter
/// outside both lists, a meta chord) or in more than one.
pub fn key_class(c: &KeyChord) -> Option<KeyClass> {
    match classes_of(c).as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// Chords of the table that are in no class or in two, and chords of a class that §12
/// does not list as its members. Empty when the table is sound.
pub fn class_faults() -> Vec<(Scope, KeyChord)> {
    all_bindings()
        .filter(|(_, b)| match key_class(&b.chord) {
            None => true,
            Some(class) => class.members().is_some_and(|m| !m.contains(&b.chord)),
        })
        .map(|(s, b)| (s, b.chord.clone()))
        .collect()
}

/// A key that types a character: no `Ctrl`, `Alt` or meta, one character (`Shift` + a
/// letter is the capital letter). `Enter`, `Esc`, `Tab` and the arrows are not text keys.
pub fn is_text_key(c: &KeyChord) -> bool {
    !c.ctrl && !c.alt && !c.meta && c.key.chars().count() == 1
}

/// Digit chords that are read from the physical key (K8): `Alt+1` to `Alt+5`, `Ctrl+0`.
pub fn is_physical_digit_chord(c: &KeyChord) -> bool {
    let key = c.key.as_str();
    let alt = c.alt && !c.ctrl && matches!(key, "1" | "2" | "3" | "4" | "5");
    let ctrl = c.ctrl && !c.alt && key == "0";
    !c.shift && !c.meta && (alt || ctrl)
}

/// The chord as it is written in this table and in config (`ctrl+shift+space`).
pub fn chord_text(c: &KeyChord) -> String {
    let mods = [
        (c.ctrl, "ctrl+"),
        (c.meta, "super+"),
        (c.alt, "alt+"),
        (c.shift, "shift+"),
    ];
    let mut s: String = mods.iter().filter(|m| m.0).map(|m| m.1).collect();
    s.push_str(if c.key == " " { "space" } else { &c.key });
    s
}

/// The key a hint names for `action` in `scope`: the first chord the scope binds to it
/// (the table lists the legacy-safe chord first), as the screen writes it. One place, so a
/// hint follows the table; `None` when the scope does not bind the action.
pub fn key_of(scope: Scope, action: &StageAction) -> Option<String> {
    scope
        .bindings()
        .iter()
        .find(|b| b.action.is_some_and(|a| a == action))
        .map(|b| key_words(&b.chord))
}

/// [`key_of`] for the accept key of a confirm.
pub fn accept_key() -> String {
    key_of(Scope::Confirm, &act::CONFIRM_ACCEPT).unwrap_or_else(commit::words)
}

/// [`key_of`] for the send key of a dialog's field (the reply field's scope).
pub fn send_key() -> String {
    key_of(Scope::Field(FieldKind::Reply), &act::FIELD_SEND).unwrap_or_else(commit::words)
}

/// E1: the commit key. It accepts a confirm and sends a field; outside those it does
/// nothing in Neil, and in terminal focus it is the program's. The tables bind
/// [`commit::CANON`]; a configured other chord (`keys.commit`) is read as it in a confirm
/// or a field ([`Scope::binding`]) and is the key every hint names ([`key_words`]).
pub mod commit {
    use crate::keymap::KeyChord;
    use std::sync::RwLock;

    /// The chord the tables bind.
    pub const CANON: &str = "ctrl+s";
    static KEY: RwLock<Option<KeyChord>> = RwLock::new(None);

    /// Chords a terminal without the kitty protocol sends as themselves and no field or
    /// confirm uses otherwise: `Ctrl` with `b f l o r s`, `Alt` with a letter, or
    /// `F2`–`F9`. Not the C0 twins of Enter, Tab and Backspace (`Ctrl+J`, `Ctrl+M`,
    /// `Ctrl+I`, `Ctrl+H`), the line editor's chords, quit, menu, signals or EOF.
    pub fn allowed(c: &KeyChord) -> bool {
        let letter = c.key.len() == 1 && c.key.as_bytes()[0].is_ascii_lowercase();
        let fkey = matches!(
            c.key.as_str(),
            "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9"
        );
        if c.shift || c.meta {
            return false;
        }
        match (c.ctrl, c.alt) {
            (true, false) => letter && "bflors".contains(c.key.as_str()),
            (false, true) => letter,
            (false, false) => fkey,
            _ => false,
        }
    }

    /// Sets the commit key from config (`keys.commit`). An empty or unknown value, or one
    /// [`allowed`] refuses, keeps `Ctrl+S` and says why.
    pub fn set(text: &str) -> Result<(), String> {
        let t = text.trim();
        let want = if t.is_empty() { CANON } else { t };
        let c: KeyChord = want
            .parse()
            .map_err(|_| format!("keys.commit: {want:?} is no chord"))?;
        let c = c.normalized();
        if !allowed(&c) {
            set_chord(None);
            return Err(format!(
                "keys.commit: {want:?} is not sent by every terminal; Ctrl+S is used"
            ));
        }
        set_chord((c != canon()).then_some(c));
        Ok(())
    }

    fn set_chord(c: Option<KeyChord>) {
        if let Ok(mut k) = KEY.write() {
            *k = c;
        }
    }

    /// The chord of [`CANON`].
    pub fn canon() -> KeyChord {
        CANON
            .parse::<KeyChord>()
            .expect("a fixed chord")
            .normalized()
    }

    /// The commit key in use.
    pub fn chord() -> KeyChord {
        KEY.read()
            .ok()
            .and_then(|k| k.clone())
            .unwrap_or_else(canon)
    }

    /// The configured chord when it is not [`CANON`].
    pub fn moved() -> Option<KeyChord> {
        KEY.read().ok().and_then(|k| k.clone())
    }

    /// The commit key as the screen writes it (`Ctrl+S`).
    pub fn words() -> String {
        super::key_words(&canon())
    }

    /// The chord a cap shows for `c`: the configured key for [`CANON`], else `c`.
    pub fn shown(c: &KeyChord) -> KeyChord {
        match moved() {
            Some(m) if *c == canon() => m,
            _ => c.clone(),
        }
    }

    /// Whether a key event is the commit key in use.
    pub fn is(c: &KeyChord) -> bool {
        *c == chord()
    }
}

/// The chord as the screen writes it (`Ctrl+Shift+Space`, `Alt+Enter`, `Shift+U`,
/// `Alt+Shift+T`): the modifiers in the order of the spec and of the chips, the key with
/// a capital where it is a word. A plain letter stays as it is typed (`y`, not `Y`: a
/// capital reads as `Shift+Y`, 383).
pub fn key_words(c: &KeyChord) -> String {
    // E1: the commit chord of the tables is written as the configured key.
    if let Some(m) = commit::moved()
        && c.key == "s"
        && c.ctrl
        && !c.alt
        && !c.shift
        && !c.meta
    {
        return key_words_raw(&m);
    }
    key_words_raw(c)
}

fn key_words_raw(c: &KeyChord) -> String {
    let plain = !(c.ctrl || c.meta || c.shift || c.alt);
    let mods = [
        (c.ctrl, "Ctrl+"),
        (c.meta, "Super+"),
        (c.alt, "Alt+"),
        (c.shift, "Shift+"),
    ];
    let mut s: String = mods.iter().filter(|m| m.0).map(|m| m.1).collect();
    s.push_str(&match c.key.as_str() {
        " " => "Space".to_string(),
        "esc" => "Esc".to_string(),
        "enter" => "Enter".to_string(),
        "tab" => "Tab".to_string(),
        "pageup" => "PgUp".to_string(),
        "pagedown" => "PgDn".to_string(),
        k if k.chars().count() == 1 && plain => k.to_string(),
        k if k.chars().count() == 1 => k.to_uppercase(),
        k => {
            let mut w = k.chars();
            w.next()
                .map(|f| f.to_uppercase().chain(w).collect())
                .unwrap_or_default()
        }
    });
    s
}

fn chord(s: &str) -> KeyChord {
    s.parse()
        .unwrap_or_else(|_| panic!("stage key table: bad chord {s:?}"))
}

// --- Actions ---

/// What an action does, as one word. A chord bound on two kinds of object has one verb
/// (I13, §14.2).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Verb {
    Menu,
    GoLens,
    Pane,
    GoType,
    Next,
    Move,
    Page,
    Find,
    AllActions,
    Help,
    Back,
    Undo,
    NewSession,
    Profile,
    FiltersOff,
    Theme,
    Look,
    NotNow,
    LeaveTerminal,
    Copy,
    Paste,
    Snooze,
    Pin,
    Mute,
    Related,
    Select,
    Send,
    /// Write to it: reply, result.
    WriteTo,
    /// Start work on it: follow up…, start a session on it….
    StartWork,
    TerminalView,
    Archive,
    /// Terminate…, skip…, discard….
    Reject,
    Note,
    Why,
    BrowserCheck,
    Open,
    FactsPage,
    Shell,
    Attach,
    Refresh,
    PastedShell,
    Approve,
    AutoMerge,
    Diff,
    Rerun,
    Log,
    Keep,
    Fold,
    Mark,
    Extend,
    Layout,
    Sort,
    Unread,
    Collapse,
    Group,
    Scope,
    Edit,
    Accept,
    Resume,
    RunWorkflow,
    EditConfig,
}

/// What an action can change.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Risk {
    /// Changes what Neil shows, opens a page, or starts a limited check.
    Harmless,
    /// Changes Neil's own state; `Ctrl+Z` takes it back where it can.
    InsideNeil,
    /// Leaves Neil: an answer, a reply, an approve, a rerun.
    OutsideEffect,
    /// Ends or throws away something outside Neil: terminate, discard, end a shell.
    Destroy,
}

/// What an action needs from the object in focus (§2.1 `reach`). An object with
/// `stream: none` offers no action that needs a stream or a send route (I19).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Needs {
    pub stream: bool,
    pub send: bool,
    pub related: bool,
}

impl Needs {
    pub const NONE: Needs = Needs {
        stream: false,
        send: false,
        related: false,
    };
    pub const STREAM: Needs = Needs {
        stream: true,
        ..Needs::NONE
    };
    pub const SEND: Needs = Needs {
        send: true,
        ..Needs::NONE
    };
    pub const STREAM_SEND: Needs = Needs {
        stream: true,
        send: true,
        related: false,
    };
    pub const RELATED: Needs = Needs {
        related: true,
        ..Needs::NONE
    };

    pub fn is_empty(self) -> bool {
        self == Needs::NONE
    }

    /// `stream+send`, `related`, or `-` for nothing.
    pub fn text(self) -> String {
        let parts = [
            (self.stream, "stream"),
            (self.send, "send"),
            (self.related, "related"),
        ];
        let on: Vec<&str> = parts.iter().filter(|p| p.0).map(|p| p.1).collect();
        if on.is_empty() {
            "-".into()
        } else {
            on.join("+")
        }
    }
}

/// Why a held key may repeat an action (F5). Every other action acts once per key-down.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Repeat {
    Movement,
    Editing,
}

/// How an act with an outside effect, or a destroy, is reached (§10, I7).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Way {
    /// A `Shift` key, then a confirm that names the object; `Ctrl+Enter`.
    ShiftConfirm,
    /// A field or dialog; `Ctrl+Enter`.
    Field,
    /// A drawn selection on a hosted ask; `Enter` directly after one answer key.
    AnswerPath,
    /// Not one of the three: Neil's own shell tab, by `Alt+T` and `Alt+X` only, the
    /// stated case of I7.
    ShellChord,
}

/// One Stage action and its tags.
#[derive(Debug, PartialEq, Eq)]
pub struct StageAction {
    /// Stable name.
    pub name: &'static str,
    /// Its words on a chip, in the `.` list and on the menu map.
    pub label: &'static str,
    pub verb: Verb,
    pub risk: Risk,
    pub needs: Needs,
    pub repeat: Option<Repeat>,
    /// The action gives the keyboard to a terminal (§8.1, I11).
    pub terminal_focus: bool,
    /// Pin, mute, snooze: never on a text key (registry test 12).
    pub housekeeping: bool,
    /// Gated by T3: acts only as a first key (answer keys, `Enter` on an ask).
    pub first_key: bool,
    /// For an act with an outside effect or a destroy: the way of §10 it belongs to. The
    /// key that opens its confirm or its field carries the tag, and so does the final key.
    pub way: Option<Way>,
}

impl StageAction {
    const fn needs(mut self, needs: Needs) -> Self {
        self.needs = needs;
        self
    }
    const fn repeat(mut self, why: Repeat) -> Self {
        self.repeat = Some(why);
        self
    }
    const fn terminal_focus(mut self) -> Self {
        self.terminal_focus = true;
        self
    }
    const fn housekeeping(mut self) -> Self {
        self.housekeeping = true;
        self
    }
    const fn first_key(mut self) -> Self {
        self.first_key = true;
        self
    }
    const fn way(mut self, way: Way) -> Self {
        self.way = Some(way);
        self
    }

    /// Whether a key-repeat event may run the action (F5).
    pub fn repeats(&self) -> bool {
        self.repeat.is_some()
    }

    /// Whether the act leaves Neil or destroys.
    pub fn is_outside(&self) -> bool {
        matches!(self.risk, Risk::OutsideEffect | Risk::Destroy)
    }
}

const fn a(name: &'static str, label: &'static str, verb: Verb, risk: Risk) -> StageAction {
    StageAction {
        name,
        label,
        verb,
        risk,
        needs: Needs::NONE,
        repeat: None,
        terminal_focus: false,
        housekeeping: false,
        first_key: false,
        way: None,
    }
}

/// The actions. A name is stable: config, tests and the golden file use it.
pub mod act {
    use super::Repeat::{Editing, Movement};
    use super::Risk::{Destroy, Harmless, InsideNeil, OutsideEffect};
    use super::Way::{AnswerPath, Field, ShellChord, ShiftConfirm};
    use super::{Needs, StageAction as A, Verb as V, a};

    // §12.1 global
    pub const MENU: A = a("menu", "menu", V::Menu, Harmless);
    pub const LENS_QUEUE: A = a("lens_queue", "queue", V::GoLens, Harmless);
    pub const LENS_SESSIONS: A = a("lens_sessions", "sessions", V::GoLens, Harmless);
    pub const LENS_PRS: A = a("lens_prs", "pull requests", V::GoLens, Harmless);
    pub const LENS_WORKFLOWS: A = a("lens_workflows", "workflows", V::GoLens, Harmless);
    pub const LENS_FEED: A = a("lens_feed", "feed", V::GoLens, Harmless);
    pub const LENS_LEDGER: A = a("lens_ledger", "ledger", V::GoLens, Harmless);
    pub const LENS_DIARY: A = a("lens_diary", "diary", V::GoLens, Harmless);
    pub const SETTINGS: A = a("settings", "settings", V::GoLens, Harmless);
    pub const SPLIT_RIGHT: A = a("split_right", "split right", V::Pane, Harmless);
    pub const CLOSE_PANE: A = a("close_pane", "close pane", V::Pane, Harmless);
    pub const FACTS_COLUMN: A = a("facts_column", "facts column", V::Pane, Harmless);
    pub const NEXT_PANE: A = a("next_pane", "next pane", V::Pane, Harmless);
    pub const PREV_PANE: A = a("prev_pane", "previous pane", V::Pane, Harmless);
    pub const NEXT_ITEM: A = a("next_item", "next", V::Next, Harmless);
    pub const PAGE_UP: A = a("page_up", "page up", V::Page, Harmless).repeat(Movement);
    pub const PAGE_DOWN: A = a("page_down", "page down", V::Page, Harmless).repeat(Movement);
    pub const FIND_IN_PANE: A = a("find_in_pane", "find inside the pane", V::Find, Harmless);
    pub const ALL_ACTIONS: A = a("all_actions", "all actions", V::AllActions, Harmless);
    pub const HELP: A = a("help", "help", V::Help, Harmless);
    pub const BACK: A = a("back", "back", V::Back, Harmless);
    pub const UNDO: A = a("undo", "take back my last act", V::Undo, InsideNeil);
    pub const NEW_SESSION: A =
        a("new_session", "new session…", V::NewSession, OutsideEffect).way(Field);
    pub const PROFILE: A = a("profile", "profile…", V::Profile, Harmless);
    pub const FILTERS_OFF: A = a("filters_off", "filters off", V::FiltersOff, Harmless);
    pub const THEME: A = a("theme", "theme", V::Theme, Harmless);
    pub const LOOK: A = a("look", "look", V::Look, Harmless);
    pub const NOT_NOW: A = a("not_now", "not now", V::NotNow, InsideNeil);
    pub const COPY: A = a("copy", "copy", V::Copy, Harmless);
    pub const PASTE: A = a("paste", "paste", V::Paste, Harmless);

    // §12.2 terminal focus
    pub const LEAVE_TERMINAL: A = a(
        "leave_terminal",
        "leave the terminal",
        V::LeaveTerminal,
        Harmless,
    );

    // §12.3 any queue item or session
    pub const SNOOZE: A = a("snooze", "snooze", V::Snooze, InsideNeil).housekeeping();
    pub const PIN: A = a("pin", "pin", V::Pin, InsideNeil).housekeeping();
    pub const MUTE: A = a("mute", "mute", V::Mute, InsideNeil).housekeeping();
    pub const RELATED: A =
        a("related_beside", "related beside", V::Related, Harmless).needs(Needs::RELATED);

    // hosted ask
    pub const ANSWER_SELECT: A = a("answer_select", "select", V::Select, Harmless)
        .needs(Needs::SEND)
        .first_key();
    pub const ANSWER_ENTER: A = a("answer_enter", "send", V::Send, OutsideEffect)
        .needs(Needs::SEND)
        .first_key()
        .way(AnswerPath);
    // §11 the cancel window (`ui.send_delay_s`): the keys of an ask whose answer waits
    // for its time ([`super::send_delay`]).
    pub const SEND_NOW: A = a("send_now", "send now", V::Send, OutsideEffect)
        .needs(Needs::SEND)
        .first_key()
        .way(AnswerPath);
    pub const CANCEL_SEND: A = a("cancel_send", "cancel", V::Back, Harmless);
    pub const REPLY: A = a("reply", "reply", V::WriteTo, OutsideEffect)
        .needs(Needs::SEND)
        .way(Field);

    // hosted session
    pub const TERMINAL_VIEW: A =
        a("terminal_view", "terminal", V::TerminalView, Harmless).needs(Needs::STREAM);
    pub const TYPE_IN_IT: A = a("type_in_it", "type in it", V::GoType, Harmless)
        .needs(Needs::STREAM_SEND)
        .terminal_focus();
    pub const FOLLOW_UP: A = a("follow_up", "follow up…", V::StartWork, OutsideEffect)
        .needs(Needs::SEND)
        .way(Field);
    pub const ARCHIVE: A = a("archive", "archive…", V::Archive, InsideNeil);
    pub const TERMINATE: A = a("terminate", "terminate…", V::Reject, Destroy).way(ShiftConfirm);
    pub const NOTE: A = a("note", "note", V::Note, InsideNeil);
    pub const WHY: A = a("why", "why", V::Why, Harmless);
    pub const BROWSER_CHECK: A = a(
        "browser_check",
        "browser check…",
        V::BrowserCheck,
        OutsideEffect,
    )
    .needs(Needs::SEND)
    .way(Field);
    pub const OPEN_ELSEWHERE: A = a("open_elsewhere", "open elsewhere", V::Open, Harmless);
    pub const FACTS_PREV: A = a("facts_prev", "facts page back", V::FactsPage, Harmless);
    pub const FACTS_NEXT: A = a("facts_next", "facts page", V::FactsPage, Harmless);
    pub const SHELL_NEW: A = a("shell_new", "new shell", V::Shell, InsideNeil)
        .terminal_focus()
        .way(ShellChord);
    pub const SHELL_CLOSE: A = a("shell_close", "close shell", V::Shell, Destroy).way(ShellChord);
    pub const SHELL_HISTORY: A = a("shell_history", "history tab", V::Shell, Harmless);
    pub const SHELL_TAB: A = a("shell_tab", "shell tab", V::Shell, Harmless);
    // B53: the scrollback of the session's terminal, with the keys at Neil (§8). In
    // terminal focus these chords are the PTY's (§12.2).
    pub const TERM_BACK: A = a("term_back", "scroll the terminal back", V::Page, Harmless)
        .needs(Needs::STREAM)
        .repeat(Movement);
    pub const TERM_FORWARD: A = a(
        "term_forward",
        "scroll the terminal forward",
        V::Page,
        Harmless,
    )
    .needs(Needs::STREAM)
    .repeat(Movement);
    pub const TERM_LIVE: A = a("term_live", "to the end", V::Move, Harmless).needs(Needs::STREAM);

    // watched
    pub const AWAY_OPEN: A = a("away_open", "open on claude.ai", V::Open, InsideNeil).first_key();
    pub const OPEN_CLAUDE: A = a("open_claude", "open on claude.ai", V::GoType, InsideNeil);
    pub const ATTACH: A = a("attach", "attach here…", V::Attach, OutsideEffect).way(ShiftConfirm);
    pub const CHECK_NOW: A = a("check_now", "check now", V::Refresh, Harmless);

    // run-locally request
    pub const SHELL_WITH_COMMAND: A = a(
        "shell_with_command",
        "open a shell with it…",
        V::PastedShell,
        OutsideEffect,
    )
    .way(ShiftConfirm);
    pub const SKIP: A = a("skip", "skip…", V::Reject, OutsideEffect).way(ShiftConfirm);
    pub const RESULT: A = a("result", "result", V::WriteTo, OutsideEffect).way(Field);

    // pull request, workflow run, config change, Neil item
    pub const APPROVE: A = a("approve", "approve…", V::Approve, OutsideEffect).way(ShiftConfirm);
    pub const AUTO_MERGE: A =
        a("auto_merge", "auto-merge…", V::AutoMerge, OutsideEffect).way(ShiftConfirm);
    pub const START_SESSION_ON: A = a(
        "start_session_on",
        "start a session on it…",
        V::StartWork,
        OutsideEffect,
    )
    .way(Field);
    pub const DIFF: A = a("diff", "diff", V::Diff, Harmless);
    pub const OPEN_PAGE: A = a("open_page", "open", V::Open, Harmless);
    pub const RERUN: A = a("rerun", "rerun…", V::Rerun, OutsideEffect).way(ShiftConfirm);
    pub const LOG: A = a("log", "log", V::Log, Harmless);
    /// Harmless by §14.2 (`k`: keep / up, "harmless both sides"); `Ctrl+Z` takes it back.
    pub const KEEP: A = a("keep", "keep", V::Keep, Harmless);
    pub const DISCARD: A = a("discard", "discard…", V::Reject, Destroy).way(ShiftConfirm);
    pub const OPEN_FIX: A = a("open_fix", "open the fix", V::Open, Harmless);

    // visit, confirm, `.` list
    pub const VISIT_FULL_PANE: A = a("visit_full_pane", "full pane", V::Look, Harmless);
    pub const VISIT_BACK: A =
        a("visit_back", "back to the terminal", V::Back, Harmless).terminal_focus();
    pub const CONFIRM_ACCEPT: A =
        a("confirm_accept", "accept", V::Accept, OutsideEffect).way(ShiftConfirm);
    pub const DOT_UP: A = a("dot_up", "row up", V::Move, Harmless).repeat(Movement);
    pub const DOT_DOWN: A = a("dot_down", "row down", V::Next, Harmless).repeat(Movement);
    /// Presses the key of the chosen row; only directly after `Up`, `Down` or a click.
    pub const DOT_ENTER: A = a("dot_enter", "do the chosen row", V::Accept, Harmless);

    // §12.4 lens
    pub const ROW_DOWN: A = a("row_down", "next row", V::Next, Harmless).repeat(Movement);
    pub const ROW_UP: A = a("row_up", "row up", V::Move, Harmless).repeat(Movement);
    pub const ROW_END: A = a("row_end", "last row", V::Move, Harmless);
    pub const ROW_HOME: A = a("row_home", "first row", V::Move, Harmless);
    /// `[` `]` in a lens with groups: the group head before, the next one. They only
    /// move the selection (§14.2: view only on every side).
    pub const GROUP_PREV: A = a("group_prev", "group head before", V::Move, Harmless);
    pub const GROUP_NEXT: A = a("group_next", "next group head", V::Move, Harmless);
    /// §12.4: the Ledger keeps its period keys in the place of the group keys.
    pub const PERIOD_PREV: A = a("period_prev", "earlier period", V::Move, Harmless);
    pub const PERIOD_NEXT: A = a("period_next", "later period", V::Move, Harmless);
    pub const FOLD: A = a("fold", "fold", V::Fold, Harmless);
    pub const UNFOLD: A = a("unfold", "unfold", V::Fold, Harmless);
    pub const ROW_OPEN: A = a("row_open", "open on the stage", V::Open, Harmless);
    pub const GO_TYPE: A = a("go_type", "go type in it", V::GoType, Harmless).terminal_focus();
    pub const MARK: A = a("mark", "mark", V::Mark, Harmless);
    pub const EXTEND_DOWN: A = a("extend_down", "extend down", V::Extend, Harmless);
    pub const EXTEND_UP: A = a("extend_up", "extend up", V::Extend, Harmless);
    pub const FILTER: A = a("filter", "filter", V::Find, Harmless);
    pub const LAYOUT: A = a("layout", "layout", V::Layout, Harmless);
    pub const SORT: A = a("sort", "sort", V::Sort, Harmless);
    pub const UNREAD: A = a("unread", "unread", V::Unread, InsideNeil);
    pub const COLLAPSE: A = a("collapse", "collapse", V::Collapse, Harmless);
    pub const REFRESH: A = a("refresh", "refresh / check now", V::Refresh, Harmless);
    pub const ARCHIVE_MARKED: A = a(
        "archive_marked",
        "archive the marked rows…",
        V::Archive,
        InsideNeil,
    );
    pub const APPROVE_ALL: A =
        a("approve_all", "approve all…", V::Approve, OutsideEffect).way(ShiftConfirm);
    pub const PR_SCOPE: A = a("pr_scope", "scope", V::Scope, Harmless);
    pub const GROUP_MOVE_TO: A = a("group_move_to", "move to group…", V::Group, InsideNeil);
    pub const GROUP_NEW: A = a("group_new", "new group", V::Group, InsideNeil);
    pub const GROUP_RENAME: A = a("group_rename", "rename group", V::Group, InsideNeil);
    pub const GROUP_DOWN: A = a("group_down", "move down one place", V::Group, Harmless);
    pub const GROUP_UP: A = a("group_up", "move up one place", V::Group, Harmless);

    // §12.5 text fields
    pub const FIELD_NEWLINE: A = a("field_newline", "new line", V::Edit, Harmless).repeat(Editing);
    pub const FIELD_SEND: A = a("field_send", "send", V::Send, OutsideEffect).way(Field);
    pub const FIELD_UNDO: A =
        a("field_undo", "undo in the field", V::Edit, Harmless).repeat(Editing);
    pub const NOTE_SAVE: A = a("note_save", "save", V::Accept, InsideNeil);
    pub const FILTER_ACCEPT: A = a(
        "filter_accept",
        "open the first match / next match",
        V::Accept,
        Harmless,
    );
    pub const FILTER_TO_LIST: A = a("filter_to_list", "to the list", V::Next, Harmless);
    /// B53: the newer match of the search of a terminal's history (`Enter` the older).
    pub const FIND_PREV: A = a("find_prev", "newer match", V::Move, Harmless).repeat(Movement);
    pub const RESULT_UP: A = a("result_up", "result up", V::Move, Harmless).repeat(Movement);
    pub const RESULT_DOWN: A = a("result_down", "next result", V::Next, Harmless).repeat(Movement);
    /// Opens the match; for a command with an outside effect, its dialog or confirm.
    pub const FIND_OPEN: A = a("find_open", "open", V::Accept, Harmless);
    pub const FIND_OPEN_BESIDE: A = a("find_open_beside", "open beside", V::Open, Harmless);

    // §9.6 commands without a chord, found by name in the menu
    pub const RESUME_SESSION: A = a(
        "resume_session",
        "resume session…",
        V::Resume,
        OutsideEffect,
    )
    .way(Field);
    pub const RUN_WORKFLOW: A = a(
        "run_workflow",
        "run workflow…",
        V::RunWorkflow,
        OutsideEffect,
    )
    .way(Field);
    pub const EDIT_CONFIG: A = a(
        "edit_config",
        "edit config with Claude…",
        V::EditConfig,
        OutsideEffect,
    )
    .way(Field);
    pub const NOTICES: A = a("notices", "notices", V::GoLens, Harmless);
    pub const ARTIFACTS: A = a("artifacts", "artifacts", V::GoLens, Harmless);
    pub const WHAT_CAN_I_DO: A = a("what_can_i_do", "what can I do", V::Help, Harmless);
    pub const ANSWER_HERE_ONLY: A = a(
        "answer_here_only",
        "only what I can answer here",
        V::FiltersOff,
        Harmless,
    );
    /// The Allow rules lens (improve PLAN 12.4): by name only.
    pub const ALLOW_RULES: A = a("allow_rules", "allow rules", V::GoLens, Harmless);
    /// The review queue lens (docs/REVIEW_LOOP.md): by name only.
    pub const REVIEW_QUEUE: A = a("review_queue", "review queue", V::GoLens, Harmless);
    /// Desktop notifications off until restart (the classic `notify_mute`): by name only;
    /// the Line has `notifications: muted` while it is on (§5). Again: on.
    pub const NOTIFY_MUTE: A = a("notify_mute", "mute notifications", V::FiltersOff, Harmless);
    // B42, B24: the screens of the app that Stage had no route to, by name. Each opens a
    // modal overlay (its own keys, `Esc` closes) or reads, and changes nothing.
    pub const SETUP: A = a("setup", "setup", V::Open, Harmless);
    pub const INTEGRATIONS: A = a("integrations", "integrations", V::Open, Harmless);
    pub const CHARTS: A = a("charts", "charts", V::Open, Harmless);
    pub const CLOUD_GUIDE: A = a("cloud_guide", "try cloud discovery", V::Open, Harmless);
    pub const CONFIG_FILE: A = a("config_file", "open the config file", V::Open, Harmless);
    pub const CHECK_CONFIG: A = a("check_config", "check the config", V::Refresh, Harmless);
    pub const SHOW_PATHS: A = a("show_paths", "show Neil's paths", V::Open, Harmless);
    // B42 (r4): the rest of the app's screens a person would look for. Each opens a modal
    // overlay with its own keys (`Esc` closes), or copies, or stages files for the next
    // message typed in the terminal; none sends anything.
    pub const ORGANIZE: A = a("organize", "organize sessions", V::Open, Harmless);
    pub const SLACK_THREAD: A = a("slack_thread", "slack thread", V::Open, Harmless);
    pub const FEEDBACK: A = a("feedback", "send feedback", V::Open, Harmless);
    pub const PERF: A = a("perf", "performance overlay", V::Open, Harmless);
    pub const AGENT_GUIDE: A = a(
        "agent_guide",
        "copy the agent config guide",
        V::Copy,
        Harmless,
    );
    pub const CLAUDE_HOME: A = a("claude_home", "open claude.ai", V::Open, Harmless);
    pub const MEMORY: A = a("memory", "memory of this session", V::Open, Harmless);
    pub const ATTACH_FILES: A = a("attach_files", "attach files", V::Attach, Harmless);
    pub const ATTACH_CLIPBOARD: A = a(
        "attach_clipboard",
        "attach the clipboard image",
        V::Attach,
        Harmless,
    );

    // the Allow rules lens: the two keys that write the user config, each through a
    // confirm that names the rule (§9.5, §10)
    pub const ALLOW_ACCEPT: A =
        a("allow_accept", "allow…", V::Approve, OutsideEffect).way(ShiftConfirm);
    pub const ALLOW_REVOKE: A =
        a("allow_revoke", "revoke…", V::Reject, OutsideEffect).way(ShiftConfirm);

    // Enterprise tracks A–D (docs/design/enterprise/PLAN.md, Phase 0 seams): the ids exist
    // here; each owning track replaces its "coming in this branch" handler.
    /// A2: `claude --teleport <id>` in a Neil terminal tab, through a confirm (C).
    pub const TELEPORT: A = a(
        "teleport",
        "work on it here…",
        V::PastedShell,
        OutsideEffect,
    )
    .way(ShiftConfirm);
    /// C2: `claude --from-pr <n>` in a Neil terminal tab, through a confirm (C).
    pub const FROM_PR: A = a(
        "from_pr",
        "work on this PR here…",
        V::PastedShell,
        OutsideEffect,
    )
    .way(ShiftConfirm);
    /// A new local claude next to a cloud session, in its own worktree on a new local
    /// branch cut from the session's branch, through a confirm. Never touches the cloud
    /// session, and works while it runs.
    pub const ALONGSIDE: A = a(
        "alongside",
        "new local session alongside…",
        V::PastedShell,
        OutsideEffect,
    )
    .way(ShiftConfirm);
    /// B53: the diary prompts of the session in focus (classic `Shift+T`, `Shift+L` on a
    /// session), in the text field over the stage. Into Neil's own diary.
    pub const ASSIGN_TOPIC: A = a("assign_topic", "assign a topic…", V::Note, InsideNeil);
    pub const ADD_LEARNING: A = a("add_learning", "add a learning…", V::Note, InsideNeil);
    /// B53: the anu composer, a dialog (§9.7). Posting leaves Neil: the first `Ctrl+Enter`
    /// shows the preview, a second one on the same text posts it.
    pub const ANU_POST: A = a("anu_post", "post to anu…", V::WriteTo, OutsideEffect).way(Field);
    /// By name, on a cloud session whose repository has no checkout here: Settings →
    /// Repositories opens with its slug in the filter (slug + path).
    pub const ADD_CHECKOUT: A = a(
        "add_checkout",
        "add its checkout in Settings…",
        V::Open,
        Harmless,
    );
    /// By name, while Neil clones a repository for a cloud session: stops git and removes
    /// the folder it made.
    pub const CANCEL_CLONE: A = a("cancel_clone", "cancel the clone", V::Reject, Harmless);
    /// A2: the F1 key for the program in the terminal (A).
    pub const SEND_F1: A = a("send_f1", "send F1 to the terminal", V::Paste, Harmless);
    /// A1: the quick sheet (F1), its Do tab (A).
    pub const HELP_DO: A = a("help_do", "how do I…", V::Help, Harmless);
    /// D1: the Scheduled group of the Workflows lens (D).
    pub const SCHEDULED: A = a("scheduled", "scheduled", V::GoLens, Harmless);
    /// The Home pages, by name (6.x): projects, a new project (the plan page), accounts, prompts.
    pub const HOME: A = a("home", "home: projects", V::Open, Harmless);
    pub const NEW_PROJECT: A = a("new_project", "home: new project", V::Open, Harmless);
    pub const ACCOUNTS: A = a("accounts", "home: accounts", V::Open, Harmless);
    pub const PROMPTS: A = a("prompts", "home: prompts", V::Open, Harmless);
    /// The three lanes (docs/design/tui/05-lanes.md), by name.
    pub const LANES: A = a(
        "lanes",
        "lanes: projects, activities, details",
        V::Open,
        Harmless,
    );
    pub const LANES_NEW_PROJECT: A =
        a("lanes_new_project", "lanes: new project", V::Open, Harmless);
    pub const LANES_NEW_SUB: A = a("lanes_new_sub", "lanes: new sub-project", V::Open, Harmless);
    pub const LANES_ADD: A = a("lanes_add", "lanes: add activity", V::Open, Harmless);
    pub const LANES_FIND: A = a(
        "lanes_find",
        "lanes: find across projects",
        V::Open,
        Harmless,
    );
    pub const LANES_TERMINAL: A = a(
        "lanes_terminal",
        "lanes: type in the terminal",
        V::Open,
        Harmless,
    );
    pub const LANES_OPEN: A = a(
        "lanes_open",
        "lanes: open the activity (page, pane or log)",
        V::Open,
        Harmless,
    );
    pub const LANES_LOCAL: A = a("lanes_local", "lanes: new local session", V::Open, Harmless);
    pub const LANES_SUBS: A = a(
        "lanes_subs",
        "lanes: subscriptions (PRs ready to merge…)",
        V::Open,
        Harmless,
    );
    pub const LANES_QUICK: A = a(
        "lanes_quick",
        "lanes: quick session from profile",
        V::Open,
        Harmless,
    );
    pub const LANES_PROFILES: A = a(
        "lanes_profiles",
        "lanes: session profiles (instructions, model…)",
        V::Open,
        Harmless,
    );
    pub const LANES_CLASSIC: A = a("lanes_classic", "lanes: classic stage", V::Open, Harmless);
    /// Session grants (`docs/GRANTS.md`): revoking only narrows, so no confirm.
    pub const GRANTS_REVOKE_ALL: A = a(
        "grants_revoke_all",
        "grants: revoke all session grants",
        V::Reject,
        InsideNeil,
    );
}

/// The keys of the three lanes (docs/design/tui/05-lanes.md): key, then what it does. The
/// footer and the help read these; the lanes' key handler is `neil_tui::views::lanes::key`.
/// Each table is most useful first: [`lanes::fit`] drops from the end when narrow, so the
/// order is the priority.
pub mod lanes {

    pub const PROJECTS: &[(&str, &str)] = &[
        ("n", "new project"),
        ("a", "add activity"),
        (".", "actions"),
        ("N", "sub-project"),
        ("r", "rename"),
        ("x", "archive"),
        ("m", "move"),
        ("d", "delete"),
        ("L", "new local session"),
        ("Q", "quick session"),
        ("!", "run a command"),
        ("S", "subscriptions"),
        ("h/l", "fold"),
        ("/", "find"),
        ("g", "next needs you"),
        ("z", "zoom lane"),
        ("w", "catch-up"),
        ("%", "usage"),
        ("I", "instances"),
    ];
    pub const ACTIVITIES: &[(&str, &str)] = &[
        ("Enter", "details"),
        ("a", "add"),
        (".", "actions"),
        ("o", "open in browser"),
        ("x", "archive"),
        ("u", "remove"),
        ("m", "move to project"),
        ("L", "new local session"),
        ("Q", "quick session"),
        ("!", "run a command"),
        ("@", "attach file"),
        ("Ctrl+V", "attach image"),
        ("h/l", "fold"),
        ("c", "copy branch"),
        ("/", "find"),
        ("g", "next needs you"),
        ("z", "zoom lane"),
        ("G", "grant for the waiting session"),
        ("w", "catch-up"),
        ("R", "review changes"),
        ("H", "handoff: cloud / here"),
        ("T", "remind me"),
        ("%", "usage"),
        ("I", "instances"),
    ];
    /// The find bar (`/`): text types, `/` too.
    pub const FIND: &[(&str, &str)] = &[
        ("Enter", "jump"),
        ("↑↓", "move"),
        ("Esc", "clear, close"),
        ("Tab", "this project/all"),
        ("Alt+A", "archived"),
        ("type", "find"),
    ];
    /// The context menu of a project or an activity (`.`, Shift+F10, right click).
    pub const MENU: &[(&str, &str)] = &[
        ("Enter", "run"),
        ("↑↓", "move"),
        ("Esc", "close"),
        ("key", "run directly"),
    ];
    /// The add-activity picker: the groups, inside a group, a start field.
    pub const PICK_TOP: &[(&str, &str)] = &[
        ("l o c t p w n i r e d s k q", "start that kind"),
        ("Enter/→", "open"),
        ("↑↓", "move"),
        ("Esc", "close"),
        ("F1", "help"),
    ];
    pub const PICK_GROUP: &[(&str, &str)] = &[
        ("Enter", "add"),
        ("Space", "mark"),
        ("↑↓", "move"),
        ("Esc/←", "back"),
        ("type", "filter"),
        ("F1", "help"),
    ];
    /// A selected service row (Activities and Details lanes; docs/SERVICES.md).
    pub const SERVICE: &[(&str, &str)] = &[
        ("s", "start / stop"),
        ("r", "restart"),
        ("b", "open its port"),
        ("t", "start with Neil"),
    ];
    /// Inside a group whose selected session runs in the cloud.
    pub const PICK_OPEN: &[(&str, &str)] = &[("Ctrl+O", "open in browser")];
    pub const PICK_INPUT: &[(&str, &str)] = &[("Enter", "start"), ("Esc", "back")];
    /// Add a plugin item (`a e`): the item kinds, the search, no plugin.
    pub const EXT_KINDS: &[(&str, &str)] = &[("Enter", "pick"), ("↑↓", "move"), ("Esc", "close")];
    pub const EXT_SEARCH: &[(&str, &str)] = &[
        ("type", "search"),
        ("Enter", "search/add"),
        ("↑↓", "move"),
        ("Esc", "clear/back"),
    ];
    pub const EXT_EMPTY: &[(&str, &str)] = &[("Esc", "close")];
    /// A plugin item row in the Activities lane.
    pub const EXT_ROW: &[(&str, &str)] = &[("o", "open link"), ("s", "session from it")];
    /// A Slack thread row in the Activities lane.
    pub const SLACK_ROW: &[(&str, &str)] = &[
        ("o", "open link"),
        ("d", "done"),
        ("b", "snooze 1 day"),
        ("s", "session from it"),
        ("r", "reply"),
    ];
    /// The reply field of a Slack thread.
    pub const SLACK_REPLY: &[(&str, &str)] =
        &[("Ctrl+S", "send"), ("Enter", "new line"), ("Esc", "cancel")];
    pub const PICK_SUGGEST: &[(&str, &str)] = &[("↑↓", "suggestion"), ("→", "use it")];
    /// Any lane: the new-local-session flow (docs/design/tui/08-local-repos.md).
    pub const LOCAL: &[(&str, &str)] = &[("L", "new local session")];
    pub const LOCAL_REPOS: &[(&str, &str)] = &[
        ("Space", "mark"),
        ("↑↓", "move"),
        ("Enter", "next"),
        ("type", "filter"),
        ("Esc", "close"),
        ("F1", "help"),
    ];
    pub const LOCAL_CWD: &[(&str, &str)] =
        &[("↑↓", "pick"), ("Enter", "working folder"), ("Esc", "back")];
    /// The model step: pick a suggestion or type a model name.
    pub const LOCAL_MODEL: &[(&str, &str)] = &[
        ("↑↓", "move"),
        ("type", "model name"),
        ("Enter", "next"),
        ("Esc", "back"),
    ];
    pub const LOCAL_PROMPT: &[(&str, &str)] = &[("Enter", "start"), ("Esc", "back")];
    /// The session profile step (only when there are profiles).
    pub const LOCAL_AGENT: &[(&str, &str)] =
        &[("↑↓", "pick"), ("Enter", "use agent"), ("Esc", "back")];
    pub const LOCAL_PROFILE: &[(&str, &str)] =
        &[("↑↓", "pick"), ("Enter", "use profile"), ("Esc", "back")];
    /// The session profiles view (`Q`, Ctrl+K "lanes: session profiles").
    /// The command palette (`!`, docs/WATCHES.md).
    pub const COMMANDS: &[(&str, &str)] = &[
        ("Enter", "run"),
        ("^E", "edit"),
        ("^N", "add"),
        ("↑↓", "move"),
        ("type", "filter or new"),
        ("Esc", "close"),
    ];
    /// The command edit form (`Ctrl+E` / `Ctrl+N` in the palette).
    pub const COMMAND_FORM: &[(&str, &str)] = &[
        ("Enter", "save"),
        ("↑↓", "field"),
        ("Space", "change"),
        ("Esc", "back"),
    ];
    pub const COMMAND_FORM_EDIT: &[(&str, &str)] = &[
        ("Enter", "save"),
        ("↑↓", "field"),
        ("Space", "change"),
        ("^D", "delete"),
        ("Esc", "back"),
    ];
    pub const PROFILES: &[(&str, &str)] = &[
        ("Enter", "start quick session"),
        ("e", "edit"),
        ("n", "new"),
        ("r", "rename"),
        ("d", "delete"),
        ("Esc", "close"),
        ("F1", "help"),
    ];
    /// The session grant dialog (`G`, `docs/GRANTS.md`).
    pub const GRANTS: &[(&str, &str)] = &[
        ("Ctrl+S", "create grant"),
        ("Space", "pin / unpin"),
        ("←/→", "duration, use limit"),
        ("↑↓", "move"),
        ("d", "revoke grant"),
        ("Esc", "close"),
    ];
    /// The handoff card (`H`, docs/CLOUD_FOLLOW.md): checks of a local session.
    pub const HANDOFF_CHECKS: &[(&str, &str)] = &[
        ("p", "ask to push"),
        ("c", "copy brief"),
        ("r", "check again"),
        ("Esc", "close"),
    ];
    /// Every check passed: the brief field.
    pub const HANDOFF_BRIEF: &[(&str, &str)] = &[
        ("Ctrl+S", "start in cloud"),
        ("Enter", "new line"),
        ("Esc", "close"),
    ];
    /// A cloud session: where its work lands here.
    pub const HANDOFF_LOCAL: &[(&str, &str)] = &[
        ("Ctrl+S", "continue here"),
        ("←/→", "teleport / alongside"),
        ("Esc", "close"),
    ];
    /// A note in Details (`kinds/note.rs`).
    pub const NOTE_DETAILS: &[(&str, &str)] = &[
        ("j/k", "line"),
        ("Space", "tick"),
        ("o", "open link"),
        ("e", "edit"),
    ];
    /// The note editor.
    pub const NOTE_EDIT: &[(&str, &str)] =
        &[("Ctrl+S", "save"), ("Enter", "new line"), ("Esc", "cancel")];
    /// The instances card (`I`, docs/PROFILES.md).
    pub const INSTANCES: &[(&str, &str)] = &[("Esc", "close")];
    /// Moving an activity: pick the project in Projects.
    pub const MOVE_ACT: &[(&str, &str)] = &[
        ("j/k", "pick project"),
        ("Enter", "move into it"),
        ("Esc", "cancel"),
    ];
    /// The prompt step with saved prompts listed under it.
    pub const LOCAL_PROMPT_SAVED: &[(&str, &str)] = &[
        ("↑↓", "saved prompt"),
        ("→", "use it"),
        ("Enter", "start"),
        ("Esc", "back"),
    ];
    /// Watch a pull request: the repository, then one of its open pull requests.
    pub const WATCH_REPO: &[(&str, &str)] = &[
        ("type", "filter or owner/name"),
        ("↑↓", "move"),
        ("Enter", "pick"),
        ("Esc", "clear/close"),
    ];
    pub const WATCH_PR: &[(&str, &str)] = &[
        ("type", "filter or number"),
        ("↑↓", "move"),
        ("Enter", "watch"),
        ("Esc", "back"),
    ];
    pub const LOCAL_STARTING: &[(&str, &str)] = &[("Esc", "hide (keeps going)")];
    /// Add an issue (`a i`): the repository (skipped for one), then one of its open issues.
    pub const ISSUE_REPO: &[(&str, &str)] = &[
        ("type", "filter, owner/name or owner/name#12"),
        ("↑↓", "move"),
        ("Enter", "pick"),
        ("Esc", "clear/close"),
    ];
    pub const ISSUE_LIST: &[(&str, &str)] = &[
        ("type", "filter or number"),
        ("↑↓", "move"),
        ("Enter", "add"),
        ("Esc", "back"),
    ];
    /// An issue row's own keys (Activities lane).
    pub const ISSUE: &[(&str, &str)] = &[("s", "session from the issue"), ("o", "open on GitHub")];
    /// The brief form of a session started from a row.
    pub const BRIEF: &[(&str, &str)] = &[
        ("Ctrl+S", "start"),
        ("Ctrl+T", "this machine/cloud"),
        ("Enter", "new line"),
        ("Esc", "close"),
    ];
    /// The Subscriptions view (`S`, Ctrl+K "lanes: subscriptions"): the list, the confirm,
    /// then the new/edit form: repository, label, filters.
    pub const SUBS_LIST: &[(&str, &str)] = &[
        ("n", "new PR subscription"),
        ("Enter", "edit"),
        ("p", "pause/resume"),
        ("d", "delete"),
        ("Esc", "close"),
        ("F1", "help"),
    ];
    pub const SUBS_DELETE: &[(&str, &str)] = DELETE;
    pub const SUBS_REPO: &[(&str, &str)] = &[
        ("type", "filter or owner/name"),
        ("↑↓", "move"),
        ("Enter", "pick"),
        ("Esc", "back"),
    ];
    pub const SUBS_LABEL: &[(&str, &str)] = &[
        ("type", "filter or label"),
        ("↑↓", "move"),
        ("Enter", "pick"),
        ("Esc", "back"),
    ];
    pub const SUBS_FORM: &[(&str, &str)] = &[
        ("Enter", "save"),
        ("↑↓", "field"),
        ("←→/Space", "change"),
        ("type", "text"),
        ("Esc", "back"),
        ("F1", "help"),
    ];
    pub const DETAILS: &[(&str, &str)] = &[
        ("Enter/i", "type"),
        ("h", "back"),
        (".", "actions"),
        ("o", "open in browser"),
        ("/", "find"),
        ("[ ]", "tabs"),
        ("R", "review changes"),
        ("%", "usage"),
    ];
    /// The review view (`R`, `docs/REVIEW.md`): no key writes to the repository.
    pub const REVIEW: &[(&str, &str)] = &[
        ("j/k", "file"),
        ("J/K", "hunk"),
        ("c", "note on hunk"),
        ("Ctrl+S", "send notes"),
        ("Space", "mark hunk"),
        ("y", "copy diff"),
        ("r", "read again"),
        ("o", "copy folder path"),
        ("Esc", "back"),
    ];
    /// The note field of the review: text types.
    pub const REVIEW_NOTE: &[(&str, &str)] = &[("Enter", "keep note"), ("Esc", "drop")];
    /// While the Details terminal has the keyboard (every other key is the program's).
    pub const TERMINAL: &[(&str, &str)] = &[
        ("Ctrl+g Esc", "leave the terminal"),
        ("Ctrl+g c", "copy"),
        ("Ctrl+g /", "find"),
        ("Ctrl+g @", "attach file"),
        ("Ctrl+g v", "attach image"),
        ("Ctrl+g z", "full screen"),
        ("Ctrl+g g", "send Ctrl+g"),
    ];
    pub const NAME: &[(&str, &str)] = &[("Enter", "save"), ("Esc", "cancel")];
    /// The remind prompt (`T` on an activity row): a time, then an optional note.
    pub const REMIND: &[(&str, &str)] = &[
        ("Enter", "set"),
        ("Esc", "cancel"),
        ("type", "1h, 30m, tomorrow 9am, then a note"),
    ];
    /// V4: a lanes confirm. `y` or the commit key answers; any other key cancels.
    pub const DELETE: &[(&str, &str)] = &[("y", "delete"), ("other key", "cancel")];
    pub const ARCHIVE: &[(&str, &str)] = &[("y", "archive"), ("other key", "cancel")];

    /// V4: the end of a lanes confirm's question: "y deletes, any other key cancels".
    pub fn confirm_words(verb: &str) -> String {
        format!("y {verb}, any other key cancels")
    }
    pub const MOVE: &[(&str, &str)] = &[
        ("j/k", "pick parent"),
        ("Enter", "move under it"),
        ("t", "top level"),
        ("Esc", "cancel"),
    ];
    /// V8: the Esc rule, one sentence in short pieces for a help column.
    pub const ESC_RULE: &[(&str, &str)] = &[
        ("Esc", "clears typed text,"),
        ("", "else closes the"),
        ("", "innermost thing,"),
        ("", "else a lane left;"),
        ("", "it never quits"),
    ];
    pub const ALWAYS: &[(&str, &str)] = &[
        ("Ctrl+K", "menu"),
        ("?", "help"),
        ("Tab", "lane"),
        ("Ctrl+Q", "quit"),
    ];

    /// One footer line: `key verb · key verb`.
    pub fn line(keys: &[&[(&str, &str)]]) -> String {
        let v: Vec<String> = (keys.iter().flat_map(|k| k.iter()))
            .map(|(k, v)| format!("{k} {v}"))
            .collect();
        v.join(" · ")
    }

    /// [`line`] in at most `width` cells: whole hints drop from the end (lowest priority
    /// first), but an `Esc` hint stays while it fits; a lone hint too long is cut with `…`.
    pub fn fit(keys: &[&[(&str, &str)]], width: usize) -> String {
        let all: Vec<String> = (keys.iter().flat_map(|k| k.iter()))
            .map(|(k, v)| format!("{k} {v}"))
            .collect();
        fit_parts(all, width)
    }

    /// [`fit`] for a line already joined with ` · ` (dialogs whose hints are strings).
    pub fn fit_str(s: &str, width: usize) -> String {
        let lead = s.len() - s.trim_start().len();
        let parts: Vec<String> = s.trim().split(" · ").map(str::to_string).collect();
        let out = fit_parts(parts, width.saturating_sub(lead));
        format!("{}{out}", &s[..lead])
    }

    fn fit_parts(mut parts: Vec<String>, width: usize) -> String {
        let len = |p: &[String]| {
            p.iter().map(|x| x.chars().count()).sum::<usize>() + 3 * p.len().saturating_sub(1)
        };
        while parts.len() > 1 && len(&parts) > width {
            // The last hint that is not a way out goes first.
            let i = (parts.iter())
                .rposition(|p| !p.starts_with("Esc"))
                .unwrap_or(parts.len() - 1);
            parts.remove(i);
        }
        let s = parts.join(" · ");
        if s.chars().count() <= width {
            return s;
        }
        let mut c: String = s.chars().take(width.saturating_sub(1)).collect();
        if width > 0 {
            c.push('…');
        }
        c
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn fit_drops_low_priority_keeps_esc() {
            let k: &[(&str, &str)] = &[("Enter", "run"), ("a", "add"), ("Esc", "close")];
            assert_eq!(fit(&[k], 80), "Enter run · a add · Esc close");
            assert_eq!(fit(&[k], 21), "Enter run · Esc close");
            assert_eq!(fit(&[k], 9), "Esc close");
            assert_eq!(fit(&[k], 5), "Esc …");
            assert_eq!(fit_str(" a b · c d · Esc x", 12), " a b · Esc x");
        }

        #[test]
        fn lane_footers_fit_80_columns() {
            for k in [PROJECTS, ACTIVITIES, DETAILS, MENU, PICK_GROUP, TERMINAL] {
                assert!(fit(&[k], 44).chars().count() <= 44);
            }
        }
    }
}

/// Commands that have no chord and are found by name in the menu (§9.6).
pub const BY_NAME: [&StageAction; 52] = [
    &act::RESUME_SESSION,
    &act::RUN_WORKFLOW,
    &act::EDIT_CONFIG,
    &act::NOTICES,
    &act::ARTIFACTS,
    &act::WHAT_CAN_I_DO,
    &act::ANSWER_HERE_ONLY,
    &act::ALLOW_RULES,
    &act::REVIEW_QUEUE,
    &act::NOTIFY_MUTE,
    &act::SETUP,
    &act::INTEGRATIONS,
    &act::CHARTS,
    &act::CLOUD_GUIDE,
    &act::CONFIG_FILE,
    &act::CHECK_CONFIG,
    &act::SHOW_PATHS,
    &act::ORGANIZE,
    &act::SLACK_THREAD,
    &act::FEEDBACK,
    &act::PERF,
    &act::AGENT_GUIDE,
    &act::CLAUDE_HOME,
    &act::MEMORY,
    &act::ATTACH_FILES,
    &act::ATTACH_CLIPBOARD,
    &act::ASSIGN_TOPIC,
    &act::ADD_LEARNING,
    &act::ANU_POST,
    &act::SEND_F1,
    &act::SCHEDULED,
    &act::TELEPORT,
    &act::FROM_PR,
    &act::ADD_CHECKOUT,
    &act::CANCEL_CLONE,
    &act::HOME,
    &act::NEW_PROJECT,
    &act::ACCOUNTS,
    &act::PROMPTS,
    &act::LANES,
    &act::LANES_NEW_PROJECT,
    &act::LANES_NEW_SUB,
    &act::LANES_ADD,
    &act::LANES_FIND,
    &act::LANES_TERMINAL,
    &act::LANES_OPEN,
    &act::LANES_LOCAL,
    &act::LANES_SUBS,
    &act::LANES_QUICK,
    &act::LANES_PROFILES,
    &act::LANES_CLASSIC,
    &act::GRANTS_REVOKE_ALL,
];

// --- The chord table ---

type Row = (&'static str, Option<&'static StageAction>, u8);

/// † of §12: also in the find field.
const FIND: u8 = 1;
/// ‡ of §12: also in terminal focus.
const TERM: u8 = 2;
/// § of §12: also in every text field.
const FIELD: u8 = 4;
/// The same with the menu panel open (§9.6 map, §14.2).
const PANEL: u8 = 8;

const fn b(chord: &'static str, action: &'static StageAction) -> Row {
    (chord, Some(action), 0)
}
const fn m(chord: &'static str, action: &'static StageAction, marks: u8) -> Row {
    (chord, Some(action), marks)
}
/// Reserved, no action: the key is held back.
const fn held(chord: &'static str, marks: u8) -> Row {
    (chord, None, marks)
}

use act::*;

/// §12.1: every Normal mode. `Alt+Enter` is bound by the scopes that have something to
/// type in. `Ctrl+Shift+L`, `N`, `C`, `V` are §12.2 chords that work elsewhere too.
const NORMAL: &[Row] = &[
    b(",", &MENU),
    // E4: `Ctrl+K` is the menu; `F10` reaches it in terminal focus too (a legacy terminal
    // cannot send `Ctrl+Shift+Space`, which stays for the kitty protocol).
    m("ctrl+k", &MENU, FIELD),
    m("ctrl+p", &MENU, FIELD),
    m("f10", &MENU, FIELD | TERM),
    m("ctrl+shift+space", &MENU, FIELD | TERM),
    m("alt+g", &LENS_QUEUE, FIND),
    m("alt+s", &LENS_SESSIONS, FIND),
    m("alt+r", &LENS_PRS, FIND),
    m("alt+o", &LENS_WORKFLOWS, FIND),
    m("alt+f", &LENS_FEED, FIND),
    m("alt+l", &LENS_LEDGER, FIND),
    m("alt+d", &LENS_DIARY, FIND),
    // E4: `Alt+,` is the settings in a terminal without the kitty protocol, also in the
    // menu's find field (in a text field `Alt` and a character are nothing, K5); the first
    // row of an action is the key the screen names. The digits are [`DIGIT_LENSES`].
    m("alt+,", &SETTINGS, FIND),
    m("ctrl+,", &SETTINGS, FIELD),
    m("alt+v", &SPLIT_RIGHT, FIND),
    m("alt+c", &CLOSE_PANE, FIND),
    m("alt+b", &FACTS_COLUMN, FIND),
    m("tab", &NEXT_PANE, PANEL),
    b("shift+tab", &PREV_PANE),
    b("down", &NEXT_ITEM),
    b("pageup", &PAGE_UP),
    b("pagedown", &PAGE_DOWN),
    b("/", &FIND_IN_PANE),
    b(".", &ALL_ACTIONS),
    b("?", &HELP),
    m("f1", &HELP_DO, FIELD | TERM),
    m("esc", &BACK, FIELD),
    held("ctrl+enter", FIELD | TERM),
    b("ctrl+z", &UNDO),
    m("ctrl+n", &NEW_SESSION, FIELD),
    b("shift+p", &PROFILE),
    m("alt+shift+p", &FILTERS_OFF, FIND),
    m("ctrl+shift+p", &FILTERS_OFF, FIELD),
    m("ctrl+t", &THEME, FIELD),
    // E4 for a legacy terminal: `Alt+Shift` in place of `Ctrl+Shift` (the terminal lane may
    // add the `Ctrl+G` prefix in terminal focus); the `Ctrl+Shift` chords stay for kitty.
    m("alt+shift+l", &LOOK, TERM | PANEL),
    m("ctrl+shift+l", &LOOK, TERM | PANEL),
    m("alt+shift+n", &NOT_NOW, TERM | PANEL),
    m("ctrl+shift+n", &NOT_NOW, TERM | PANEL),
    m("alt+shift+c", &COPY, TERM),
    m("ctrl+shift+c", &COPY, TERM),
    m("alt+shift+v", &PASTE, TERM),
    m("ctrl+shift+v", &PASTE, TERM),
];

/// E4: the lenses on `1` to `8` where no object and no field has the keyboard: the stage
/// with no item and the lenses. Not on an object: a digit there is an answer key (a
/// numbered ask) or a stray text key that locks the pane ("Keys that answer"), and a text
/// stream never moves the stage.
const DIGIT_LENSES: &[Row] = &[
    b("1", &LENS_QUEUE),
    b("2", &LENS_SESSIONS),
    b("3", &LENS_PRS),
    b("4", &LENS_WORKFLOWS),
    b("5", &LENS_FEED),
    b("6", &LENS_LEDGER),
    b("7", &LENS_DIARY),
    b("8", &SETTINGS),
];

/// §12.2: with the ‡ rows of [`NORMAL`], the reserved chords and their `Alt+Shift` twins
/// (E4).
const TERMINAL: &[Row] = &[
    b("alt+shift+t", &LEAVE_TERMINAL),
    b("ctrl+shift+t", &LEAVE_TERMINAL),
];

/// §12.3: any queue item or session; any object with a related object.
const ITEM: &[Row] = &[
    b("shift+down", &SNOOZE),
    b("shift+up", &PIN),
    b("shift+right", &MUTE),
    b("shift+o", &RELATED),
];

/// §12.3, "Any queue item or session": `Down` next. The chord is bound by [`NORMAL`]; this
/// row only places it among the keys of an object ([`Scope::object_keys`]).
const OBJECT_NEXT: &[Row] = &[b("down", &NEXT_ITEM)];

const HOSTED_YES_NO: &[Row] = &[
    b("y", &ANSWER_SELECT),
    b("n", &ANSWER_SELECT),
    b("enter", &ANSWER_ENTER),
    b("i", &REPLY),
];

const HOSTED_NUMBERED: &[Row] = &[
    b("1", &ANSWER_SELECT),
    b("2", &ANSWER_SELECT),
    b("3", &ANSWER_SELECT),
    b("4", &ANSWER_SELECT),
    b("5", &ANSWER_SELECT),
    b("6", &ANSWER_SELECT),
    b("7", &ANSWER_SELECT),
    b("8", &ANSWER_SELECT),
    b("9", &ANSWER_SELECT),
    b("enter", &ANSWER_ENTER),
    b("i", &REPLY),
];

/// §11, T3: inside the cancel window the answer keys are off; `Esc` cancels the send and
/// `Enter` sends it now. Every other key is a key of the hosted session.
const HOSTED_SENDING: &[Row] = &[b("esc", &CANCEL_SEND), b("enter", &SEND_NOW)];

const HOSTED_SESSION: &[Row] = &[
    b("t", &TERMINAL_VIEW),
    b("alt+enter", &TYPE_IN_IT),
    b("f", &FOLLOW_UP),
    b("a", &ARCHIVE),
    b("shift+x", &TERMINATE),
    b("e", &NOTE),
    b("w", &WHY),
    b("b", &BROWSER_CHECK),
    b("o", &OPEN_ELSEWHERE),
    b("[", &FACTS_PREV),
    b("]", &FACTS_NEXT),
    b("alt+t", &SHELL_NEW),
    b("alt+x", &SHELL_CLOSE),
    b("alt+h", &SHELL_HISTORY),
    b("alt+1", &SHELL_TAB),
    b("alt+2", &SHELL_TAB),
    b("alt+3", &SHELL_TAB),
    b("alt+4", &SHELL_TAB),
    b("alt+5", &SHELL_TAB),
];

/// B53: the scrollback of a hosted session's terminal (§8), with the keys at Neil. A table
/// of its own, last of the kind's tables, so it ranks last in the action row.
const HOSTED_TERM: &[Row] = &[
    b("shift+pageup", &TERM_BACK),
    b("shift+pagedown", &TERM_FORWARD),
    b("end", &TERM_LIVE),
];

const WATCHED_ASK: &[Row] = &[b("enter", &AWAY_OPEN)];

const WATCHED_SESSION: &[Row] = &[
    b("alt+enter", &OPEN_CLAUDE),
    b("r", &CHECK_NOW),
    b("shift+d", &ATTACH),
    // A local claude next to it, through its confirm (it was in the menu by name only).
    b("shift+l", &ALONGSIDE),
    b("a", &ARCHIVE),
    b("e", &NOTE),
    b("w", &WHY),
    b("[", &FACTS_PREV),
    b("]", &FACTS_NEXT),
];

/// §7.5, §7.6: a watched session that failed, or whose pull request has failed checks,
/// with a pull request. `f` starts a new session on that pull request: it is no key of
/// the watched session itself and needs no send route.
const WATCHED_FAILED: &[Row] = &[b("f", &START_SESSION_ON)];

const RUN_LOCALLY: &[Row] = &[
    b("shift+s", &SHELL_WITH_COMMAND),
    b("shift+x", &SKIP),
    b("i", &RESULT),
];

const PULL_REQUEST: &[Row] = &[
    b("shift+a", &APPROVE),
    b("shift+m", &AUTO_MERGE),
    b("f", &START_SESSION_ON),
    b("d", &DIFF),
    b("o", &OPEN_PAGE),
];

const WORKFLOW_RUN: &[Row] = &[
    b("shift+r", &RERUN),
    b("l", &LOG),
    b("f", &START_SESSION_ON),
    b("o", &OPEN_PAGE),
];

const CONFIG_CHANGE: &[Row] = &[b("k", &KEEP), b("shift+x", &DISCARD), b("d", &DIFF)];

const NEIL_ITEM: &[Row] = &[b("o", &OPEN_FIX)];

const HANDLED_HOSTED: &[Row] = &[b("i", &REPLY), b("t", &TERMINAL_VIEW)];

const VISIT: &[Row] = &[
    b("alt+shift+l", &VISIT_FULL_PANE),
    b("ctrl+shift+l", &VISIT_FULL_PANE),
    b("esc", &VISIT_BACK),
];

/// E1: `Ctrl+S` ([`commit`]) accepts and is the key the hints name. E4: `Ctrl+J` accepts in a legacy terminal (it cannot tell `Ctrl+Enter` from `Enter`;
/// `Ctrl+J` is the LF byte every terminal sends). Like `Ctrl+Enter` it is bound nowhere
/// else, so no habitual key accepts a confirm.
const CONFIRM: &[Row] = &[
    b("ctrl+s", &CONFIRM_ACCEPT),
    b("ctrl+j", &CONFIRM_ACCEPT),
    b("ctrl+enter", &CONFIRM_ACCEPT),
];

const DOT_LIST: &[Row] = &[
    b("up", &DOT_UP),
    b("down", &DOT_DOWN),
    b("enter", &DOT_ENTER),
];

/// §12.4: every lens.
const LENS: &[Row] = &[
    b("j", &ROW_DOWN),
    b("down", &ROW_DOWN),
    b("k", &ROW_UP),
    b("up", &ROW_UP),
    b("home", &ROW_HOME),
    b("end", &ROW_END),
    b("h", &FOLD),
    b("l", &UNFOLD),
    b("enter", &ROW_OPEN),
    b("alt+enter", &GO_TYPE),
    b("space", &MARK),
    b("shift+j", &EXTEND_DOWN),
    b("shift+k", &EXTEND_UP),
    b("/", &FILTER),
    b("v", &LAYOUT),
    b("s", &SORT),
    b("t", &TERMINAL_VIEW),
    b("a", &ARCHIVE),
    // The selected cloud row: a local session alongside it (its confirm, its guards).
    b("shift+l", &ALONGSIDE),
    b("u", &UNREAD),
    b("c", &COLLAPSE),
    b("r", &REFRESH),
    // Enterprise track B2: the claude.ai list, the chip of a refused or missing cloud list.
    b("o", &CLAUDE_HOME),
];

/// A lens with no marks: queue order on the row.
const LENS_NO_MARKS: &[Row] = &[
    b("shift+down", &SNOOZE),
    b("shift+up", &PIN),
    b("shift+right", &MUTE),
];

/// A lens with marks set (§9.4): `Shift+Down` `Shift+Up` extend; `Shift+Right` is not bound.
const LENS_MARKS: &[Row] = &[
    b("shift+down", &EXTEND_DOWN),
    b("shift+up", &EXTEND_UP),
    b("a", &ARCHIVE_MARKED),
];

/// A lens with groups (Sessions, Queue, pull requests; §12.4): the group head before and
/// the next one. The Ledger keeps its period keys.
const LENS_GROUPS: &[Row] = &[b("[", &GROUP_PREV), b("]", &GROUP_NEXT)];

/// The lenses that show a hub view body (§9.5): Feed, Ledger, Diary, Settings, and the
/// lenses of later tasks. The Ledger's period keys; the Settings lens discards its draft
/// with `Shift+X` (a confirm). A key the view of the lens does not have does nothing.
const LENS_OTHER_ROWS: &[Row] = &[
    b("[", &PERIOD_PREV),
    b("]", &PERIOD_NEXT),
    b("shift+x", &DISCARD),
];

/// `Ctrl+Shift+A` is "show archived" in the classic layout; here it is approve all….
const LENS_PRS_ROWS: &[Row] = &[
    b("shift+a", &APPROVE),
    b("shift+m", &AUTO_MERGE),
    b("alt+shift+a", &APPROVE_ALL),
    b("ctrl+shift+a", &APPROVE_ALL),
    b("shift+f", &PR_SCOPE),
    // B41: the selected pull request's key of §12.3, as on its pane.
    b("f", &START_SESSION_ON),
];

/// The Allow rules lens (§9.5): `Shift+A` allow… a suggestion, `Shift+X` revoke… a rule.
/// Each opens a confirm that names the rule; only `Ctrl+Enter` writes the user config.
const LENS_ALLOW_ROWS: &[Row] = &[b("shift+a", &ALLOW_ACCEPT), b("shift+x", &ALLOW_REVOKE)];

/// §9.3 "Own groups" (B49): the group picker, the title field and the order keys
/// ([`super::own_groups`]).
const LENS_SESSIONS_ROWS: &[Row] = &[
    b("shift+g", &GROUP_MOVE_TO),
    // `Ctrl+N` is a new session (E4).
    b("shift+n", &GROUP_NEW),
    b("f2", &GROUP_RENAME),
    b("alt+j", &GROUP_DOWN),
    b("alt+k", &GROUP_UP),
];

/// §12.5, every field: `Ctrl+Z` is the field's own undo.
const FIELD_COMMON: &[Row] = &[b("ctrl+z", &FIELD_UNDO)];

/// E1: `Ctrl+S` sends and is the key the hints name; `Alt+Enter` (every terminal) and
/// `Ctrl+Enter` (kitty) stay as aliases.
const FIELD_REPLY: &[Row] = &[
    b("ctrl+s", &FIELD_SEND),
    b("enter", &FIELD_NEWLINE),
    b("alt+enter", &FIELD_SEND),
    b("ctrl+enter", &FIELD_SEND),
];

const FIELD_NOTE: &[Row] = &[b("enter", &NOTE_SAVE)];

const FIELD_FILTER: &[Row] = &[
    b("enter", &FILTER_ACCEPT),
    b("ctrl+r", &FIND_PREV),
    b("shift+enter", &FIND_PREV),
    b("down", &FILTER_TO_LIST),
];

const FIND_FIELD: &[Row] = &[
    b("up", &RESULT_UP),
    b("down", &RESULT_DOWN),
    b("enter", &FIND_OPEN),
    b("alt+enter", &GO_TYPE),
    b("ctrl+o", &FIND_OPEN_BESIDE),
    b("shift+enter", &FIND_OPEN_BESIDE),
];

/// The map of the menu panel (§9.6): group and chords. Words and actions come from the
/// Normal scope ([`menu_map`]).
const MENU_MAP: &[(&str, &[&str])] = &[
    (
        "GO",
        &[
            "alt+g", "alt+s", "alt+r", "alt+o", "alt+f", "alt+l", "alt+d", "alt+,",
        ],
    ),
    ("PANES", &["alt+v", "alt+c", "alt+b", "tab"]),
    ("NEIL", &["ctrl+n", "ctrl+t", "alt+shift+p", "f1"]),
];

/// Plain keys and chords that are not Stage keys (§12.1). `Ctrl+F` and `Ctrl+1`–`6` only
/// show a hint (§9.7).
pub const NOT_STAGE_KEYS: [&str; 12] = [
    "g", "x", "z", "p", "m", "ctrl+f", "ctrl+1", "ctrl+2", "ctrl+3", "ctrl+4", "ctrl+5", "ctrl+6",
];

// --- Scopes ---

/// The kind and state of the object in focus (§12.3).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    HostedAskYesNo,
    HostedAskNumbered,
    /// A hosted ask inside the cancel window (§11): the answer waits for its time.
    HostedSending,
    HostedSession,
    /// A watched ask: the away card.
    WatchedAsk,
    WatchedSession,
    /// A watched session that failed, or whose pull request has failed checks, and that
    /// has a pull request (§7.6): the watched session's keys and `f`.
    WatchedFailed,
    RunLocally,
    PullRequest,
    WorkflowRun,
    ConfigChange,
    NeilItem,
    /// A handled item of a hosted session.
    HandledHosted,
    /// Any other handled item.
    Handled,
}

impl ObjectKind {
    pub const ALL: [ObjectKind; 14] = [
        ObjectKind::HostedAskYesNo,
        ObjectKind::HostedAskNumbered,
        ObjectKind::HostedSending,
        ObjectKind::HostedSession,
        ObjectKind::WatchedAsk,
        ObjectKind::WatchedSession,
        ObjectKind::WatchedFailed,
        ObjectKind::RunLocally,
        ObjectKind::PullRequest,
        ObjectKind::WorkflowRun,
        ObjectKind::ConfigChange,
        ObjectKind::NeilItem,
        ObjectKind::HandledHosted,
        ObjectKind::Handled,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ObjectKind::HostedAskYesNo => "hosted_ask_yes_no",
            ObjectKind::HostedAskNumbered => "hosted_ask_numbered",
            ObjectKind::HostedSending => "hosted_sending",
            ObjectKind::HostedSession => "hosted_session",
            ObjectKind::WatchedAsk => "watched_ask",
            ObjectKind::WatchedSession => "watched_session",
            ObjectKind::WatchedFailed => "watched_failed",
            ObjectKind::RunLocally => "run_locally",
            ObjectKind::PullRequest => "pull_request",
            ObjectKind::WorkflowRun => "workflow_run",
            ObjectKind::ConfigChange => "config_change",
            ObjectKind::NeilItem => "neil_item",
            ObjectKind::HandledHosted => "handled_hosted",
            ObjectKind::Handled => "handled",
        }
    }

    /// A queue item or a session: it has queue order and may have a related object.
    pub fn is_queue_item(self) -> bool {
        !matches!(self, ObjectKind::HandledHosted | ObjectKind::Handled)
    }

    /// A watched object: `stream: none`, so nothing on it may need a stream or a send
    /// route (I19).
    pub fn is_watched(self) -> bool {
        matches!(
            self,
            ObjectKind::WatchedAsk | ObjectKind::WatchedSession | ObjectKind::WatchedFailed
        )
    }

    /// The tables of the kind, the most specific first.
    fn tables(self) -> &'static [&'static [Row]] {
        match self {
            ObjectKind::HostedAskYesNo => &[HOSTED_YES_NO, HOSTED_SESSION, HOSTED_TERM],
            ObjectKind::HostedAskNumbered => &[HOSTED_NUMBERED, HOSTED_SESSION, HOSTED_TERM],
            ObjectKind::HostedSending => &[HOSTED_SENDING, HOSTED_SESSION, HOSTED_TERM],
            ObjectKind::HostedSession => &[HOSTED_SESSION, HOSTED_TERM],
            ObjectKind::WatchedAsk => &[WATCHED_ASK, WATCHED_SESSION],
            ObjectKind::WatchedSession => &[WATCHED_SESSION],
            ObjectKind::WatchedFailed => &[WATCHED_FAILED, WATCHED_SESSION],
            ObjectKind::RunLocally => &[RUN_LOCALLY],
            ObjectKind::PullRequest => &[PULL_REQUEST],
            ObjectKind::WorkflowRun => &[WORKFLOW_RUN],
            ObjectKind::ConfigChange => &[CONFIG_CHANGE],
            ObjectKind::NeilItem => &[NEIL_ITEM],
            ObjectKind::HandledHosted => &[HANDLED_HOSTED],
            ObjectKind::Handled => &[],
        }
    }
}

/// Which lens has the keyboard, as far as its keys differ (§12.4).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LensKind {
    Queue,
    Sessions,
    PullRequests,
    /// Workflows, feed, ledger, diary, settings, artifacts, notices.
    Other,
    /// Allow rules (by name; improve PLAN 12.4): no groups, its own two keys.
    AllowRules,
}

impl LensKind {
    pub const ALL: [LensKind; 5] = [
        LensKind::Queue,
        LensKind::Sessions,
        LensKind::PullRequests,
        LensKind::Other,
        LensKind::AllowRules,
    ];

    pub fn name(self) -> &'static str {
        match self {
            LensKind::Queue => "queue",
            LensKind::Sessions => "sessions",
            LensKind::PullRequests => "prs",
            LensKind::Other => "other",
            LensKind::AllowRules => "allow_rules",
        }
    }
}

/// The text fields of §12.5 other than the find field.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FieldKind {
    /// Reply, follow up…, start a session…, browser check…, result: the content leaves
    /// Neil, by `Ctrl+Enter` only.
    Reply,
    Note,
    /// The filter of a lens and find in pane.
    Filter,
}

impl FieldKind {
    pub const ALL: [FieldKind; 3] = [FieldKind::Reply, FieldKind::Note, FieldKind::Filter];

    pub fn name(self) -> &'static str {
        match self {
            FieldKind::Reply => "reply",
            FieldKind::Note => "note",
            FieldKind::Filter => "filter",
        }
    }
}

/// What a scope does with a key it does not bind.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Stray {
    /// A text key locks the pane (T5); a chord does nothing.
    Lock,
    /// The key is text for the field.
    Text,
    /// The key goes to the PTY.
    Pty,
    /// The key closes the confirm and is used up (T2).
    CloseAndConsume,
    /// Nothing: the pane is locked already.
    Nothing,
}

/// What has the keyboard.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// §12.1 alone: a Normal mode with no object in focus (the clear stage).
    Normal,
    Object(ObjectKind),
    /// The short pane of a visit (§8.3): the item's keys, `Ctrl+Shift+L`, `Esc`.
    Visit(ObjectKind),
    Lens {
        kind: LensKind,
        marks: bool,
    },
    Confirm,
    /// A locked pane (T5): `Esc`, `Ctrl+Z` and the chords with `Ctrl` or `Alt`.
    Locked,
    /// The `.` list of an object or of the marked rows.
    DotList,
    /// The menu panel: every chord that does the same with the panel open (§9.6, §14.2).
    Menu,
    /// The find field of the menu panel.
    FindField,
    Field(FieldKind),
    /// A terminal has the keyboard (§12.2).
    Terminal,
}

impl Scope {
    /// Every scope, in the order of the golden file.
    pub fn all() -> Vec<Scope> {
        let mut v = vec![Scope::Normal];
        v.extend(ObjectKind::ALL.map(Scope::Object));
        v.extend(
            ObjectKind::ALL
                .into_iter()
                .filter(|k| k.is_queue_item())
                .map(Scope::Visit),
        );
        for marks in [false, true] {
            v.extend(LensKind::ALL.map(|kind| Scope::Lens { kind, marks }));
        }
        v.extend([
            Scope::Confirm,
            Scope::Locked,
            Scope::DotList,
            Scope::Menu,
            Scope::FindField,
        ]);
        v.extend(FieldKind::ALL.map(Scope::Field));
        v.push(Scope::Terminal);
        v
    }

    pub fn name(self) -> String {
        match self {
            Scope::Normal => "normal".into(),
            Scope::Object(k) => format!("object:{}", k.name()),
            Scope::Visit(k) => format!("visit:{}", k.name()),
            Scope::Lens { kind, marks } => {
                format!("lens:{}{}", kind.name(), if marks { "+marks" } else { "" })
            }
            Scope::Confirm => "confirm".into(),
            Scope::Locked => "locked".into(),
            Scope::DotList => "dot_list".into(),
            Scope::Menu => "menu".into(),
            Scope::FindField => "find_field".into(),
            Scope::Field(k) => format!("field:{}", k.name()),
            Scope::Terminal => "terminal".into(),
        }
    }

    /// What kind of focus the scope is for [`crate::keymap::chord_from_event`].
    pub fn focus(self) -> ChordFocus {
        match self {
            Scope::Menu | Scope::FindField => ChordFocus::FindField,
            Scope::Field(_) => ChordFocus::TextField,
            Scope::Terminal => ChordFocus::Terminal,
            _ => ChordFocus::Object,
        }
    }

    /// An object on the stage, in a visit, or a lens: the scopes of I13 and §14.2 (a).
    pub fn is_object(self) -> bool {
        matches!(
            self,
            Scope::Object(_) | Scope::Visit(_) | Scope::Lens { .. }
        )
    }

    /// The kind of the object, for an object on the stage or in a visit.
    pub fn object_kind(self) -> Option<ObjectKind> {
        match self {
            Scope::Object(k) | Scope::Visit(k) => Some(k),
            _ => None,
        }
    }

    pub fn is_lens(self) -> bool {
        matches!(self, Scope::Lens { .. })
    }

    /// A text field: the find field or a field of §12.5.
    pub fn is_field(self) -> bool {
        matches!(self, Scope::FindField | Scope::Field(_))
    }

    pub fn is_confirm(self) -> bool {
        self == Scope::Confirm
    }

    /// A field whose content leaves Neil: sent by `Ctrl+Enter` only (T1, I8).
    pub fn is_outside_effect_field(self) -> bool {
        self == Scope::Field(FieldKind::Reply)
    }

    /// What the scope does with a key it does not bind.
    pub fn stray(self) -> Stray {
        match self {
            Scope::Confirm => Stray::CloseAndConsume,
            Scope::Locked => Stray::Nothing,
            Scope::Menu | Scope::FindField | Scope::Field(_) => Stray::Text,
            Scope::Terminal => Stray::Pty,
            _ => Stray::Lock,
        }
    }

    /// The tables of the scope, the first that has a chord wins. Not deduplicated: a
    /// chord twice in one layer is a fault of the table (registry test 1).
    pub fn layers(self) -> Vec<Vec<Binding>> {
        let rows = |t: &[Row]| t.iter().map(Binding::of).collect::<Vec<_>>();
        let normal = |keep: &dyn Fn(&Row, &KeyChord) -> bool| {
            NORMAL
                .iter()
                .filter(|r| keep(r, &chord(r.0)))
                .map(Binding::of)
                .collect::<Vec<_>>()
        };
        let marked = |marks: u8| normal(&move |r: &Row, _: &KeyChord| r.2 & marks != 0);
        // `Esc`, and the chords: a text key and `Enter` are off.
        let chords = || normal(&|_: &Row, c: &KeyChord| c.ctrl || c.alt || c.key == "esc");
        let object = |k: ObjectKind| {
            let mut v: Vec<_> = k.tables().iter().map(|t| rows(t)).collect();
            if k.is_queue_item() {
                v.push(rows(ITEM));
            }
            v.push(rows(NORMAL));
            v
        };
        match self {
            Scope::Normal => vec![rows(NORMAL), rows(DIGIT_LENSES)],
            Scope::Object(k) => object(k),
            Scope::Visit(k) => {
                let mut v = vec![rows(VISIT)];
                v.extend(object(k));
                v
            }
            Scope::Lens { kind, marks } => {
                let own = match kind {
                    LensKind::PullRequests => LENS_PRS_ROWS,
                    LensKind::Sessions => LENS_SESSIONS_ROWS,
                    LensKind::Other => LENS_OTHER_ROWS,
                    LensKind::AllowRules => LENS_ALLOW_ROWS,
                    LensKind::Queue => &[],
                };
                let order = if marks { LENS_MARKS } else { LENS_NO_MARKS };
                let groups = match kind {
                    LensKind::Other | LensKind::AllowRules => &[],
                    _ => LENS_GROUPS,
                };
                vec![
                    rows(order),
                    rows(own),
                    rows(groups),
                    rows(LENS),
                    rows(NORMAL),
                    rows(DIGIT_LENSES),
                ]
            }
            Scope::Confirm => vec![rows(CONFIRM)],
            Scope::Locked => vec![chords()],
            Scope::DotList => vec![rows(DOT_LIST), chords()],
            Scope::Menu => vec![marked(FIND | FIELD | PANEL)],
            Scope::FindField => vec![
                rows(FIND_FIELD),
                rows(FIELD_COMMON),
                marked(FIND | FIELD | PANEL),
            ],
            Scope::Field(k) => {
                let own = match k {
                    FieldKind::Reply => FIELD_REPLY,
                    FieldKind::Note => FIELD_NOTE,
                    FieldKind::Filter => FIELD_FILTER,
                };
                vec![rows(own), rows(FIELD_COMMON), marked(FIELD)]
            }
            Scope::Terminal => vec![rows(TERMINAL), marked(TERM)],
        }
    }

    /// Every chord the scope reserves with what it does, the winning layer first.
    pub fn bindings(self) -> &'static [Binding] {
        static ALL: LazyLock<HashMap<Scope, Vec<Binding>>> = LazyLock::new(|| {
            Scope::all()
                .into_iter()
                .map(|s| {
                    let mut out: Vec<Binding> = Vec::new();
                    for b in s.layers().into_iter().flatten() {
                        if !out.iter().any(|o| o.chord == b.chord) {
                            out.push(b);
                        }
                    }
                    (s, out)
                })
                .collect()
        });
        ALL.get(&self).map_or(&[], Vec::as_slice)
    }

    /// The keys of the object itself (§12.3), in the order of its tables: the keys of its
    /// kind and state, `Down`, then the keys of any queue item. No key of §12.1 but
    /// `Down`. Each is the binding that wins in this scope; a scope that is no object has
    /// none. The `.` list is made from it.
    pub fn object_keys(self) -> Vec<&'static Binding> {
        let Some(k) = self.object_kind() else {
            return vec![];
        };
        let item: &[Row] = if k.is_queue_item() { ITEM } else { &[] };
        let rows = k.tables().iter().copied().chain([OBJECT_NEXT, item]);
        let mut out: Vec<&'static Binding> = Vec::new();
        for r in rows.flatten() {
            let c = chord(r.0);
            if !out.iter().any(|b| b.chord == c)
                && let Some(b) = self.binding(&c)
            {
                out.push(b);
            }
        }
        out
    }

    /// [`Self::object_keys`] in the order of the action row (§4.3, §6.1), the rank of a
    /// chip: the keys of the object's own state (its first table), `Down` and the keys
    /// of any queue item, then the keys of the tables it shares (a hosted ask: the keys
    /// of every hosted session). The same bindings as [`Self::object_keys`].
    pub fn row_keys(self) -> Vec<&'static Binding> {
        let Some(k) = self.object_kind() else {
            return vec![];
        };
        let item: &[Row] = if k.is_queue_item() { ITEM } else { &[] };
        let (own, shared) = k.tables().split_at(1.min(k.tables().len()));
        let rows = (own.iter().copied())
            .chain([OBJECT_NEXT, item])
            .chain(shared.iter().copied());
        let mut out: Vec<&'static Binding> = Vec::new();
        for r in rows.flatten() {
            let c = chord(r.0);
            if !out.iter().any(|b| b.chord == c)
                && let Some(b) = self.binding(&c)
            {
                out.push(b);
            }
        }
        out
    }

    /// The binding of the chord in this scope, if the scope reserves it.
    pub fn binding(self, c: &KeyChord) -> Option<&'static Binding> {
        // E1: a configured commit key is the canonical one in a confirm and a field.
        let canon;
        let c = match commit::moved() {
            Some(m) if *c == m && (self.is_confirm() || self.is_field()) => {
                canon = commit::canon();
                &canon
            }
            _ => c,
        };
        self.bindings().iter().find(|b| b.chord == *c)
    }

    /// The action of the chord in this scope. `None` for a chord the scope does not bind
    /// and for one it holds back (`Ctrl+Enter` in terminal focus).
    pub fn resolve(self, c: &KeyChord) -> Option<&'static StageAction> {
        self.binding(c).and_then(|b| b.action)
    }

    /// Whether the scope keeps the chord for Neil, with or without an action.
    pub fn reserves(self, c: &KeyChord) -> bool {
        self.binding(c).is_some()
    }

    /// The scope with the go modifier in use, for
    /// [`chord_from_event`](crate::keymap::chord_from_event).
    pub fn with_go(self, go: GoMod) -> Focused {
        Focused { scope: self, go }
    }
}

impl ChordScope for Scope {
    fn is_bound(&self, c: &KeyChord) -> bool {
        self.reserves(c)
    }
    fn focus(&self) -> ChordFocus {
        Scope::focus(*self)
    }
}

/// A scope and the go modifier of this run (§13.4).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Focused {
    pub scope: Scope,
    pub go: GoMod,
}

impl ChordScope for Focused {
    fn is_bound(&self, c: &KeyChord) -> bool {
        self.scope.reserves(c)
    }
    fn focus(&self) -> ChordFocus {
        self.scope.focus()
    }
    fn go_modifier(&self) -> GoMod {
        self.go
    }
}

/// One row of a scope: a chord and what it does there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub chord: KeyChord,
    /// `None`: the chord is reserved and held back; nothing happens.
    pub action: Option<&'static StageAction>,
}

impl Binding {
    fn of(r: &Row) -> Self {
        Binding {
            chord: chord(r.0),
            action: r.1,
        }
    }
}

/// Every (scope, binding) of the registry.
pub fn all_bindings() -> impl Iterator<Item = (Scope, &'static Binding)> {
    Scope::all()
        .into_iter()
        .flat_map(|s| s.bindings().iter().map(move |b| (s, b)))
}

/// Every action: those a chord reaches, then those found by name, each once.
pub fn actions() -> Vec<&'static StageAction> {
    let mut out: Vec<&'static StageAction> = Vec::new();
    let bound = all_bindings().filter_map(|(_, b)| b.action);
    for a in bound.chain(BY_NAME) {
        if !out.iter().any(|o| o.name == a.name) {
            out.push(a);
        }
    }
    out
}

/// The action with this stable name.
pub fn action(name: &str) -> Option<&'static StageAction> {
    actions().into_iter().find(|a| a.name == name)
}

/// The map of the menu panel (§9.6), generated from the Normal scope: group, then chord
/// and action.
pub fn menu_map() -> Vec<(&'static str, Vec<(KeyChord, &'static StageAction)>)> {
    MENU_MAP
        .iter()
        .map(|(group, chords)| {
            let rows = chords
                .iter()
                .map(|s| chord(s))
                .filter_map(|c| Scope::Normal.resolve(&c).map(|a| (c, a)))
                .collect();
            (*group, rows)
        })
        .collect()
}

// --- Help text ---

/// A statement the help overlay makes about Stage chords (§13.1, §13.3).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct HelpNote {
    pub id: &'static str,
    pub text: &'static str,
}

pub const HELP_NOTES: [HelpNote; 4] = [
    HelpNote {
        id: "option_follows_qwerty",
        text: "On macOS an Option chord follows the QWERTY position of the key.",
    },
    HelpNote {
        id: "left_alt_only",
        text: "On a layout with AltGr only the left Alt makes a chord.",
    },
    HelpNote {
        id: "rebind",
        text: "To move a chord, add a [[bind]] entry with key and action to your config.",
    },
    HelpNote {
        id: "ctrl_k_in_fields",
        text: "Ctrl+K is new session… in every text field. It does not delete to the end of \
               the line there.",
    },
];

/// The Stage keymap of the clear stage (`Scope::Normal`, §12.1) as a markdown table, one
/// row per chord that does something: `| Key | Action |`. It is written between the
/// `stage-keymap` markers of `docs/UX.md`, and `tests/docs_ux.rs` fails when they differ.
/// A reserved chord (no action) has no row.
pub fn keymap_markdown() -> String {
    let mut out = String::from("| Key | Action |\n|---|---|\n");
    for b in Scope::Normal.bindings() {
        if let Some(a) = b.action {
            out.push_str(&format!("| `{}` | {} |\n", key_words(&b.chord), a.label));
        }
    }
    out
}

#[cfg(test)]
mod keymap_doc_tests {
    use super::*;

    /// A plain letter is drawn as typed; a capital would read as `Shift+Y` (383).
    #[test]
    fn a_plain_letter_cap_is_lowercase() {
        let w = |s: &str| key_words(&s.parse().unwrap());
        assert_eq!(w("y"), "y");
        assert_eq!(w("shift+x"), "Shift+X");
        assert_eq!(w("alt+t"), "Alt+T");
        assert_eq!(w("enter"), "Enter");
    }

    /// The table has a header and one row per bound chord, and each row names a chord
    /// and an action (no empty cell, no pipe inside a cell).
    #[test]
    fn keymap_table_has_a_row_per_bound_chord() {
        let md = keymap_markdown();
        let mut lines = md.lines();
        assert_eq!(lines.next(), Some("| Key | Action |"));
        assert_eq!(lines.next(), Some("|---|---|"));
        let rows: Vec<&str> = lines.collect();
        let bound = Scope::Normal
            .bindings()
            .iter()
            .filter(|b| b.action.is_some())
            .count();
        assert_eq!(rows.len(), bound);
        assert!(bound > 0, "the clear stage has keys");
        for r in rows {
            let cells: Vec<&str> = r
                .split('|')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .collect();
            assert_eq!(cells.len(), 2, "{r}");
            assert!(cells[0].starts_with('`') && cells[0].ends_with('`'), "{r}");
            assert!(cells[1].len() > 1 && !cells[1].contains('|'), "{r}");
        }
        assert_eq!(keymap_markdown(), md, "same input, same text");
    }
}
