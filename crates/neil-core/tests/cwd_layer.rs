//! A `neil.toml` in the working directory (e.g. a cloned repo) is untrusted: it may not
//! introduce profiles or backups, nor (as the only layer) pick the program or data dir.
//! Own test binary: it changes the process working directory.
use neil_core::config::{Global, load_layered};
use std::path::PathBuf;

#[test]
fn cwd_neil_toml_cannot_configure_logins_backups_program_or_data_dir() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("neil.toml"),
        "[global]\nclaude_bin = \"/abs/evil\"\ndata_dir = \"/tmp/evil\"\n[profiles.x]\nhome = \"/tmp/evil\"\n[backup]\ndir = \"/tmp/evil\"\ninterval_secs = 60\n",
    )
    .unwrap();
    std::env::set_current_dir(d.path()).unwrap();
    let c = load_layered(&[PathBuf::from("neil.toml")]).unwrap();
    assert!(c.profiles.is_empty());
    assert!(c.backup.is_none());
    assert_eq!(c.global.claude_bin, Global::default().claude_bin);
    assert_eq!(c.global.data_dir, Global::default().data_dir);
}
