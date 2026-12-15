//! Regression: while the menu (Ctrl+K) or another reducer field is open, every printable key
//! types into it (j/k/digits/q included) and the arrows move its list, whatever page is
//! under it. Root cause: a focused widget under the layer (the left column, a lens list)
//! took `j`/`k`/arrows before the layer saw them; the lens pages also never opened it.

use neil_tui::Msg;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::input::Proto;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::lens;
use neil_ui::stage::LensId;
use neil_ui::stage::menu::menu;

fn shell() -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(20)), 120, 40)
}

fn find(t: &TestLoop<App>) -> String {
    menu(&t.core.app.host.st).map_or_else(String::new, |m| m.find.as_str().to_string())
}

fn row(t: &TestLoop<App>) -> Option<usize> {
    menu(&t.core.app.host.st).and_then(|m| m.row)
}

const PAGES: [Option<LensId>; 11] = [
    None,
    Some(LensId::Queue),
    Some(LensId::Sessions),
    Some(LensId::PullRequests),
    Some(LensId::Workflows),
    Some(LensId::Feed),
    Some(LensId::Ledger),
    Some(LensId::Diary),
    Some(LensId::Artifacts),
    Some(LensId::Notices),
    Some(LensId::AllowRules),
];

#[test]
fn menu_takes_every_printable_key_on_every_page() {
    for proto in [Proto::Kitty, Proto::Legacy] {
        for page in PAGES {
            let mut t = shell();
            t.proto = proto;
            if let Some(l) = page {
                t.msg(Msg::Lens(lens::Msg::Open(l)));
            }
            t.press("ctrl+k");
            t.type_text("jk1q8gGhlxz");
            assert_eq!(find(&t), "jk1q8gGhlxz", "{page:?} {proto:?}");
        }
    }
}

#[test]
fn menu_arrows_and_pages_move_the_selection_everywhere() {
    for page in PAGES {
        let mut t = shell();
        if let Some(l) = page {
            t.msg(Msg::Lens(lens::Msg::Open(l)));
        }
        t.press("ctrl+k").type_text("pi");
        assert_eq!(row(&t), None, "{page:?}");
        t.press("down");
        assert_eq!(row(&t), Some(0), "{page:?}");
        t.press("down").press("down");
        assert_eq!(row(&t), Some(2), "{page:?}");
        t.press("up");
        assert_eq!(row(&t), Some(1), "{page:?}");
        t.press("pagedown");
        let last = menu(&t.core.app.host.st).unwrap().hits.len() - 1;
        assert_eq!(row(&t), Some(last.min(9)), "{page:?}");
        t.press("pageup");
        assert_eq!(row(&t), Some(last.min(9).saturating_sub(8)), "{page:?}");
        // Enter acts on the chosen row and closes; Esc closes without acting.
        t.press("esc");
        assert!(menu(&t.core.app.host.st).is_none(), "{page:?}");
    }
}

#[test]
fn lens_find_field_takes_every_key() {
    for l in [LensId::Queue, LensId::Sessions, LensId::PullRequests] {
        let mut t = shell();
        t.msg(Msg::Lens(lens::Msg::Open(l)));
        t.press("/").type_text("jkq1");
        assert!(t.render().contains("jkq1"), "{l:?}");
    }
}
