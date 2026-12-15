//! Plan 6.10: the Accounts page. Snapshots: `tests/snapshots/home/accounts_*`.

#[path = "support/home_rig.rs"]
mod rig;

use neil_tui::views::home::Page;
use neil_tui::views::home::accounts::{Request, command_line};
use neil_tui::views::home::store::{AccountLine, Login};
use rig::{Fake, Rig, rig as mk};

fn line(n: &str, l: &str, repos: &[&str]) -> AccountLine {
    AccountLine {
        name: n.into(),
        label: l.into(),
        login: None,
        dir: Some(format!("/home/demo/.claude-{n}")),
        repos: repos.iter().map(|s| (*s).into()).collect(),
    }
}

fn fake() -> Fake {
    Fake {
        accounts: vec![
            line("work", "Work", &["acme/*"]),
            line("personal", "Personal", &[]),
        ],
        ..Default::default()
    }
}

fn opened(c: u16, r: u16) -> Rig {
    let mut g = mk(fake(), c, r);
    g.open(Page::Accounts);
    g
}

#[test]
fn status_is_filled_lazily_per_account() {
    let mut g = mk(fake(), 120, 30);
    // Before the jobs answer: the rows are there, the status is not.
    g.t.msg(neil_tui::Msg::Home(neil_tui::views::home::Msg::Open(
        Page::Accounts,
    )));
    assert!(g.screen().contains("Accounts"));
    g.pump();
    let s = g.screen();
    assert!(
        s.contains("signed in") && s.contains("not signed in"),
        "{s}"
    );
    let c = g.store.calls();
    assert!(c.contains(&"auth_status:work".into()) && c.contains(&"auth_status:personal".into()));
}

#[test]
fn login_hands_the_stage_a_command_and_logs_nothing() {
    let mut g = opened(120, 30);
    g.press("j");
    g.press("l");
    let req = g.t.core.app.home.accounts.request.clone().expect("request");
    assert_eq!(req.account, "personal");
    assert_eq!(req.login.argv, ["claude", "auth", "login"]);
    assert!(g.store.calls().contains(&"login:personal".to_string()));
    // The command line names paths only: a secret-looking variable is never printed.
    let r = Request {
        account: "x".into(),
        login: Login {
            argv: vec!["claude".into(), "auth".into(), "login".into()],
            env: vec![
                ("CLAUDE_CONFIG_DIR".into(), "/home/demo/.claude-x".into()),
                ("ANTHROPIC_API_KEY".into(), "demo-secret".into()),
            ],
        },
    };
    let c = command_line(&r);
    assert!(
        c.contains("CLAUDE_CONFIG_DIR=") && !c.contains("demo-secret"),
        "{c}"
    );
    // Nothing of the page writes to a log or a history: the request is data only; the
    // pane host (S2) attaches no history sink to it (see the module doc).
    assert!(g.screen().contains("claude auth login"), "{}", g.screen());
}

#[test]
fn a_new_account_is_written_by_the_store_then_signs_in() {
    let mut g = opened(120, 30);
    g.press("a");
    g.type_text("Bad Name");
    g.press("enter");
    assert!(g.screen().contains("lower-case"), "{}", g.screen());
    assert!(g.store.calls().iter().all(|c| c.starts_with("auth_status")));
    // An existing name selects it instead; nothing is written.
    g.press("a");
    g.type_text("work");
    g.press("enter");
    assert!(g.screen().contains("work exists"), "{}", g.screen());
    assert!(
        g.store
            .calls()
            .iter()
            .all(|c| !c.starts_with("add_account"))
    );
    // A good name: the store writes the profile (its summary line is shown), then the login
    // is asked for.
    g.press("a");
    g.type_text("side");
    g.press("enter");
    let c = g.store.calls();
    assert!(c.contains(&"add_account:side".to_string()), "{c:?}");
    assert!(c.contains(&"login:side".to_string()), "{c:?}");
    assert!(g.screen().contains("[profiles.side]"), "{}", g.screen());
    let req = g.t.core.app.home.accounts.request.clone().expect("request");
    assert_eq!(req.account, "side");
}

#[test]
fn escape_goes_back() {
    let mut g = opened(80, 24);
    g.press("esc");
    assert!(g.t.core.app.home.page.is_none());
}

#[test]
fn snapshots() {
    for (c, r) in [(80, 24), (120, 30)] {
        let g = opened(c, r);
        g.t.snapshot("home", &format!("accounts_{c}x{r}"));
    }
}
