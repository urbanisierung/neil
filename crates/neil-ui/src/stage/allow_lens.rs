//! The Allow rules lens and the spawn notice (stage-spec §9.5, §9.7, §17 row 35; improve
//! PLAN 12.4). The smallest form of phase 12: a rule is one exact read-only command in one
//! folder, stored in Neil's own user config, given to local sessions started afterwards.
//!
//! - **Reached by name** (the menu: "allow rules"); no chord. Like the Artifacts lens the
//!   body is one [`Screen`] drawn by the one `ViewScreen`: the suggestions first (the claude
//!   rule, "asked n times in s sessions over d days", the folder), then the rules of the
//!   config.
//! - **Reads.** Opening the lens and `r` ask for one read ([`AllowState::want`]); the stage
//!   reducer turns it into `Cmd::Allow(AllowCmd::Fetch)` ([`take_fetch`]) and the app runs
//!   `Orchestrator::allow_suggestions` on its runtime. Nothing is read per frame or per key.
//! - **Writes** (§10, the first way): `Shift+A` on a suggestion and `Shift+X` on a rule
//!   only open a confirm that names the rule and says that it applies to sessions started
//!   afterwards ([`Confirm::AllowRule`]). `Ctrl+Enter` there is the one key that emits
//!   `Cmd::Allow(AllowCmd::Set)`; every other key closes it (T2). One write at a time.
//! - **Results** come back as [`Input::Allow`](super::Input::Allow): the notice says what
//!   changed, or why nothing did (§17 row 35).
//! - **Spawn.** When the app started a local session in a folder that has rules, the notice
//!   lists them ([`Notice::AllowedHere`]); never the question they came from.
//!
//! Reading (I10): a rule is no command text of a session. It is Neil's own config entry,
//! checked against the deny-list and a small character set before it can exist, and it is
//! what the person decides on, so the rows, the confirm and the notices name it.
use super::{Confirm, LensId, Notice, StageAction, act, keys};
use crate::{
    Cmd, ReduceCtx, UiState,
    keymap::Action,
    lineedit::LineEdit,
    view::{EmptyState, Hint, clip, clip_left},
    views::{DetailLine, LineStyle, Screen, list},
};
use neil_core::config::{AllowRule, allow};
use neil_orchestrator::AllowSuggestion;

/// Rows a `PgUp` or `PgDn` moves.
const PAGE: i32 = 10;
/// Most characters of the rules a spawn notice lists before "and n more".
const LIST_MAX: usize = 70;

/// What the reducer asks the app to do (`Cmd::Allow`). The app runs it on its runtime,
/// never on the UI thread, and answers with an [`AllowIn`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllowCmd {
    /// Read the suggestions (`Orchestrator::allow_suggestions`): on open and on `r` only.
    Fetch,
    /// Put the rule into the user config (`accept`) or take it out
    /// (`Orchestrator::set_allow_rule`). Only from the confirm, by `Ctrl+Enter`.
    Set { rule: AllowRule, accept: bool },
}

/// What the app answers ([`super::Input::Allow`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllowIn {
    /// The suggestions as `allow_suggestions` gave them.
    Suggestions(Vec<AllowSuggestion>),
    /// A [`AllowCmd::Set`] is done: `Err` holds why nothing changed.
    Done {
        rule: AllowRule,
        accept: bool,
        result: Result<(), String>,
    },
    /// The app started a local claude session in `cwd`.
    Spawned { cwd: String },
}

/// The state of the lens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllowState {
    pub suggestions: Vec<AllowSuggestion>,
    /// The rules of the config as the last read saw them, with the writes since.
    pub active: Vec<AllowRule>,
    /// `allow_rules.suggest` as the last read saw it.
    pub suggest: bool,
    /// A read came back since the lens was opened.
    pub loaded: bool,
    pub list: list::ListState,
    /// A read is asked for; [`take_fetch`] takes it.
    pub want: bool,
    /// The write in flight: one at a time.
    pub writing: Option<(AllowRule, bool)>,
}

/// One row of the lens.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pick {
    Suggestion(AllowSuggestion),
    Rule(AllowRule),
}

const HEAD_SUGGESTED: &str = "h:suggested";
const HEAD_ACTIVE: &str = "h:active";

/// Whether the lens in focus is the Allow rules lens.
pub fn in_focus(st: &UiState) -> bool {
    super::lens::lens_in_focus(st) == Some(LensId::AllowRules)
}

/// The lens was opened (§9.1): the first row; one read is asked for.
pub(super) fn opened(st: &mut UiState, lens: LensId) {
    if lens != LensId::AllowRules {
        return;
    }
    let a = &mut st.stage_vm.allow;
    a.want = true;
    a.loaded = false;
    a.list.sel = 1;
    a.list.insp_top = 0;
}

/// The filter of the lens changed: it narrows the rows, the selection starts again.
pub(super) fn filtered(st: &mut UiState, lens: LensId) {
    if lens != LensId::AllowRules {
        return;
    }
    let text = super::lens::state(st, lens).map_or_else(String::new, |s| s.filter.text.clone());
    let l = &mut st.stage_vm.allow.list;
    if l.filter.text != text {
        l.filter = LineEdit::with_text(&text, false);
    }
    l.editing = false;
    l.sel = 0;
}

/// The read the lens asked for, as a command, once. The rules of the config are read now
/// (`ctx.cfg`); while a write is in flight they stay as the lens has them.
pub(super) fn take_fetch(st: &mut UiState, ctx: &ReduceCtx) -> Option<Cmd> {
    let a = &mut st.stage_vm.allow;
    if !std::mem::take(&mut a.want) {
        return None;
    }
    if a.writing.is_none() {
        a.active = ctx.cfg.allow_rules.rule.clone();
    }
    a.suggest = ctx.cfg.allow_rules.suggest;
    Some(Cmd::Allow(AllowCmd::Fetch))
}

fn rows_of(a: &AllowState) -> (Vec<list::Row>, Vec<(String, Pick)>) {
    let mut rows = vec![];
    let mut picks = vec![];
    let head = |rows: &mut Vec<list::Row>, key: &str, text: String| {
        let mut r = list::Row::new(key, text);
        r.header = true;
        rows.push(r);
    };
    head(
        &mut rows,
        HEAD_SUGGESTED,
        format!("Suggested · {}", a.suggestions.len()),
    );
    for (i, s) in a.suggestions.iter().enumerate() {
        let key = format!("s:{i}");
        let mut r = list::Row::new(&key, s.claude_rule.clone());
        r.group = Some(HEAD_SUGGESTED.into());
        // B35: the folder's last segment first, so the clip never eats it.
        r.detail = format!("{} · {}", folder_name(&s.rule.cwd), evidence(s));
        rows.push(r);
        picks.push((key, Pick::Suggestion(s.clone())));
    }
    head(
        &mut rows,
        HEAD_ACTIVE,
        format!("Allowed without asking · {}", a.active.len()),
    );
    for (i, rule) in a.active.iter().enumerate() {
        let key = format!("a:{i}");
        let mut r = list::Row::new(&key, allow::claude_rule(rule));
        r.group = Some(HEAD_ACTIVE.into());
        r.detail = folder_name(&rule.cwd);
        rows.push(r);
        picks.push((key, Pick::Rule(rule.clone())));
    }
    (rows, picks)
}

/// The last segment of a folder (`/home/me/acme-api` → `acme-api`); the whole path in the
/// detail pane. `/` stays `/`.
pub fn folder_name(cwd: &str) -> String {
    let t = cwd.trim_end_matches(['/', '\\']);
    match t.rsplit(['/', '\\']).next() {
        Some(last) if !last.is_empty() => last.to_string(),
        _ => cwd.to_string(),
    }
}

/// "asked 5 times in 3 sessions over 2 days".
pub fn evidence(s: &AllowSuggestion) -> String {
    let n = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    format!(
        "asked {} in {} over {}",
        n(s.asks, "time", "times"),
        n(s.sessions, "session", "sessions"),
        n(s.days, "day", "days")
    )
}

fn selected(a: &AllowState) -> Option<Pick> {
    let (rows, picks) = rows_of(a);
    let r = list::selected(&rows, &a.list)?;
    picks.into_iter().find(|(k, _)| *k == r.key).map(|(_, p)| p)
}

/// A key of the lens (§12.4). `None`: not a key of the lens (a key of §12.1, `/`).
pub(super) fn key(st: &mut UiState, action: &'static StageAction) -> Option<Vec<Cmd>> {
    let is = |a: &StageAction| action == a;
    let nav = if is(&act::ROW_DOWN) {
        Some(Action::SelectDown)
    } else if is(&act::ROW_UP) {
        Some(Action::SelectUp)
    } else if is(&act::ROW_HOME) {
        Some(Action::SelectBy(i32::MIN / 2))
    } else if is(&act::ROW_END) {
        Some(Action::SelectBy(i32::MAX / 2))
    } else if is(&act::PAGE_DOWN) {
        Some(Action::SelectBy(PAGE))
    } else if is(&act::PAGE_UP) {
        Some(Action::SelectBy(-PAGE))
    } else {
        None
    };
    if let Some(n) = nav {
        let (rows, _) = rows_of(&st.stage_vm.allow);
        list::reduce(&mut st.stage_vm.allow.list, &rows, &n, 1);
        return Some(vec![]);
    }
    if is(&act::ALLOW_ACCEPT) || is(&act::ALLOW_REVOKE) {
        ask(st, is(&act::ALLOW_ACCEPT));
    } else if is(&act::REFRESH) {
        st.stage_vm.allow.want = true;
    } else if !(super::hub_lens::idle(action)
        || is(&act::ROW_OPEN)
        || is(&act::FOLD)
        || is(&act::UNFOLD)
        || is(&act::LAYOUT))
    {
        return None;
    }
    Some(vec![])
}

/// `Shift+A` on a suggestion, `Shift+X` on a rule: the confirm opens and nothing else
/// happens. On any other row, or while a write is in flight, the key does nothing.
fn ask(st: &mut UiState, accept: bool) {
    let a = &st.stage_vm.allow;
    if a.writing.is_some() {
        return;
    }
    let rule = match (selected(a), accept) {
        (Some(Pick::Suggestion(s)), true) => s.rule,
        (Some(Pick::Rule(r)), false) => r,
        _ => return,
    };
    if let Some(p) = st.stage_vm.pane_mut() {
        p.input.confirm = Some(Confirm::AllowRule { rule, accept });
    }
}

/// `Ctrl+Enter` in the confirm (T1): the write, when the row is still there and no other
/// write is in flight.
pub(super) fn accept(st: &mut UiState, c: Confirm) -> Vec<Cmd> {
    let Confirm::AllowRule { rule, accept } = c else {
        return vec![];
    };
    let a = &mut st.stage_vm.allow;
    let there = if accept {
        a.suggestions.iter().any(|s| s.rule == rule)
    } else {
        a.active.contains(&rule)
    };
    if !there || a.writing.is_some() {
        return vec![];
    }
    a.writing = Some((rule.clone(), accept));
    vec![Cmd::Allow(AllowCmd::Set { rule, accept })]
}

/// The words of the confirm (§9.7): the rule, the folder, and when it applies.
pub(super) fn confirm_text(c: &Confirm) -> Option<String> {
    let Confirm::AllowRule { rule, accept } = c else {
        return None;
    };
    let (name, cwd) = (
        clip(&allow::claude_rule(rule), 60),
        clip_left(&rule.cwd, 40),
    );
    Some(if *accept {
        format!(
            "Allow {name} without asking in {cwd}? Neil adds it to your config; it applies to sessions started afterwards."
        )
    } else {
        format!(
            "Revoke {name} in {cwd}? Neil takes it out of your config; sessions started afterwards ask again."
        )
    })
}

/// The accent word of a write and what it means.
pub(super) fn set_words(accept: bool) -> (&'static str, &'static str) {
    if accept {
        (
            "allowed",
            "sessions started from now on run it without asking",
        )
    } else {
        ("revoked", "sessions started from now on ask again")
    }
}

/// The rules of a spawn notice, cut to [`LIST_MAX`] characters with "and n more".
pub(super) fn list(rules: &[String]) -> String {
    let mut shown: Vec<String> = vec![];
    let mut len = 0;
    for r in rules {
        let r = clip(r, 40);
        let add = r.chars().count() + 2;
        if !shown.is_empty() && len + add > LIST_MAX {
            break;
        }
        len += add;
        shown.push(r);
    }
    let more = rules.len() - shown.len();
    let mut s = shown.join(", ");
    if more > 0 {
        s.push_str(&format!(" and {more} more"));
    }
    s
}

/// The app's answer ([`AllowIn`]).
pub(super) fn input(st: &mut UiState, i: &AllowIn, ctx: &ReduceCtx) {
    let a = &mut st.stage_vm.allow;
    match i {
        AllowIn::Suggestions(v) => {
            let active = a.active.clone();
            a.suggestions = (v.iter())
                .filter(|s| !active.contains(&s.rule))
                .cloned()
                .collect();
            a.loaded = true;
            let (rows, _) = rows_of(a);
            let n = list::visible(&rows, &a.list).len();
            a.list.sel = a.list.sel.min(n.saturating_sub(1));
        }
        AllowIn::Done {
            rule,
            accept,
            result,
        } => {
            if a.writing.as_ref() == Some(&(rule.clone(), *accept)) {
                a.writing = None;
            }
            let name = allow::claude_rule(rule);
            st.stage_vm.notice = Some(match result {
                Ok(()) => {
                    if *accept {
                        a.suggestions.retain(|s| s.rule != *rule);
                        if !a.active.contains(rule) {
                            a.active.push(rule.clone());
                        }
                    } else {
                        a.active.retain(|r| r != rule);
                    }
                    let (rows, _) = rows_of(a);
                    let n = list::visible(&rows, &a.list).len();
                    a.list.sel = a.list.sel.min(n.saturating_sub(1));
                    Notice::AllowSet {
                        rule: name,
                        accept: *accept,
                    }
                }
                Err(why) => Notice::AllowRefused {
                    rule: name,
                    accept: *accept,
                    reason: why.clone(),
                },
            });
        }
        AllowIn::Spawned { cwd } => {
            let rules = allow::rules_for(&ctx.cfg.allow_rules, cwd);
            if !rules.is_empty() {
                st.stage_vm.notice = Some(Notice::AllowedHere { rules });
            }
        }
    }
}

fn hint(action: &StageAction, label: &str) -> Option<Hint> {
    let scope = keys::Scope::Lens {
        kind: keys::LensKind::AllowRules,
        marks: false,
    };
    let b = scope.bindings().iter().find(|b| b.action == Some(action))?;
    Some(Hint {
        keys: keys::key_words(&b.chord),
        label: label.into(),
    })
}

/// Everything the lens draws: the one [`Screen`] of the shared `ViewScreen`.
pub fn screen(st: &UiState) -> Screen {
    let a = &st.stage_vm.allow;
    let (rows, _) = rows_of(a);
    let shown = list::view(&rows, &a.list);
    let total = a.suggestions.len() + a.active.len();
    let text = a.list.filter.text.trim().to_string();
    let empty = if !a.loaded && total == 0 {
        Some(EmptyState {
            title: "Reading the suggestions…".into(),
            body: String::new(),
            hints: vec![],
        })
    } else if total == 0 {
        Some(EmptyState {
            title: "Allow rules is empty.".into(),
            body: if a.suggest {
                "When you answer yes to the same read-only command in one folder in 3 sessions on 2 days, Neil suggests it here. Rules you allow are listed here too."
            } else {
                "Suggestions are off (allow_rules.suggest). Rules you allow are listed here."
            }
            .into(),
            hints: hint(&act::REFRESH, "read again").into_iter().collect(),
        })
    } else if shown.iter().all(|r| r.row.header) && !text.is_empty() {
        Some(EmptyState {
            title: "No match".into(),
            body: format!("No match for “{text}” in {total} rules."),
            hints: vec![Hint {
                keys: "Esc".into(),
                label: "clear filter".into(),
            }],
        })
    } else {
        None
    };
    let (title, lines) = match selected(a) {
        Some(Pick::Suggestion(s)) => (
            s.claude_rule.clone(),
            // B36: what the rule is, where it applies and where it is kept, so the pane
            // answers "what does allow do" before the confirm.
            vec![
                DetailLine::field("Command", s.rule.command.clone()),
                DetailLine::field("Folder", s.rule.cwd.clone()),
                DetailLine::field("Evidence", evidence(&s)),
                DetailLine::field("Claude rule", s.claude_rule.clone()),
                DetailLine::field("Applies to", "new local sessions started in this folder"),
                DetailLine::field("Kept in", "your Neil user config (allow_rules.rule)"),
                DetailLine::field(
                    "Not changed",
                    "running sessions, cloud sessions, other folders",
                ),
                DetailLine::new(
                    LineStyle::Note,
                    format!(
                        "Shift+A allows it: a confirm names the rule; {} writes it. Shift+X revokes it later.",
                        keys::accept_key()
                    ),
                ),
            ],
        ),
        Some(Pick::Rule(r)) => (
            allow::claude_rule(&r),
            vec![
                DetailLine::field("Command", r.command.clone()),
                DetailLine::field("Folder", r.cwd.clone()),
                DetailLine::field("Applies to", "new local sessions started in this folder"),
                DetailLine::field("Kept in", "your Neil user config (allow_rules.rule)"),
                DetailLine::new(
                    LineStyle::Note,
                    "Allowed without asking in new local sessions here. Shift+X revokes it.",
                ),
            ],
        ),
        None => ("Allow rules".into(), vec![]),
    };
    let writing = a.writing.as_ref().map(|(r, accept)| {
        let w = if *accept { "Allowing" } else { "Revoking" };
        format!("{w} {}…", allow::claude_rule(r))
    });
    // The confirm or the lock over the body, else the write in flight, else the read in
    // flight, else the notice of a write.
    let reading = (!a.loaded).then(|| "Reading the suggestions…".to_string());
    let error = (super::hub_lens::layer_words(st).or(writing).or(reading)).or_else(|| {
        st.stage_vm.notice.as_ref().and_then(|n| match n {
            Notice::AllowSet { .. } | Notice::AllowRefused { .. } => {
                Some(n.text(&|_| String::new()))
            }
            _ => None,
        })
    });
    let footer = [
        hint(&act::ROW_DOWN, "move"),
        hint(&act::ALLOW_ACCEPT, "allow…"),
        hint(&act::ALLOW_REVOKE, "revoke…"),
        hint(&act::FILTER, "filter"),
        hint(&act::REFRESH, "read again"),
    ]
    .into_iter()
    .flatten()
    .collect();
    Screen {
        view: None,
        name: "allow-rules",
        label: "Allow rules",
        rows: shown,
        filter: (!a.list.filter.text.is_empty()).then(|| a.list.filter.clone()),
        editing: false,
        title,
        detail: lines.iter().map(DetailLine::plain).collect(),
        lines,
        inspector: vec![
            ("Suggested".into(), a.suggestions.len().to_string()),
            ("Allowed".into(), a.active.len().to_string()),
        ],
        empty,
        error,
        footer,
        prompt: None,
        charts: vec![],
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn folder_name_is_the_last_segment() {
        assert_eq!(super::folder_name("/home/demo/acme-api"), "acme-api");
        assert_eq!(super::folder_name("/home/demo/acme-api/"), "acme-api");
        assert_eq!(super::folder_name("C:\\src\\web"), "web");
        assert_eq!(super::folder_name("/"), "/");
    }
}
