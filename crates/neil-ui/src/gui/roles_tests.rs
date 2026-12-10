//! The accessibility tree of the stage (stage-spec §16, PLAN 16.4): each state is drawn by a
//! headless `blitz-dom` document, the tree is built by `build_accessibility_tree` (the one
//! the shell hands to the platform), and every row of the §16 table is read back from it.
//! Roles and labels only; the words are made in `crate::stage` and have their own tests.
use super::{
    lens::{LensPane, tests::page},
    menu::Menu,
    stage::{ActionRow, Line, Pane},
    stage_clear::IntroCard,
    strip::Strip,
};
use crate::{
    Action, KeyChord,
    rail::Mark,
    stage::{
        NoticeVm,
        answer::Layer,
        lens::LensConfirm,
        line::line_of,
        menu::{Menu as MenuVm, MenuRow, Target},
        pane::tests::{World, YES_NO},
        watch_pane::{StripTone, StripVm},
    },
};
use dioxus::prelude::*;
use dioxus_native::{DioxusDocument, DocumentConfig};
use std::collections::HashMap;

/// One node of the tree, in the words of the table.
#[derive(Debug, Clone)]
struct A {
    role: String,
    label: String,
    expanded: Option<bool>,
    selected: Option<bool>,
    disabled: bool,
}

/// The tree in reading order (the order of the DOM: parents first, children left to right).
fn tree(app: fn() -> Element) -> Vec<A> {
    let mut doc = DioxusDocument::new(VirtualDom::new(app), DocumentConfig::default());
    doc.initial_build();
    let update = doc.inner.borrow().build_accessibility_tree();
    let root = update.tree.as_ref().expect("a tree").root;
    let by_id: HashMap<_, _> = update.nodes.iter().map(|(id, n)| (id.0, n)).collect();
    let mut out = vec![];
    let mut todo = vec![root.0];
    while let Some(id) = todo.pop() {
        let n = by_id[&id];
        out.push(A {
            role: format!("{:?}", n.role()),
            label: n.label().unwrap_or_default().to_string(),
            expanded: n.is_expanded(),
            selected: n.is_selected(),
            disabled: n.is_disabled(),
        });
        todo.extend(n.children().iter().rev().map(|c| c.0));
    }
    out
}

fn find<'a>(t: &'a [A], role: &str, label: &str) -> &'a A {
    t.iter()
        .find(|a| a.role == role && a.label.contains(label))
        .unwrap_or_else(|| panic!("no {role} labelled {label:?} in {t:#?}"))
}

fn at(t: &[A], role: &str, label: &str) -> usize {
    t.iter()
        .position(|a| a.role == role && a.label.contains(label))
        .unwrap_or_else(|| panic!("no {role} labelled {label:?}"))
}

thread_local! {
    static PANE: std::cell::RefCell<Option<World>> = const { std::cell::RefCell::new(None) };
}

fn noop() -> EventHandler<KeyChord> {
    EventHandler::new(|_| {})
}

/// Triage with a hosted ask: the Line, the pane with its decision, the notice, the action row.
#[component]
fn Triage() -> Element {
    let w = PANE.with_borrow(|w| w.as_ref().map(|w| (line_of(&w.st), w.vm())));
    let (line, vm) = w.expect("a world");
    let notice = NoticeVm {
        lead: "opened".into(),
        subject: "Typed error codes".into(),
        text: "on claude.ai".into(),
        cap: Some(("Ctrl+Z", "put back")),
    };
    rsx! {
        div { id: "host",
            Line { vm: line, onaction: |_: Action| {} }
            Pane { vm, notice: Some(notice), onchip: noop() }
        }
    }
}

fn world(confirm: bool, dot: bool) {
    let mut w = World::asks(&[YES_NO]);
    if confirm {
        w.pane().input.confirm = Some(crate::stage::Confirm::Archive);
    }
    if dot {
        w.st.stage_vm.layer = Some(Layer::DotList);
        w.st.stage_vm.dot_row = Some(1);
    }
    PANE.set(Some(w));
}

#[component]
fn Lens() -> Element {
    rsx! { div { id: "host", LensPane { vm: LENS.with_borrow(Clone::clone), onevent: |_| {} } } }
}

thread_local! {
    static LENS: std::cell::RefCell<crate::stage::lens::LensVm> = std::cell::RefCell::new(Default::default());
    static MENU: std::cell::RefCell<Option<MenuVm>> = const { std::cell::RefCell::new(None) };
    static STRIP: std::cell::RefCell<Option<StripVm>> = const { std::cell::RefCell::new(None) };
}

#[component]
fn MenuHost() -> Element {
    let m = MENU.with_borrow(Clone::clone).expect("a menu");
    rsx! { div { id: "host", Menu { menu: m, band: None } } }
}

#[component]
fn StripHost() -> Element {
    let s = STRIP.with_borrow(Clone::clone).expect("a strip");
    rsx! { div { id: "host", Strip { s, onchip: noop() } } }
}

#[component]
fn Intro() -> Element {
    let st = crate::model::UiState {
        stage_vm: crate::stage::StageVm {
            intro: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let vm = crate::stage::clear::intro_vm(&st).expect("due");
    rsx! { div { id: "host", IntroCard { vm, onclose: |_| {} } } }
}

#[component]
fn Row() -> Element {
    let w = PANE.with_borrow(|w| w.as_ref().map(|w| w.vm().actions));
    rsx! { div { id: "host", ActionRow { row: w.expect("a world"), onchip: noop() } } }
}

/// §16, every row of the table, read from the accessibility tree.
#[test]
fn stage_roles_and_labels_follow_section_16() {
    // -- Triage, a hosted ask: Line, Pane, Notice, decision options, chips, reading order.
    world(false, false);
    let t = tree(Triage);
    let line = at(&t, "Status", "waiting");
    assert!(
        t[line].label.starts_with("Triage. 1 waiting"),
        "{}",
        t[line].label
    );
    assert!(t[line].label.ends_with('.'));
    let pane = at(&t, "Region", "title of a");
    let option = at(&t, "ListBoxOption", "");
    let toolbar = at(&t, "Toolbar", "actions");
    assert!(
        line < pane && pane < option && option < toolbar,
        "reading order: Line, pane, decision, action row"
    );
    let notice = find(&t, "Status", "opened Typed error codes on claude.ai");
    assert_eq!(notice.role, "Status");
    assert!(find(&t, "Button", "Ctrl+Z, put back").label == "Ctrl+Z, put back");
    // The decision's options carry `aria-selected` (the one the person did not pick: false).
    assert!(
        t.iter()
            .filter(|a| a.role == "ListBoxOption")
            .all(|a| a.selected == Some(false))
    );
    // A chip is `button` "key, action"; the dim one has `aria-disabled`.
    let chips: Vec<&A> = t[toolbar..].iter().filter(|a| a.role == "Button").collect();
    assert!(
        chips.len() > 4 && chips.iter().all(|c| c.label.contains(", ")),
        "{chips:#?}"
    );
    // B26 (§18): a chip is drawn only when its key acts. Nothing is chosen, so no
    // `Enter send` chip, and no chip is dim.
    assert!(
        !chips.iter().any(|c| c.label.ends_with(", send")),
        "nothing is chosen: no `Enter send` chip"
    );
    assert!(chips.iter().all(|c| !c.disabled));

    // -- A confirm is a dialog.
    world(true, false);
    let t = tree(Triage);
    assert_eq!(find(&t, "Dialog", "confirm").role, "Dialog");

    // -- The `.` list is a menu of menuitems.
    world(false, true);
    let t = tree(Triage);
    let menu = at(&t, "Menu", "all actions");
    assert!(
        t[menu + 1..]
            .iter()
            .filter(|a| a.role == "MenuItem")
            .count()
            > 3
    );

    // -- The action row alone.
    world(false, false);
    assert_eq!(find(&tree(Row), "Toolbar", "actions").role, "Toolbar");

    // -- The lens: list, filter, rows.
    let mut vm = page(2, 30);
    vm.confirm = Some(LensConfirm {
        text: "Archive 2 sessions?".into(),
        rows: vec!["Add the CSV import 9".into()],
        more: 0,
        caps: vec![],
        offer: false,
    });
    LENS.set(vm);
    let t = tree(Lens);
    let list = at(&t, "ListBox", "Sessions");
    let filter = at(&t, "TextInput", "Filter sessions");
    assert!(filter < list, "the head comes before the list");
    let rows: Vec<&A> = t[list..]
        .iter()
        .filter(|a| a.role == "ListBoxOption")
        .collect();
    assert!(rows.len() > 20);
    let marked = rows
        .iter()
        .find(|r| r.label.starts_with("Add the CSV import 9"))
        .expect("the marked row");
    assert!(marked.label.contains("marked"), "{}", marked.label);
    let title = rows
        .iter()
        .find(|r| r.label.starts_with("Add the CSV import 5"))
        .expect("a title row");
    assert_eq!(title.expanded, Some(false));
    assert_eq!(title.selected, Some(true));
    assert!(
        title.label.contains("12 sessions")
            && title.label.contains("3 moving")
            && title.label.contains("7 quiet"),
        "{}",
        title.label
    );
    let head = rows
        .iter()
        .find(|r| r.label.starts_with("acme/api"))
        .expect("a group head");
    assert_eq!(head.expanded, Some(true));
    assert!(head.label.contains("951 sessions"), "{}", head.label);
    let needs = rows
        .iter()
        .find(|r| r.label.starts_with("Rotate the auth tokens 0"))
        .expect("a needs-you row");
    assert!(
        needs.label.contains("asks a question"),
        "its reason: {}",
        needs.label
    );
    assert!(rows.iter().filter(|r| r.selected == Some(true)).count() == 1);
    assert_eq!(find(&t, "Dialog", "Archive 2 sessions?").role, "Dialog");

    // -- The menu.
    MENU.set(Some(MenuVm {
        find: crate::lineedit::LineEdit::new(false),
        row: Some(0),
        armed: false,
        entries: std::sync::Arc::new(
            (0..3)
                .map(|i| MenuRow {
                    label: format!("row {i}"),
                    detail: "session".into(),
                    chord: None,
                    target: Target::Command(&crate::stage::keys::act::NEW_SESSION),
                })
                .collect(),
        ),
        hits: vec![0, 1, 2],
        searches: 1,
        from_terminal: None,
    }));
    let mut m = MENU.take().unwrap();
    m.find.text = "row".into();
    m.find.cursor = 3;
    MENU.set(Some(m));
    let t = tree(MenuHost);
    let menu = at(&t, "Menu", "Menu");
    let items: Vec<&A> = t[menu..].iter().filter(|a| a.role == "MenuItem").collect();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].selected, Some(true));

    // -- The strip: `alert` for an ask, `status` otherwise; the title and the repository,
    // never a question.
    let ask = StripVm {
        tone: StripTone::Ask,
        boxed: Some("ask"),
        mark: Some(Mark::Blocked),
        title: "Typed error codes".into(),
        name: "Typed error codes".into(),
        repo: "acme/api".into(),
        text: "acme/api · 4m".into(),
        ..StripVm::default()
    };
    STRIP.set(Some(ask.clone()));
    let t = tree(StripHost);
    let a = find(&t, "Alert", "New ask");
    assert_eq!(a.label, "New ask: Typed error codes, acme/api");
    STRIP.set(Some(StripVm {
        tone: StripTone::Stuck,
        boxed: Some("stuck"),
        ..ask.clone()
    }));
    assert_eq!(find(&tree(StripHost), "Status", "Stuck:").role, "Status");
    STRIP.set(Some(StripVm {
        text: "nothing new since 14:02".into(),
        ..StripVm::default()
    }));
    assert_eq!(
        find(&tree(StripHost), "Status", "nothing new").role,
        "Status"
    );

    // -- The first-run card is a dialog.
    assert_eq!(
        find(&tree(Intro), "Dialog", "This is the Stage layout").role,
        "Dialog"
    );
}

#[component]
fn ClearFrame() -> Element {
    use crate::stage::clear::{
        ClearBlock, ClearBlockKind, ClearRow, ClearState, ClearVm, ClearWhy,
    };
    let row = |title: &str| ClearRow {
        mark: Some(crate::stage::line::FleetKind::Moving),
        lead: String::new(),
        title: title.into(),
        note: "api".into(),
        age: "2m".into(),
    };
    let block = |kind, rows| ClearBlock {
        kind,
        head: String::new(),
        rows,
        empty: "Nothing handled since Neil started.",
        chips: vec![],
    };
    let vm = ClearVm {
        state: ClearState::Clear,
        why: ClearWhy::Empty,
        text: "Nothing needs you.".into(),
        card: None,
        keys: vec!["Ctrl+K"],
        answer_keys_off: false,
        moving: 2,
        digest: vec![],
        moving_rows: vec![(crate::stage::line::FleetKind::Moving, 2)],
        start: vec![],
        setup: Box::default(),
        blocks: vec![
            block(
                ClearBlockKind::Moving,
                vec![
                    row("Paginate list endpoints"),
                    row("Add token expiry tests"),
                ],
            ),
            block(ClearBlockKind::Handled, vec![]),
        ],
    };
    rsx! {
        div { id: "host",
            super::stage_clear::StageClear { vm, notice: None, onchip: noop(), onpage: |_| {} }
        }
    }
}

/// C6: the frame under the clear card is a group per block, named by its cap, its rows a
/// list; a block with no row has its one line and no list item.
#[test]
fn the_clear_frame_blocks_are_named_groups_of_list_items() {
    let t = tree(ClearFrame);
    let moving = at(&t, "Group", "Moving now");
    let handled = at(&t, "Group", "Handled");
    assert!(moving < handled, "reading order: Moving now, then Handled");
    let items: Vec<usize> = (t.iter().enumerate())
        .filter(|(_, a)| a.role == "ListItem")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(items.len(), 2, "two session rows: {t:#?}");
    assert!(items.iter().all(|i| (moving..handled).contains(i)));
}
