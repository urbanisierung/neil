//! A kind that exists only in tests: proves a new kind is one `KindSpec` row and one file
//! of [`KindView`] defaults, and that the generic parts (badge, poll, nesting, tokens) work
//! for a kind they never heard of.

use super::poll::{PollReq, Polled};
use super::{AddRow, Flow, KindView};
use crate::App;
use crate::ui::Role;
use crate::views::home::store::Store;
use neil_core::kind::{ActivityKind, ItemState, KindSpec, Origin, State};
use neil_storage::ActivityRow;

/// The row a lane would append to `KINDS` (here borrowed on an existing variant).
pub const SPEC: KindSpec = KindSpec {
    kind: ActivityKind::Slack,
    stored: "stub",
    label: "stub item",
    mark: '⊡',
    icon: "🧪",
    add: Some('x'),
    origin: Origin::Direct,
    polled: true,
    can_need: false,
    parent_of_sessions: true,
    item: true,
};

pub struct Stub;

fn read(_s: &dyn Store, x: &ActivityRow) -> Polled {
    Polled::Item(Some(ItemState {
        state: State::Running,
        needs: true,
        text: format!("read {}", x.key),
        ..Default::default()
    }))
}

impl KindView for Stub {
    fn adds(&self) -> &'static [AddRow] {
        &[AddRow {
            letter: 'x',
            label: "Add a stub",
            mark: ("+", Role::Accent),
            flow: Flow::Field {
                label: "Key",
                preflight: false,
            },
        }]
    }

    fn poll(&self, app: &App, x: &ActivityRow) -> Option<PollReq> {
        Some(PollReq {
            fast: super::poll::running(app, x),
            ..PollReq::new(read)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i64, kind: ActivityKind, parent: Option<i64>) -> ActivityRow {
        ActivityRow {
            id,
            kind,
            key: format!("k{id}"),
            project_id: Some(1),
            parent_id: parent,
            title: format!("a{id}"),
            repo: None,
            account: None,
            ord: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn one_row_and_one_file_make_a_kind() {
        assert!(neil_core::kind::add_item_allowed(&SPEC));
        let v = Stub;
        assert_eq!(v.adds()[0].letter, SPEC.add.unwrap());
        // Defaults: no pane, nothing opens, no keys.
        let app = App::with_fleet(crate::app::Fleet::demo(0));
        let x = row(1, ActivityKind::Slack, None);
        assert!(v.pane(&app, &x).is_none());
        assert!(v.keys().is_empty());
        assert!(matches!(
            v.target(&app, &x),
            Ok(super::super::super::open::Target::Nothing(_))
        ));
        let r = v.poll(&app, &x).unwrap();
        assert!(!r.fast);
        let Polled::Item(Some(st)) = (r.read)(&neil_storage::Db::open_in_memory().unwrap(), &x)
        else {
            panic!("an item read")
        };
        assert_eq!(st.state, State::Running);
        // `can_need: false`: the state's flag never reaches the badge.
        let b = crate::views::status::item(&st, st.needs && SPEC.can_need);
        assert!(!b.needs);
        assert_eq!(b.glyphs(), " ◔");
    }

    #[test]
    fn nesting_needs_a_session_under_a_parent_kind() {
        let p = row(1, ActivityKind::WatchPr, None);
        let s = row(2, ActivityKind::Local, None);
        // No kind of today files sessions under it.
        assert!(!super::super::can_nest(&p, &s));
        const { assert!(SPEC.parent_of_sessions) };
    }
}
