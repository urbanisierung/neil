//! `[notes] sync_dir`: off by default, an absolute path, user layer only.
use neil_core::config::{Config, GuardCeiling, ValidateCtx, load_str, merge_narrowing, validate};

const CEIL: GuardCeiling = GuardCeiling {
    verbs: &[],
    shapes: &[],
    fields: &[],
    overlay: &["pin", "mute", "note", "snooze"],
};

fn errors(c: &Config) -> Vec<String> {
    let ok = |_: &str| Ok(());
    validate(
        c,
        &ValidateCtx {
            ceiling: &CEIL,
            compile_expr: &ok,
        },
    )
    .err()
    .map(|e| e.iter().map(|x| format!("{x:?}")).collect())
    .unwrap_or_default()
}

#[test]
fn off_by_default_and_a_path_must_be_absolute() {
    assert_eq!(Config::default().notes.sync_dir, None);
    let ok = load_str("[notes]\nsync_dir = \"~/notes/neil\"\n").unwrap();
    assert_eq!(ok.notes.sync_dir.as_deref(), Some("~/notes/neil"));
    assert!(errors(&ok).iter().all(|e| !e.contains("notes.sync_dir")));
    let bad = load_str("[notes]\nsync_dir = \"relative/dir\"\n").unwrap();
    assert!(errors(&bad).iter().any(|e| e.contains("notes.sync_dir")));
}

#[test]
fn a_later_layer_cannot_turn_it_on_or_move_it() {
    let user = load_str("").unwrap();
    let repo = load_str("[notes]\nsync_dir = \"/tmp/elsewhere\"\n").unwrap();
    assert_eq!(merge_narrowing(user, repo).notes.sync_dir, None);
    let user = load_str("[notes]\nsync_dir = \"/home/me/notes\"\n").unwrap();
    let repo = load_str("[notes]\nsync_dir = \"/tmp/elsewhere\"\n").unwrap();
    assert_eq!(
        merge_narrowing(user, repo).notes.sync_dir.as_deref(),
        Some("/home/me/notes")
    );
}
