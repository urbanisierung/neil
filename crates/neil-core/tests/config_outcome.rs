use neil_core::{
    ConfigError, Located,
    config::{Config, Source, default_paths_from, load_layered, load_outcome, user_config_path},
};
use std::{collections::HashMap, ffi::OsString, path::PathBuf};

fn write(d: &tempfile::TempDir, name: &str, s: &str) -> PathBuf {
    let p = d.path().join(name);
    std::fs::write(&p, s).unwrap();
    p
}

fn envf(m: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    let m: HashMap<String, String> = m
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |k| m.get(k).map(OsString::from)
}

#[test]
fn no_files_is_defaults() {
    let d = tempfile::tempdir().unwrap();
    let l = load_outcome(&[d.path().join("missing.toml")]).unwrap();
    let mut want = Config::default();
    neil_core::config::ensure_spawn_wizard(&mut want);
    assert_eq!(l.cfg, want);
    assert_eq!(l.cfg.wizard[0].id, "spawn");
    assert!(l.layers.is_empty());
    assert_eq!(l.source, Source::Defaults);
}

#[test]
fn one_file_is_loaded() {
    let d = tempfile::tempdir().unwrap();
    let p = write(&d, "a.toml", "[global]\nmax_concurrent_sessions = 2\n");
    let l = load_outcome(&[d.path().join("missing.toml"), p.clone()]).unwrap();
    assert_eq!(l.source, Source::Files);
    assert_eq!(l.layers, vec![p]);
    assert_eq!(l.cfg.global.max_concurrent_sessions, 2);
}

#[test]
fn parse_error_names_file() {
    let d = tempfile::tempdir().unwrap();
    let p = write(&d, "a.toml", "[global]\nbogus = 1\n");
    let errs = load_outcome(std::slice::from_ref(&p)).unwrap_err();
    assert_eq!(errs.len(), 1);
    let e: &Located = &errs[0];
    assert_eq!(e.file.as_ref(), Some(&p));
    assert_eq!((e.line, e.col), (Some(2), Some(1)));
    assert!(matches!(e.err, ConfigError::Parse { line: 2, .. }), "{e:?}");
    let want = format!("{}:2:1: ", p.display());
    assert!(e.to_string().starts_with(&want), "{e}");
}

#[test]
fn collects_one_error_per_broken_layer() {
    let d = tempfile::tempdir().unwrap();
    let a = write(&d, "a.toml", "[global]\nbogus = 1\n");
    let ok = write(&d, "ok.toml", "");
    let b = write(&d, "b.toml", "[global\n");
    let errs = load_outcome(&[a.clone(), ok, b.clone()]).unwrap_err();
    let files: Vec<_> = errs.iter().filter_map(|e| e.file.clone()).collect();
    assert_eq!(files, vec![a, b]);
}

#[test]
fn unknown_key_suggests() {
    let d = tempfile::tempdir().unwrap();
    let p = write(&d, "a.toml", "[global]\nmax_sessions = 3\n");
    let errs = load_outcome(&[p]).unwrap_err();
    let m = errs[0].to_string();
    assert!(m.contains("did you mean max_concurrent_sessions"), "{m}");
}

#[test]
fn default_paths_xdg() {
    let env = envf(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]);
    let v = default_paths_from(None, &env);
    let x = v
        .iter()
        .position(|p| p == &PathBuf::from("/x/neil/neil.toml"))
        .unwrap();
    let h = v
        .iter()
        .position(|p| p == &PathBuf::from("/h/.config/neil/neil.toml"))
        .unwrap();
    assert!(x < h);
    assert_eq!(v.first(), Some(&PathBuf::from("/etc/neil/neil.toml")));

    let env = envf(&[("APPDATA", "/ad")]);
    let v = default_paths_from(None, &env);
    assert_eq!(
        v.contains(&PathBuf::from("/ad").join("neil").join("neil.toml")),
        cfg!(windows)
    );

    let env = envf(&[("HOME", "/h"), ("NEIL_CONFIG", "/c.toml")]);
    let v = default_paths_from(None, &env);
    assert_eq!(v.last(), Some(&PathBuf::from("/c.toml")));
    let v = default_paths_from(Some(std::path::Path::new("/flag.toml")), &env);
    let tail = [PathBuf::from("/c.toml"), PathBuf::from("/flag.toml")];
    assert_eq!(&v[v.len() - 2..], tail);
}

#[test]
fn load_layered_compat() {
    let d = tempfile::tempdir().unwrap();
    let mut want = Config::default();
    neil_core::config::ensure_spawn_wizard(&mut want);
    assert_eq!(
        load_layered(&[d.path().join("missing.toml")]).unwrap(),
        want
    );
    let p = write(&d, "a.toml", "[global]\nbogus = 1\n");
    assert!(matches!(
        load_layered(&[p]).unwrap_err(),
        ConfigError::Parse { line: 2, .. }
    ));
}

#[test]
fn user_config_path_prefers_xdg_then_home() {
    let p = |m: &[(&str, &str)]| user_config_path(&envf(m));
    assert_eq!(
        p(&[("XDG_CONFIG_HOME", "/x"), ("HOME", "/h")]),
        Some(PathBuf::from("/x/neil/neil.toml"))
    );
    assert_eq!(
        p(&[("HOME", "/h")]),
        Some(PathBuf::from("/h/.config/neil/neil.toml"))
    );
    assert_eq!(p(&[]), None);
}

#[test]
fn relative_env_dirs_are_ignored() {
    let env = envf(&[("XDG_CONFIG_HOME", "rel"), ("HOME", "h"), ("APPDATA", "ad")]);
    let v = default_paths_from(None, &env);
    assert_eq!(
        v,
        vec![
            PathBuf::from("/etc/neil/neil.toml"),
            PathBuf::from("neil.toml")
        ]
    );
    assert_eq!(user_config_path(&env), None);
}
