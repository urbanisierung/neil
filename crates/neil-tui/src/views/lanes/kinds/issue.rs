//! A GitHub issue (`a i`, mark `⊙`, docs/design/tui/12-activities-r2.md S1): read through
//! `gh` by the generic poll, never "needs you" (P2). `s` opens the brief form (`brief.rs`):
//! the session it starts files under the issue, so issue → session → branch → PR is one
//! tree and the row tallies its sessions. A new comment marks the row `•` until its
//! Details are seen.

use super::super::open::Target;
use super::super::{Msg, Op, local};
use super::poll::{PollReq, Polled};
use super::{AddRow, Flow, KindView, brief};
use crate::ui::{Node, Role, text};
use crate::views::home::store::Store;
use crate::views::status::{self, Badge};
use crate::{App, Msg as Root};
use neil_core::plan::Step;
use neil_core::project::ProjectId;
use neil_storage::ActivityRow;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub struct Issue;

pub static VIEW: Issue = Issue;

/// The stored kind string (`Step::AddItem.item`).
pub const ITEM: &str = "issue";

/// What Details say while the row has no state: what to run.
pub const NOT_READ: &str = "not read yet (needs the gh CLI, signed in: gh auth login)";

/// The fact the comment count is stored under (the unread mark compares it).
const COMMENTS: &str = "comments";
/// Body lines are stored as facts of this label (Details print them under the facts).
const BODY: &str = "body";

/// `owner/name#12` -> its parts.
pub fn split(key: &str) -> Option<(&str, u64)> {
    super::pr::split(key)
}

/// `owner/name#12` typed in full -> the repository (lower case) and the number.
pub fn typed(t: &str) -> Option<(String, u64)> {
    let (r, n) = t.trim().rsplit_once('#')?;
    let number: u64 = n.trim().parse().ok().filter(|n| *n > 0)?;
    let r = r.trim().to_ascii_lowercase();
    (neil_core::project::valid_repo_pattern(&r) && !r.contains('*')).then_some((r, number))
}

/// The step that adds issue `owner/name#12` to `project`; `title` is the issue's title
/// when known (the row shows the key otherwise).
pub fn op(project: ProjectId, key: &str, title: &str) -> Result<Op, String> {
    let (repo, n) = typed(key).ok_or("Write it as owner/name#12")?;
    let key = format!("{repo}#{n}");
    let title = match title.trim() {
        "" => key.clone(),
        t => format!("#{n} {t}"),
    };
    Ok(Op::Add(
        project,
        Step::AddItem {
            item: ITEM.into(),
            key,
            title,
            repo: Some(repo),
            spec: None,
        },
    ))
}

fn read(s: &dyn Store, x: &ActivityRow) -> Polled {
    Polled::Item(split(&x.key).and_then(|(r, n)| s.issue_state(r, n)))
}

/// The brief of the issue a form was opened for (on a job).
fn load(s: &dyn Store, key: &str) -> Result<String, String> {
    let (r, n) = split(key).ok_or("This issue has no address Neil can read")?;
    s.issue_brief(r, n)
}

fn comments(app: &App, x: &ActivityRow) -> Option<String> {
    let st = super::state(app, x)?;
    (st.facts.iter())
        .find(|(k, _)| k == COMMENTS)
        .map(|(_, v)| v.clone())
}

/// A comment arrived since the user last looked. The first count seen is the baseline.
pub fn unread(app: &App, x: &ActivityRow) -> bool {
    let Some(now) = comments(app, x) else {
        return false;
    };
    let mut seen = app.lanes.poll.seen.borrow_mut();
    let was = seen.entry(x.id).or_insert_with(|| now.clone());
    let n = |v: &str| v.parse::<u64>().unwrap_or(0);
    n(&now) > n(was)
}

/// The sessions filed under row `x`.
fn sessions<'a>(app: &'a App, x: &ActivityRow) -> impl Iterator<Item = &'a ActivityRow> {
    let id = x.id;
    (app.home.snap.acts.iter()).filter(move |c| c.parent_id == Some(id) && c.kind.is_session())
}

/// The words of a stored fact's label in Details (`None`: not a fact line).
fn label(k: &str) -> Option<&'static str> {
    Some(match k {
        "labels" => "Labels",
        "assignees" => "Assignees",
        "linked PRs" => "Linked PRs",
        COMMENTS => "Comments",
        _ => return None,
    })
}

impl KindView for Issue {
    fn role(&self) -> Role {
        Role::Info
    }

    fn badge(&self, app: &App, x: &ActivityRow) -> Badge {
        let mut b = match super::state(app, x) {
            // Never "needs you" (P2): the flag of the state is ignored.
            Some(st) => {
                let mut b = status::item(st, false);
                (b.facts)
                    .extend((st.facts.iter()).filter_map(|(k, v)| Some((label(k)?, v.clone()))));
                b
            }
            None => status::item_unknown(NOT_READ),
        };
        if unread(app, x) {
            b.cells.push(status::UNREAD);
        }
        let kids: Vec<Badge> = sessions(app, x)
            .map(|c| super::view_of(c.kind).badge(app, c))
            .collect();
        let tally = super::super::rows::tally(&kids);
        if !tally.is_empty() {
            b.cells
                .push((" ", crate::ui::theme::Tone::Role(Role::Muted)));
            b.cells.extend(tally);
        }
        b
    }

    fn details(&self, app: &App, x: &ActivityRow, out: &mut Vec<Node<Root>>) {
        // Seen: the unread mark clears.
        if let Some(c) = comments(app, x) {
            app.lanes.poll.seen.borrow_mut().insert(x.id, c);
        }
        let muted =
            |t: String| -> Node<Root> { text(t).class("text-muted truncate shrink-0").into() };
        if let Some(st) = super::state(app, x) {
            let body: Vec<&String> = (st.facts.iter())
                .filter(|(k, _)| k == BODY)
                .map(|(_, v)| v)
                .collect();
            if !body.is_empty() {
                out.push(text(String::new()).class("h-1 shrink-0").into());
                out.extend(body.into_iter().map(|l| muted(format!("│ {l}"))));
            }
        }
        out.push(text(String::new()).class("h-1 shrink-0").into());
        out.push(muted(
            "s starts a session from it (brief shown first) · o opens it on GitHub".into(),
        ));
    }

    fn target(&self, _app: &App, x: &ActivityRow) -> Result<Target, &'static str> {
        Ok(
            match split(&x.key).and_then(|(r, n)| neil_ui::IssueLink::new(r, n)) {
                Some(l) => Target::Link(neil_ui::BrowserLink::Issue(l)),
                None => Target::Nothing("This issue has no address Neil can open"),
            },
        )
    }

    fn open_label(&self) -> &'static str {
        "Open on GitHub"
    }

    fn keys(&self) -> &'static [(&'static str, &'static str)] {
        neil_ui::stage::keys::lanes::ISSUE
    }

    fn key(&self, _app: &App, x: &ActivityRow, k: &KeyEvent) -> Option<Root> {
        if k.code != KeyCode::Char('s')
            || k.modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        start_msg(x)
    }

    fn adds(&self) -> &'static [AddRow] {
        &[AddRow {
            letter: 'i',
            label: "Add an issue",
            mark: ("+", Role::Accent),
            flow: Flow::Open(|app, p, fx| local::update(app, local::Msg::OpenIssue(p), fx)),
        }]
    }

    fn add_op(
        &self,
        project: ProjectId,
        _letter: char,
        text: &str,
        _repo: Option<String>,
    ) -> Result<Op, String> {
        op(project, text, "")
    }

    fn poll(&self, app: &App, x: &ActivityRow) -> Option<PollReq> {
        split(&x.key)?;
        Some(PollReq {
            fast: super::poll::running(app, x),
            ..PollReq::new(read)
        })
    }
}

/// The lanes message that opens the brief form (tests and the menu).
pub fn start_msg(x: &ActivityRow) -> Option<Root> {
    let project = x.project_id?;
    Some(Root::Lanes(Msg::Brief(brief::Msg::Open(brief::Req {
        parent: x.id,
        project,
        title: x.title.clone(),
        key: x.key.clone(),
        load: Some(load),
    }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_issue_needs_owner_name_and_number() {
        assert_eq!(
            typed(" Acme/Widgets#12 "),
            Some(("acme/widgets".into(), 12))
        );
        assert_eq!(typed("acme/widgets#0"), None);
        assert_eq!(typed("acme/*#3"), None);
        assert_eq!(typed("widgets#3"), None);
        assert_eq!(typed("acme/widgets"), None);
    }

    #[test]
    fn the_op_is_an_item_of_the_issue_kind() {
        let Ok(Op::Add(
            7,
            Step::AddItem {
                item,
                key,
                title,
                repo,
                spec,
            },
        )) = op(7, "acme/widgets#12", "Login times out")
        else {
            panic!("an add_item step")
        };
        assert_eq!(item, ITEM);
        assert_eq!(key, "acme/widgets#12");
        assert_eq!(title, "#12 Login times out");
        assert_eq!(repo.as_deref(), Some("acme/widgets"));
        assert!(spec.is_none());
        assert_eq!(
            neil_core::kind::ActivityKind::parse(ITEM),
            Some(neil_core::kind::ActivityKind::Issue)
        );
    }
}
