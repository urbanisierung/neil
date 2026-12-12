//! Claude's slash commands in the menu (stage-spec §9.6, §12.5; B53): the picker of the
//! classic layout (`Action::SlashPicker`) as rows of the menu's find field.
//!
//! - **Rows**: while the pane in focus shows a live Claude session that Neil hosts (one
//!   the reply route can type into), the menu lists its slash commands, `/name` with the
//!   source and the words in the detail: the session's own (`UiState::slash`, found on disk
//!   off the UI thread for the session in focus) else the built-ins. `slash` finds them
//!   all (the detail matches), `/` or a name narrows them.
//! - **`Enter` on a row only writes text** into the reply field (an ask) or the follow up…
//!   field (any other hosted session), opened with its kept draft, at the cursor:
//!   `/name`, and a blank after a command that takes arguments. Nothing leaves before
//!   `Ctrl+S` (T1); a command that cannot be undone says so when it goes in.
use super::{FieldUse, ObjectRef, act, commit, keys::Scope, menu::MenuRow, menu::Target};
use crate::{ReduceCtx, Toast, UiState, slash::SlashCmd};
use neil_core::SessionId;

/// The hosted Claude session in focus whose terminal the reply route types into.
fn target(st: &UiState, ctx: &ReduceCtx) -> Option<SessionId> {
    let ObjectRef::Session(id) = &st.stage_vm.pane()?.object else {
        return None;
    };
    let v = (ctx.view)(id)?;
    (v.agent == neil_core::local::Agent::Claude && (ctx.guard)(id).is_some()).then(|| id.clone())
}

/// The commands of the session in focus: its own, else the built-ins.
fn commands<'a>(st: &'a UiState, id: &SessionId) -> std::borrow::Cow<'a, [SlashCmd]> {
    if st.slash_for.as_ref() == Some(id) && !st.slash.is_empty() {
        std::borrow::Cow::Borrowed(&st.slash)
    } else {
        std::borrow::Cow::Owned(crate::slash::builtins())
    }
}

/// The rows of the menu (module doc); none without a hosted Claude session in focus.
pub(super) fn rows(st: &UiState, ctx: &ReduceCtx) -> Vec<MenuRow> {
    let Some(id) = target(st, ctx) else {
        return vec![];
    };
    (commands(st, &id).iter())
        .map(|c| {
            let label = c.line();
            let mut text = label.clone();
            if c.takes_args() {
                text.push(' ');
            }
            MenuRow {
                label,
                detail: format!("slash command · {}", c.detail()),
                chord: None,
                target: Target::Slash(text),
            }
        })
        .collect()
}

/// `Enter` on a row: the text into the field of the session in focus (module doc).
pub(super) fn insert(st: &mut UiState, text: &str, ctx: &ReduceCtx) {
    let Some(id) = target(st, ctx) else {
        st.toast = Some(Toast::warn(
            "Claude commands need a live Claude session you can type into",
        ));
        return;
    };
    let open = st.stage_vm.pane().and_then(|p| p.input.field.as_ref());
    let what = match open.map(|f| f.what) {
        Some(w @ (FieldUse::Reply | FieldUse::FollowUp)) => w,
        Some(_) => {
            st.toast = Some(Toast::warn("This field takes no Claude command"));
            return;
        }
        None => {
            // The field the object's own key opens: `i` on an ask, else `f` follow up….
            let scope = super::scope(st, ctx);
            let reply = scope.resolve(&crate::KeyChord::plain("i")) == Some(&act::REPLY);
            let what = if reply {
                FieldUse::Reply
            } else {
                FieldUse::FollowUp
            };
            if matches!(scope, Scope::Object(_) | Scope::Visit(_)) {
                commit::open_field(st, what);
            }
            what
        }
    };
    let Some(f) = (st.stage_vm.pane_mut())
        .and_then(|p| p.input.field.as_mut())
        .filter(|f| f.what == what)
    else {
        return;
    };
    f.buf.insert_text(text);
    let name = text.trim().trim_start_matches('/');
    let danger = (commands(st, &id).iter())
        .find(|c| c.name == name)
        .and_then(|c| c.danger);
    if let Some(d) = danger {
        st.toast = Some(Toast::warn(format!(
            "/{name}: {d} {} sends it.",
            super::keys::send_key()
        )));
    }
}
