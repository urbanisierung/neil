//! Regression: every printable character reaches every text input of the TUI.
//!
//! Global, lane and menu shortcuts (`x . ? q`, digits, `j k`, space, `/`, Shift characters)
//! must not eat a character while a text field has the focus. One table lists the inputs
//! (name, how to open it, how to read its value); the two tests loop over it, collect every
//! failure and report them all at the end.
#![allow(dead_code)]

#[path = "support/home_rig.rs"]
mod home_rig;
#[path = "support/stage.rs"]
mod stage;

use neil_tui::Msg;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::input::Input;
use neil_tui::rt::loop_::Program;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::lens;
use neil_ui::stage::LensId;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use stage::{hosted_asks, tui};

/// Every printable ASCII character in order, then a few that are not ASCII.
const ALL: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~äé€";
const PASTED: &str = "x.?q 1jk/äé€";

/// The characters a US keyboard types with Shift.
const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";

fn typed(c: char) -> KeyEvent {
    let shift = c.is_uppercase() || SHIFTED.contains(c);
    let m = if shift {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    KeyEvent::new(KeyCode::Char(c), m)
}

/// What a row reads back of its input.
enum Got {
    /// The exact value of the field.
    Exact(String),
    /// The input can only be read off the screen: the screen must contain the text.
    Screen(String),
    /// A masked field: only the number of characters is readable.
    Len(usize),
}

/// A running input under test.
trait Rig {
    fn key(&mut self, c: char);
    fn paste(&mut self, s: &str);
    fn read(&self) -> Got;
}

struct W<P: Program> {
    t: TestLoop<P>,
    read: fn(&TestLoop<P>) -> Got,
}

impl<P: Program> Rig for W<P> {
    fn key(&mut self, c: char) {
        self.t.input(Input::Key(typed(c)));
    }
    fn paste(&mut self, s: &str) {
        self.t.paste(s);
    }
    fn read(&self) -> Got {
        (self.read)(&self.t)
    }
}

fn rig<P: Program + 'static>(t: TestLoop<P>, read: fn(&TestLoop<P>) -> Got) -> Box<dyn Rig> {
    Box::new(W { t, read })
}

/// A wide terminal: nothing the rows type is truncated by the width.
const WIDE: (u16, u16) = (300, 50);

fn shell() -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(20)), WIDE.0, WIDE.1)
}

fn screen<P: Program>(t: &TestLoop<P>) -> String {
    t.render()
}

type Open = fn() -> Box<dyn Rig>;

/// One input of the table: how to open it, and how many characters it keeps at most.
struct Row {
    name: &'static str,
    open: Open,
    cap: usize,
    /// Characters the field never keeps because the key is a command of that step.
    drop: &'static str,
    /// Space marks while the field is empty: leading spaces are not kept.
    lead_marks: bool,
}

fn row(name: &'static str, open: Open) -> Row {
    Row {
        name,
        open,
        cap: usize::MAX,
        drop: "",
        lead_marks: false,
    }
}

impl Row {
    /// The field truncates what it takes to `n` characters (a `max_chars` of its own).
    fn cap(mut self, n: usize) -> Self {
        self.cap = n;
        self
    }

    /// The field is not a place for these characters: the key does something else there
    /// (Space marks the typed repository; no repository name has a space).
    fn drop(mut self, chars: &'static str) -> Self {
        self.drop = chars;
        self
    }

    /// Space marks the selected row while the filter is empty (a filter has no leading
    /// space); after text, Space types.
    fn lead_marks(mut self) -> Self {
        self.lead_marks = true;
        self
    }

    /// What the field must hold after `text` went in.
    fn want(&self, text: &str) -> String {
        let text = if self.lead_marks {
            text.trim_start_matches(' ')
        } else {
            text
        };
        (text.chars().filter(|c| !self.drop.contains(*c)))
            .take(self.cap)
            .collect()
    }
}

// ---------------------------------------------------------------- the rows: stage

fn menu_find(t: &TestLoop<App>) -> Got {
    Got::Exact(
        neil_ui::stage::menu::menu(&t.core.app.host.st)
            .map_or_else(String::new, |m| m.find.as_str().to_string()),
    )
}

fn menu_comma() -> Box<dyn Rig> {
    let mut t = shell();
    t.press(",");
    rig(t, menu_find)
}

fn menu_ctrl_k() -> Box<dyn Rig> {
    let mut t = shell();
    t.press("ctrl+k");
    rig(t, menu_find)
}

fn lens_filter(l: LensId) -> Box<dyn Rig> {
    let mut t = shell();
    t.msg(Msg::Lens(lens::Msg::Open(l)));
    t.press("/");
    // The filter field of the lens in focus (every lens has its own state).
    rig(t, |t| {
        let st = &t.core.app.host.st;
        let id = t.core.app.host.lens();
        Got::Exact(
            (st.stage_vm.lenses.iter())
                .find(|(i, _)| Some(*i) == id)
                .map_or_else(String::new, |(_, l)| l.filter.as_str().to_string()),
        )
    })
}

fn pane_reply(key: &str) -> Box<dyn Rig> {
    let (mut t, _) = tui(hosted_asks(), WIDE.0, WIDE.1);
    t.press(key);
    rig(t, |t| {
        Got::Exact(
            t.core
                .app
                .host
                .st
                .stage_vm
                .pane()
                .and_then(|p| p.input.field.as_ref())
                .map_or_else(String::new, |f| f.buf.as_str().to_string()),
        )
    })
}

const NOW: i64 = 1_700_000_000;

/// A demo session of acme/*: a local one, or a cloud one linked to claude.ai.
fn demo_view(id: &str, state: &str, cloud: bool) -> neil_board::SessionView {
    use neil_board::SessionView;
    use neil_core::{Light, Location};
    use neil_rules::SessionFacts;
    SessionView {
        facts: SessionFacts {
            id: id.parse().unwrap(),
            repo: Some("acme/api".into()),
            status: if cloud { "exited" } else { "running" }.into(),
            state: state.into(),
            light: if cloud { Light::Red } else { Light::Green },
            age_secs: if cloud { 7_200 } else { 60 },
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: format!("Demo task {id}"),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: cloud.then(|| "session_01Demo".into()),
        location: if cloud {
            Location::Cloud
        } else {
            Default::default()
        },
        agent: Default::default(),
        discovered: cloud,
        subagents: vec![],
        branch: None,
        status_child: false,
        last_change: NOW - if cloud { 7_200 } else { 60 },
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    }
}

/// An app whose host holds `views` (as `layers_menu.rs` builds it).
fn app_with(views: Vec<neil_board::SessionView>) -> App {
    use neil_core::config::load_str;
    use neil_tui::views::lens::host::Host;
    let mut a = App::with_fleet(Fleet::demo(5));
    let cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    a.host = Host::new(std::sync::Arc::new(cfg));
    a.host.feed_views(views, NOW);
    a
}

/// The Sessions lens over four demo sessions.
fn sessions_lens() -> TestLoop<App> {
    let views = (0..4)
        .map(|i| demo_view(&format!("s{i:05}"), "working", false))
        .collect();
    let mut t = TestLoop::new(app_with(views), WIDE.0, WIDE.1);
    t.press("alt+s");
    t
}

/// The watch pane of a cloud session that waits for an answer, with the reply field open
/// (`Shift+D`, then the attach confirm `Ctrl+Enter`, as `watched.rs` does).
fn watched_reply() -> Box<dyn Rig> {
    use neil_core::{Event, SessionId};
    use neil_tui::views::stage::{self, watched};
    use neil_ui::model::SessionDetail;
    let views = vec![
        demo_view("auth", "cloud_waiting", true),
        demo_view("dark", "cloud_waiting", true),
    ];
    let mut t = TestLoop::new(app_with(views), WIDE.0, WIDE.1);
    let id: SessionId = "auth".parse().unwrap();
    let w = |m| Msg::Stage(stage::Msg::Watched(m));
    t.press("alt+s");
    t.msg(w(watched::Msg::Open(id.clone())));
    let ev = |id: i64, kind: &str, data: serde_json::Value| Event {
        id,
        session_id: "auth".parse().unwrap(),
        ts: time::OffsetDateTime::from_unix_timestamp(NOW - 7_200).unwrap(),
        kind: kind.into(),
        data,
    };
    let detail = SessionDetail {
        events: vec![
            ev(1, "session.discovered", serde_json::json!({})),
            ev(
                2,
                "session.cloud_status",
                serde_json::json!({"state": "cloud_waiting", "detail": "", "recap": "Moved tokens.",
                    "pending_action": "", "last_message": "Drop the legacy token table?"}),
            ),
        ],
        now: NOW,
        ..Default::default()
    };
    t.msg(w(watched::Msg::Detail(id, std::sync::Arc::new(detail))));
    t.press("shift+d").press("ctrl+enter");
    rig(t, |t| {
        Got::Exact(
            t.core
                .app
                .watched
                .reply
                .as_ref()
                .map_or_else(|| "<no reply field>".into(), |r| r.text()),
        )
    })
}

fn group_title() -> Box<dyn Rig> {
    use neil_ui::stage::own_groups::Draft;
    let mut t = sessions_lens();
    t.press("shift+g").press("down").press("enter");
    rig(t, |t| {
        Got::Exact(match &t.core.app.host.st.stage_vm.group {
            Some(Draft::Name { edit, .. }) => edit.as_str().to_string(),
            other => format!("<group title field not open: {other:?}>"),
        })
    })
}

// ---------------------------------------------------------------- layers

fn caps_filter() -> Box<dyn Rig> {
    use neil_tui::rt::RtMsg;
    use neil_tui::views::layers::Layer;
    let mut t = shell();
    t.msg(Msg::Rt(RtMsg::OpenLayer(Layer::Capabilities)));
    t.press("/");
    rig(t, |t| {
        Got::Exact(t.core.app.lu.help.cap.ui.filter.as_str().to_string())
    })
}

/// The Config sync layer (09-config-sync) on a demo folder: its Pick or Create stage.
fn sync_input(keys: &[&str]) -> Box<dyn Rig> {
    use neil_tui::rt::RtMsg;
    use neil_tui::views::layers::Layer;
    let mut app = App::with_fleet(Fleet::demo(3));
    app.lu.sync.ops = neil_tui::views::layers::sync::Ops {
        dir: Some("/demo/.config/neil".into()),
        repos: std::sync::Arc::new(|| Ok(vec!["acme/widgets".into()])),
        ..Default::default()
    };
    let mut t = TestLoop::new(app, WIDE.0, WIDE.1);
    t.msg(Msg::Rt(RtMsg::OpenLayer(Layer::Sync)));
    for k in keys {
        t.press(k);
    }
    rig(t, |t| Got::Exact(t.core.app.lu.sync.input.text.clone()))
}

/// The new-session wizard on three demo repos (as `layers_wizard.rs` opens it).
fn wizard() -> TestLoop<App> {
    use neil_core::config::{ensure_spawn_wizard, load_str};
    use neil_tui::rt::RtMsg;
    use neil_tui::views::layers::Layer;
    let mut c = load_str(
        "[[repos]]\nslug = \"acme/api\"\n[[repos]]\nslug = \"acme/web\"\n[[repos]]\nslug = \"acme/docs\"\n",
    )
    .expect("demo config");
    ensure_spawn_wizard(&mut c);
    let mut app = App::with_fleet(Fleet::demo(20));
    app.lu.wizard.cfg = std::sync::Arc::new(c);
    let mut t = TestLoop::new(app, WIDE.0, WIDE.1);
    t.msg(Msg::Rt(RtMsg::OpenLayer(Layer::Wizard)));
    t
}

fn wizard_input(t: &TestLoop<App>) -> Got {
    Got::Exact(t.core.app.lu.wizard.input().to_string())
}

fn wizard_filter() -> Box<dyn Rig> {
    rig(wizard(), wizard_input)
}

fn wizard_prompt() -> Box<dyn Rig> {
    let mut t = wizard();
    t.type_text("we")
        .press("enter")
        .press("down")
        .press("enter");
    while t.core.app.lu.wizard.run().is_some_and(|r| r.step < 4) {
        t.press("enter");
    }
    rig(t, wizard_input)
}

// ---------------------------------------------------------------- dialogs

use neil_tui::views::dialogs::{Kind, Msg as D};

fn open_dialog(t: &mut TestLoop<App>, k: Kind) {
    t.msg(Msg::Dialog(D::Open(k)));
}

fn feedback() -> TestLoop<App> {
    use neil_runner::feedback::EnvFacts;
    use neil_ui::handle::{FeedbackDrafted, FeedbackHooks};
    use std::sync::Arc;
    let mut t = shell();
    t.core.app.dialogs.feedback.hooks = Some(FeedbackHooks {
        env: Arc::new(|| EnvFacts {
            neil_version: "0.0.0-demo".into(),
            features: vec!["tui".into()],
            os: "linux".into(),
            arch: "x86_64".into(),
            claude_version: Some("2.1.4".into()),
        }),
        open: Arc::new(|_: &str| Ok(())),
        draft: Arc::new(|_, _, _| FeedbackDrafted {
            title: String::new(),
            body: String::new(),
            note: String::new(),
        }),
        drafts: Arc::new(Vec::new),
        remove: Arc::new(|_| {}),
    });
    open_dialog(&mut t, Kind::Feedback);
    t
}

fn feedback_title() -> Box<dyn Rig> {
    rig(feedback(), |t| {
        Got::Exact(
            t.core
                .app
                .dialogs
                .feedback
                .ui
                .as_ref()
                .map_or_else(String::new, |u| u.title.clone()),
        )
    })
}

fn feedback_details() -> Box<dyn Rig> {
    let mut t = feedback();
    t.press("tab");
    rig(t, |t| {
        Got::Exact(
            t.core
                .app
                .dialogs
                .feedback
                .ui
                .as_ref()
                .map_or_else(String::new, |u| u.text.clone()),
        )
    })
}

fn slack() -> TestLoop<App> {
    use neil_ui::handle::SlackHooks;
    use neil_ui::slack_thread::SlackOutcome;
    use std::sync::Arc;
    let mut t = shell();
    t.core.app.dialogs.slack.hooks = Some(SlackHooks {
        post: Arc::new(|channel, _, _| SlackOutcome::Partial {
            channel,
            ts: "1700000000.000100".into(),
            error: "ratelimited (demo, nothing was sent)".into(),
        }),
        retry: Arc::new(|_, _, _| SlackOutcome::ThreadRetried),
    });
    open_dialog(&mut t, Kind::Slack);
    t
}

fn slack_channel() -> Box<dyn Rig> {
    rig(slack(), |t| {
        Got::Exact(
            t.core
                .app
                .dialogs
                .slack
                .ui
                .as_ref()
                .map_or_else(String::new, |u| u.channel.as_str().to_string()),
        )
    })
}

/// The root message (prefilled from the selected session, cleared first) and the thread reply.
fn slack_field(tabs: usize, clear: bool) -> Box<dyn Rig> {
    let mut t = slack();
    for _ in 0..tabs {
        t.press("tab");
    }
    if clear {
        t.press("ctrl+a").press("ctrl+k");
    }
    let read: fn(&TestLoop<App>) -> Got = if tabs == 1 {
        |t| {
            Got::Exact(
                t.core
                    .app
                    .dialogs
                    .slack
                    .ui
                    .as_ref()
                    .map_or_else(String::new, |u| u.root.as_str().to_string()),
            )
        }
    } else {
        |t| {
            Got::Exact(
                t.core
                    .app
                    .dialogs
                    .slack
                    .ui
                    .as_ref()
                    .map_or_else(String::new, |u| u.thread.as_str().to_string()),
            )
        }
    };
    rig(t, read)
}

fn attach_path() -> Box<dyn Rig> {
    let dir = std::env::temp_dir().join(format!("neil-tui-typing-attach-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let mut t = shell();
    t.core.app.dialogs.attach.data = Some(dir);
    open_dialog(&mut t, Kind::Attach);
    rig(t, |t| {
        Got::Exact(t.core.app.dialogs.attach.input.as_str().to_string())
    })
}

use neil_core::integrations::{Facts, Id, TestOutcome, assess_all, sort_worst_first};

/// The integrations hub on the demo facts, with the card of `open` shown.
fn hub_card(open: Id) -> TestLoop<App> {
    use neil_tui::views::dialogs::integrations::Hooks;
    use neil_ui::integrations::{CardData, SecretSlot};
    use std::sync::Arc;
    let mut reports = assess_all(&Facts::fixture_mixed());
    sort_worst_first(&mut reports);
    let mut t = shell();
    t.core.app.dialogs.integrations.hooks = Some(Hooks {
        reports: Arc::new(move || reports.clone()),
        card: Arc::new(|id| CardData {
            secrets: if id == Id::Slack {
                vec![SecretSlot {
                    name: "slack-user".into(),
                    label: "Slack token".into(),
                    storable: true,
                    keychain: true,
                    create_link: "https://api.slack.com/apps?new_app=1".into(),
                    ..Default::default()
                }]
            } else {
                vec![]
            },
            ..Default::default()
        }),
        test: Arc::new(|_, _| TestOutcome::ok(vec!["demo: reachable".into()])),
        save: Arc::new(|_, _| Ok("saved".into())),
        set_secret: Arc::new(|_, _, _| Ok("stored".into())),
        forget_secret: Arc::new(|_, _| Ok("forgotten".into())),
        set_enabled: Arc::new(|_, _| Ok("switched".into())),
        open_url: Arc::new(|_| Ok(())),
        open_file: Arc::new(|_, _| Err("open it in your editor".into())),
    });
    open_dialog(&mut t, Kind::Integrations);
    for _ in 0..12 {
        let ui = t.core.app.dialogs.integrations.ui.as_ref().unwrap();
        if ui.reports.get(ui.cursor).map(|r| r.id) == Some(open) {
            break;
        }
        t.press("j");
    }
    t.press("enter");
    t
}

fn card(t: &TestLoop<App>) -> Option<&neil_ui::integrations::CardState> {
    t.core.app.dialogs.integrations.ui.as_ref()?.card.as_ref()
}

fn hub_secret() -> Box<dyn Rig> {
    let mut t = hub_card(Id::Slack);
    t.press("tab");
    rig(t, |t| {
        Got::Len(card(t).and_then(|c| c.typed.first()).map_or(0, |m| m.len()))
    })
}

/// The required text field of the anu.network card (the identity name).
fn hub_field() -> Box<dyn Rig> {
    let t = hub_card(Id::Anu);
    rig(t, |t| {
        let Some(c) = card(t) else {
            return Got::Exact("<no card open>".into());
        };
        let f = match &c.focus {
            Some(neil_ui::integrations::Focus::Field(k)) => {
                c.fields.iter().find(|f| f.spec.key == *k)
            }
            _ => None,
        };
        Got::Exact(f.map_or_else(
            || format!("<no field focused: {:?}>", c.focus),
            |f| f.text.as_str().to_string(),
        ))
    })
}

// ---------------------------------------------------------------- settings

/// The Settings lens over an in-memory user file (nothing is saved here).
fn settings() -> TestLoop<App> {
    use neil_core::config::{Layer, Origins, load_str};
    use neil_core::onboard::write::content_hash;
    use neil_tui::rt::input::Proto;
    use neil_tui::views::lens::settings::LoadFn;
    use neil_ui::views::settings::Data;
    use neil_ui::views::settings::draft::Validator;
    use std::rc::Rc;
    const DEMO: &str = "[global]\nmax_concurrent_sessions = 4\n\n[notify]\nsound = true\n\n[profiles.work]\nlabel = \"Work (demo)\"\nwork_dirs = [\"~/src/demo\"]\n\n[[environments]]\nid = \"default\"\ncloud_env_id = \"env_demo\"\n\n[[repos]]\nslug = \"acme/demo\"\n";
    let load: Rc<LoadFn> = Rc::new(|_| {
        let mut origins = Origins::default();
        origins.push(Layer::User, "/demo/neil.toml".into(), DEMO.parse().unwrap());
        Some(Data {
            loaded: true,
            path: Some("/demo/neil.toml".into()),
            text: Some(DEMO.into()),
            hash: content_hash(Some(DEMO.as_bytes())),
            layered: load_str(DEMO).ok().map(Box::new),
            origins: Box::new(origins),
            validator: Validator(std::sync::Arc::new(|_| Ok(()))),
            ..Default::default()
        })
    });
    let mut app = App::with_fleet(Fleet::demo(5));
    app.settings.loader = Some(load);
    let mut t = TestLoop::new(app, WIDE.0, WIDE.1);
    t.proto = Proto::Legacy;
    t.press("ctrl+6");
    t
}

/// `/`, the query, `Enter`: the selection is on the first match.
fn settings_at(key: &str) -> TestLoop<App> {
    let mut t = settings();
    t.press("/").type_text(key).press("enter");
    t
}

fn settings_search() -> Box<dyn Rig> {
    let mut t = settings();
    t.press("/");
    rig(t, |t| {
        Got::Exact(
            t.core
                .app
                .settings
                .search
                .as_ref()
                .map_or_else(String::new, |s| s.line.text.clone()),
        )
    })
}

fn settings_edit() -> Box<dyn Rig> {
    let mut t = settings_at("claude_bin");
    t.press("enter").press("ctrl+u");
    rig(t, |t| {
        Got::Exact(
            t.core
                .app
                .settings
                .edit
                .as_ref()
                .map_or_else(|| "<no inline editor>".into(), |l| l.text.clone()),
        )
    })
}

fn pop_text(t: &TestLoop<App>) -> Got {
    use neil_tui::views::lens::settings::Pop;
    Got::Exact(match &t.core.app.settings.pop {
        Some(Pop::Prompt { line, .. }) => line.text.clone(),
        Some(Pop::List { edit: Some(l), .. }) => l.text.clone(),
        Some(Pop::Form { fields, sel, .. }) => fields[*sel].1.text.clone(),
        _ => "<no text popup open>".into(),
    })
}

fn settings_prompt() -> Box<dyn Rig> {
    let mut t = settings_at("environments.cloud_env_id");
    t.press("a");
    rig(t, pop_text)
}

fn settings_list() -> Box<dyn Rig> {
    let mut t = settings_at("work_dirs");
    t.press("enter").press("a");
    rig(t, pop_text)
}

fn settings_form() -> Box<dyn Rig> {
    let mut t = settings_at("queue.filter");
    t.press("a");
    rig(t, pop_text)
}

// ---------------------------------------------------------------- home pages

use neil_tui::views::home::Page;
use neil_tui::views::home::store::PromptLine;

fn home(page: Option<Page>, keys: &[&str]) -> TestLoop<App> {
    let mut g = home_rig::rig(
        home_rig::Fake {
            plan: Some(home_rig::demo_plan()),
            prompts: vec![
                PromptLine {
                    name: "review".into(),
                    body: "Review the diff.\nBe brief.\n".into(),
                    vars: vec![],
                },
                PromptLine {
                    name: "fix-issue".into(),
                    body: "Fix issue {{issue}} in {{repo}}.\n".into(),
                    vars: vec!["issue".into(), "repo".into()],
                },
            ],
            calls: Default::default(),
            accounts: vec![neil_tui::views::home::store::AccountLine {
                name: "work".into(),
                label: "Work".into(),
                login: None,
                dir: Some("/home/demo/.claude-work".into()),
                repos: vec!["acme/*".into()],
            }],
        },
        WIDE.0,
        WIDE.1,
    );
    if let Some(p) = page {
        g.open(p);
    }
    // A pane to paste a saved prompt into (`Ctrl+P` needs a destination).
    g.t.core.app.home.paste.pane = Some(neil_tui::views::home::paste::PaneTarget {
        bracketed: false,
        write: std::sync::Arc::new(|_| {}),
    });
    for k in keys {
        g.press(k);
    }
    let home_rig::Rig { t, .. } = g;
    t
}

fn home_plan() -> Box<dyn Rig> {
    rig(home(Some(Page::Plan), &[]), |t| {
        Got::Exact(t.core.app.home.plan.field.text())
    })
}

fn prompt_form(t: &TestLoop<App>) -> Option<&neil_tui::views::home::prompts::Form> {
    t.core.app.home.prompts.form.as_ref()
}

fn home_prompt_name() -> Box<dyn Rig> {
    rig(home(Some(Page::Prompts), &["n"]), |t| {
        Got::Exact(prompt_form(t).map_or_else(|| "<no form>".into(), |f| f.name.clone()))
    })
}

fn home_prompt_body() -> Box<dyn Rig> {
    rig(home(Some(Page::Prompts), &["n", "tab"]), |t| {
        Got::Exact(prompt_form(t).map_or_else(|| "<no form>".into(), |f| f.body.text()))
    })
}

fn home_account_name() -> Box<dyn Rig> {
    rig(home(Some(Page::Accounts), &["a"]), |t| {
        Got::Exact(
            t.core
                .app
                .home
                .accounts
                .naming
                .clone()
                .unwrap_or_else(|| "<not naming>".into()),
        )
    })
}

fn home_paste_picker() -> Box<dyn Rig> {
    rig(home(None, &["ctrl+p"]), |t| {
        Got::Exact(
            (t.core.app.home.paste.picker.as_ref())
                .map_or_else(|| "<no picker>".into(), |p| p.filter().to_owned()),
        )
    })
}

// ---------------------------------------------------------------- lanes

mod lane_rig {
    //! The lanes (`lanes.rs`): the app with an in-memory Db behind it; store jobs run inline.
    use neil_core::project::{ActivityKind as K, NewActivity};
    use neil_storage::Db;
    use neil_tui::app::{App, Fleet};
    use neil_tui::rt::test::TestLoop;
    use neil_tui::rt::{Fx, MouseIn, Program};
    use neil_tui::ui::Node;
    use neil_tui::views::home::{Msg as H, store::Store};
    use neil_tui::views::lanes::Msg as L;
    use neil_tui::{Msg, views};
    use ratatui::crossterm::event::KeyEvent;
    use std::sync::Arc;

    pub struct P(pub App, pub Arc<Db>);

    impl Program for P {
        type Msg = Msg;
        fn update(&mut self, m: Msg, fx: &mut Fx) {
            let loaded = |db: &Db| Msg::Home(H::Loaded(db.snapshot().map(Arc::new)));
            match m {
                Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
                m => views::update(&mut self.0, m, fx),
            }
            for op in std::mem::take(&mut self.0.lanes.pending) {
                let r = op.run(self.1.as_ref());
                views::update(&mut self.0, Msg::Lanes(L::Ran(r)), fx);
                views::update(&mut self.0, loaded(&self.1), fx);
            }
        }
        fn view(&self) -> Node<Msg> {
            self.0.view()
        }
        fn key(&self, k: &KeyEvent, kitty: bool) -> Option<Msg> {
            self.0.key(k, kitty)
        }
        fn intercept(&self, k: &KeyEvent, kitty: bool, f: Option<&str>) -> Option<Msg> {
            self.0.intercept(k, kitty, f)
        }
        fn text_key(&self, k: &KeyEvent) -> Option<Msg> {
            self.0.text_key(k)
        }
        fn typing(&self) -> bool {
            self.0.typing()
        }
        fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
            self.0.mouse(ev)
        }
        fn paste(&self, t: String) -> Option<Msg> {
            self.0.paste(t)
        }
        fn resize(&self, c: u16, r: u16) -> Option<Msg> {
            self.0.resize(c, r)
        }
    }

    fn act(kind: K, key: &str, title: &str, repo: &str) -> NewActivity {
        NewActivity {
            kind,
            key: key.into(),
            title: title.into(),
            repo: Some(repo.into()),
            account: None,
            parent: None,
        }
    }

    /// Discovered sessions of acme/* and (with `project`) a project "Billing".
    pub fn at(project: bool, c: u16, r: u16) -> TestLoop<P> {
        let db = Db::open_in_memory().unwrap();
        db.activities_sync(
            &[
                act(K::Cloud, "c1", "Replay webhook failures", "acme/billing"),
                act(
                    K::Local,
                    "l1",
                    "Move invoices to the ledger",
                    "acme/billing",
                ),
                act(K::Local, "l2", "Tidy the docs index", "acme/docs"),
            ],
            1_000,
        )
        .unwrap();
        if project {
            db.project_create_under("Billing", None, 1_000).unwrap();
        }
        let db = Arc::new(db);
        let mut app = App::with_fleet(Fleet::demo(1));
        app.home.store = Some(db.clone());
        app.lanes.on = true;
        let mut t = TestLoop::new(P(app, db), c, r);
        t.msg(Msg::Home(H::Reload));
        t
    }
}

use lane_rig::{P, at as lane_at};

fn lanes_of(t: &TestLoop<P>) -> &neil_tui::views::lanes::State {
    &t.core.app.0.lanes
}

fn lane_name_text(t: &TestLoop<P>) -> Got {
    use neil_tui::views::lanes::Mode;
    Got::Exact(match &lanes_of(t).mode {
        Mode::Name { text, .. } => text.clone(),
        other => format!("<no name field: {other:?}>"),
    })
}

fn lane_new_project() -> Box<dyn Rig> {
    let mut t = lane_at(false, WIDE.0, WIDE.1);
    t.press("n");
    rig(t, lane_name_text)
}

fn lane_rename() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.press("r");
    for _ in 0.."Billing".len() {
        t.press("backspace");
    }
    rig(t, lane_name_text)
}

/// `T` on an activity row: the remind prompt.
fn lane_remind() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    let db = t.core.app.1.clone();
    let p = db.projects_all().unwrap()[0].id;
    let a = (db.activities(neil_storage::ActivityScope::All).unwrap())[0].id;
    db.activity_file(a, Some(p), 1_000).unwrap();
    t.msg(Msg::Home(neil_tui::views::home::Msg::Reload));
    t.press("tab").press("shift+t");
    rig(t, |t| {
        use neil_tui::views::lanes::Mode;
        Got::Exact(match &lanes_of(t).mode {
            Mode::Remind { text, .. } => text.clone(),
            other => format!("<no remind field: {other:?}>"),
        })
    })
}

fn lane_picker_filter() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    // `a`: the picker; Down + Enter: the group of discovered local sessions.
    t.press("a").press("j").press("enter");
    rig(t, |t| {
        Got::Exact(
            lanes_of(t)
                .picker
                .as_ref()
                .map_or_else(|| "<no picker>".into(), |p| p.filter.clone()),
        )
    })
}

fn lane_picker_command() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    // `a w`: the command field (letters of the start rows type inside it).
    t.press("a").press("w");
    rig(t, |t| {
        Got::Exact(
            lanes_of(t)
                .picker
                .as_ref()
                .and_then(|p| p.input.as_ref())
                .map_or_else(|| "<no input field>".into(), |(_, s)| s.clone()),
        )
    })
}

fn lane_note_field() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    // `a n`: the note editor (a multi-line field: every printable key types).
    t.press("a").press("n");
    rig(t, |t| {
        Got::Exact(
            lanes_of(t)
                .note
                .editor
                .as_ref()
                .map_or_else(|| "<no editor>".into(), |e| e.area.text()),
        )
    })
}

/// `a d`: the service command field (tui10-service).
fn lane_service_command() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.press("a").press("d");
    rig(t, |t| {
        Got::Exact(
            lanes_of(t)
                .picker
                .as_ref()
                .and_then(|p| p.input.as_ref())
                .map_or_else(|| "<no input field>".into(), |(_, s)| s.clone()),
        )
    })
}

fn local_state(t: &TestLoop<P>) -> Option<&neil_tui::views::lanes::local::State> {
    lanes_of(t).local.as_ref()
}

fn lane_local_repos() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.press("shift+l");
    rig(t, |t| {
        Got::Exact(local_state(t).map_or_else(|| "<no flow>".into(), |l| l.filter.clone()))
    })
}

fn lane_local_prompt() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.press("shift+l");
    t.type_text("acme/widgets").press("space").press("enter");
    t.press("enter"); // model step: keep the first row
    rig(t, |t| {
        Got::Exact(match local_state(t) {
            Some(l) if format!("{:?}", l.step) == "Prompt" => l.prompt.clone(),
            Some(l) => format!("<step {:?}>", l.step),
            None => "<no flow>".into(),
        })
    })
}

fn lane_local_model() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.press("shift+l");
    t.type_text("acme/widgets").press("space").press("enter");
    rig(t, |t| {
        Got::Exact(match local_state(t) {
            Some(l) if format!("{:?}", l.step) == "Model" => l.model_filter.clone(),
            Some(l) => format!("<step {:?}>", l.step),
            None => "<no flow>".into(),
        })
    })
}

fn lane_watch_repo() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.press("a").press("p");
    rig(t, |t| {
        Got::Exact(local_state(t).map_or_else(|| "<no flow>".into(), |l| l.filter.clone()))
    })
}

fn lane_profile_name() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    // `Q`: the session profiles view; `n`: the name of a new profile.
    t.press("shift+q").press("n");
    rig(t, |t| {
        use neil_tui::views::lanes::profiles::Mode;
        Got::Exact(match lanes_of(t).profiles.as_ref().map(|p| &p.mode) {
            Some(Mode::Name { text, .. }) => text.clone(),
            other => format!("<no name field: {other:?}>"),
        })
    })
}

// ---------------------------------------------------------------- hub lenses

/// A hub lens of the full app with its filter field open (`/`).
/// The filter field of a hub lens (Feed, Diary, Ledger).
fn hub_filter(h: &neil_tui::views::lens::feed::Hub) -> String {
    h.screen()
        .filter
        .as_ref()
        .map_or_else(String::new, |f| f.as_str().to_owned())
}

fn hub_lens(l: LensId, read: fn(&TestLoop<App>) -> Got) -> Box<dyn Rig> {
    let mut t = shell();
    t.msg(Msg::Lens(lens::Msg::Open(l)));
    t.press("/");
    rig(t, read)
}

/// The review queue lens with one PR whose loop has findings and a session (demo data).
fn rq_item() -> neil_tui::views::lens::review_queue::Item {
    use neil_core::review_loop::{Finding, FindingSource, LoopState};
    use neil_tui::views::lens::review_queue::{Item, LoopRow, Section};
    Item {
        repo: "acme/widgets".into(),
        pr: 42,
        title: "Cache widget thumbnails".into(),
        section: Section::Returned,
        at: 0,
        lp: Some(LoopRow {
            state: LoopState::CopilotFindings,
            round: 1,
            max_rounds: 3,
            looks: 0,
            max_looks: 24,
            auto_fix: None,
            session: Some("sess-demo".into()),
            thread: None,
            cursor: String::new(),
            slack_root: None,
            slack_reply: None,
            findings: vec![Finding {
                source: FindingSource::Copilot,
                author: "review-bot".into(),
                path: "src/widgets.rs".into(),
                line: 42,
                text: "Cap the retries".into(),
            }],
        }),
    }
}

/// `b` on that row: the brief preview field (editable when the lens sends its own text).
fn review_brief() -> Box<dyn Rig> {
    use neil_tui::views::lens::review_queue as rq;
    let mut t = shell();
    t.msg(Msg::Lens(lens::Msg::Open(LensId::ReviewQueue)));
    t.msg(Msg::Lens(lens::Msg::ReviewQueue(rq::Msg::Loaded(
        vec![rq_item()],
        0,
    ))));
    t.press("b");
    rig(t, |t| {
        let base = rq::brief(&rq_item());
        let p = t.core.app.lenses.review_queue.preview.clone();
        let text = p.map(|p| p.text).unwrap_or_default();
        Got::Exact(text.strip_prefix(&base).unwrap_or(&text).to_string())
    })
}

// ---------------------------------------------------------------- terminal scrollback search

/// A session pane over a test engine, fed through the real feed thread (`term_session.rs`).
struct TermRig {
    t: TestLoop<App>,
    rx: std::sync::mpsc::Receiver<neil_tui::term::feed::Out>,
}

impl TermRig {
    fn pump(&mut self) {
        use std::time::{Duration, Instant};
        let end = Instant::now() + Duration::from_millis(300);
        while let Ok(o) = self.rx.recv_timeout(
            end.saturating_duration_since(Instant::now())
                .min(Duration::from_millis(60)),
        ) {
            self.t.msg(Msg::Term(neil_tui::term::Msg::Out(o)));
        }
    }
}

impl Rig for TermRig {
    fn key(&mut self, c: char) {
        self.t.input(Input::Key(typed(c)));
        self.pump();
    }
    fn paste(&mut self, s: &str) {
        self.t.paste(s);
        self.pump();
    }
    fn read(&self) -> Got {
        Got::Screen(screen(&self.t))
    }
}

fn term_search() -> Box<dyn Rig> {
    use neil_core::SessionId;
    use neil_tui::term::feed::Feed;
    use neil_tui::term::host::Engine;
    use neil_tui::term::{HostRef, Msg as TMsg, Tab, TermKey};
    use neil_tui::views::stage::session::SMsg;
    let id: SessionId = "demo-session-1".parse().unwrap();
    let mut app = App::with_fleet(Fleet::demo(1));
    let (tx, rx) = std::sync::mpsc::channel();
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    let rt = RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_time()
            .build()
            .unwrap()
    });
    app.term.feed = Some(Feed::start(rt.handle(), move |o| {
        let _ = tx.send(o);
    }));
    let mut t = TestLoop::new(app, WIDE.0, WIDE.1);
    t.msg(Msg::Term(TMsg::Session(SMsg::Open(id.clone()))));
    let key = TermKey {
        session: id,
        tab: Tab::Agent,
    };
    let eng = Engine::test(WIDE.1 - 5, WIDE.0 - 2);
    for i in 0..100 {
        eng.feed(format!("hay {i}\r\n").as_bytes());
    }
    t.msg(Msg::Term(TMsg::Watch(key, HostRef(eng))));
    let mut r = TermRig { t, rx };
    r.pump();
    r.t.press("/");
    Box::new(r)
}

fn rows() -> Vec<Row> {
    vec![
        row("slack root message", || slack_field(1, true)),
        row("slack thread reply", || slack_field(2, true)),
        row("terminal scrollback search (/)", term_search),
        row("watched pane reply", watched_reply),
        row("lens artifacts filter (/)", || {
            hub_lens(LensId::Artifacts, |t| {
                Got::Exact(t.core.app.lenses.artifacts.filter.clone())
            })
        }),
        row("lens notices filter (/)", || {
            hub_lens(LensId::Notices, |t| {
                Got::Exact(t.core.app.lenses.notices.filter.clone())
            })
        }),
        row("lens allow rules filter (/)", || {
            hub_lens(LensId::AllowRules, |t| {
                Got::Exact(t.core.app.lenses.allow.filter.clone())
            })
        }),
        row("lens feed filter (/)", || {
            hub_lens(LensId::Feed, |t| {
                Got::Exact(hub_filter(&t.core.app.lenses.feed.0))
            })
        }),
        row("lens diary filter (/)", || {
            hub_lens(LensId::Diary, |t| {
                Got::Exact(hub_filter(&t.core.app.lenses.diary.0))
            })
        }),
        row("lens ledger filter (/)", || {
            hub_lens(LensId::Ledger, |t| {
                Got::Exact(hub_filter(&t.core.app.lenses.ledger.0))
            })
        }),
        row("lens review queue brief (b)", review_brief),
        row("lanes new project (n)", lane_new_project).cap(80),
        row("lanes rename (r)", lane_rename).cap(80),
        row("lanes remind (T)", lane_remind).cap(240),
        row("lanes picker filter", lane_picker_filter).lead_marks(),
        row("lanes picker: watch a command", lane_picker_command),
        row("lanes local flow: repos filter", lane_local_repos).drop(" "),
        row("lanes local flow: model filter", lane_local_model),
        row("lanes local flow: prompt", lane_local_prompt),
        row("lanes session profile: name", lane_profile_name),
        row("lanes watch a PR: repository", lane_watch_repo).drop(" "),
        row("home plan prompt", home_plan),
        row("home new prompt: name", home_prompt_name).cap(64),
        row("home new prompt: body", home_prompt_body),
        row("home account name", home_account_name).cap(32),
        row(
            "home saved-prompt picker filter (ctrl+p)",
            home_paste_picker,
        ),
        row("settings search (/)", settings_search),
        row("settings inline edit", settings_edit),
        row("settings popup: prompt", settings_prompt),
        row("settings popup: list", settings_list),
        row("settings popup: form", settings_form),
        row("integrations secret (masked)", hub_secret),
        row("integrations field", hub_field),
        row("capabilities filter (/)", caps_filter),
        row("wizard repo filter", wizard_filter),
        row("config sync: repository", || sync_input(&["c"])),
        row("config sync: new repository name", || {
            sync_input(&["n", "ctrl+u"])
        }),
        row("wizard prompt", wizard_prompt),
        row("feedback title", feedback_title),
        row("feedback details", feedback_details),
        row("slack channel", slack_channel).cap(80),
        row("attach path", attach_path),
        row("group title (shift+g, new group)", group_title).cap(80),
        row("stage menu find (,)", menu_comma),
        row("stage menu find (ctrl+k)", menu_ctrl_k),
        row("lens filter: Queue", || lens_filter(LensId::Queue)),
        row("lens filter: Sessions", || lens_filter(LensId::Sessions)),
        row("lens filter: PullRequests", || {
            lens_filter(LensId::PullRequests)
        }),
        row("pane reply (i)", || pane_reply("i")),
        row("lanes find (/)", lane_find),
        row("review note (R, c)", review_note),
        row("lanes handoff brief (H)", lane_handoff_brief),
        row("lanes note field (a n)", lane_note_field),
        row("lanes add an issue: filter (a i)", lane_issue_filter).drop(" "),
        row("lanes session brief (s on an issue)", lane_session_brief),
        row("lanes picker: run a service (a d)", lane_service_command),
        row("lanes plugin item search (a e)", lane_ext_search),
    ]
}

fn lane_issue_filter() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.press("a").press("i");
    rig(t, |t| {
        Got::Exact(local_state(t).map_or_else(|| "<no flow>".into(), |l| l.filter.clone()))
    })
}

fn lane_session_brief() -> Box<dyn Rig> {
    use neil_tui::views::lanes::kinds::brief;
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.msg(brief::wrap(brief::Msg::Open(brief::Req {
        parent: 1,
        project: 1,
        title: "#12 Login times out".into(),
        key: "acme/widgets#12".into(),
        load: None,
    })));
    rig(t, |t| {
        Got::Exact(
            (lanes_of(t).brief.as_ref())
                .and_then(brief::State::text)
                .unwrap_or_else(|| "<no form>".into()),
        )
    })
}

fn lane_ext_search() -> Box<dyn Rig> {
    use neil_tui::views::home::store::ItemKindLine;
    use neil_tui::views::lanes::{Msg as L, kinds::ext};
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.press("a").press("e");
    // One plugin item kind (the demo plugin's): the search field opens at once.
    t.msg(Msg::Lanes(L::Ext(ext::Msg::Kinds(vec![ItemKindLine {
        plugin: "acme-tracker".into(),
        kind: "acme-tracker.ticket".into(),
        label: "Ticket".into(),
    }]))));
    rig(t, |t| {
        Got::Exact(
            lanes_of(t)
                .ext
                .as_ref()
                .map_or_else(|| "<no flow>".into(), |p| p.query.clone()),
        )
    })
}

fn lane_handoff_brief() -> Box<dyn Rig> {
    use neil_tui::views::lanes::handoff::{Card, Side};
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    // The card as it stands once every check passed: the brief field has the keys.
    t.core.app.0.lanes.handoff.card = Some(Card {
        session: "l1".parse().unwrap(),
        title: "Move invoices to the ledger".into(),
        side: Side::ToCloud {
            checks: Some(Ok((vec![], String::new()))),
            brief: Some(Default::default()),
        },
        error: None,
        busy: false,
    });
    rig(t, |t| {
        Got::Exact(
            (lanes_of(t).handoff.card.as_ref())
                .and_then(|c| c.brief())
                .unwrap_or_else(|| "<no card>".into()),
        )
    })
}

fn lane_find() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.press("/");
    rig(t, |t| {
        Got::Exact(
            (lanes_of(t).find.as_ref()).map_or_else(|| "<no find bar>".into(), |f| f.text.clone()),
        )
    })
}

fn review_note() -> Box<dyn Rig> {
    let mut t = lane_at(true, WIDE.0, WIDE.1);
    t.core.app.0.lanes.review = Some(neil_tui::views::lanes::review::State {
        session: "demo-s1".parse().unwrap(),
        activity: 1,
        dir: String::new(),
        r: neil_ui::stage::review_pane::demo(),
        asked: Default::default(),
    });
    t.press("c");
    rig(t, |t| {
        Got::Exact(
            (lanes_of(t).review.as_ref())
                .and_then(|s| s.r.field.clone())
                .unwrap_or_else(|| "<no note field>".into()),
        )
    })
}

// ---------------------------------------------------------------- the checks

/// What went wrong: the characters of `want` that are missing from `got`, in order.
fn lost(want: &str, got: &str) -> String {
    let mut g = got.chars().peekable();
    let mut out = String::new();
    for c in want.chars() {
        if g.peek() == Some(&c) {
            g.next();
        } else {
            out.push(c);
        }
    }
    out
}

fn check(got: Got, want: &str) -> Result<(), String> {
    match got {
        Got::Exact(v) if v == want => Ok(()),
        Got::Exact(v) => Err(format!(
            "expected {want:?}\n      got      {v:?}\n      lost     {:?}",
            lost(want, &v)
        )),
        Got::Screen(s) if s.contains(want) => Ok(()),
        Got::Screen(s) => {
            // The longest start of the text that the screen shows anywhere.
            let shown = (0..=want.chars().count())
                .rev()
                .map(|n| want.chars().take(n).collect::<String>())
                .find(|p| s.contains(p.as_str()))
                .unwrap_or_default();
            Err(format!(
                "screen does not contain {want:?}\n      longest start on screen {shown:?}"
            ))
        }
        Got::Len(n) if n == want.chars().count() => Ok(()),
        Got::Len(n) => Err(format!(
            "expected {} masked characters, got {n}",
            want.chars().count()
        )),
    }
}

fn report(what: &str, fails: &[(String, String)], total: usize) {
    assert!(
        fails.is_empty(),
        "{} of {} inputs lose characters ({what}):\n{}",
        fails.len(),
        total,
        fails
            .iter()
            .map(|(n, e)| format!("  - {n}\n      {e}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn every_char_reaches_every_input() {
    let mut fails = vec![];
    let rows = rows();
    for r in &rows {
        let mut rig = (r.open)();
        for c in ALL.chars() {
            rig.key(c);
        }
        if let Err(e) = check(rig.read(), &r.want(ALL)) {
            fails.push((r.name.to_string(), e));
        }
    }
    report("typed key by key", &fails, rows.len());
}

#[test]
fn paste_reaches_every_input() {
    let mut fails = vec![];
    let rows = rows();
    for r in &rows {
        let mut rig = (r.open)();
        rig.paste(PASTED);
        if let Err(e) = check(rig.read(), &r.want(PASTED)) {
            fails.push((r.name.to_string(), e));
        }
    }
    report("pasted", &fails, rows.len());
}
