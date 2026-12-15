//! Folder completion, fuzzy ranking and repository search (onboarding §12).
use neil_core::onboard::Probe;
use neil_core::onboard::pick::{
    RepoFinder, Source, complete_dir, expand, fuzzy_filter, fuzzy_score, gh_labels, gh_open_prs,
    gh_repo_list, gh_search, tilde,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

const HOME: &str = "/home/u";

#[derive(Default, Clone)]
struct Fake {
    files: HashSet<PathBuf>,
    dirs: HashMap<PathBuf, Vec<String>>,
    bins: HashMap<String, PathBuf>,
    cmds: HashMap<String, (i32, String)>,
}

impl Fake {
    fn dir(mut self, p: &str, names: &[&str]) -> Self {
        self.dirs
            .insert(p.into(), names.iter().map(|s| s.to_string()).collect());
        self
    }
    fn repo(mut self, p: &str, slug: &str) -> Self {
        self.dirs.insert(p.into(), vec![".git".into()]);
        self.dirs.insert(format!("{p}/.git").into(), vec![]);
        self.cmds.insert(
            format!("/usr/bin/git -C {p} remote get-url origin"),
            (0, format!("git@github.com:{slug}.git\n")),
        );
        self
    }
    fn bin(mut self, name: &str, at: &str) -> Self {
        self.bins.insert(name.into(), at.into());
        self.files.insert(at.into());
        self
    }
    fn cmd(mut self, line: &str, out: &str) -> Self {
        self.cmds.insert(line.into(), (0, out.into()));
        self
    }
}

impl Probe for Fake {
    fn env(&self, _: &str) -> Option<String> {
        None
    }
    fn is_file(&self, p: &Path) -> bool {
        self.files.contains(p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.dirs.contains_key(p)
    }
    fn read_dir_names(&self, p: &Path, max: usize) -> Vec<String> {
        self.dirs
            .get(p)
            .map(|v| v.iter().take(max).cloned().collect())
            .unwrap_or_default()
    }
    fn which(&self, name: &str) -> Option<PathBuf> {
        self.bins.get(name).cloned()
    }
    fn run(&self, bin: &Path, args: &[&str], _: Duration) -> Option<(i32, String)> {
        let line = format!("{} {}", bin.display(), args.join(" "));
        self.cmds.get(line.trim()).cloned()
    }
}

fn home_tree() -> Fake {
    Fake::default()
        .dir(
            HOME,
            &["src", "Documents", ".config", "Downloads", "notes.txt"],
        )
        .dir("/home/u/src", &["api", "web", "Apps"])
        .dir("/home/u/src/api", &[])
        .dir("/home/u/src/web", &[])
        .dir("/home/u/src/Apps", &[])
        .dir("/home/u/Documents", &[])
        .dir("/home/u/Downloads", &[])
        .dir("/home/u/.config", &[])
}

#[test]
fn completes_folders_under_tilde() {
    let p = home_tree();
    let h = Path::new(HOME);
    assert_eq!(
        complete_dir(&p, "~/D", h, 6),
        ["~/Documents/", "~/Downloads/"]
    );
    assert_eq!(
        complete_dir(&p, "~/src/", h, 6),
        ["~/src/api/", "~/src/Apps/", "~/src/web/"]
    );
    // Case is ignored, exact case first.
    assert_eq!(
        complete_dir(&p, "~/src/a", h, 6),
        ["~/src/api/", "~/src/Apps/"]
    );
    assert_eq!(complete_dir(&p, "~/src/a", h, 1), ["~/src/api/"]);
}

#[test]
fn completion_hides_dotfolders_and_files() {
    let p = home_tree();
    let h = Path::new(HOME);
    let all = complete_dir(&p, "~/", h, 10);
    assert!(!all.iter().any(|s| s.contains(".config")));
    assert!(!all.iter().any(|s| s.contains("notes")));
    assert_eq!(complete_dir(&p, "~/.c", h, 10), ["~/.config/"]);
    // Bare text completes in the home folder; absolute paths work too.
    assert_eq!(complete_dir(&p, "sr", h, 6), ["~/src/"]);
    assert_eq!(
        complete_dir(&p, "/home/u/src/w", h, 6),
        ["/home/u/src/web/"]
    );
    assert!(complete_dir(&p, "", h, 6).is_empty());
    assert!(complete_dir(&p, "~/nope/x", h, 6).is_empty());
}

#[test]
fn expand_and_tilde_round_trip() {
    let h = Path::new(HOME);
    assert_eq!(expand("~/src", h), PathBuf::from("/home/u/src"));
    assert_eq!(expand("~", h), PathBuf::from(HOME));
    assert_eq!(expand("/opt", h), PathBuf::from("/opt"));
    assert_eq!(tilde(Path::new("/home/u/src"), h), "~/src");
    assert_eq!(tilde(Path::new("/opt"), h), "/opt");
}

#[test]
fn fuzzy_ranks_name_prefix_over_scattered_letters() {
    assert!(fuzzy_score("xyz", "acme/api").is_none());
    assert_eq!(fuzzy_score("", "acme/api"), Some(0));
    let hits = fuzzy_filter("api", ["other/rapid-io", "acme/api", "zeta/a-p-i"]);
    assert_eq!(hits[0], "acme/api");
    assert_eq!(hits.len(), 3);
    // Subsequence across owner and name.
    let hits = fuzzy_filter("acweb", ["acme/web", "acme/api", "bob/web"]);
    assert_eq!(hits, ["acme/web"]);
    // Case-insensitive.
    assert_eq!(fuzzy_filter("NEIL", ["u/neil"]), ["u/neil"]);
}

#[test]
fn gh_list_and_search_parse_lines_and_drop_a_cut_line() {
    let gh = "/usr/bin/gh";
    let p = Fake::default().bin("gh", gh).cmd(
        "/usr/bin/gh repo list --limit 100 --json nameWithOwner --jq .[].nameWithOwner",
        "acme/api\nacme/web\nnot a slug\nacme/api\n",
    );
    let got: Vec<String> = gh_repo_list(&p, Path::new(gh), 100)
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(got, ["acme/api", "acme/web"]);
    let p = p.cmd(
        "/usr/bin/gh search repos tokio --limit 10 --json fullName --jq .[].fullName",
        "tokio-rs/tokio\n",
    );
    assert_eq!(gh_search(&p, Path::new(gh), "tokio", 10).len(), 1);
    // A query that looks like a flag is never passed to gh.
    assert!(gh_search(&p, Path::new(gh), "--help", 10).is_empty());
    // Failure yields nothing.
    assert!(gh_search(&p, Path::new(gh), "nothing", 10).is_empty());
}

#[test]
fn finder_lists_local_first_then_github_without_duplicates() {
    let p = Fake::default()
        .bin("git", "/usr/bin/git")
        .bin("gh", "/usr/bin/gh")
        .dir("/home/u/src", &["api", "web"])
        .repo("/home/u/src/api", "acme/api")
        .repo("/home/u/src/web", "acme/web")
        .cmd(
            "/usr/bin/gh search repos api --limit 10 --json fullName --jq .[].fullName",
            "acme/api\nother/api-kit\n",
        );
    let f = RepoFinder::new(
        Box::new(p),
        vec!["/home/u/src".into()],
        Some("/usr/bin/gh".into()),
    );
    assert_eq!(f.local().len(), 2);
    let got: Vec<(String, Source)> = f
        .search("api", 10)
        .into_iter()
        .map(|x| (x.slug.to_string(), x.source))
        .collect();
    assert_eq!(
        got,
        [
            ("acme/api".into(), Source::Local),
            ("other/api-kit".into(), Source::GitHub)
        ]
    );
    assert!(f.search("  ", 10).is_empty());
    assert_eq!(f.search("api", 1).len(), 1);
}

#[test]
fn gh_open_prs_parse_number_and_title() {
    let gh = "/usr/bin/gh";
    let p = Fake::default().bin("gh", gh).cmd(
        r#"/usr/bin/gh pr list --repo acme/widgets --state open --limit 30 --json number,title --jq .[] | "\(.number)\t\(.title[0:80])""#,
        "12\tFix the build\nnope\n7\tAdd \u{1b}docs\n",
    );
    let slug = "acme/widgets".parse().unwrap();
    assert_eq!(
        gh_open_prs(&p, Path::new(gh), &slug, 30),
        [
            (12, "Fix the build".to_string()),
            (7, "Add docs".to_string())
        ]
    );
    let other = "acme/api".parse().unwrap();
    assert!(gh_open_prs(&p, Path::new(gh), &other, 30).is_empty());
}

#[test]
fn gh_labels_sorted_deduped_clean() {
    let gh = "/usr/bin/gh";
    let p = Fake::default().bin("gh", gh).cmd(
        "/usr/bin/gh label list --repo acme/widgets --limit 200 --json name --jq .[].name",
        "bug\nZed\nalpha\nbug\n\nrea\u{1b}dy\n",
    );
    let slug = "acme/widgets".parse().unwrap();
    assert_eq!(
        gh_labels(&p, Path::new(gh), &slug),
        ["alpha", "bug", "ready", "Zed"]
    );
    let other = "acme/api".parse().unwrap();
    assert!(gh_labels(&p, Path::new(gh), &other).is_empty());
}
