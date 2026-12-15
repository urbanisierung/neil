//! Integrations hub view model: the list (H01) and one card per integration (H02–H04).
//! Spec: `docs/design/integrations-onboarding.md` §4, §5.
//!
//! Pure, like [`crate::setup`]: no I/O, no clock. The shell feeds [`HubEvent`]s into
//! [`reduce`] and carries out the returned [`HubCmd`]s off the UI thread; every result comes
//! back as another event.
//!
//! * **Typing** arrives as [`HubEvent::Type`] (the typed text, appended to the focused box)
//!   and [`HubEvent::Backspace`]; keys arrive as [`HubEvent::Key`] and never type. The shell
//!   decides which is which (see `gui::integrations::Shell::key`).
//! * **A secret** is typed into a [`Masked`] buffer (zeroized on drop, never printed by
//!   `Debug`). On `Enter` it *moves* into [`HubCmd::SetSecret`]; leaving the card drops it.
//!   No state the reducer keeps after a submit holds the value.
//! * **Save** is `SetSecret` (when a secret was typed), then `Save` (when a field changed),
//!   then `Test`, in that order; the shell runs them one after the other and stops at the
//!   first failure.

use crate::{
    keymap::KeyChord,
    view::{Hint, Tone},
};
use neil_core::integrations::{
    FieldKind, FieldSpec, Fix, Id, Report, Shape, Status, TestOutcome, check_shape, spec,
    tool_add_fields,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::PathBuf,
};
use zeroize::Zeroizing;

/// A secret being typed. Wiped when dropped; `Debug` shows only its length.
#[derive(Clone, Default)]
pub struct Masked(Zeroizing<String>);

impl Masked {
    pub fn new(s: impl Into<String>) -> Self {
        Self(Zeroizing::new(s.into()))
    }
    pub fn len(&self) -> usize {
        self.0.chars().count()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// The value, for the one call that stores it.
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn into_inner(self) -> Zeroizing<String> {
        self.0
    }
    fn push_str(&mut self, s: &str) {
        self.0.push_str(s);
    }
    fn pop(&mut self) {
        self.0.pop();
    }
}

impl fmt::Debug for Masked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Masked({} chars)", self.len())
    }
}

impl PartialEq for Masked {
    fn eq(&self, o: &Self) -> bool {
        *self.0 == *o.0
    }
}

/// One secret a card can store (the app fills these from `connect::secrets`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecretSlot {
    /// Keychain secret name (`slack-user`, `anu-octo`, `gh-token`).
    pub name: String,
    pub label: String,
    pub shape: Option<Shape>,
    /// Where it was found (`keychain`, `environment NEIL_SECRET_…`), `None` when missing.
    pub stored: Option<String>,
    /// `false`: Neil reads it from an environment variable only; the card says which.
    pub storable: bool,
    /// The variable to set instead (no keychain, or an `env:` reference).
    pub env_var: Option<String>,
    /// This build can store secrets (keychain feature).
    pub keychain: bool,
    /// The exact page where it is created (Slack: the manifest link).
    pub create_link: String,
    /// Or a command that prints it (`anu join --github`).
    pub create_command: String,
    pub scopes: Vec<String>,
}

/// What a card shows beyond the report: current field values and the secrets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardData {
    /// `(field key, current value)`; a missing key means empty.
    pub values: Vec<(String, String)>,
    pub secrets: Vec<SecretSlot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// H01.
    List,
    /// H02–H04.
    Card(Id),
    /// The hub was left; the shell drops it.
    Closed,
}

/// Which box of a card has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// Index into [`CardData::secrets`].
    Secret(usize),
    /// A field, by key.
    Field(&'static str),
}

/// One field of a card, as typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldState {
    pub spec: &'static FieldSpec,
    pub text: crate::lineedit::LineEdit,
    /// The value it had when the card loaded (the edit is `text != original`).
    pub original: String,
    pub problem: Option<String>,
}

impl FieldState {
    pub fn dirty(&self) -> bool {
        self.text != self.original
    }
}

#[derive(Debug, PartialEq)]
pub struct CardState {
    pub id: Id,
    pub focus: Option<Focus>,
    /// Optional fields are shown ("More", `m`).
    pub more: bool,
    pub fields: Vec<FieldState>,
    /// What [`HubCmd::LoadCard`] answered (`None` while it loads).
    pub data: Option<CardData>,
    /// One buffer per entry of `data.secrets`.
    pub typed: Vec<Masked>,
    pub secret_problems: Vec<Option<String>>,
    /// Put the focus on the first missing thing once the data is in.
    focus_missing: bool,
    /// What the last save / forget / switch said.
    pub note: Option<(String, Tone)>,
    /// Something is being written ("Saving…").
    pub busy: Option<String>,
    /// This is the "Add a tool" form (`neil tools add`), not an integration's own card.
    pub adding: bool,
}

impl CardState {
    /// The "Add a tool" form: the steps of `neil tools add`, every field shown.
    fn new_add_tool() -> Self {
        let mut c = Self::new(Id::Tools);
        c.adding = true;
        c.more = true;
        c.fields = tool_add_fields()
            .iter()
            .map(|f| FieldState {
                spec: f,
                text: Default::default(),
                original: String::new(),
                problem: None,
            })
            .collect();
        c.data = Some(CardData::default());
        c.focus = Some(Focus::Field("name"));
        c
    }

    fn new(id: Id) -> Self {
        Self {
            id,
            focus: None,
            more: false,
            fields: spec(id)
                .fields
                .iter()
                .map(|f| FieldState {
                    spec: f,
                    text: Default::default(),
                    original: String::new(),
                    problem: None,
                })
                .collect(),
            data: None,
            typed: vec![],
            secret_problems: vec![],
            focus_missing: false,
            note: None,
            busy: None,
            adding: false,
        }
    }

    fn slots(&self) -> &[SecretSlot] {
        self.data.as_ref().map_or(&[], |d| d.secrets.as_slice())
    }

    /// Something was typed or changed that `Enter` would save.
    pub fn has_edits(&self) -> bool {
        self.typed.iter().any(|t| !t.is_empty()) || self.fields.iter().any(FieldState::dirty)
    }

    /// The boxes `Tab` visits, in order: storable secrets, required fields, then the
    /// optional ones while "More" is open.
    pub fn focus_order(&self) -> Vec<Focus> {
        let mut v: Vec<Focus> = self
            .slots()
            .iter()
            .enumerate()
            .filter(|(_, s)| s.storable && s.keychain)
            .map(|(i, _)| Focus::Secret(i))
            .collect();
        v.extend(
            self.fields
                .iter()
                .filter(|f| f.spec.required)
                .map(|f| Focus::Field(f.spec.key)),
        );
        if self.more {
            v.extend(
                self.fields
                    .iter()
                    .filter(|f| !f.spec.required)
                    .map(|f| Focus::Field(f.spec.key)),
            );
        }
        v
    }

    /// The first thing that is missing: a secret not stored, else an empty required field.
    fn first_missing(&self) -> Option<Focus> {
        self.focus_order().into_iter().find(|f| match f {
            Focus::Secret(i) => self.slots().get(*i).is_some_and(|s| s.stored.is_none()),
            Focus::Field(k) => self
                .fields
                .iter()
                .any(|x| x.spec.key == *k && x.text.trim().is_empty()),
        })
    }

    fn field_mut(&mut self, key: &str) -> Option<&mut FieldState> {
        self.fields.iter_mut().find(|f| f.spec.key == key)
    }

    /// The focused box is a field (not a secret): it takes the editing keys.
    pub fn focused_field(&self) -> bool {
        matches!(self.focus, Some(Focus::Field(_)))
    }

    /// The text of the focused box (secrets: only whether it is empty matters).
    pub fn focused_empty(&self) -> Option<bool> {
        match self.focus? {
            Focus::Secret(i) => self.typed.get(i).map(Masked::is_empty),
            Focus::Field(k) => self
                .fields
                .iter()
                .find(|f| f.spec.key == k)
                .map(|f| f.text.is_empty()),
        }
    }

    fn clear_secrets(&mut self) {
        for t in &mut self.typed {
            *t = Masked::default();
        }
    }
}

/// The hub's state.
#[derive(Debug, PartialEq)]
pub struct HubUi {
    pub screen: Screen,
    /// Worst first (`sort_worst_first`).
    pub reports: Vec<Report>,
    /// A re-check is running.
    pub loading: bool,
    /// Highlighted row of the list.
    pub cursor: usize,
    pub card: Option<CardState>,
    /// Tests running now.
    pub testing: BTreeSet<Id>,
    /// The last test of each integration (this window only).
    pub tests: BTreeMap<Id, TestOutcome>,
    /// Integrations saved whose test is still to come: re-read once it is in.
    reload_after: BTreeSet<Id>,
}

#[derive(Clone, Debug)]
pub enum HubEvent {
    Key(KeyChord),
    /// Text typed into the focused box (appended).
    Type(String),
    /// The clipboard, pasted into the focused box (kept masked on its way).
    Paste(Masked),
    /// One character off the end of the focused box.
    Backspace,
    /// An editing key for the focused field (caret moves, selection, word delete, undo …).
    Edit(KeyChord),
    /// The answer to [`HubCmd::Reload`].
    Reports(Vec<Report>),
    /// The answer to [`HubCmd::LoadCard`].
    Card(Id, CardData),
    Tested(Id, TestOutcome),
    SecretStored(Id, Result<String, String>),
    Saved(Id, Result<String, String>),
    Forgotten(Id, Result<String, String>),
    Switched(Id, Result<String, String>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum HubCmd {
    /// Hide the hub.
    Close,
    /// Gather the reports again (`hooks.reports`), then send [`HubEvent::Reports`].
    Reload,
    /// Current values and secrets of one card, then send [`HubEvent::Card`].
    LoadCard(Id),
    /// The live test, then send [`HubEvent::Tested`].
    Test(Id),
    /// Store a secret in the keychain, then send [`HubEvent::SecretStored`].
    SetSecret { id: Id, name: String, value: Masked },
    /// Write field values (`connect --set`), then send [`HubEvent::Saved`].
    Save { id: Id, sets: Vec<(String, String)> },
    /// Delete a stored secret, then send [`HubEvent::Forgotten`].
    Forget { id: Id, name: Option<String> },
    /// Turn on / off, keeping settings, then send [`HubEvent::Switched`].
    SetEnabled { id: Id, on: bool },
    /// Open a web page in the browser.
    OpenUrl(String),
    /// Open a file in the editor.
    OpenFile(PathBuf),
    /// Put this text on the clipboard.
    Copy(String),
    /// Show a short message.
    Notice(String),
}

/// Setup steps that are an integration: they open its card (design §5).
pub fn step_card(s: neil_core::onboard::Step) -> Option<Id> {
    use neil_core::onboard::Step;
    match s {
        Step::Gh => Some(Id::Github),
        Step::Narro => Some(Id::Narro),
        Step::Web => Some(Id::Web),
        Step::Backup => Some(Id::Backup),
        _ => None,
    }
}

/// What the rest of the window knows about integrations (top-bar pill, palette details).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubInfo {
    /// Errors plus needs-setup, once the first re-check is in.
    pub need_you: usize,
    /// Status of each integration, once known.
    pub statuses: Vec<(Id, Status)>,
    /// `NEIL_NO_SETUP`: no top-bar pill (kiosks and tests). The palette entries stay.
    pub hidden: bool,
}

impl HubInfo {
    pub fn from_reports(reports: &[Report], hidden: bool) -> Self {
        Self {
            need_you: counts(reports).0,
            statuses: reports.iter().map(|r| (r.id, r.status)).collect(),
            hidden,
        }
    }

    /// "Integrations · 2 need you", only when something needs you.
    pub fn pill(&self) -> Option<String> {
        (!self.hidden && self.need_you > 0)
            .then(|| format!("Integrations · {} need you", self.need_you))
    }

    pub fn status(&self, id: Id) -> Option<Status> {
        self.statuses.iter().find(|(i, _)| *i == id).map(|x| x.1)
    }
}

/// (need you, connected, off) — off counts unavailable too.
pub fn counts(reports: &[Report]) -> (usize, usize, usize) {
    let n = |f: &dyn Fn(Status) -> bool| reports.iter().filter(|r| f(r.status)).count();
    (
        n(&|s| matches!(s, Status::Error | Status::NeedsSetup)),
        n(&|s| s == Status::Connected),
        n(&|s| matches!(s, Status::Off | Status::Unavailable)),
    )
}

impl HubUi {
    /// The list, with `reports` (sorted worst first here).
    pub fn new(mut reports: Vec<Report>) -> Self {
        neil_core::integrations::sort_worst_first(&mut reports);
        Self {
            screen: Screen::List,
            reports,
            loading: false,
            cursor: 0,
            card: None,
            testing: BTreeSet::new(),
            tests: BTreeMap::new(),
            reload_after: BTreeSet::new(),
        }
    }

    /// The hub while its first re-check runs (the shell then sends [`HubEvent::Reports`]).
    pub fn loading() -> Self {
        let mut h = Self::new(vec![]);
        h.loading = true;
        h
    }

    pub fn report(&self, id: Id) -> Option<&Report> {
        self.reports.iter().find(|r| r.id == id)
    }

    fn selected(&self) -> Option<Id> {
        self.reports.get(self.cursor).map(|r| r.id)
    }

    /// Open a card (`Enter` on a row, `Connect: <name>`, a setup step). With a problem the
    /// focus goes to the first missing field once the card's data is in.
    pub fn open_card(&mut self, id: Id) -> Vec<HubCmd> {
        if let Some(i) = self.reports.iter().position(|r| r.id == id) {
            self.cursor = i;
        }
        let mut c = CardState::new(id);
        c.focus_missing = self
            .report(id)
            .is_none_or(|r| !r.problems.is_empty() || r.status == Status::NeedsSetup);
        self.card = Some(c);
        self.screen = Screen::Card(id);
        vec![HubCmd::LoadCard(id)]
    }

    /// The "Add a tool" form (the palette entry, `a` on the CLI tools row or card): the same
    /// steps as `neil tools add`; `Enter` registers the tool.
    pub fn open_add_tool(&mut self) -> Vec<HubCmd> {
        if let Some(i) = self.reports.iter().position(|r| r.id == Id::Tools) {
            self.cursor = i;
        }
        self.card = Some(CardState::new_add_tool());
        self.screen = Screen::Card(Id::Tools);
        vec![]
    }

    /// Back to the list. Whatever was typed is dropped (a secret is wiped).
    fn leave_card(&mut self) {
        if let Some(mut c) = self.card.take() {
            c.clear_secrets();
        }
        self.screen = Screen::List;
    }

    fn test(&mut self, id: Id) -> Vec<HubCmd> {
        if !self.testing.insert(id) {
            return vec![];
        }
        vec![HubCmd::Test(id)]
    }
}

/// A key as the hub reads it. Modifier chords other than `Shift` mean nothing here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum K {
    Enter,
    Esc,
    Tab,
    BackTab,
    Up,
    Down,
    Char(char),
}

fn key(c: &KeyChord) -> Option<K> {
    if c.ctrl || c.alt {
        return None;
    }
    Some(match (c.key.as_str(), c.shift) {
        ("tab", true) => K::BackTab,
        ("tab", false) => K::Tab,
        ("enter", _) => K::Enter,
        ("esc", _) => K::Esc,
        ("up", _) => K::Up,
        ("down", _) => K::Down,
        (s, shift) => {
            let mut it = s.chars();
            match (it.next(), it.next()) {
                (Some(ch), None) if shift => K::Char(ch.to_ascii_uppercase()),
                (Some(ch), None) => K::Char(ch),
                _ => return None,
            }
        }
    })
}

/// Apply one event. Pure: every effect is a returned command.
pub fn reduce(ui: &mut HubUi, ev: HubEvent) -> Vec<HubCmd> {
    match ev {
        HubEvent::Key(c) => key(&c).map_or_else(Vec::new, |k| match ui.screen {
            Screen::List => on_list_key(ui, k),
            Screen::Card(id) => on_card_key(ui, id, k),
            Screen::Closed => vec![],
        }),
        HubEvent::Type(t) => {
            on_type(ui, Some(&t));
            vec![]
        }
        HubEvent::Paste(m) => {
            on_type(ui, Some(m.expose()));
            vec![]
        }
        HubEvent::Backspace => {
            on_type(ui, None);
            vec![]
        }
        HubEvent::Edit(c) => {
            on_edit(ui, &c);
            vec![]
        }
        HubEvent::Reports(mut r) => {
            neil_core::integrations::sort_worst_first(&mut r);
            // The highlight stays on the same integration when the order changes.
            let sel = ui.selected();
            ui.reports = r;
            ui.loading = false;
            ui.cursor = sel
                .and_then(|id| ui.reports.iter().position(|x| x.id == id))
                .unwrap_or(0)
                .min(ui.reports.len().saturating_sub(1));
            vec![]
        }
        HubEvent::Card(id, data) => {
            let Some(c) = ui.card.as_mut().filter(|c| c.id == id) else {
                return vec![];
            };
            for f in &mut c.fields {
                let v = data
                    .values
                    .iter()
                    .find(|(k, _)| k == f.spec.key)
                    .map(|x| x.1.clone())
                    .unwrap_or_default();
                if !f.dirty() {
                    f.text = v.as_str().into();
                }
                f.original = v;
            }
            if c.typed.len() != data.secrets.len() {
                c.typed = vec![Masked::default(); data.secrets.len()];
                c.secret_problems = vec![None; data.secrets.len()];
            }
            c.data = Some(data);
            if std::mem::take(&mut c.focus_missing) {
                c.focus = c.first_missing();
                if let Some(Focus::Field(k)) = c.focus
                    && c.fields.iter().any(|f| f.spec.key == k && !f.spec.required)
                {
                    c.more = true;
                }
            }
            vec![]
        }
        HubEvent::Tested(id, out) => {
            ui.testing.remove(&id);
            ui.tests.insert(id, out);
            if let Some(c) = ui.card.as_mut().filter(|c| c.id == id) {
                c.busy = None;
            }
            if ui.reload_after.remove(&id) {
                let mut v = vec![HubCmd::Reload];
                if ui.card.as_ref().is_some_and(|c| c.id == id) {
                    v.push(HubCmd::LoadCard(id));
                }
                return v;
            }
            vec![]
        }
        HubEvent::Saved(id, r) if ui.card.as_ref().is_some_and(|c| c.id == id && c.adding) => {
            // "Add a tool": on success the CLI tools card shows the new tool (and any
            // secret it still needs); on failure the form stays with the reason.
            match r {
                Ok(m) => {
                    let mut v = ui.open_card(id);
                    v.push(HubCmd::Reload);
                    if let Some(c) = ui.card.as_mut() {
                        c.note = Some((m, Tone::Good));
                    }
                    v
                }
                Err(e) => {
                    if let Some(c) = ui.card.as_mut() {
                        c.busy = None;
                        c.note = Some((e, Tone::Attention));
                        c.focus = Some(Focus::Field("name"));
                    }
                    vec![]
                }
            }
        }
        HubEvent::SecretStored(id, r) | HubEvent::Saved(id, r) => {
            let failed = r.is_err();
            if failed {
                // The shell stopped the chain: no test follows.
                ui.testing.remove(&id);
                ui.reload_after.remove(&id);
            }
            if let Some(c) = ui.card.as_mut().filter(|c| c.id == id) {
                c.note = Some(match r {
                    Ok(m) => (m, Tone::Good),
                    Err(e) => (e, Tone::Attention),
                });
                if failed {
                    c.busy = None;
                } else {
                    c.busy = Some("Testing…".into());
                }
            }
            vec![]
        }
        HubEvent::Forgotten(id, r) | HubEvent::Switched(id, r) => {
            let ok = r.is_ok();
            if let Some(c) = ui.card.as_mut().filter(|c| c.id == id) {
                c.busy = None;
                c.note = Some(match r {
                    Ok(m) => (m, Tone::Good),
                    Err(e) => (e, Tone::Attention),
                });
            }
            if !ok {
                return vec![];
            }
            let mut v = vec![HubCmd::Reload];
            if ui.card.as_ref().is_some_and(|c| c.id == id) {
                v.push(HubCmd::LoadCard(id));
            }
            v
        }
    }
}

/// An editing key into the focused field (a secret box takes none: it only appends and
/// backspaces, so nothing of it is kept in an undo history).
fn on_edit(ui: &mut HubUi, c: &KeyChord) {
    let Some(card) = ui.card.as_mut() else { return };
    if card.busy.is_some() {
        return;
    }
    if let Some(Focus::Field(k)) = card.focus
        && let Some(f) = card.field_mut(k)
    {
        f.text.handle(c);
        if let Some(y) = f.text.yank.take() {
            std::thread::spawn(move || {
                let _ = crate::clip::copy(&y);
            });
        }
        f.problem = field_problem(f.spec, f.text.as_str());
    }
}

/// Type into (or delete from) the focused box, checking it at once.
fn on_type(ui: &mut HubUi, text: Option<&str>) {
    let Some(c) = ui.card.as_mut() else { return };
    if c.busy.is_some() {
        return;
    }
    match c.focus {
        Some(Focus::Secret(i)) => {
            let shape = c.slots().get(i).and_then(|s| s.shape);
            let Some(buf) = c.typed.get_mut(i) else {
                return;
            };
            match text {
                // A pasted token often ends with a line break: never part of the value.
                Some(t) => buf.push_str(t.trim_end_matches(['\n', '\r'])),
                None => buf.pop(),
            }
            let p = secret_problem(shape, buf.expose());
            c.secret_problems[i] = p;
        }
        Some(Focus::Field(k)) => {
            let Some(f) = c.field_mut(k) else { return };
            match text {
                Some(t) => f.text.insert_text(t),
                None => {
                    f.text.handle(&KeyChord::plain("backspace"));
                }
            }
            f.problem = field_problem(f.spec, f.text.as_str());
        }
        None => {}
    }
}

/// What is wrong with a secret as typed so far. Half of a known prefix is not wrong yet.
pub fn secret_problem(shape: Option<Shape>, v: &str) -> Option<String> {
    let shape = shape?;
    if v.is_empty() {
        return None;
    }
    let prefix = match shape {
        Shape::Opaque => "",
    };
    if !prefix.is_empty() && prefix.starts_with(v) {
        return None;
    }
    check_shape(shape, v).err().map(|e| e.0)
}

/// What is wrong with a field value (empty is fine here; `required` is checked on save).
pub fn field_problem(f: &FieldSpec, v: &str) -> Option<String> {
    let v = v.trim();
    if v.is_empty() {
        return None;
    }
    match f.kind {
        FieldKind::Number if v.parse::<u64>().is_err() => Some("a whole number, e.g. 30".into()),
        FieldKind::Port if v.parse::<u16>().ok().filter(|p| *p > 0).is_none() => {
            Some("a port from 1 to 65535".into())
        }
        FieldKind::Bool
            if !matches!(
                v.to_ascii_lowercase().as_str(),
                "true" | "false" | "on" | "off" | "yes" | "no"
            ) =>
        {
            Some("true or false".into())
        }
        FieldKind::Path if !(v.starts_with('/') || v.starts_with('~')) && v.contains('/') => {
            Some("an absolute path or one starting with ~/".into())
        }
        _ => None,
    }
}

fn on_list_key(ui: &mut HubUi, k: K) -> Vec<HubCmd> {
    let n = ui.reports.len();
    match k {
        K::Down | K::Char('j') if n > 0 => {
            ui.cursor = (ui.cursor + 1).min(n - 1);
            vec![]
        }
        K::Up | K::Char('k') => {
            ui.cursor = ui.cursor.saturating_sub(1);
            vec![]
        }
        K::Enter => match ui.selected() {
            Some(id) => ui.open_card(id),
            None => vec![],
        },
        K::Char('t') => match ui.selected() {
            Some(id) => ui.test(id),
            None => vec![],
        },
        K::Char('a') if ui.selected() == Some(Id::Tools) => ui.open_add_tool(),
        K::Char('T') => {
            let ids: Vec<Id> = ui
                .reports
                .iter()
                .filter(|r| r.status == Status::Connected)
                .map(|r| r.id)
                .collect();
            ids.into_iter().flat_map(|id| ui.test(id)).collect()
        }
        K::Char('r') if !ui.loading => {
            ui.loading = true;
            vec![HubCmd::Reload]
        }
        K::Esc => {
            ui.screen = Screen::Closed;
            vec![HubCmd::Close]
        }
        _ => vec![],
    }
}

/// The first problem's fix, as a hub action (`Enter` on a card with a problem).
fn first_fix(ui: &mut HubUi, id: Id) -> Vec<HubCmd> {
    let Some(fix) = ui
        .report(id)
        .and_then(|r| r.problems.first())
        .map(|p| p.fix.clone())
    else {
        return ui.test(id);
    };
    match fix {
        Fix::Connect(_) => {
            let c = ui.card.as_mut().expect("card open");
            match c.first_missing() {
                Some(f) => {
                    c.focus = Some(f);
                    vec![]
                }
                None => ui.test(id),
            }
        }
        Fix::Run(cmd) => vec![HubCmd::Copy(cmd)],
        Fix::Open(url) => vec![HubCmd::OpenUrl(url)],
        Fix::Edit(p) => vec![HubCmd::OpenFile(p)],
    }
}

/// `Enter` with edits: check, then store the secret, save the fields and test.
fn submit(ui: &mut HubUi, id: Id) -> Vec<HubCmd> {
    let c = ui.card.as_mut().expect("card open");
    // Every typed secret must have its shape.
    for i in 0..c.typed.len() {
        if c.typed[i].is_empty() {
            continue;
        }
        let shape = c.slots().get(i).and_then(|s| s.shape);
        if let Some(sh) = shape
            && let Err(e) = check_shape(sh, c.typed[i].expose())
        {
            c.secret_problems[i] = Some(e.0);
            c.focus = Some(Focus::Secret(i));
            return vec![];
        }
    }
    let adding = c.adding;
    let any_field = adding || c.fields.iter().any(FieldState::dirty);
    if any_field {
        let mut first_bad = None;
        for f in &mut c.fields {
            f.problem = field_problem(f.spec, f.text.as_str());
            if f.problem.is_none() && f.spec.required && f.text.trim().is_empty() {
                f.problem = Some(format!("{} is required", f.spec.label));
            }
            if f.problem.is_some() && first_bad.is_none() {
                first_bad = Some((f.spec.key, f.spec.required));
            }
        }
        if let Some((k, required)) = first_bad {
            c.focus = Some(Focus::Field(k));
            if !required {
                c.more = true;
            }
            return vec![];
        }
    }
    let mut cmds = vec![];
    let names: Vec<String> = c.slots().iter().map(|s| s.name.clone()).collect();
    for (i, name) in names.into_iter().enumerate() {
        if let Some(t) = c.typed.get_mut(i).filter(|t| !t.is_empty()) {
            // The value leaves the state here: only the command carries it.
            let value = std::mem::take(t);
            c.secret_problems[i] = None;
            cmds.push(HubCmd::SetSecret { id, name, value });
        }
    }
    if any_field {
        let sets = c
            .fields
            .iter()
            .filter(|f| {
                if adding {
                    !f.text.trim().is_empty()
                } else {
                    f.dirty()
                }
            })
            .map(|f| (f.spec.key.to_string(), f.text.trim().to_string()))
            .collect();
        cmds.push(HubCmd::Save { id, sets });
    }
    c.busy = Some(
        if adding {
            "Registering…"
        } else {
            "Saving…"
        }
        .into(),
    );
    c.note = None;
    c.focus = None;
    if adding {
        // Registering is not followed by a test: the new tool's card is opened instead.
        return cmds;
    }
    ui.reload_after.insert(id);
    ui.testing.insert(id);
    cmds.push(HubCmd::Test(id));
    cmds
}

fn on_card_key(ui: &mut HubUi, id: Id, k: K) -> Vec<HubCmd> {
    if ui.card.as_ref().is_some_and(|c| c.busy.is_some()) && k != K::Esc {
        return vec![];
    }
    let Some(c) = ui.card.as_mut() else {
        ui.screen = Screen::List;
        return vec![];
    };
    let sp = spec(id);
    let status = ui.reports.iter().find(|r| r.id == id).map(|r| r.status);
    match k {
        K::Esc => {
            ui.leave_card();
            vec![]
        }
        K::Tab | K::BackTab => {
            let order = c.focus_order();
            if order.is_empty() {
                return vec![];
            }
            let at = c.focus.and_then(|f| order.iter().position(|x| *x == f));
            let n = order.len();
            let next = match (at, k) {
                (None, K::Tab) => 0,
                (None, _) => n - 1,
                (Some(i), K::Tab) => (i + 1) % n,
                (Some(i), _) => (i + n - 1) % n,
            };
            c.focus = Some(order[next]);
            vec![]
        }
        K::Enter if c.adding || c.has_edits() => submit(ui, id),
        K::Char('a') if id == Id::Tools && !c.adding && c.focus.is_none() => ui.open_add_tool(),
        K::Char(_) | K::Up | K::Down if c.adding => vec![],
        K::Enter => first_fix(ui, id),
        K::Char('t') => ui.test(id),
        K::Char('r') => {
            ui.loading = true;
            vec![HubCmd::Reload, HubCmd::LoadCard(id)]
        }
        K::Char('m') => {
            if sp.optional_fields().next().is_none() {
                return vec![];
            }
            c.more = !c.more;
            if !c.more
                && let Some(Focus::Field(k)) = c.focus
                && c.fields.iter().any(|f| f.spec.key == k && !f.spec.required)
            {
                c.focus = None;
            }
            vec![]
        }
        K::Char('d') => match status {
            Some(Status::Unavailable) => vec![HubCmd::Notice(format!(
                "{} is not available in this build",
                sp.name
            ))],
            _ if sp.enable_key.is_none()
                && !matches!(id, Id::Backup | Id::Plugins | Id::Workflows) =>
            {
                vec![HubCmd::Notice(format!("{} has no on/off switch", sp.name))]
            }
            _ => {
                let on = status == Some(Status::Off);
                c.busy = Some(
                    if on {
                        "Turning on…"
                    } else {
                        "Turning off…"
                    }
                    .into(),
                );
                vec![HubCmd::SetEnabled { id, on }]
            }
        },
        K::Char('x') => {
            let stored = c
                .slots()
                .iter()
                .find(|s| s.stored.as_deref() == Some("keychain"))
                .map(|s| s.name.clone());
            match stored {
                Some(name) => {
                    c.busy = Some("Forgetting…".into());
                    vec![HubCmd::Forget {
                        id,
                        name: Some(name),
                    }]
                }
                None => vec![HubCmd::Notice("No secret is stored in the keychain".into())],
            }
        }
        K::Char('o') => match open_target(ui, id) {
            Some(u) => vec![HubCmd::OpenUrl(u)],
            None => vec![HubCmd::Notice("No page to open for this one".into())],
        },
        K::Char('y') => match copy_target(ui, id) {
            Some(t) => vec![HubCmd::Copy(t)],
            None => vec![HubCmd::Notice("No command to copy".into())],
        },
        K::Char('e') => {
            let path = ui.report(id).and_then(|r| {
                r.problems.iter().find_map(|p| match &p.fix {
                    Fix::Edit(p) => Some(p.clone()),
                    _ => None,
                })
            });
            match path {
                Some(p) => vec![HubCmd::OpenFile(p)],
                None => vec![],
            }
        }
        K::Char('?') => vec![HubCmd::Notice(format!("Docs: {}", sp.docs))],
        _ => vec![],
    }
}

/// `o`: the focused secret's page, else the first secret's, else a problem's page, else the
/// install page.
fn open_target(ui: &HubUi, id: Id) -> Option<String> {
    let c = ui.card.as_ref()?;
    let slot = match c.focus {
        Some(Focus::Secret(i)) => c.slots().get(i),
        _ => c.slots().iter().find(|s| !s.create_link.is_empty()),
    };
    if let Some(l) = slot
        .map(|s| s.create_link.clone())
        .filter(|l| !l.is_empty())
    {
        return Some(l);
    }
    if let Some(u) = ui.report(id).and_then(|r| {
        r.problems.iter().find_map(|p| match &p.fix {
            Fix::Open(u) => Some(u.clone()),
            _ => None,
        })
    }) {
        return Some(u);
    }
    let i = spec(id).install;
    i.starts_with("https://").then(|| i.to_string())
}

/// `y`: a problem's command, else the command that prints the secret, else the install
/// command.
fn copy_target(ui: &HubUi, id: Id) -> Option<String> {
    if let Some(c) = ui.report(id).and_then(|r| {
        r.problems.iter().find_map(|p| match &p.fix {
            Fix::Run(c) => Some(c.clone()),
            _ => None,
        })
    }) {
        return Some(c);
    }
    if let Some(c) = ui.card.as_ref().and_then(|c| {
        c.slots()
            .iter()
            .map(|s| s.create_command.clone())
            .find(|x| !x.is_empty())
    }) {
        return Some(c);
    }
    let i = spec(id).install;
    (!i.is_empty() && !i.starts_with("https://")).then(|| i.to_string())
}

// ---------------------------------------------------------------------------------------
// Views: plain data a shell renders without further logic.

/// A status word with its colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub text: String,
    pub tone: Tone,
}

pub fn status_tag(s: Status) -> Tag {
    let tone = match s {
        Status::Connected => Tone::Good,
        Status::NeedsSetup => Tone::Warn,
        Status::Error => Tone::Attention,
        Status::Off | Status::Unavailable => Tone::Neutral,
    };
    Tag {
        text: s.label().into(),
        tone,
    }
}

fn test_tag(ui: &HubUi, id: Id) -> Option<Tag> {
    if ui.testing.contains(&id) {
        return Some(Tag {
            text: "testing…".into(),
            tone: Tone::Neutral,
        });
    }
    ui.tests.get(&id).map(|t| Tag {
        text: if t.ok { "test ok" } else { "test failed" }.into(),
        tone: if t.ok { Tone::Good } else { Tone::Attention },
    })
}

/// One row of H01.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubRow {
    pub id: Id,
    pub name: String,
    /// What was found, one line (mono).
    pub summary: String,
    pub purpose: String,
    pub tag: Tag,
    /// The last test, or "testing…".
    pub test: Option<Tag>,
    pub cursor: bool,
}

/// H01, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListView {
    /// "2 need you · 6 connected · 5 off".
    pub header: String,
    pub rows: Vec<HubRow>,
    pub loading: bool,
    pub hints: Vec<Hint>,
}

pub fn list_view(ui: &HubUi) -> ListView {
    let (need, conn, off) = counts(&ui.reports);
    ListView {
        header: format!("{need} need you · {conn} connected · {off} off"),
        rows: ui
            .reports
            .iter()
            .enumerate()
            .map(|(i, r)| HubRow {
                id: r.id,
                name: r.name.clone(),
                summary: r.summary.clone(),
                purpose: spec(r.id).purpose.into(),
                tag: status_tag(r.status),
                test: test_tag(ui, r.id),
                cursor: i == ui.cursor,
            })
            .collect(),
        loading: ui.loading,
        hints: hints(ui),
    }
}

/// One "Found" line: what, and where it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactLine {
    pub label: String,
    pub value: String,
    pub source: Option<String>,
}

/// A problem with its one fix (H04).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProblemLine {
    pub what: String,
    /// Why it matters ("Browser checks need the narro program and allowed sites.").
    pub why: String,
    /// The fix in words ("Run", "Open", "Edit", "Fill in below").
    pub fix_label: String,
    /// The command, page or file; empty for "fill in below".
    pub fix: String,
    /// The key that does it (`Enter` for the first, then `y` / `o` / `e`).
    pub key: Option<String>,
}

/// A secret row (H03).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretView {
    pub label: String,
    /// "stored in keychain", "found in environment NEIL_SECRET_…", or `None` (missing).
    pub stored: Option<String>,
    /// Bullets only, never a character of the value.
    pub masked: String,
    pub typed: usize,
    pub focused: bool,
    pub problem: Option<String>,
    /// The shape passed and something was typed.
    pub ok: bool,
    /// What the value looks like ("starts with xoxp-").
    pub placeholder: String,
    /// How to get it, numbered.
    pub steps: Vec<String>,
    pub link: Option<String>,
    /// The page as a short readable line (`api.slack.com/apps?new_app=1…`).
    pub link_text: Option<String>,
    /// Permissions, in words.
    pub scopes: Vec<String>,
    /// Shown instead of a box when it cannot be stored here.
    pub env_note: Option<String>,
}

/// A field row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldView {
    pub key: String,
    pub label: String,
    pub value: String,
    /// The field itself (caret, selection) for drawing.
    pub edit: crate::lineedit::LineEdit,
    /// The default, shown while empty.
    pub placeholder: String,
    /// One-line explanation (`config::docs`).
    pub help: String,
    /// Where to find the value.
    pub hint: String,
    pub required: bool,
    pub focused: bool,
    pub dirty: bool,
    pub problem: Option<String>,
}

/// The last test (or the one running).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestView {
    /// `None` while it runs.
    pub ok: Option<bool>,
    pub lines: Vec<String>,
    pub ms: u64,
}

/// H02–H04, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardView {
    pub id: Id,
    pub name: String,
    pub tag: Tag,
    pub purpose: String,
    pub summary: String,
    pub facts: Vec<FactLine>,
    pub problems: Vec<ProblemLine>,
    pub secrets: Vec<SecretView>,
    pub required: Vec<FieldView>,
    pub optional: Vec<FieldView>,
    /// "More" is open.
    pub more: bool,
    pub test: Option<TestView>,
    pub note: Option<(String, Tone)>,
    pub busy: Option<String>,
    pub loading: bool,
    pub docs: String,
    pub hints: Vec<Hint>,
}

fn get_steps(s: &SecretSlot) -> Vec<String> {
    match s.shape {
        _ if !s.create_command.is_empty() => vec![
            format!("Run {} (y copies it); it prints the key.", s.create_command),
            "Paste the key below (Ctrl+V) and press Enter.".into(),
        ],
        _ => vec!["Paste the value below (Ctrl+V) and press Enter.".into()],
    }
}

/// A link for reading, not for copying: no scheme, at most 44 characters.
pub fn short_link(u: &str) -> String {
    let s = u
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    if s.chars().count() <= 44 {
        return s.to_string();
    }
    let cut: String = s.chars().take(43).collect();
    format!("{cut}…")
}

fn fix_parts(fix: &Fix) -> (&'static str, String, Option<&'static str>) {
    match fix {
        Fix::Connect(_) => ("Fill in below", String::new(), None),
        Fix::Run(c) => ("Run", c.clone(), Some("y")),
        Fix::Open(u) => ("Open", u.clone(), Some("o")),
        Fix::Edit(p) => ("Edit", p.display().to_string(), Some("e")),
    }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The card, when one is open.
pub fn card_view(ui: &HubUi) -> Option<CardView> {
    let c = ui.card.as_ref()?;
    let id = c.id;
    let sp = spec(id);
    let r = ui.report(id);
    let status = r.map_or(Status::Off, |r| r.status);
    let problems = r
        .filter(|_| !c.adding)
        .map(|r| {
            r.problems
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let (label, fix, key) = fix_parts(&p.fix);
                    ProblemLine {
                        what: p.what.clone(),
                        why: format!("{} needs {}.", sp.name, sp.needs),
                        fix_label: label.into(),
                        fix,
                        key: if i == 0 {
                            Some("Enter".into())
                        } else {
                            key.map(String::from)
                        },
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let secrets = c
        .slots()
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let typed = c.typed.get(i).map_or(0, Masked::len);
            let problem = c.secret_problems.get(i).cloned().flatten();
            let env_note = if !s.keychain {
                Some(format!(
                    "This build has no keychain, so nothing is stored here. Set {} in the environment Neil starts from.",
                    s.env_var.as_deref().unwrap_or("the variable")
                ))
            } else if !s.storable {
                Some(format!(
                    "Neil reads this from the environment variable {}; set it there.",
                    s.env_var.as_deref().unwrap_or("?")
                ))
            } else {
                None
            };
            SecretView {
                label: s.label.clone(),
                stored: s.stored.as_ref().map(|w| {
                    if w == "keychain" {
                        "stored in keychain".to_string()
                    } else {
                        format!("found in {w}")
                    }
                }),
                masked: "•".repeat(typed.min(32)),
                typed,
                focused: c.focus == Some(Focus::Secret(i)),
                ok: typed > 0 && problem.is_none(),
                problem,
                placeholder: s.shape.map_or("", Shape::hint).into(),
                steps: if s.stored.is_none() || typed > 0 {
                    get_steps(s)
                } else {
                    vec![]
                },
                link: (!s.create_link.is_empty()).then(|| s.create_link.clone()),
                link_text: (!s.create_link.is_empty()).then(|| short_link(&s.create_link)),
                scopes: s.scopes.iter().map(|x| (*x).to_string()).collect(),
                env_note,
            }
        })
        .collect();
    let field = |f: &FieldState| FieldView {
        key: f.spec.key.into(),
        label: f.spec.label.into(),
        value: f.text.text.clone(),
        edit: f.text.clone(),
        placeholder: {
            let d = f.spec.default_text().replace('`', "");
            if d.is_empty() || d == "none" {
                String::new()
            } else {
                format!("default {d}")
            }
        },
        help: f.spec.help().into(),
        hint: f.spec.hint.into(),
        required: f.spec.required,
        focused: c.focus == Some(Focus::Field(f.spec.key)),
        dirty: f.dirty(),
        problem: f.problem.clone(),
    };
    let test = if ui.testing.contains(&id) {
        Some(TestView {
            ok: None,
            lines: vec!["Testing…".into()],
            ms: 0,
        })
    } else {
        ui.tests.get(&id).map(|t| TestView {
            ok: Some(t.ok),
            lines: t.lines.clone(),
            ms: t.ms,
        })
    };
    Some(CardView {
        id,
        name: if c.adding { "Add a tool" } else { sp.name }.into(),
        tag: if c.adding {
            Tag {
                text: "new".into(),
                tone: Tone::Neutral,
            }
        } else {
            status_tag(status)
        },
        purpose: if c.adding {
            "Register a command-line tool for sessions to use, like `neil tools add`."
        } else {
            sp.purpose
        }
        .into(),
        summary: r
            .filter(|_| !c.adding)
            .map(|r| r.summary.clone())
            .unwrap_or_default(),
        facts: r
            .filter(|_| !c.adding)
            .map(|r| {
                r.facts
                    .iter()
                    .map(|f| FactLine {
                        label: f.label.clone(),
                        value: f.value.clone(),
                        source: f.source.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        problems,
        secrets,
        required: c
            .fields
            .iter()
            .filter(|f| f.spec.required)
            .map(field)
            .collect(),
        optional: c
            .fields
            .iter()
            .filter(|f| !f.spec.required)
            .map(field)
            .collect(),
        more: c.more,
        test,
        note: c.note.clone(),
        busy: c.busy.clone(),
        loading: c.data.is_none(),
        docs: format!("Needs {} · {}", lower_first(sp.needs), sp.docs),
        hints: hints(ui),
    })
}

fn h(keys: &str, label: &str) -> Hint {
    Hint {
        keys: keys.into(),
        label: label.into(),
    }
}

/// The keys that act now, for the footer. Every key listed does something.
pub fn hints(ui: &HubUi) -> Vec<Hint> {
    match ui.screen {
        Screen::List => {
            let mut v = vec![h("j k", "move"), h("Enter", "open")];
            if !ui.reports.is_empty() {
                v.push(h("t", "test"));
            }
            if ui.reports.iter().any(|r| r.status == Status::Connected) {
                v.push(h("T", "test all connected"));
            }
            if ui.selected() == Some(Id::Tools) {
                v.push(h("a", "add a tool"));
            }
            v.push(h("r", "re-check"));
            v.push(h("Esc", "close"));
            v
        }
        Screen::Card(id) => {
            let Some(c) = ui.card.as_ref() else {
                return vec![];
            };
            if c.busy.is_some() {
                return vec![h("Esc", "back")];
            }
            if c.adding {
                return vec![
                    h("Tab", "next field"),
                    h("Enter", "register the tool"),
                    h("Esc", "cancel"),
                ];
            }
            let sp = spec(id);
            let r = ui.report(id);
            let mut v = vec![];
            if !c.focus_order().is_empty() {
                v.push(h("Tab", "next field"));
            }
            if c.has_edits() {
                v.push(h("Enter", "save and test"));
            } else if let Some(p) = r.and_then(|r| r.problems.first()) {
                v.push(h(
                    "Enter",
                    match p.fix {
                        Fix::Connect(_) => "fill in what is missing",
                        Fix::Run(_) => "copy the fix",
                        Fix::Open(_) => "open the fix",
                        Fix::Edit(_) => "edit the file",
                    },
                ));
            } else {
                v.push(h("Enter", "test"));
            }
            v.push(h("t", "test"));
            if id == Id::Tools && c.focus.is_none() {
                v.push(h("a", "add a tool"));
            }
            if open_target(ui, id).is_some() {
                v.push(h("o", "open page"));
            }
            if copy_target(ui, id).is_some() {
                v.push(h("y", "copy command"));
            }
            if sp.optional_fields().next().is_some() {
                v.push(h("m", if c.more { "less" } else { "more" }));
            }
            let switchable =
                sp.enable_key.is_some() || matches!(id, Id::Backup | Id::Plugins | Id::Workflows);
            if switchable && r.is_none_or(|r| r.status != Status::Unavailable) {
                let off = r.is_some_and(|r| r.status == Status::Off);
                v.push(h("d", if off { "turn on" } else { "turn off" }));
            }
            if c.slots()
                .iter()
                .any(|s| s.stored.as_deref() == Some("keychain"))
            {
                v.push(h("x", "forget secret"));
            }
            v.push(h("?", "docs"));
            v.push(h("Esc", "back"));
            v
        }
        Screen::Closed => vec![],
    }
}
