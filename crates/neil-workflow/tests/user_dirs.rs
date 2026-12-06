//! User workflow dirs: `<config dir>/workflows` first, then `~/.neil/workflows`.
use neil_workflow::{Origin, discover, user_dirs_from};
use std::ffi::OsString;
use std::path::PathBuf;

fn env<'a>(pairs: &'a [(&'a str, PathBuf)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |k| {
        pairs
            .iter()
            .find(|(n, _)| *n == k)
            .map(|(_, v)| v.as_os_str().to_owned())
    }
}

#[test]
fn config_dir_then_dot_neil() {
    let home = PathBuf::from("/h");
    let d = user_dirs_from(&env(&[("HOME", home.clone())]));
    assert_eq!(
        d,
        vec![
            PathBuf::from("/h/.config/neil/workflows"),
            PathBuf::from("/h/.neil/workflows")
        ]
    );
    let d = user_dirs_from(&env(&[("HOME", home), ("XDG_CONFIG_HOME", "/x".into())]));
    assert_eq!(d[0], PathBuf::from("/x/neil/workflows"));
    assert_eq!(d[1], PathBuf::from("/h/.neil/workflows"));
}

const WF: &str = "name = \"{n}\"\n[[step]]\nid = \"a\"\nkind = \"notify\"\ntitle = \"{t}\"\n";

#[test]
fn config_dir_wins_on_clash() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().to_path_buf();
    let dirs = user_dirs_from(&env(&[("HOME", home)]));
    for d in &dirs {
        std::fs::create_dir_all(d).unwrap();
    }
    let w = |n: &str, t: &str| WF.replace("{n}", n).replace("{t}", t);
    std::fs::write(dirs[0].join("a.toml"), w("same", "cfg")).unwrap();
    std::fs::write(dirs[1].join("a.toml"), w("same", "dot")).unwrap();
    std::fs::write(dirs[1].join("b.toml"), w("only-dot", "dot")).unwrap();
    let spec: Vec<_> = dirs.iter().map(|d| (d.clone(), Origin::User)).collect();
    let (ls, errs) = discover(&spec, &neil_workflow::Registry::builtin(), &|_| None);
    assert!(errs.is_empty(), "{errs:?}");
    assert_eq!(ls.len(), 2);
    let same = ls.iter().find(|l| l.wf.name == "same").unwrap();
    assert_eq!(same.path, dirs[0].join("a.toml"));
}
