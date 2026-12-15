//! A deep link arriving in the running window (`neil open`, a `neil://` URL): navigation
//! only. A session link selects the session, a PR link shows the PRs view narrowed to it, a
//! view link shows the view. Nothing here (and nothing a link can name) starts, stops,
//! answers, archives or deletes anything.
use crate::{
    actions::{ReduceCtx, reduce},
    keymap::Action,
    model::{Mode, Toast, UiState},
    registry::ViewId,
};
use neil_board::TreeNode;
use neil_core::{
    SessionId,
    deeplink::{Link, Target},
};

/// Ids of every session on the board, children included.
fn ids(st: &UiState) -> Vec<SessionId> {
    fn go(n: &TreeNode, out: &mut Vec<SessionId>) {
        out.push(n.id.clone());
        n.children.iter().for_each(|c| go(c, out));
    }
    let mut out = vec![];
    st.all
        .groups
        .iter()
        .flat_map(|g| g.roots.iter())
        .for_each(|r| go(r, &mut out));
    out
}

/// Whether the window can take a link now: not while a prompt, wizard or palette is open
/// (the caller keeps the link and asks again).
pub fn ready(st: &UiState) -> bool {
    matches!(st.mode, Mode::Normal) && crate::stage::link_ready(st)
}

/// The one session a session link names (an id or the unique prefix of one). The Stage
/// layout puts it on the stage (`stage::Input::Link`); [`open`] selects it in classic.
pub fn session(st: &UiState, link: &Link, own: Option<&str>) -> Result<SessionId, String> {
    own_instance(link, own)?;
    let Target::Session(p) = &link.target else {
        return Err("not a session link".into());
    };
    let hits: Vec<SessionId> = ids(st)
        .into_iter()
        .filter(|i| i.as_str().starts_with(p.as_str()))
        .collect();
    match hits.as_slice() {
        [id] => Ok(id.clone()),
        [] => Err(format!(
            "no session {p} on this board (archived or other profile?)"
        )),
        _ => Err(format!("{p} matches several sessions: use more of the id")),
    }
}

/// A link made for another instance is refused (posted to the wrong data dir, or edited).
pub fn own_instance(link: &Link, own: Option<&str>) -> Result<(), String> {
    match link.instance.as_deref() {
        Some(n) if Some(n) != own => Err(format!("link is for instance {n:?}, not this one")),
        _ => Ok(()),
    }
}

/// Show what `link` names. `own` is this window's instance name: a link made for another
/// instance is refused (it was posted to the wrong data dir, or hand-edited). Returns what
/// the user is told when nothing could be shown.
pub fn open(
    st: &mut UiState,
    link: &Link,
    own: Option<&str>,
    ctx: &ReduceCtx,
) -> Result<(), String> {
    own_instance(link, own)?;
    let nav = |st: &mut UiState, a: Action| {
        let cmds = reduce(st, a, ctx);
        debug_assert!(cmds.is_empty(), "a link never starts work: {cmds:?}");
        cmds.is_empty()
    };
    match &link.target {
        Target::View(v) => match ViewId::parse(v) {
            Some(v) => {
                nav(st, Action::GoView(v));
                Ok(())
            }
            None => Err(format!("unknown view {v:?}")),
        },
        Target::Pr { repo, number } => {
            let short = repo.rsplit('/').next().unwrap_or(repo);
            nav(
                st,
                Action::OpenHit(ViewId::Prs, format!("{short} #{number}")),
            );
            Ok(())
        }
        // The project page is the terminal UI's Home (it handles the link before this).
        Target::Project(id) => Err(format!("project {id} opens in the terminal UI only")),
        Target::Session(_) => {
            let id = session(st, link, own)?;
            nav(st, Action::GoView(ViewId::Sessions));
            nav(st, Action::Select(id));
            Ok(())
        }
    }
}

/// [`open`], telling the user about a refusal in a toast.
pub fn open_or_toast(st: &mut UiState, link: &Link, own: Option<&str>, ctx: &ReduceCtx) {
    if let Err(m) = open(st, link, own, ctx) {
        st.toast = Some(Toast::warn(format!("Link not opened — {m}")));
    }
}
