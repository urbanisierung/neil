//! The integrations hub over the window (H01–H04). No hub logic lives here:
//! `crate::integrations::reduce` decides, this module draws its views and carries out its
//! commands. Every hook blocks (reports, tests, the keychain, config writes), so each runs on
//! `rt.spawn_blocking` and answers with a [`Msg`] the app loop drains: the window never waits.
use super::{
    IntegrationsHooks, handle,
    widgets::{Hints, TextField},
};
use crate::{
    Hint, KeyChord, Toast, UiState,
    integrations::{
        self as hub, CardView, HubCmd, HubEvent, HubInfo, HubUi, ListView, Masked, Screen,
    },
    view::Tone,
};
use dioxus::prelude::*;
use neil_core::integrations::{Id, Report};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// A result coming back from a background task.
pub(crate) enum Msg {
    Ev(HubEvent),
    /// A re-check finished: the pill and an open hub take it.
    Reports(Vec<Report>),
    Toast(Toast),
}

fn hooks() -> Option<&'static IntegrationsHooks> {
    handle().integrations.as_ref()
}

/// What the window starts with: the hub is known (no counts until the first re-check).
pub(crate) fn initial(st: &mut UiState) {
    if let Some(h) = hooks() {
        st.integrations = Some(HubInfo {
            hidden: h.hidden,
            ..HubInfo::default()
        });
    }
}

/// The hub side of the app: its own signal plus the channel results come back on.
#[derive(Clone)]
pub(crate) struct Shell {
    pub hub: Signal<Option<HubUi>>,
    pub ui: Signal<UiState>,
    tx: UnboundedSender<Msg>,
}

impl Shell {
    pub fn new(hub: Signal<Option<HubUi>>, ui: Signal<UiState>) -> (Self, UnboundedReceiver<Msg>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (Self { hub, ui, tx }, rx)
    }

    /// Run `f` off the UI thread; it sends what it has to say on the channel.
    fn bg(&self, f: impl FnOnce(&UnboundedSender<Msg>) + Send + 'static) {
        let tx = self.tx.clone();
        handle()
            .rt
            .spawn_blocking(neil_core::task::blocking(move || f(&tx)));
    }

    fn toast(&mut self, t: Toast) {
        self.ui.write().toast = Some(t);
    }

    /// Re-check in the background (start of the window, the hub opening, `r`).
    pub fn recheck(&self) {
        let Some(h) = hooks() else { return };
        let f = h.reports.clone();
        self.bg(move |tx| {
            let _ = tx.send(Msg::Reports(f()));
        });
    }

    /// Open the hub (`Cmd::OpenIntegrations`): the list, or a card.
    pub fn open(&mut self, id: Option<Id>) {
        if hooks().is_none() {
            self.toast(Toast::warn("Integrations are not available here"));
            return;
        }
        let mut h = HubUi::loading();
        // The last re-check, so the list shows at once; a fresh one follows.
        if let Some(prev) = self.hub.peek().as_ref() {
            h.reports.clone_from(&prev.reports);
        }
        let cmds = match id {
            Some(id) => h.open_card(id),
            None => vec![],
        };
        self.hub.set(Some(h));
        self.recheck();
        self.exec_all(cmds);
    }

    /// Open the hub on the "Add a tool" form (`Cmd::OpenAddTool`).
    pub fn open_add_tool(&mut self) {
        if hooks().is_none() {
            self.toast(Toast::warn("Integrations are not available here"));
            return;
        }
        let mut h = HubUi::loading();
        if let Some(prev) = self.hub.peek().as_ref() {
            h.reports.clone_from(&prev.reports);
        }
        let cmds = h.open_add_tool();
        self.hub.set(Some(h));
        self.recheck();
        self.exec_all(cmds);
    }

    /// One event into the reducer, then its commands.
    pub fn feed(&mut self, ev: HubEvent) {
        let (cmds, closed) = {
            let mut w = self.hub.write();
            let Some(h) = w.as_mut() else { return };
            let cmds = hub::reduce(h, ev);
            (cmds, h.screen == Screen::Closed)
        };
        if closed {
            self.hub.set(None);
        }
        self.exec_all(cmds);
    }

    /// Carry out commands. A run of `SetSecret` / `Save` / `Test` is one background job, in
    /// order, that stops at the first failure (a refused token is never followed by a save).
    fn exec_all(&mut self, cmds: Vec<HubCmd>) {
        let mut chain = vec![];
        for c in cmds {
            match c {
                HubCmd::SetSecret { .. } | HubCmd::Save { .. } | HubCmd::Test(_) => chain.push(c),
                other => {
                    self.run_chain(std::mem::take(&mut chain));
                    self.exec(other);
                }
            }
        }
        self.run_chain(chain);
    }

    fn run_chain(&self, chain: Vec<HubCmd>) {
        let Some(h) = hooks() else { return };
        if chain.is_empty() {
            return;
        }
        let (set, save, test) = (h.set_secret.clone(), h.save.clone(), h.test.clone());
        self.bg(move |tx| {
            for c in chain {
                let failed = match c {
                    HubCmd::SetSecret { id, name, value } => {
                        let r = set(id, name, value.into_inner());
                        let bad = r.is_err();
                        let _ = tx.send(Msg::Ev(HubEvent::SecretStored(id, r)));
                        bad
                    }
                    HubCmd::Save { id, sets } => {
                        let r = save(id, sets);
                        let bad = r.is_err();
                        let _ = tx.send(Msg::Ev(HubEvent::Saved(id, r)));
                        bad
                    }
                    HubCmd::Test(id) => {
                        let _ = tx.send(Msg::Ev(HubEvent::Tested(id, test(id, None))));
                        false
                    }
                    _ => false,
                };
                if failed {
                    break;
                }
            }
        });
    }

    fn exec(&mut self, c: HubCmd) {
        let Some(h) = hooks() else { return };
        match c {
            HubCmd::Close | HubCmd::SetSecret { .. } | HubCmd::Save { .. } | HubCmd::Test(_) => {}
            HubCmd::Reload => self.recheck(),
            HubCmd::LoadCard(id) => {
                let f = h.card.clone();
                self.bg(move |tx| {
                    let _ = tx.send(Msg::Ev(HubEvent::Card(id, f(id))));
                });
            }
            HubCmd::Forget { id, name } => {
                let f = h.forget_secret.clone();
                self.bg(move |tx| {
                    let _ = tx.send(Msg::Ev(HubEvent::Forgotten(id, f(id, name))));
                });
            }
            HubCmd::SetEnabled { id, on } => {
                let f = h.set_enabled.clone();
                self.bg(move |tx| {
                    let _ = tx.send(Msg::Ev(HubEvent::Switched(id, f(id, on))));
                });
            }
            HubCmd::OpenUrl(u) => {
                let f = h.open_url.clone();
                let shown = hub::short_link(&u);
                self.bg(move |tx| {
                    let _ = tx.send(Msg::Toast(match f(&u) {
                        Ok(()) => Toast::ok(format!("Opened {shown}")),
                        Err(e) => Toast::warn(format!("Not opened — {e}")),
                    }));
                });
            }
            HubCmd::OpenFile(p) => {
                let f = h.open_file.clone();
                self.bg(move |tx| {
                    let _ = tx.send(Msg::Toast(match f(&p, None) {
                        Ok(()) => Toast::ok(format!("Opened {}", super::setup::tilde(&p))),
                        Err(e) => Toast::warn(format!("Not opened — {e}")),
                    }));
                });
            }
            // A command or a page address, never a secret.
            HubCmd::Copy(text) => self.bg(move |tx| {
                let _ = tx.send(Msg::Toast(match crate::clip::copy(&text) {
                    Ok(()) => Toast::ok(format!("Copied: {text}")),
                    Err(e) => Toast::warn(format!("Not copied — {e}")),
                }));
            }),
            HubCmd::Notice(t) => self.toast(Toast::ok(t)),
        }
    }

    /// Results of background tasks, in the order they finished.
    pub fn drain(&mut self, rx: &mut UnboundedReceiver<Msg>) {
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Ev(ev) => self.feed(ev),
                Msg::Reports(r) => {
                    let hidden = self
                        .ui
                        .peek()
                        .integrations
                        .as_ref()
                        .is_some_and(|i| i.hidden);
                    let info = HubInfo::from_reports(&r, hidden);
                    if self.ui.peek().integrations.as_ref() != Some(&info) {
                        self.ui.write().integrations = Some(info);
                        // Stage layout: an integration that needs the person is a Neil
                        // item (`stage::other_items`); the next board read feeds it.
                        neil_core::activity::data_changed();
                    }
                    self.feed(HubEvent::Reports(r));
                }
                Msg::Toast(t) => self.toast(t),
            }
        }
    }

    /// The clipboard into the focused box, off the UI thread.
    fn paste(&self) {
        self.bg(|tx| {
            let _ = tx.send(match crate::clip::paste() {
                Ok(t) => Msg::Ev(HubEvent::Paste(Masked::new(t.as_str()))),
                Err(e) => Msg::Toast(Toast::warn(format!("Nothing pasted — {e}"))),
            });
        });
    }

    /// A key while the hub is open (it is modal). `text` is what the key types. Returns
    /// whether the key was the hub's.
    ///
    /// A focused box takes what is typed, and `Ctrl+V` pastes into it. While the box is
    /// empty the card's letters (`o` `t` `m` `d` `y` `e` `?`) act instead (not on the "Add a tool" form), so the hints work
    /// before typing starts; `x` always types.
    pub fn key(&mut self, c: &KeyChord, text: Option<&str>) -> bool {
        let (screen, empty, adding) = match self.hub.peek().as_ref() {
            None => return false,
            Some(h) => (
                h.screen,
                h.card.as_ref().and_then(|c| c.focused_empty()),
                h.card.as_ref().is_some_and(|c| c.adding),
            ),
        };
        if screen == Screen::Closed {
            return false;
        }
        if let Some(empty) = empty {
            if c.ctrl && !c.alt && !c.shift && c.key == "v" {
                self.paste();
                return true;
            }
            // A focused field is an editor (caret, selection, word moves, undo); a secret box
            // only appends and backspaces.
            if self
                .hub
                .peek()
                .as_ref()
                .and_then(|h| h.card.as_ref())
                .is_some_and(|c| c.focused_field())
                && !matches!(c.key.as_str(), "enter" | "esc" | "tab" | "up" | "down")
                && crate::textfield::is_edit_chord(c)
                && (c.ctrl
                    || c.alt
                    || matches!(c.key.as_str(), "left" | "right" | "home" | "end" | "delete"))
            {
                self.feed(HubEvent::Edit(c.clone()));
                return true;
            }
            if !c.ctrl && !c.alt {
                if c.key == "backspace" {
                    self.feed(HubEvent::Backspace);
                    return true;
                }
                let typed = text.filter(|t| !t.is_empty() && !t.chars().any(char::is_control));
                if let Some(t) = typed {
                    // The "Add a tool" form is all typing: no card letter acts there.
                    let acts =
                        empty && !adding && matches!(t, "o" | "t" | "m" | "d" | "y" | "e" | "?");
                    if !acts {
                        self.feed(HubEvent::Type(t.to_string()));
                        return true;
                    }
                }
            }
        }
        self.feed(HubEvent::Key(c.clone()));
        true
    }
}

// ---------------------------------------------------------------------------------------
// Views

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HubScreen {
    List(ListView),
    Card(Box<CardView>),
}

pub(crate) fn screen_view(h: &HubUi) -> Option<HubScreen> {
    match h.screen {
        Screen::List => Some(HubScreen::List(hub::list_view(h))),
        Screen::Card(_) => hub::card_view(h).map(|c| HubScreen::Card(Box::new(c))),
        Screen::Closed => None,
    }
}

fn tone(t: Tone) -> &'static str {
    t.class()
}

#[component]
fn Foot(hints: Vec<Hint>) -> Element {
    let show = vec![true; hints.len()];
    rsx! {
        div { class: "setup-foot",
            Hints { hints, show }
        }
    }
}

/// H01–H04 over the window.
#[component]
pub(crate) fn HubOverlay(v: HubScreen) -> Element {
    match v {
        HubScreen::List(l) => {
            let empty = l.rows.is_empty();
            rsx! {
            div { class: "overlay",
                div { class: "setup-card hub-card",
                    div { class: "setup-head",
                        div { class: "setup-head-line",
                            span { class: "setup-kicker", "Integrations" }
                            if l.loading { span { class: "setup-note", "checking…" } }
                        }
                        div { class: "setup-title", "What Neil is connected to" }
                        div { class: "setup-sub hub-counts", "{l.header}" }
                    }
                    div { class: "hub-rows",
                        for r in l.rows.into_iter() {
                            div { class: if r.cursor { "hub-row cur" } else { "hub-row" }, key: "{r.id}",
                                div { class: "hub-row-text",
                                    div { class: "hub-row-head",
                                        span { class: "hub-name", "{r.name}" }
                                        span { class: "hub-summary", "{r.summary}" }
                                    }
                                    div { class: "hub-purpose", "{r.purpose}" }
                                }
                                if let Some(t) = r.test {
                                    span { class: "hub-test setup-{tone(t.tone)}", "{t.text}" }
                                }
                                span { class: "tag hub-tag setup-{tone(r.tag.tone)}", "{r.tag.text}" }
                            }
                        }
                        if empty {
                            div { class: "setup-note hub-empty", "Checking what is set up…" }
                        }
                    }
                    Foot { hints: l.hints }
                }
            }
            }
        }
        HubScreen::Card(c) => {
            let c = *c;
            let side = !c.facts.is_empty() || !c.problems.is_empty();
            let main = !c.secrets.is_empty() || !c.required.is_empty() || !c.optional.is_empty();
            rsx! {
                div { class: "overlay",
                    div { class: "setup-card hub-card hub-wide",
                        div { class: "setup-head",
                            div { class: "setup-head-line",
                                span { class: "setup-kicker", "Integration" }
                                span { class: "setup-profile", "{c.docs}" }
                            }
                            div { class: "setup-head-line",
                                span { class: "setup-title", "{c.name}" }
                                span { class: "tag hub-tag setup-{tone(c.tag.tone)}", "{c.tag.text}" }
                            }
                            div { class: "setup-sub", "{c.purpose}" }
                        }
                        if let Some(b) = c.busy.clone() { div { class: "setup-note", "{b}" } }
                        if let Some((n, t)) = c.note.clone() {
                            div { class: if t == Tone::Good { "banner-note" } else { "banner-warn" },
                                span { class: "toast-dot" }
                                span { class: "banner-text", "{n}" }
                            }
                        }
                        div { class: "hub-body",
                            if main {
                                div { class: "hub-main",
                                    for s in c.secrets.iter().cloned() { SecretBlock { key: "{s.label}", s } }
                                    if !c.required.is_empty() {
                                        div { class: "setup-label", "Required" }
                                        for f in c.required.iter().cloned() { FieldBlock { key: "{f.key}", f } }
                                    }
                                    if !c.optional.is_empty() {
                                        if c.more {
                                            div { class: "setup-label", "More" }
                                            for f in c.optional.iter().cloned() { FieldBlock { key: "{f.key}", f } }
                                        } else {
                                            div { class: "hub-more",
                                                span { class: "kbd", "m" }
                                                span { class: "setup-note", "More: {c.optional.len()} optional settings" }
                                            }
                                        }
                                    }
                                    if let Some(t) = c.test.clone() { TestBlock { t } }
                                }
                            }
                            if side || !main {
                                div { class: if main { "hub-side" } else { "hub-main hub-solo" },
                                    if !c.problems.is_empty() {
                                        div { class: "setup-label", "Problems" }
                                        for (i, p) in c.problems.iter().cloned().enumerate() {
                                            if p.fix.is_empty() {
                                                div { class: "hub-problem-line", key: "{i}",
                                                    span { class: "hub-dot" }
                                                    span { class: "hub-problem-what", "{p.what}" }
                                                }
                                            } else {
                                                div { class: "hub-problem", key: "{i}",
                                                    div { class: "hub-problem-what", "{p.what}" }
                                                    div { class: "hub-problem-why", "{p.why}" }
                                                    div { class: "hub-fix",
                                                        span { class: "hub-fix-label", "{p.fix_label}" }
                                                        span { class: "hub-fix-cmd", "{p.fix}" }
                                                        if let Some(k) = p.key.clone() { span { class: "kbd", "{k}" } }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if !c.facts.is_empty() {
                                        div { class: "setup-label", "Found" }
                                        div { class: "hub-facts",
                                            for (i, f) in c.facts.iter().cloned().enumerate() {
                                                div { class: "hub-fact", key: "{i}",
                                                    span { class: "hub-fact-k", "{f.label}" }
                                                    span { class: "hub-fact-v", "{f.value}" }
                                                    if let Some(s) = f.source.clone() { span { class: "hub-fact-src", "{s}" } }
                                                }
                                            }
                                        }
                                    }
                                    if c.loading { div { class: "setup-note", "Reading the settings…" } }
                                    if !main {
                                        if let Some(t) = c.test.clone() { TestBlock { t } }
                                    }
                                }
                            }
                        }
                        Foot { hints: c.hints }
                    }
                }
            }
        }
    }
}

#[component]
fn TestBlock(t: hub::TestView) -> Element {
    let (word, cls) = match t.ok {
        None => ("running".to_string(), "setup-neutral"),
        Some(true) => (format!("ok · {} ms", t.ms), "setup-good"),
        Some(false) => (format!("failed · {} ms", t.ms), "setup-attention"),
    };
    rsx! {
        div { class: "setup-head-line",
            span { class: "setup-label", "Test" }
            span { class: "hub-test {cls}", "{word}" }
        }
        div { class: "setup-code hub-code",
            for (i, l) in t.lines.into_iter().enumerate() {
                div { class: "setup-code-line", key: "{i}", "{l}" }
            }
        }
    }
}

#[component]
fn SecretBlock(s: hub::SecretView) -> Element {
    let cls = if s.problem.is_some() {
        "setup-input bad"
    } else if s.ok {
        "setup-input ok"
    } else if s.focused {
        "setup-input hub-focus"
    } else {
        "setup-input"
    };
    rsx! {
        div { class: "hub-secret",
            div { class: "setup-head-line",
                span { class: "hub-field-label", "{s.label}" }
                match s.stored.clone() {
                    Some(w) => rsx! { span { class: "hub-test setup-good", "{w}" } },
                    None => rsx! { span { class: "hub-test setup-warn", "missing" } },
                }
            }
            if !s.steps.is_empty() {
                div { class: "hub-steps",
                    for (i, st) in s.steps.iter().enumerate() {
                        div { class: "hub-step", key: "{i}",
                            span { class: "setup-num", "{i + 1}" }
                            span { class: "hub-step-text", "{st}" }
                        }
                    }
                }
            }
            if let Some(l) = s.link_text.clone() {
                div { class: "hub-link",
                    span { class: "kbd", "o" }
                    span { class: "hub-link-text", "{l}" }
                }
            }
            if !s.scopes.is_empty() {
                div { class: "hub-scopes",
                    div { class: "hub-scopes-k", "Permissions it asks for" }
                    for sc in s.scopes.iter() {
                        div { class: "hub-scope", key: "{sc}", "· {sc}" }
                    }
                }
            }
            if let Some(n) = s.env_note.clone() {
                div { class: "setup-note", "{n}" }
            } else {
                div { class: cls,
                    span { class: "prompt-buf hub-mask", "{s.masked}" }
                    if s.focused { span { class: if s.typed == 0 { "caret caret-first" } else { "caret" } } }
                    if s.typed == 0 { span { class: "setup-ph", "{s.placeholder}" } }
                    if s.typed > 0 { span { class: "hub-count", "{s.typed} characters, hidden" } }
                }
                if let Some(p) = s.problem.clone() { div { class: "prompt-problem", "{p}" } }
            }
        }
    }
}

#[component]
fn FieldBlock(f: hub::FieldView) -> Element {
    let cls = if f.problem.is_some() {
        "setup-input bad"
    } else if f.focused {
        "setup-input hub-focus"
    } else {
        "setup-input"
    };
    rsx! {
        div { class: "setup-field",
            div { class: "setup-head-line",
                span { class: "hub-field-label", "{f.label}" }
                if f.dirty { span { class: "hub-test setup-you", "changed" } }
            }
            div { class: cls,
                if f.focused {
                    TextField { edit: f.edit.clone(), placeholder: Some(f.placeholder.clone()), cols: 56 }
                } else {
                    span { class: "prompt-buf", "{f.value}" }
                    if f.value.is_empty() { span { class: "setup-ph", "{f.placeholder}" } }
                }
            }
            if let Some(p) = f.problem.clone() { div { class: "prompt-problem", "{p}" } }
            div { class: "hub-help", "{f.help}" }
            if !f.hint.is_empty() { div { class: "hub-hint", "{f.hint}" } }
        }
    }
}
