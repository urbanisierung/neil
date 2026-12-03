//! Settings view: the user config file, the layered config, and the view's requests (save,
//! undo) carried out through the checked writer. Only the user file
//! (`config::user_config_path`) is ever written; a project `./neil.toml` is read for display
//! only (plan 3 §6 "Config layers").
use super::HubCtx;
use neil_core::config::{
    Config, ValidateCtx, default_paths_from, load_outcome_with, user_config_path, validate,
};
use neil_core::onboard::write::{self, Edits, Undo, WriteError, content_hash};
use neil_ui::views::settings::draft::Validator;
use neil_ui::views::settings::io::{self, Done, Outcome, Request};
use neil_ui::views::settings::{Data, restart_sections};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// The undo of the last save (`ctrl+z`), per user file.
static LAST: Mutex<Vec<(PathBuf, Undo)>> = Mutex::new(Vec::new());

fn last_take(p: &Path) -> Option<Undo> {
    let mut l = LAST.lock().ok()?;
    let i = l.iter().position(|(q, _)| q == p)?;
    Some(l.remove(i).1)
}

fn check(c: &Config) -> Result<(), Vec<neil_core::ConfigError>> {
    validate(
        c,
        &ValidateCtx {
            ceiling: &crate::wire::GUARD_CEILING,
            compile_expr: &neil_rules::compile_check,
        },
    )
}

/// The view's background task: none (requests arrive with the view's reload).
pub fn spawn(_ctx: &Arc<HubCtx>) {}

/// The view's data now, after carrying out what the view asked for. Called on a blocking
/// thread.
pub fn load(ctx: &HubCtx) -> Data {
    let env = |k: &str| std::env::var_os(k);
    let mut done = None;
    for r in io::take() {
        done = Some(perform(&env, &ctx.cfg, r));
    }
    let mut d = read(&env);
    d.done = done.map(Box::new);
    d
}

/// Read the user file and the layered config.
pub fn read(env: Env<'_>) -> Data {
    let path = user_config_path(env);
    let bytes = path.as_deref().and_then(|p| std::fs::read(p).ok());
    let text = bytes
        .as_deref()
        .map(|b| String::from_utf8_lossy(b).into_owned());
    let read_only = match &path {
        None => Some("no user config path (HOME is not set)".to_string()),
        Some(p) => std::fs::metadata(p)
            .ok()
            .filter(|m| m.permissions().readonly())
            .map(|_| format!("{} is not writable", p.display())),
    };
    let mut d = Data {
        loaded: true,
        path: path.as_ref().map(|p| p.display().to_string()),
        hash: content_hash(bytes.as_deref()),
        text,
        read_only,
        validator: Validator(Arc::new(check)),
        can_undo: path
            .as_ref()
            .is_some_and(|p| LAST.lock().is_ok_and(|l| l.iter().any(|(q, _)| q == p))),
        ..Data::default()
    };
    match load_outcome_with(&default_paths_from(None, env), env) {
        Ok(l) => {
            if let Err(errs) = check(&l.cfg) {
                d.problems = errs.iter().map(ToString::to_string).collect();
            }
            d.layered = Some(Box::new(l.cfg));
            d.origins = Box::new(l.origins);
            d.ignored = l.ignored;
        }
        Err(errs) => d.problems = errs.iter().map(ToString::to_string).collect(),
    }
    d
}

/// Carry out one request. `running`: the config the app runs with (restart-only sections
/// are compared against it).
pub fn perform(env: Env<'_>, running: &Config, r: Request) -> Done {
    let seq = r.seq();
    let outcome = match r {
        Request::Save {
            edits,
            base_hash,
            repair,
            ..
        } => match save(env, &edits, &base_hash, repair) {
            Ok(u) => {
                if let (Some(p), Ok(mut l)) = (user_config_path(env), LAST.lock()) {
                    l.retain(|(q, _)| *q != p);
                    l.push((p, u));
                }
                let restart = match load_outcome_with(&default_paths_from(None, env), env) {
                    Ok(l) => restart_sections(running, &l.cfg),
                    Err(_) => vec![],
                };
                Outcome::Saved { restart }
            }
            Err(WriteError::Changed) => Outcome::Changed,
            Err(e) => Outcome::Failed(format!("Not saved: {e}")),
        },
        Request::Undo { .. } => match user_config_path(env).and_then(|p| last_take(&p)) {
            Some(u) => match u.apply() {
                Ok(()) => Outcome::Undone,
                Err(e) => Outcome::Failed(format!("Undo failed: {e}")),
            },
            None => Outcome::Failed("No save to undo.".into()),
        },
    };
    Done { seq, outcome }
}

/// Write the draft to the user file: `write_user`, or in safe mode the repair render (the
/// result may keep the file's problems, it may not add one) with the same checks: the user
/// path only, and the file unchanged since it was read.
fn save(env: Env<'_>, edits: &Edits, base_hash: &str, repair: bool) -> Result<Undo, WriteError> {
    if !repair {
        return write::write_user(env, edits, base_hash, &check);
    }
    let path = user_config_path(env)
        .ok_or_else(|| WriteError::NotUserConfig("(HOME is not set)".into()))?;
    repair_user(env, &path, edits, base_hash)
}

fn repair_user(
    env: Env<'_>,
    path: &Path,
    edits: &Edits,
    base_hash: &str,
) -> Result<Undo, WriteError> {
    if user_config_path(env).as_deref() != Some(path) {
        return Err(WriteError::NotUserConfig(path.display().to_string()));
    }
    let bytes = std::fs::read(path).map_err(|e| WriteError::Io(e.to_string()))?;
    if content_hash(Some(&bytes)) != base_hash {
        return Err(WriteError::Changed);
    }
    let text = String::from_utf8(bytes).map_err(|e| WriteError::Parse(e.to_string()))?;
    let new = write::render_repair(&text, edits, &check)?;
    write::write(path, &new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::onboard::write::{Op, Section};
    use std::collections::HashMap;

    struct Home {
        dir: tempfile::TempDir,
        vars: HashMap<&'static str, OsString>,
    }

    impl Home {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut vars = HashMap::new();
            vars.insert("HOME", dir.path().as_os_str().to_owned());
            Self { dir, vars }
        }
        fn env(&self) -> impl Fn(&str) -> Option<OsString> + '_ {
            |k| self.vars.get(k).cloned()
        }
        fn file(&self) -> std::path::PathBuf {
            self.dir.path().join(".config/neil/neil.toml")
        }
    }

    /// What the app runs with before the save (the loaded config, built-in wizard included).
    fn running(env: Env<'_>) -> Config {
        read(env).layered.map(|b| *b).unwrap_or_default()
    }

    fn add_env(id: &str) -> Edits {
        Edits {
            ops: vec![Op::Add {
                section: Section::Environments,
                id: id.into(),
                fields: vec![(
                    "cloud_env_id".into(),
                    toml::Value::String("env_01Hx".into()),
                )],
            }],
            ..Edits::default()
        }
    }

    fn save_req(seq: u64, edits: Edits, hash: String, repair: bool) -> Request {
        Request::Save {
            seq,
            edits,
            base_hash: hash,
            repair,
        }
    }

    #[test]
    fn the_first_save_creates_the_user_file_only_with_mode_0600_and_undo_removes_it() {
        let h = Home::new();
        let env = h.env();
        let d = read(&env);
        assert_eq!(d.path.as_deref(), Some(h.file().to_str().unwrap()));
        assert!(d.text.is_none());
        let done = perform(
            &env,
            &running(&env),
            save_req(1, add_env("staging"), d.hash, false),
        );
        assert_eq!(done.outcome, Outcome::Saved { restart: vec![] });
        let text = std::fs::read_to_string(h.file()).unwrap();
        assert!(text.contains("cloud_env_id = \"env_01Hx\""), "{text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(h.file()).unwrap().permissions().mode();
            assert_eq!(m & 0o777, 0o600);
        }
        // Nothing else was written: only the user file (and its folder) exist.
        let all: Vec<_> = walk(h.dir.path());
        assert_eq!(all, vec![h.file()]);
        assert!(read(&env).can_undo);
        let undone = perform(&env, &running(&env), Request::Undo { seq: 2 });
        assert_eq!(undone.outcome, Outcome::Undone);
        assert!(!h.file().exists());
    }

    fn walk(p: &Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(p).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    #[test]
    fn a_file_changed_after_load_is_not_overwritten() {
        let h = Home::new();
        let env = h.env();
        std::fs::create_dir_all(h.file().parent().unwrap()).unwrap();
        std::fs::write(h.file(), "[[environments]]\nid = \"dev\"\n").unwrap();
        let d = read(&env);
        std::fs::write(h.file(), "[[environments]]\nid = \"dev\"\nprompt = \"x\"\n").unwrap();
        let done = perform(
            &env,
            &running(&env),
            save_req(3, add_env("prod"), d.hash, false),
        );
        assert_eq!(done.outcome, Outcome::Changed);
        // Reload and re-apply: the same draft over the new text.
        let d = read(&env);
        let done = perform(
            &env,
            &running(&env),
            save_req(4, add_env("prod"), d.hash, false),
        );
        assert!(matches!(done.outcome, Outcome::Saved { .. }), "{done:?}");
        let text = std::fs::read_to_string(h.file()).unwrap();
        assert!(text.contains("prompt = \"x\"") && text.contains("id = \"prod\""));
    }

    #[test]
    fn a_web_change_waits_for_a_restart_a_notify_change_does_not() {
        let h = Home::new();
        let env = h.env();
        let d = read(&env);
        let notify = Edits {
            sets: vec![("notify.sound".into(), toml::Value::Boolean(false))],
            ..Edits::default()
        };
        let done = perform(&env, &running(&env), save_req(5, notify, d.hash, false));
        assert_eq!(done.outcome, Outcome::Saved { restart: vec![] });
        let d = read(&env);
        let web = Edits {
            sets: vec![("update.auto".into(), toml::Value::Boolean(false))],
            ..Edits::default()
        };
        let done = perform(&env, &running(&env), save_req(6, web, d.hash, false));
        assert_eq!(
            done.outcome,
            Outcome::Saved {
                restart: vec!["update".into()]
            }
        );
    }

    #[test]
    fn safe_mode_saves_a_repair_and_refuses_a_new_problem() {
        let h = Home::new();
        let env = h.env();
        std::fs::create_dir_all(h.file().parent().unwrap()).unwrap();
        std::fs::write(
            h.file(),
            "[[repos]]\nslug = \"acme/api\"\nenvironment = \"ghost\"\n",
        )
        .unwrap();
        let d = read(&env);
        assert!(!d.problems.is_empty(), "the file does not load");
        let fine = Edits {
            sets: vec![("notify.sound".into(), toml::Value::Boolean(false))],
            ..Edits::default()
        };
        let done = perform(&env, &running(&env), save_req(7, fine, d.hash, true));
        assert!(matches!(done.outcome, Outcome::Saved { .. }), "{done:?}");
        let d = read(&env);
        let bad = Edits {
            sets: vec![(
                "global.default_environment".into(),
                toml::Value::String("ghost2".into()),
            )],
            ..Edits::default()
        };
        let done = perform(&env, &running(&env), save_req(8, bad, d.hash, true));
        assert!(
            matches!(done.outcome, Outcome::Failed(ref m) if m.contains("ghost2")),
            "{done:?}"
        );
    }

    #[test]
    fn repair_writes_only_the_user_file() {
        let h = Home::new();
        let env = h.env();
        let other = h.dir.path().join("neil.toml");
        std::fs::write(&other, "").unwrap();
        let e = repair_user(&env, &other, &Edits::default(), &content_hash(Some(b"")));
        assert!(matches!(e, Err(WriteError::NotUserConfig(_))));
    }
}
