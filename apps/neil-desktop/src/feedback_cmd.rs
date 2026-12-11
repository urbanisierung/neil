//! `neil feedback [bug|feature|idea] [--print]` and the environment facts the GUI dialog
//! uses. Neil sends nothing: it builds a prefilled GitHub issue link (docs/FEEDBACK.md); the
//! user reviews and submits the issue in the browser.
use crate::{connect, wire};
use neil_runner::feedback::{AgentDraft, Draft, EnvFacts, Kind, MAX_AGENT_PER_DAY, build};
use neil_storage::Db;
use std::{
    io::{IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

/// Cargo features of this build that matter in a bug report.
pub fn build_features() -> Vec<&'static str> {
    [
        ("web", cfg!(feature = "web")),
        ("os-notify", cfg!(feature = "os-notify")),
        ("gui", cfg!(feature = "gui")),
        ("ghostty", cfg!(feature = "ghostty")),
        ("keychain", cfg!(feature = "keychain")),
        ("plugins", cfg!(feature = "plugins")),
    ]
    .into_iter()
    .filter_map(|(n, on)| on.then_some(n))
    .collect()
}

/// The only environment facts that may go into an issue. Runs `claude --version` (blocking,
/// at most a few seconds): call it off the UI thread. Only the version number survives.
pub fn env_facts(claude_bin: &str, gui: bool) -> EnvFacts {
    let out = connect::run_capture(
        Path::new(claude_bin),
        &["--version"],
        Duration::from_secs(5),
    )
    .filter(|(code, _)| *code == 0)
    .map(|(_, o)| o);
    EnvFacts::new(&build_features(), gui, out.as_deref())
}

fn home() -> Option<String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
}

/// What `neil feedback` was asked.
pub struct Args {
    pub kind: Option<String>,
    pub title: Option<String>,
    pub text: Option<String>,
    pub no_env: bool,
    pub print: bool,
}

fn prompt(label: &str) -> String {
    eprint!("{label}");
    let _ = std::io::stderr().flush();
    let mut s = String::new();
    let _ = std::io::stdin().read_line(&mut s);
    s.trim_end().to_string()
}

pub fn run(a: Args, paths: &[PathBuf]) -> ExitCode {
    let kind = match a.kind.as_deref() {
        None => Kind::Bug,
        Some(k) => match Kind::parse(k) {
            Some(k) => k,
            None => {
                eprintln!("neil feedback: unknown kind `{k}` (bug, feature or idea)");
                return ExitCode::from(2);
            }
        },
    };
    let tty = std::io::stdin().is_terminal();
    let (mut title, mut text) = (a.title.unwrap_or_default(), a.text.unwrap_or_default());
    if title.is_empty() && text.is_empty() && !tty {
        // Piped: the first line is the title, the rest the text.
        let mut all = String::new();
        let _ = std::io::stdin().read_to_string(&mut all);
        let (t, rest) = all.split_once('\n').unwrap_or((all.as_str(), ""));
        title = t.trim().to_string();
        text = rest.trim().to_string();
    } else if tty {
        if title.is_empty() {
            title = prompt(&format!("{} - title: ", kind.label()));
        }
        if text.is_empty() {
            eprintln!("Details (finish with an empty line):");
            loop {
                let l = prompt("");
                if l.is_empty() {
                    break;
                }
                text.push_str(&l);
                text.push('\n');
            }
        }
    }
    if title.trim().is_empty() {
        eprintln!("neil feedback: a title is needed (--title or the first line on stdin)");
        return ExitCode::from(2);
    }
    if text.trim().is_empty() {
        text = title.clone();
    }
    let cfg = match wire::startup(paths) {
        wire::Startup::Ready(c, _) => c,
        wire::Startup::Safe(_) => neil_core::config::Config::default(),
    };
    let env = env_facts(&cfg.global.claude_bin, cfg!(feature = "gui"));
    let built = build(
        &Draft {
            kind,
            title,
            text,
            include_env: !a.no_env,
        },
        &env,
        home().as_deref(),
    );
    eprintln!("This is exactly what the issue will contain:\n");
    eprintln!("{}\n", built.preview());
    let hidden = built.scrubbed.summary();
    if !hidden.is_empty() {
        eprintln!("hidden before sending: {hidden}");
    }
    if built.truncated {
        eprintln!("the text was cut to fit the link");
    }
    if a.print {
        println!("{}", built.url);
        return ExitCode::SUCCESS;
    }
    match connect::open_url(&built.url) {
        Ok(()) => {
            eprintln!("Opened GitHub: review the issue and press Submit there. Neil sent nothing.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Could not open a browser ({e}). Open this link yourself:");
            println!("{}", built.url);
            ExitCode::from(1)
        }
    }
}

// ---------- agent drafts ----------
//
// `neil feedback draft`: stored scrubbed and size-capped in `ui_kv`, at most
// `MAX_AGENT_PER_DAY` per local day. The text is data: it is shown to the user and never given
// to a model; nothing here opens a browser or submits.

const DRAFT_PREFIX: &str = "feedback.draft.";
const COUNT_KEY: &str = "feedback.draft_count";

/// Stores an agent draft. Refused after [`MAX_AGENT_PER_DAY`] for the local day (deleting a
/// draft does not give the slot back).
pub fn store_agent(db: &Db, d: &AgentDraft, today: &str) -> Result<(), String> {
    let n = match db.ui_kv_get(COUNT_KEY).ok().flatten() {
        Some(v) => match v.split_once(':') {
            Some((dy, n)) if dy == today => n.parse::<u32>().unwrap_or(MAX_AGENT_PER_DAY),
            _ => 0,
        },
        None => 0,
    };
    if n >= MAX_AGENT_PER_DAY {
        return Err(format!(
            "limit reached: {MAX_AGENT_PER_DAY} feedback drafts per day"
        ));
    }
    db.ui_kv_set(&format!("{DRAFT_PREFIX}{}", d.id), &d.to_json())
        .map_err(|e| e.to_string())?;
    db.ui_kv_set(COUNT_KEY, &format!("{today}:{}", n + 1))
        .map_err(|e| e.to_string())
}

/// The waiting agent drafts, oldest first. A damaged row is skipped.
#[cfg(any(feature = "app-handle", test))]
pub fn list_agent(db: &Db) -> Vec<AgentDraft> {
    let mut v: Vec<AgentDraft> = db
        .ui_kv_list(DRAFT_PREFIX)
        .unwrap_or_default()
        .iter()
        .filter_map(|(_, s)| AgentDraft::from_json(s))
        .collect();
    neil_core::sort::by(&mut *v, |a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    v
}

#[cfg(any(feature = "app-handle", test))]
pub fn remove_agent(db: &Db, id: &str) {
    let _ = db.ui_kv_delete(&format!("{DRAFT_PREFIX}{id}"));
}

/// `neil feedback draft --kind K --text T|-  [--agent NAME]`: leaves a draft in the needs-me
/// queue. Reads stdin for `-`. Never opens a browser, never submits.
pub fn run_draft(kind: &str, text: &str, agent: Option<&str>, paths: &[PathBuf]) -> ExitCode {
    let Some(kind) = Kind::parse(kind) else {
        eprintln!("neil feedback draft: unknown kind `{kind}` (bug, feature or improvement)");
        return ExitCode::from(2);
    };
    let mut raw = text.to_string();
    if text == "-" {
        raw.clear();
        // Bounded: more than this is never kept anyway.
        let _ = std::io::stdin().take(64 * 1024).read_to_string(&mut raw);
    }
    let now = crate::ledger_cmd::now_unix();
    let Some(d) = AgentDraft::new(kind, agent.unwrap_or("agent"), &raw, now, home().as_deref())
    else {
        eprintln!("neil feedback draft: the text is empty");
        return ExitCode::from(2);
    };
    let cfg = match wire::startup(paths) {
        wire::Startup::Ready(c, _) => c,
        wire::Startup::Safe(_) => neil_core::config::Config::default(),
    };
    let dir = wire::data_dir(&cfg);
    let res = neil_storage::private_data_dir(&dir)
        .map_err(|e| e.to_string())
        .and_then(|()| Db::open(&dir.join("neil.db")).map_err(|e| e.to_string()))
        .and_then(|db| {
            let today =
                neil_core::ledger::parse::day_string(now, crate::ledger_cmd::local_offset())
                    .unwrap_or_default();
            store_agent(&db, &d, &today)
        });
    match res {
        Ok(()) => {
            eprintln!(
                "Feedback draft saved as \"{}\". It waits in Neil's needs-me queue: the user reviews it and decides. Nothing was sent.",
                d.title
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("neil feedback draft: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_drafts_limit_per_day_and_list_oldest_first() {
        let db = Db::open_in_memory().unwrap();
        for i in 0..MAX_AGENT_PER_DAY {
            let d = AgentDraft::new(
                Kind::Bug,
                "a",
                &format!("t{i}\nb"),
                100 + i64::from(i),
                None,
            )
            .unwrap();
            store_agent(&db, &d, "2026-12-05").unwrap();
        }
        let extra = AgentDraft::new(Kind::Bug, "a", "late", 999, None).unwrap();
        assert!(store_agent(&db, &extra, "2026-12-05").is_err());
        assert!(store_agent(&db, &extra, "2026-12-06").is_ok());
        let l = list_agent(&db);
        assert_eq!(l.len(), 6);
        assert_eq!(l[0].title, "t0");
        remove_agent(&db, &l[0].id);
        assert_eq!(list_agent(&db).len(), 5);
        db.ui_kv_set("feedback.draft.bad", "{").unwrap();
        assert_eq!(list_agent(&db).len(), 5);
    }
}
