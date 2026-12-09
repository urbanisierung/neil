//! Setup and safe mode hosted on the stage (stage-spec §17 rows 7 and 8; PLAN task 15.5).
mod common;
use neil_core::onboard::{
    State,
    status::{Checklist, Item, ItemState, Need, Page},
};
use neil_ui::{
    UiState,
    model::SetupInfo,
    stage::{
        clear::{ClearWhy, clear_screen},
        reach::SourceAsOf,
    },
};

const NOW: i64 = 1_000_000;

fn item(id: &str, page: Page, need: Need, state: ItemState) -> Item {
    Item {
        id: id.into(),
        page,
        need,
        state,
        title: id.into(),
        detail: String::new(),
        fix: None,
    }
}

fn first_run() -> UiState {
    let mut st = UiState {
        setup: Some(SetupInfo {
            state: State::default(),
            detected: Default::default(),
            dismissed: false,
            hidden: false,
            checklist: Some(Checklist {
                items: vec![
                    item(
                        "agent.claude",
                        Page::Agents,
                        Need::Required,
                        ItemState::Missing,
                    ),
                    item(
                        "repos.any",
                        Page::Repos,
                        Need::Optional,
                        ItemState::Optional,
                    ),
                ],
            }),
        }),
        ..Default::default()
    };
    st.source_as_of = SourceAsOf {
        cloud: Some(NOW - 5),
        github: Some(NOW - 5),
    };
    st
}

#[test]
fn no_sessions_lists_the_setup_checklist() {
    let st = first_run();
    let vm = clear_screen(&st, NOW).expect("clear");
    assert_eq!(vm.why, ClearWhy::NoSessions);
    assert_eq!(vm.text, "No sessions yet.");
    let pages: Vec<Page> = vm.setup.iter().map(|r| r.page).collect();
    assert!(pages.contains(&Page::Agents), "{pages:?}");
    assert!(vm.setup.iter().all(|r| !r.status.is_empty()));
    let keys: Vec<&str> = vm.start.iter().map(|c| c.cap.as_str()).collect();
    assert_eq!(keys, ["Ctrl+K", "Ctrl+,"]);
}

#[test]
fn checklist_is_the_classic_one_and_goes_when_dismissed() {
    let mut st = first_run();
    let vm = clear_screen(&st, NOW).unwrap();
    assert_eq!(
        Some(vm.setup.to_vec()),
        neil_ui::setup::rail_checklist(st.setup.as_ref().unwrap())
    );
    st.setup.as_mut().unwrap().dismissed = true;
    assert!(clear_screen(&st, NOW).unwrap().setup.is_empty());
}

#[test]
fn the_checklist_is_for_row_7_only() {
    let mut st = first_run();
    st.stage.queue = std::sync::Arc::new(neil_ui::stage::queue::Queue {
        all: neil_ui::stage::queue::Counts {
            sessions: 4,
            ..Default::default()
        },
        ..Default::default()
    });
    let vm = clear_screen(&st, NOW).unwrap();
    assert_eq!(vm.text, "Nothing needs you.");
    assert!(vm.setup.is_empty());
}

/// B40: a first start on built-in defaults (the plan never seen) lists the checklist even
/// when nothing is missing, so setup is in sight from the start; once the plan was seen
/// and nothing is left it goes.
#[test]
fn a_first_start_with_nothing_missing_still_lists_the_checklist() {
    let mut st = first_run();
    let info = st.setup.as_mut().unwrap();
    for i in info.checklist.as_mut().unwrap().items.iter_mut() {
        i.state = ItemState::Done;
    }
    assert_eq!(info.left(), 0);
    let vm = clear_screen(&st, NOW).unwrap();
    assert!(!vm.setup.is_empty(), "no checklist on a first start");
    st.setup.as_mut().unwrap().state.seen_plan = true;
    assert!(clear_screen(&st, NOW).unwrap().setup.is_empty());
    // Hidden (`NEIL_NO_SETUP`) wins.
    let mut st = first_run();
    st.setup.as_mut().unwrap().hidden = true;
    assert!(clear_screen(&st, NOW).unwrap().setup.is_empty());
}
