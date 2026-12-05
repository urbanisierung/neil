//! Profiles (several Claude logins) in the UI and the claude.ai jump points: pure view-model
//! and wording. Switching only changes which profile *new* sessions run under (an in-memory
//! orchestrator setting); running sessions keep theirs. Nothing here shows a profile's
//! paths or environment — only its label.
use crate::{
    keymap::Action,
    model::{ClaudeLink, Toast, UiState},
    view::{FleetRow, Pill},
};
use neil_board::SessionView;
use neil_core::config::{self, Config};

/// A configured profile as the UI shows it: name (what config and binds use) and label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileTag {
    pub name: String,
    pub label: String,
}

/// Every configured profile in display order (the implicit `default` when none are).
pub fn tags(cfg: &Config) -> Vec<ProfileTag> {
    config::profile_names(cfg)
        .into_iter()
        .map(|name| {
            let label = config::profile(cfg, &name)
                .map(|p| p.display_label(&name).to_string())
                .unwrap_or_else(|| name.clone());
            ProfileTag { name, label }
        })
        .collect()
}

/// Label of a profile by name; an unknown name (removed from config) shows as itself.
pub fn label_of(st: &UiState, name: &str) -> String {
    st.profiles
        .iter()
        .find(|p| p.name == name)
        .map_or_else(|| name.to_string(), |p| p.label.clone())
}

/// Waiting sessions (asking, or a permission) per profile name, sorted by name (WP8).
pub fn waiting_by_profile(views: &[SessionView]) -> Vec<(String, usize)> {
    let mut m = std::collections::BTreeMap::<String, usize>::new();
    for v in views.iter().filter(|v| !v.archived) {
        if matches!(v.facts.state.as_str(), "needs_me" | "cloud_waiting") {
            *m.entry(v.profile.clone()).or_default() += 1;
        }
    }
    m.into_iter().collect()
}

/// The other profiles with something waiting, as top-bar chips "Personal 2" (D11): red,
/// a click opens the profile picker. Only with more than one profile.
pub fn others_waiting(st: &UiState) -> Vec<Pill> {
    if !multi(st) {
        return vec![];
    }
    st.waiting_by_profile
        .iter()
        .filter(|(p, n)| *p != st.profile && *n > 0)
        .map(|(p, n)| Pill {
            light: Some(neil_core::Light::Red),
            label: format!("{} {n}", label_of(st, p)),
            active: true,
            action: Some(Action::ProfilePicker),
        })
        .collect()
}

/// Label of the active profile.
pub fn active_label(st: &UiState) -> String {
    label_of(st, &st.profile)
}

/// More than one profile is configured: only then is a profile worth showing anywhere.
pub fn multi(st: &UiState) -> bool {
    st.profiles.len() > 1
}

/// The sessions the board is built from: all of them, or only the active profile's while
/// the "this profile only" filter is on (and there is more than one profile).
pub fn narrow(views: &[SessionView], st: &UiState) -> Vec<SessionView> {
    if !(st.profile_only && multi(st)) {
        return views.to_vec();
    }
    views
        .iter()
        .filter(|v| v.profile == st.profile)
        .cloned()
        .collect()
}

/// Quiet profile tag on each session row: the label ends the secondary line (state, age
/// and PR matter more, and a narrow row cuts from the end), only when more than one
/// profile exists (red stays the only loud thing in the rail).
pub fn tag_rows(rows: &mut [FleetRow], views: &[SessionView], st: &UiState) {
    if !multi(st) {
        return;
    }
    for r in rows.iter_mut() {
        // A group of the `profile` rule is headed by the label, not the config name.
        if r.id.is_none() {
            let by_profile = st
                .board
                .groups
                .iter()
                .any(|g| g.key == r.key && g.by == "profile" && g.title == g.key);
            if by_profile {
                r.title = label_of(st, &r.key);
            }
            continue;
        }
        let Some(v) =
            r.id.as_ref()
                .and_then(|id| views.iter().find(|v| &v.facts.id == id))
        else {
            continue;
        };
        let label = label_of(st, &v.profile);
        r.sub = if r.sub.is_empty() {
            label
        } else {
            format!("{} · {label}", r.sub)
        };
    }
}

/// Top-bar chips: the active profile (click = picker) and the "this profile only" filter.
/// Both only exist with more than one profile: with one there is nothing to choose.
pub fn chips(st: &UiState) -> (Option<Pill>, Option<Pill>) {
    if !multi(st) {
        return (None, None);
    }
    let who = Pill {
        light: None,
        label: if st.profile_pinned {
            format!("profile: {} (pinned)", active_label(st))
        } else {
            format!("profile: {}", active_label(st))
        },
        active: false,
        action: (!st.profile_pinned).then_some(Action::ProfilePicker),
    };
    let only = Pill {
        light: None,
        label: "this profile only".into(),
        active: st.profile_only,
        action: Some(Action::ToggleProfileFilter),
    };
    (Some(who), Some(only))
}

/// Why switching is off under `--instance NAME` (tooltip of the profile chip, toast text).
pub const PINNED_TIP: &str = "This instance is pinned to one profile (--instance). Start another instance to use a different profile.";

/// Tooltip of a top-bar pill: only the pinned profile chip has one.
pub fn pill_tip(p: &Pill) -> Option<&'static str> {
    (p.action.is_none() && p.label.starts_with("profile: ")).then_some(PINNED_TIP)
}

/// What the picker types into the palette: it narrows the palette to the profile entries.
pub const PICKER_QUERY: &str = "Switch profile";

/// Palette label of a profile entry.
pub fn switch_label(p: &ProfileTag) -> String {
    format!("{PICKER_QUERY}: {}", p.label)
}

/// Feedback after a switch: what changes (new sessions) and what does not.
pub fn switched(label: &str, res: Result<(), String>) -> Toast {
    match res {
        Ok(()) => Toast::ok(format!(
            "New sessions run as {label} — running sessions keep theirs"
        )),
        Err(e) => Toast::error(format!(
            "Profile not switched — {}",
            crate::view::clip(&neil_runner::Redactor::default().redact(&e), 120)
        )),
    }
}

/// Warn toast when a session has no claude.ai link yet (nothing is opened).
pub const NO_LINK: &str = "No claude.ai link yet — it appears once the session prints it";

/// The claude.ai page of a session, if it printed a valid id.
pub fn session_link(v: &SessionView) -> Option<ClaudeLink> {
    v.cloud_session_id.as_deref().and_then(ClaudeLink::session)
}

/// Feedback after handing a claude.ai page to the browser. The browser's own sign-in
/// decides which account sees it; the toast names the profile it belongs to.
pub fn opened(link: &ClaudeLink, profile_label: &str, res: Result<(), String>) -> Toast {
    match res {
        Ok(()) => Toast::ok(format!(
            "Opened {} — your browser's signed-in account is used (profile {profile_label})",
            if link.is_session() {
                "session on claude.ai"
            } else {
                "claude.ai"
            }
        )),
        Err(e) => Toast::error(format!(
            "Not opened — {}",
            crate::view::clip(&neil_runner::Redactor::default().redact(&e), 120)
        )),
    }
}

/// The inspector's session card names the session's profile (after the repository), only
/// when more than one profile exists. The label only: never a path or a variable.
pub fn detail_rows(details: &mut Vec<(String, String)>, v: &SessionView, st: &UiState) {
    if !multi(st) {
        return;
    }
    let at = details
        .iter()
        .position(|(k, _)| k == "Repo")
        .or_else(|| details.iter().position(|(k, _)| k == "Status"))
        .map_or(details.len(), |i| i + 1);
    details.insert(at, ("Profile".into(), label_of(st, &v.profile)));
}
