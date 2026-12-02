//! Plugin palette commands: listed from the manifest, run as `Cmd::Plugin`.
mod common;
use common::*;
use neil_board::BoardFilter;
use neil_core::Light;
use neil_ui::{Action::*, *};

#[test]
fn plugin_commands_are_in_the_palette_and_run_with_the_selection() {
    let c = cfg();
    let v = vec![view("a", Light::Green, "working", None)];
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|id| v.iter().find(|x| &x.facts.id == id).cloned(),
        screen: &|_| None,
        now: 1000,
    };
    let mut st = UiState::default();
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    st.selected = Some(sid("a"));
    let all = neil_ui::palette::snapshot(&st, &c, v.first(), None, 1000);
    assert!(
        !all.iter().any(|i| i.detail == "plugin"),
        "none without plugins"
    );
    st.plugin_commands = vec![PluginCommand {
        plugin: "fleet-digest".into(),
        command: "digest".into(),
        title: "Fleet digest".into(),
    }];
    let all = neil_ui::palette::snapshot(&st, &c, v.first(), None, 1000);
    let it = all.iter().find(|i| i.detail == "plugin").unwrap();
    assert_eq!(it.label, "Fleet digest (fleet-digest)");
    reduce(&mut st, Palette, &ctx);
    type_text(&mut st, "fleet digest");
    let cmds = reduce(&mut st, Submit, &ctx);
    assert!(matches!(
        &cmds[..],
        [Cmd::Plugin { plugin, command, session: Some(s) }]
            if plugin == "fleet-digest" && command == "digest" && s == &sid("a")
    ));
}
