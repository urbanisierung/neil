//! `o` / Enter / the menu: open an activity by its kind: pull requests and cloud sessions in
//! the browser, a local session or terminal in its pane, a command watch at its log. Branch
//! and PR rows under a session open on GitHub (the PR page, else the branch's compare page;
//! built by `neil_ui` links, never free text).
//!
//! The URL is `https://claude.ai/code/<session id>` (`neil_core::claude_ai::session_url`,
//! the only builder; ids look like `session_01…`). The activity's key is Neil's own session
//! id; the cloud id comes from the board's view of that session. The opener (the profile's
//! browser, else `xdg-open` / `open` / `rundll32`) is a process spawn: it runs on a job
//! thread. When it fails (no display, no browser) a toast shows the URL and it is copied to
//! the host terminal's clipboard (OSC 52).

use super::Msg;
use super::rows::ASel;
use crate::rt::Fx;
use crate::ui::Kind;
use crate::views::toasts::toast;
use crate::{App, Msg as Root};
use neil_core::SessionId;
use neil_core::project::{ActivityId, ActivityKind};
use neil_ui::handle::OpenFn;
use std::sync::Arc;

/// A test double for the shell's opener.
#[derive(Clone)]
pub struct Opener(pub Arc<OpenFn>);

impl std::fmt::Debug for Opener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Opener")
    }
}

/// True for a cloud session activity.
pub fn is_cloud(app: &App, a: ActivityId) -> bool {
    (app.home.snap.acts.iter()).any(|x| x.id == a && x.kind == ActivityKind::Cloud)
}

/// What "open" does for an activity.
#[derive(Debug, PartialEq)]
pub enum Target {
    /// A page for the browser.
    Link(neil_ui::BrowserLink),
    /// Show it in the Details pane: a local session resumes in its terminal pane, a
    /// terminal takes focus, a command watch shows its log. The words say which.
    Pane(&'static str),
    /// Nothing opens: what it can do instead.
    Nothing(&'static str),
}

/// What opening activity `a` does, or why not.
pub fn target(app: &App, a: ActivityId) -> Result<Target, &'static str> {
    let Some(x) = app.home.snap.acts.iter().find(|x| x.id == a) else {
        return Err("That activity is gone");
    };
    Ok(match x.kind {
        ActivityKind::Cloud => {
            let csid = (x.key.parse::<SessionId>().ok())
                .and_then(|id| crate::views::stage::drive::view_of(app, &id))
                .and_then(|v| v.cloud_session_id.clone());
            match csid.as_deref().and_then(neil_ui::ClaudeLink::session) {
                Some(l) => Target::Link(neil_ui::BrowserLink::Claude(l)),
                None => {
                    Target::Nothing("This session has no claude.ai page yet: it shows in Details")
                }
            }
        }
        ActivityKind::Pr | ActivityKind::WatchPr => {
            let pr = x
                .key
                .rsplit_once('#')
                .and_then(|(r, n)| neil_ui::PrLink::new(r, n.parse().ok()?));
            match pr {
                Some(l) => Target::Link(neil_ui::BrowserLink::Pr(l)),
                None => Target::Nothing("This pull request has no address Neil can open"),
            }
        }
        ActivityKind::Local => Target::Pane("Resumed in the terminal pane"),
        ActivityKind::Terminal => Target::Pane("Terminal focused"),
        ActivityKind::WatchCmd => Target::Pane("Showing the command's log"),
        ActivityKind::Slack => {
            Target::Nothing("Slack threads have no link here: Enter shows them in Details")
        }
    })
}

/// True for an activity that opens in the browser (the menu says so).
pub fn is_link(app: &App, a: ActivityId) -> bool {
    matches!(target(app, a), Ok(Target::Link(_)))
}

/// The menu's word for "open" on activity `a`.
pub fn menu_label(app: &App, a: ActivityId) -> &'static str {
    match target(app, a) {
        Ok(Target::Pane(_)) => {
            match (app.home.snap.acts.iter().find(|x| x.id == a)).map(|x| x.kind) {
                Some(ActivityKind::WatchCmd) => "Open log",
                _ => "Open terminal",
            }
        }
        _ => "Open in browser",
    }
}

/// Opens activity `a` by its kind. A browser start runs off the loop (inline without a
/// job runner, as the tests have none).
pub fn start(app: &mut App, a: ActivityId, fx: &mut Fx) {
    let link = match target(app, a) {
        Err(e) => return toast(app, Kind::Warning, e),
        Ok(Target::Nothing(m)) => {
            super::update(app, Msg::Focus(super::Lane::Details), fx);
            return toast(app, Kind::Info, m);
        }
        Ok(Target::Pane(m)) => {
            super::update(app, Msg::Focus(super::Lane::Details), fx);
            return toast(app, Kind::Info, m);
        }
        Ok(Target::Link(l)) => l,
    };
    launch(app, link, fx);
}

/// The GitHub page of a branch or PR row: the PR, else the branch's compare page.
pub fn ref_link(app: &App, sel: ASel) -> Result<neil_ui::BrowserLink, &'static str> {
    let (b, pr) = super::rows::ref_of(&app.lanes.refs, sel).ok_or("That branch is gone")?;
    let repo = b
        .repo
        .as_deref()
        .ok_or("The repository of this branch is not known")?;
    let link = match pr {
        Some(p) => neil_ui::PrLink::new(repo, p.pr.number).map(neil_ui::BrowserLink::Pr),
        None => neil_ui::model::CompareLink::new(repo, &b.name).map(neil_ui::BrowserLink::Compare),
    };
    link.ok_or("No GitHub page for this branch")
}

/// `o` / Enter on a branch or PR row.
pub fn start_ref(app: &mut App, sel: ASel, fx: &mut Fx) {
    match ref_link(app, sel) {
        Ok(l) => launch(app, l, fx),
        Err(e) => toast(app, Kind::Warning, e),
    }
}

fn launch(app: &mut App, link: neil_ui::BrowserLink, fx: &mut Fx) {
    let f = (app.lanes.opener.as_ref().map(|o| o.0.clone()))
        .or_else(|| app.jobs.as_ref().map(|j| j.handle().open.clone()));
    let url = link.url();
    let Some(f) = f else {
        return done(
            app,
            &url,
            Err("opening links is not available here".into()),
            fx,
        );
    };
    let work = move || (f)(&link, None);
    match app.jobs.clone() {
        Some(j) => j.blocking(move |_| Some(Root::Lanes(Msg::Opened(url, work())))),
        None => done(app, &url, work(), fx),
    }
}

/// The opener's answer: a toast with the URL; a failure copies the URL to the clipboard.
pub fn done(app: &mut App, url: &str, r: Result<(), String>, fx: &mut Fx) {
    match r {
        Ok(()) => toast(app, Kind::Success, &format!("Opened {url}")),
        // The configured browser failed, the system one showed the page.
        Err(e) if neil_core::browser::fell_back(&e) => {
            toast(app, Kind::Warning, &format!("Opened {url} · {e}"))
        }
        Err(e) => {
            fx.emit.extend(crate::term::select::osc52(url));
            toast(
                app,
                Kind::Warning,
                &format!("Copied {url} · not opened: {e}"),
            );
        }
    }
}

/// The argv of the OS default opener, for a platform (see `neil_core::browser`).
pub fn opener_argv(os: neil_core::browser::Os, url: &str) -> Result<(String, Vec<String>), String> {
    neil_core::browser::build_argv(&neil_core::browser::default_argv_for(os), url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::browser::Os;

    #[test]
    fn url_is_the_code_page_of_the_session() {
        let l = neil_ui::ClaudeLink::session("session_01AbCdEfGhIj").unwrap();
        assert_eq!(l.url(), "https://claude.ai/code/session_01AbCdEfGhIj");
        assert!(neil_ui::ClaudeLink::session("../etc").is_none());
        assert!(neil_ui::ClaudeLink::session("c1").is_none());
    }

    #[test]
    fn opener_is_chosen_by_platform() {
        let u = "https://claude.ai/code/session_01AbCdEfGhIj";
        assert_eq!(opener_argv(Os::Unix, u).unwrap().0, "xdg-open");
        assert_eq!(opener_argv(Os::Mac, u).unwrap().0, "open");
        let (p, a) = opener_argv(Os::Windows, u).unwrap();
        assert_eq!(
            (p.as_str(), a[0].as_str()),
            ("rundll32", "url.dll,FileProtocolHandler")
        );
        assert_eq!(a.last().map(String::as_str), Some(u));
        assert!(opener_argv(Os::Unix, "file:///x").is_err());
    }
}
