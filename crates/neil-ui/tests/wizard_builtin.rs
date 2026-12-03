//! No config file: "New session" (Ctrl+K, the palette, the empty fleet) must open a wizard,
//! never toast "unknown wizard".
mod common;
use common::*;
use neil_board::BoardFilter;
use neil_core::config::{Config, load_outcome};
use neil_ui::{Action, *};

fn guard(_: &neil_core::SessionId) -> Option<neil_runner::PtyGuard> {
    None
}

fn no_config() -> Config {
    load_outcome(&[]).unwrap().cfg
}

fn open(cfg: &Config, a: Action) -> UiState {
    let mut st = UiState::default();
    set_board(&mut st, board(cfg, &[], BoardFilter::default()));
    let ctx = ReduceCtx {
        cfg,
        guard: &guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 1000,
    };
    reduce(&mut st, a, &ctx);
    st
}

#[test]
fn ctrl_k_opens_spawn_wizard_without_config() {
    let cfg = no_config();
    let km = Keymap::defaults()
        .with_config(&cfg.bind, &cfg.wizard)
        .unwrap();
    let a = km
        .resolve(&"ctrl+k".parse().unwrap(), &Mode::Normal)
        .unwrap();
    let st = open(&cfg, a);
    assert!(st.toast.is_none(), "toast: {:?}", st.toast);
    assert!(matches!(st.mode, Mode::Wizard));
}

#[test]
fn every_palette_wizard_entry_is_known() {
    let cfg = no_config();
    let mut st = UiState::default();
    set_board(&mut st, board(&cfg, &[], BoardFilter::default()));
    let items = palette::snapshot(&st, &cfg, None, None, 1000);
    let wizards: Vec<_> = items
        .iter()
        .filter_map(|i| match &i.action {
            Action::OpenWizard(id) => Some(id.clone()),
            _ => None,
        })
        .collect();
    assert!(!wizards.is_empty(), "palette lists no New session entry");
    for id in wizards {
        assert!(
            cfg.wizard.iter().any(|w| w.id == id),
            "palette opens unknown wizard {id:?}"
        );
        let st = open(&cfg, Action::OpenWizard(id));
        assert!(st.toast.is_none(), "toast: {:?}", st.toast);
    }
}

#[test]
fn builtin_wizard_takes_a_typed_repo_without_repos() {
    let cfg = no_config();
    let w = &cfg.wizard[0];
    let mut run = WizardRun::start(w);
    assert!(matches!(
        run.submit(w, &cfg, "owner/name"),
        Ok(WizardProgress::Next)
    ));
}

#[test]
fn builtin_wizard_key_avoids_bound_keys() {
    let mut cfg = load_str("[[bind]]\nkey = \"ctrl+k\"\naction = \"next_needs_me\"\n").unwrap();
    neil_core::config::ensure_spawn_wizard(&mut cfg);
    assert_ne!(cfg.wizard[0].key, "ctrl+k");
    Keymap::defaults()
        .with_config(&cfg.bind, &cfg.wizard)
        .unwrap();
}

#[test]
fn configured_wizards_are_kept() {
    let mut cfg =
        load_str("[[wizard]]\nid = \"mine\"\nkey = \"ctrl+j\"\nrun = \"spawn\"\nsteps = []\n")
            .unwrap();
    neil_core::config::ensure_spawn_wizard(&mut cfg);
    assert_eq!(cfg.wizard.len(), 1);
    assert_eq!(cfg.wizard[0].id, "mine");
}

fn load_str(s: &str) -> Result<Config, neil_core::ConfigError> {
    neil_core::config::load_str(s)
}
