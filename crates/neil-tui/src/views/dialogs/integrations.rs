//! Integrations hub (H01-H04), keyboard first. Phase 4 (4.6).
//!
//! No hub logic lives here: `neil_ui::integrations::reduce` decides, this module maps keys to
//! its events, draws its views and carries out its commands on jobs (every hook blocks: the
//! keychain, config writes, live tests). A secret is typed into a masked buffer that only the
//! reducer holds; nothing here ever sees, draws or logs its value.

use super::{frame_hits, line, room};
use crate::app::App;
use crate::rt::Fx;
use crate::ui::{Kind, Node};
use crate::views::toasts;
use crate::{Msg as RootMsg, views::dialogs};
use neil_core::integrations::Report;
use neil_ui::handle::{
    HubCardFn, HubForgetFn, HubReportsFn, HubSaveFn, HubSetEnabledFn, HubSetSecretFn, HubTestFn,
    IntegrationsHooks, OpenFileFn, OpenUrlFn,
};
use neil_ui::integrations::{
    self as hub, CardView, HubCmd, HubEvent, HubUi, Masked, Screen, SecretView,
};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::sync::Arc;

/// The hooks a job calls, cloned out of the handle (or set by a test).
#[derive(Clone)]
pub struct Hooks {
    pub reports: Arc<HubReportsFn>,
    pub card: Arc<HubCardFn>,
    pub test: Arc<HubTestFn>,
    pub save: Arc<HubSaveFn>,
    pub set_secret: Arc<HubSetSecretFn>,
    pub forget_secret: Arc<HubForgetFn>,
    pub set_enabled: Arc<HubSetEnabledFn>,
    pub open_url: Arc<OpenUrlFn>,
    pub open_file: Arc<OpenFileFn>,
}

impl From<&IntegrationsHooks> for Hooks {
    fn from(h: &IntegrationsHooks) -> Self {
        Self {
            reports: h.reports.clone(),
            card: h.card.clone(),
            test: h.test.clone(),
            save: h.save.clone(),
            set_secret: h.set_secret.clone(),
            forget_secret: h.forget_secret.clone(),
            set_enabled: h.set_enabled.clone(),
            open_url: h.open_url.clone(),
            open_file: h.open_file.clone(),
        }
    }
}

/// This dialog's state (a field of `dialogs::State`).
#[derive(Default)]
pub struct State {
    pub ui: Option<HubUi>,
    /// Set by a test; otherwise taken from the handle when the hub opens.
    pub hooks: Option<Hooks>,
}

/// Messages of this dialog.
#[derive(Clone, Debug)]
pub enum Msg {
    /// An event for the reducer (a key, typed text, a job's answer).
    Ev(HubEvent),
    /// A re-check finished.
    Reports(Vec<Report>),
    /// Ctrl+V: read the clipboard off the loop; the answer comes back as `Ev(Paste)`.
    PasteClipboard,
    /// The outcome of an open or a copy: a toast.
    Toast(bool, String),
}

fn hooks(app: &App) -> Option<Hooks> {
    app.dialogs.integrations.hooks.clone().or_else(|| {
        let j = app.jobs.as_ref()?;
        j.handle().integrations.as_ref().map(Hooks::from)
    })
}

fn send(app: &mut App, work: impl FnOnce(&dyn Fn(RootMsg)) + Send + 'static, fx: &mut Fx) {
    for m in app.spawn(work) {
        crate::views::update(app, m, fx);
    }
}

fn ev(e: HubEvent) -> RootMsg {
    RootMsg::Dialog(dialogs::Msg::Integrations(Msg::Ev(e)))
}

/// `Open(Integrations)` was handled: start on the list and re-check in the background.
pub fn opened(app: &mut App, k: dialogs::Kind) {
    if k != dialogs::Kind::Integrations {
        return;
    }
    let Some(h) = hooks(app) else {
        app.dialogs.open = None;
        toasts::toast(app, Kind::Warning, "Integrations are not available here");
        return;
    };
    let prev = app.dialogs.integrations.ui.take().map(|u| u.reports);
    let mut ui = HubUi::loading();
    ui.reports = prev.unwrap_or_default();
    app.dialogs.integrations.ui = Some(ui);
    app.dialogs.integrations.hooks = Some(h.clone());
    let mut fx = Fx::default();
    send(app, recheck(h), &mut fx);
}

fn recheck(h: Hooks) -> impl FnOnce(&dyn Fn(RootMsg)) + Send + 'static {
    move |out| {
        out(RootMsg::Dialog(dialogs::Msg::Integrations(Msg::Reports(
            (h.reports)(),
        ))))
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Reports(r) => feed(app, HubEvent::Reports(r), fx),
        Msg::Ev(e) => feed(app, e, fx),
        Msg::Toast(ok, t) => toasts::toast(app, if ok { Kind::Success } else { Kind::Warning }, &t),
        Msg::PasteClipboard => send(
            app,
            |out| {
                out(match neil_ui::clip::paste() {
                    Ok(t) => ev(HubEvent::Paste(Masked::new(t.as_str()))),
                    Err(e) => RootMsg::Dialog(dialogs::Msg::Integrations(Msg::Toast(
                        false,
                        format!("Nothing pasted: {e}"),
                    ))),
                })
            },
            fx,
        ),
    }
}

/// One event into the reducer, then its commands.
fn feed(app: &mut App, e: HubEvent, fx: &mut Fx) {
    let Some(ui) = app.dialogs.integrations.ui.as_mut() else {
        return;
    };
    let cmds = hub::reduce(ui, e);
    if ui.screen == Screen::Closed {
        app.dialogs.integrations.ui = None;
        app.dialogs.open = None;
    }
    exec_all(app, cmds, fx);
}

fn say(ok: bool, t: String) -> RootMsg {
    RootMsg::Dialog(dialogs::Msg::Integrations(Msg::Toast(ok, t)))
}

/// Carries out commands. A run of `SetSecret` / `Save` / `Test` is one job, in order, that
/// stops at the first failure (a refused token is never followed by a save).
fn exec_all(app: &mut App, cmds: Vec<HubCmd>, fx: &mut Fx) {
    let Some(h) = hooks(app) else { return };
    let mut chain = vec![];
    for c in cmds {
        match c {
            HubCmd::SetSecret { .. } | HubCmd::Save { .. } | HubCmd::Test(_) => chain.push(c),
            other => {
                run_chain(app, &h, std::mem::take(&mut chain), fx);
                exec(app, &h, other, fx);
            }
        }
    }
    run_chain(app, &h, chain, fx);
}

fn run_chain(app: &mut App, h: &Hooks, chain: Vec<HubCmd>, fx: &mut Fx) {
    if chain.is_empty() {
        return;
    }
    let (set, save, test) = (h.set_secret.clone(), h.save.clone(), h.test.clone());
    send(
        app,
        move |out| {
            for c in chain {
                let failed = match c {
                    HubCmd::SetSecret { id, name, value } => {
                        let r = set(id, name, value.into_inner());
                        let bad = r.is_err();
                        out(ev(HubEvent::SecretStored(id, r)));
                        bad
                    }
                    HubCmd::Save { id, sets } => {
                        let r = save(id, sets);
                        let bad = r.is_err();
                        out(ev(HubEvent::Saved(id, r)));
                        bad
                    }
                    HubCmd::Test(id) => {
                        out(ev(HubEvent::Tested(id, test(id, None))));
                        false
                    }
                    _ => false,
                };
                if failed {
                    break;
                }
            }
        },
        fx,
    );
}

fn exec(app: &mut App, h: &Hooks, c: HubCmd, fx: &mut Fx) {
    match c {
        HubCmd::Close | HubCmd::SetSecret { .. } | HubCmd::Save { .. } | HubCmd::Test(_) => {}
        HubCmd::Reload => send(app, recheck(h.clone()), fx),
        HubCmd::LoadCard(id) => {
            let f = h.card.clone();
            send(app, move |out| out(ev(HubEvent::Card(id, f(id)))), fx);
        }
        HubCmd::Forget { id, name } => {
            let f = h.forget_secret.clone();
            send(
                app,
                move |out| out(ev(HubEvent::Forgotten(id, f(id, name)))),
                fx,
            );
        }
        HubCmd::SetEnabled { id, on } => {
            let f = h.set_enabled.clone();
            send(
                app,
                move |out| out(ev(HubEvent::Switched(id, f(id, on)))),
                fx,
            );
        }
        HubCmd::OpenUrl(u) => {
            let (f, shown) = (h.open_url.clone(), hub::short_link(&u));
            send(
                app,
                move |out| {
                    out(match f(&u) {
                        Ok(()) => say(true, format!("Opened {shown}")),
                        Err(e) => say(false, format!("Not opened: {e}")),
                    })
                },
                fx,
            );
        }
        HubCmd::OpenFile(p) => {
            let f = h.open_file.clone();
            send(
                app,
                move |out| {
                    out(match f(&p, None) {
                        Ok(()) => say(true, format!("Opened {}", p.display())),
                        Err(e) => say(false, format!("Not opened: {e}")),
                    })
                },
                fx,
            );
        }
        // A command or a page address, never a secret.
        HubCmd::Copy(text) => send(
            app,
            move |out| {
                out(match neil_ui::clip::copy(&text) {
                    Ok(()) => say(true, format!("Copied: {text}")),
                    Err(e) => say(false, format!("Not copied: {e}")),
                })
            },
            fx,
        ),
        HubCmd::Notice(t) => toasts::toast(app, Kind::Success, &t),
    }
}

/// What a key means to the hub: a focused box takes typed text and `Ctrl+V` pastes into it;
/// while the box is empty the card's letters (`o t m d y e ?`) act instead (not on the "Add
/// a tool" form), so the hints work before typing starts; `x` always types.
pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    let ui = app.dialogs.integrations.ui.as_ref()?;
    let card = ui.card.as_ref();
    let empty = card.and_then(|c| c.focused_empty());
    let chord = dialogs::chord(k)?;
    let (ctrl, alt) = (
        k.modifiers.contains(KeyModifiers::CONTROL),
        k.modifiers.contains(KeyModifiers::ALT),
    );
    if let Some(empty) = empty {
        if ctrl && !alt && chord.key == "v" {
            return Some(RootMsg::Dialog(dialogs::Msg::Integrations(
                Msg::PasteClipboard,
            )));
        }
        if card.is_some_and(|c| c.focused_field())
            && !matches!(chord.key.as_str(), "enter" | "esc" | "tab" | "up" | "down")
            && neil_ui::textfield::is_edit_chord(&chord)
            && (ctrl
                || alt
                || matches!(
                    chord.key.as_str(),
                    "left" | "right" | "home" | "end" | "delete"
                ))
        {
            return Some(ev(HubEvent::Edit(chord)));
        }
        if !ctrl && !alt {
            if k.code == KeyCode::Backspace {
                return Some(ev(HubEvent::Backspace));
            }
            if let KeyCode::Char(c) = k.code
                && !c.is_control()
            {
                let adding = card.is_some_and(|c| c.adding);
                let acts = empty && !adding && matches!(c, 'o' | 't' | 'm' | 'd' | 'y' | 'e' | '?');
                if !acts {
                    return Some(ev(HubEvent::Type(c.to_string())));
                }
            }
        }
    }
    Some(ev(HubEvent::Key(chord)))
}

/// Bracketed paste into the focused box (kept masked on its way into a secret).
pub fn paste(app: &App, s: String) -> Option<RootMsg> {
    let c = app.dialogs.integrations.ui.as_ref()?.card.as_ref()?;
    c.focused_empty()?;
    Some(ev(HubEvent::Paste(Masked::new(s))))
}

fn tone(t: neil_ui::view::Tone) -> &'static str {
    use neil_ui::view::Tone as T;
    match t {
        T::Good => "text-success",
        T::Attention | T::Warn => "text-warning",
        T::You => "text-accent",
        T::Neutral => "text-muted",
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    let Some(ui) = app.dialogs.integrations.ui.as_ref() else {
        return frame_hits(app, "Integrations", vec![], "Esc close", vec![]);
    };
    let (title, rows, hints, focus_at, hit) = match ui.screen {
        Screen::Card(_) => match hub::card_view(ui) {
            Some(c) => card_rows(&c),
            None => (
                "Integration".to_string(),
                vec![("text-muted", "Reading the settings...".to_string())],
                "Esc back".to_string(),
                0,
                vec![],
            ),
        },
        _ => list_rows(ui),
    };
    // Window of rows around the line that has the keyboard.
    let n = room(app);
    let start = focus_at
        .saturating_sub(n.saturating_sub(2))
        .min(rows.len().saturating_sub(n));
    let body = rows
        .into_iter()
        .skip(start)
        .take(n)
        .map(|(c, t)| line(c, t))
        .collect();
    // The row-to-item map follows the same window as the rows.
    let hit = hit.into_iter().skip(start).take(n).collect();
    frame_hits(app, &title, body, &hints, hit)
}

/// The keys that act on this screen (the model's own hints), for the action row.
pub fn hints(app: &App) -> Option<String> {
    let ui = app.dialogs.integrations.ui.as_ref()?;
    Some(hint_line(&hub::hints(ui)))
}

fn hint_line(h: &[neil_ui::Hint]) -> String {
    h.iter()
        .map(|h| format!("{} {}", h.keys, h.label))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// `s` cut or padded to `n` characters.
fn pad(s: &str, n: usize) -> String {
    format!("{:<n$}", s.chars().take(n - 1).collect::<String>())
}

type Rows = (
    String,
    Vec<(&'static str, String)>,
    String,
    usize,
    Vec<Option<usize>>,
);

fn list_rows(ui: &HubUi) -> Rows {
    let l = hub::list_view(ui);
    let mut v = vec![(
        "text-muted",
        if l.loading {
            format!("{} · checking...", l.header)
        } else {
            l.header.clone()
        },
    )];
    let mut at = 0;
    let mut hit = vec![None];
    for (i, r) in l.rows.iter().enumerate() {
        let test = r
            .test
            .as_ref()
            .map_or(String::new(), |t| format!(" · {}", t.text));
        let mark = if r.cursor { "> " } else { "  " };
        if r.cursor {
            at = v.len();
        }
        v.push((
            tone(r.tag.tone),
            format!(
                "{mark}{}{}{}{test}",
                pad(&r.name, 25),
                pad(&r.tag.text, 12),
                r.summary
            ),
        ));
        hit.push(Some(i));
        if r.cursor {
            v.push(("text-muted", format!("    {}", r.purpose)));
            hit.push(Some(i));
        }
    }
    if l.rows.is_empty() {
        v.push(("text-muted", "Checking what is set up...".into()));
    }
    (
        "Integrations: what Neil is connected to".into(),
        v,
        hint_line(&l.hints),
        at,
        hit,
    )
}

/// A click on item `i` of the list (a double click acts, as `Enter`): the cursor moves, the
/// reducer's own `Enter` does the rest. Only the list takes it.
pub fn pick(app: &mut App, i: usize, act: bool, fx: &mut Fx) {
    let Some(ui) = app.dialogs.integrations.ui.as_mut() else {
        return;
    };
    if ui.screen != Screen::List || ui.reports.is_empty() {
        return;
    }
    ui.cursor = i.min(ui.reports.len() - 1);
    if act {
        feed(
            app,
            HubEvent::Key(neil_ui::keymap::KeyChord::plain("enter")),
            fx,
        );
    }
}

fn secret_rows(s: &SecretView, v: &mut Vec<(&'static str, String)>, at: &mut usize) {
    v.push((
        if s.stored.is_some() {
            "text-success"
        } else {
            "text-warning"
        },
        format!("{}: {}", s.label, s.stored.as_deref().unwrap_or("missing")),
    ));
    for (i, st) in s.steps.iter().enumerate() {
        v.push(("", format!("  {}. {st}", i + 1)));
    }
    if let Some(l) = &s.link_text {
        v.push(("text-accent", format!("  o  {l}")));
    }
    if !s.scopes.is_empty() {
        v.push((
            "text-muted",
            format!("  permissions: {}", s.scopes.join(", ")),
        ));
    }
    if let Some(n) = &s.env_note {
        v.push(("text-muted", format!("  {n}")));
        return;
    }
    if s.focused {
        *at = v.len();
    }
    // bullets only: the buffer's length is all the view has
    let shown = if s.typed == 0 {
        s.placeholder.clone()
    } else {
        format!("{} ({} characters, hidden)", s.masked, s.typed)
    };
    let caret = if s.focused { "▏" } else { "" };
    v.push((
        if s.problem.is_some() {
            "text-danger"
        } else {
            ""
        },
        format!("  [ {shown}{caret} ]"),
    ));
    if let Some(p) = &s.problem {
        v.push(("text-danger", format!("  {p}")));
    }
}

fn card_rows(c: &CardView) -> Rows {
    let mut v: Vec<(&'static str, String)> =
        vec![(tone(c.tag.tone), format!("{} · {}", c.tag.text, c.purpose))];
    let mut at = 0;
    if let Some(b) = &c.busy {
        v.push(("text-muted", b.clone()));
    }
    if let Some((n, t)) = &c.note {
        v.push((tone(*t), n.clone()));
    }
    for p in &c.problems {
        v.push(("text-warning", format!("! {}", p.what)));
        if !p.fix.is_empty() {
            v.push(("text-muted", format!("  {}", p.why)));
            let k = p
                .key
                .as_deref()
                .map_or(String::new(), |k| format!("  [{k}]"));
            v.push(("", format!("  {}: {}{k}", p.fix_label, p.fix)));
        }
    }
    for f in &c.facts {
        let src = f
            .source
            .as_deref()
            .map_or(String::new(), |s| format!("  ({s})"));
        v.push(("", format!("{}: {}{src}", f.label, f.value)));
    }
    for s in &c.secrets {
        secret_rows(s, &mut v, &mut at);
    }
    let fields = c
        .required
        .iter()
        .chain(c.more.then_some(&c.optional).into_iter().flatten());
    for (i, f) in fields.enumerate() {
        if i == 0 || (c.more && i == c.required.len()) {
            v.push((
                "text-muted",
                if i == 0 {
                    "Required".into()
                } else {
                    "More".into()
                },
            ));
        }
        let dirty = if f.dirty { " (changed)" } else { "" };
        v.push(("", format!("{}{dirty}", f.label)));
        if f.focused {
            at = v.len();
        }
        let (a, b) = f.edit.split_at_cursor();
        let shown = match (f.focused, f.value.is_empty()) {
            (true, _) => format!("{a}▏{b}"),
            (false, true) => f.placeholder.clone(),
            (false, false) => f.value.clone(),
        };
        v.push((
            if f.problem.is_some() {
                "text-danger"
            } else {
                ""
            },
            format!("  [ {shown} ]"),
        ));
        if let Some(p) = &f.problem {
            v.push(("text-danger", format!("  {p}")));
        }
        v.push(("text-muted", format!("  {}", f.help)));
    }
    if !c.more && !c.optional.is_empty() {
        v.push((
            "text-muted",
            format!("m  more: {} optional settings", c.optional.len()),
        ));
    }
    if let Some(t) = &c.test {
        let (w, cls) = match t.ok {
            None => ("running".to_string(), "text-muted"),
            Some(true) => (format!("ok · {} ms", t.ms), "text-success"),
            Some(false) => (format!("failed · {} ms", t.ms), "text-danger"),
        };
        v.push((cls, format!("Test: {w}")));
        v.extend(t.lines.iter().map(|l| ("text-muted", format!("  {l}"))));
    }
    if c.loading {
        v.push(("text-muted", "Reading the settings...".into()));
    }
    (c.name.clone(), v, hint_line(&c.hints), at, vec![])
}
