//! Output parsers of watches (docs/WATCHES.md, docs/design/tui/14-watch-design.md §5).
//!
//! A [`Watcher`] is fed the kept (redacted) output lines of a service, one by one, and says
//! what they mean as a [`Summary`]: one of the shared [`State`]s, "needs you", one line for
//! the row and a small table for Details. Pure and bounded: no I/O, at most [`MAX_ROWS`]
//! rows, [`MAX_JSON`] bytes of buffered JSON. The service host runs it on its reader thread.

use crate::kind::State;
use std::collections::BTreeMap;

/// Rows a summary table keeps.
pub const MAX_ROWS: usize = 64;
/// Characters a table cell keeps.
pub const MAX_CELL: usize = 60;
/// Bytes of JSON output a watcher buffers before it gives up on the document.
pub const MAX_JSON: usize = 4 << 20;
/// Most `ok` or `fail` patterns of one command.
pub const MAX_PATTERNS: usize = 16;
/// Longest pattern, in characters.
pub const MAX_PATTERN: usize = 200;
/// Characters of the summary line.
const MAX_TEXT: usize = 200;

/// What turns output into state. The stored names are in [`Parser::NAMES`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Parser {
    /// `kubectl get pods` (table, `-w`, `-o wide`, `-A`, `-o json`).
    KubectlPods,
    /// `kubectl rollout status`.
    KubectlRollout,
    /// `docker ps`, `docker compose ps`, `podman ps` (table or `--format json`).
    DockerPs,
    /// The command's own `ok` and `fail` patterns.
    Rules,
    /// Exit code only (the service's own glyphs).
    #[default]
    None,
}

impl Parser {
    /// Setting names (`parser = …`); `auto` picks from the argv.
    pub const NAMES: &[&str] = &[
        "auto",
        "kubectl-pods",
        "kubectl-rollout",
        "docker-ps",
        "rules",
        "none",
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Parser::KubectlPods => "kubectl-pods",
            Parser::KubectlRollout => "kubectl-rollout",
            Parser::DockerPs => "docker-ps",
            Parser::Rules => "rules",
            Parser::None => "none",
        }
    }

    /// The parser setting `name` means for `argv` (`auto` or absent: detected; with rules,
    /// detection falls back to `rules`). `None` for an unknown name.
    pub fn resolve(name: Option<&str>, argv: &[String], has_rules: bool) -> Option<Parser> {
        Some(match name.unwrap_or("auto") {
            "auto" => detect(argv).unwrap_or(if has_rules {
                Parser::Rules
            } else {
                Parser::None
            }),
            "kubectl-pods" => Parser::KubectlPods,
            "kubectl-rollout" => Parser::KubectlRollout,
            "docker-ps" => Parser::DockerPs,
            "rules" => Parser::Rules,
            "none" => Parser::None,
            _ => return None,
        })
    }
}

fn base(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// The parser an argv calls for, by its program and words (no shell is looked into).
pub fn detect(argv: &[String]) -> Option<Parser> {
    let prog = base(argv.first()?);
    // Words that are not flags (a flag's value may follow it: skip `-n demo`-like pairs only
    // for the known value flags).
    let mut words = vec![];
    let mut it = argv[1..].iter();
    while let Some(w) = it.next() {
        if matches!(
            w.as_str(),
            "-n" | "--namespace"
                | "--context"
                | "--kubeconfig"
                | "-l"
                | "--selector"
                | "-f"
                | "--file"
                | "-p"
                | "--project-name"
        ) {
            it.next();
        } else if !w.starts_with('-') {
            words.push(w.as_str());
        }
    }
    match (prog, words.as_slice()) {
        ("kubectl" | "oc", ["get", "po" | "pod" | "pods", ..]) => Some(Parser::KubectlPods),
        ("kubectl" | "oc", ["rollout", "status", ..]) => Some(Parser::KubectlRollout),
        ("docker" | "podman", ["ps", ..] | ["container", "ls" | "ps", ..]) => {
            Some(Parser::DockerPs)
        }
        ("docker" | "podman", ["compose", "ps", ..]) => Some(Parser::DockerPs),
        ("docker-compose" | "podman-compose", ["ps", ..]) => Some(Parser::DockerPs),
        _ => None,
    }
}

/// The argv of the one-shot `kubectl get pods` that lists what a `kubectl get pods -w` watch
/// shows, to reconcile deleted pods (a `-w` table never says a pod went away). It is the same
/// argv without `-w`/`--watch`/`--watch-only`, with the same `-n`/`-A`/`-l`/`--field-selector`
/// and context flags. `None` (derived by words only, no shell): not a pods watch, one
/// `--output-watch-events` (it says deletions itself), `-o` other than `wide`, or any flag
/// not on the short list of known ones.
pub fn reconcile_argv(argv: &[String]) -> Option<Vec<String>> {
    // Flags that take one value; flags without one.
    const VALUE: &[&str] = &[
        "-n",
        "--namespace",
        "-l",
        "--selector",
        "--field-selector",
        "--context",
        "--kubeconfig",
        "-s",
        "--server",
        "--cluster",
        "--user",
    ];
    const PLAIN: &[&str] = &["-A", "--all-namespaces", "--ignore-not-found"];
    const WATCH: &[&str] = &["-w", "--watch", "--watch-only"];
    let prog = argv.first()?;
    if prog.rsplit('/').next() != Some("kubectl") {
        return None;
    }
    let mut out = vec![prog.clone()];
    let (mut watching, mut pos) = (false, 0);
    let mut it = argv[1..].iter();
    while let Some(a) = it.next() {
        if WATCH.contains(&a.as_str()) {
            watching = true;
        } else if PLAIN.contains(&a.as_str()) {
            out.push(a.clone());
        } else if VALUE.contains(&a.as_str()) {
            out.push(a.clone());
            out.push(it.next()?.clone());
        } else if a == "-o" || a == "--output" {
            if it.next()? != "wide" {
                return None;
            }
            out.extend([a.clone(), "wide".into()]);
        } else if let Some((f, v)) = a.split_once('=')
            && ((VALUE.contains(&f) && f.starts_with("--")) || (f == "--output" && v == "wide"))
        {
            out.push(a.clone());
        } else if a == "-owide" {
            out.push(a.clone());
        } else if a.starts_with('-') {
            return None;
        } else {
            pos += 1;
            match (pos, a.as_str()) {
                (1, "get") | (2, "pods" | "pod" | "po") => {}
                (1 | 2, _) => return None,
                // Pod names.
                _ => {}
            }
            out.push(a.clone());
        }
    }
    (watching && pos >= 2).then_some(out)
}

/// What a watch's output says now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub state: State,
    /// Something is wrong: the row needs you.
    pub needs: bool,
    /// One line for the row and Details.
    pub text: String,
    /// Table header for Details (empty: no table).
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

fn cap(s: &str, n: usize) -> String {
    let one: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    match one.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", &one[..i]),
        None => one,
    }
}

/// How a pod or container status reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Health {
    Bad,
    Wait,
    Good,
}

fn health_of(h: Health) -> State {
    match h {
        Health::Bad => State::Failed,
        Health::Wait => State::Waiting,
        Health::Good => State::Ok,
    }
}

const BAD_POD: &[&str] = &[
    "CrashLoopBackOff",
    "Error",
    "ImagePullBackOff",
    "ErrImagePull",
    "OOMKilled",
    "CreateContainerConfigError",
    "CreateContainerError",
    "InvalidImageName",
    "RunContainerError",
    "Failed",
    "Evicted",
    "Unknown",
    "ContainerStatusUnknown",
];

fn pod_health(status: &str, ready: &str) -> Health {
    let s = status.trim();
    if BAD_POD.contains(&s) || s.starts_with("Init:Error") || s.starts_with("Init:CrashLoop") {
        return Health::Bad;
    }
    match s {
        "Completed" | "Succeeded" => Health::Good,
        "Running" => match ready.split_once('/') {
            Some((a, b)) if a.trim() == b.trim() => Health::Good,
            Some(_) => Health::Wait,
            None => Health::Good,
        },
        _ => Health::Wait,
    }
}

#[derive(Clone, Debug)]
struct Pod {
    ready: String,
    status: String,
    restarts: u64,
    restarts_text: String,
    age: String,
    /// The [`Watcher::mark`] of the line that last set this row (a snapshot never overrides
    /// a newer line).
    at: u64,
}

/// Column positions of a `kubectl get pods` table.
#[derive(Clone, Copy, Debug)]
struct PodCols {
    ns: Option<usize>,
    name: usize,
    ready: usize,
    status: usize,
    restarts: Option<usize>,
    age: Option<usize>,
}

fn pod_cols(line: &str) -> Option<PodCols> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let at = |k: &str| w.iter().position(|x| *x == k);
    Some(PodCols {
        ns: at("NAMESPACE"),
        name: at("NAME")?,
        ready: at("READY")?,
        status: at("STATUS")?,
        restarts: at("RESTARTS"),
        age: at("AGE"),
    })
}

/// One `docker ps` / `compose ps` container.
#[derive(Clone, Debug)]
struct Ctr {
    status: String,
    health: Health,
}

fn docker_health(status: &str) -> Health {
    let s = status.to_ascii_lowercase();
    if s.contains("(unhealthy)")
        || s.starts_with("restarting")
        || s.starts_with("dead")
        || s.starts_with("removing")
    {
        return Health::Bad;
    }
    if let Some(rest) = s.strip_prefix("exited") {
        let code = rest
            .trim()
            .strip_prefix('(')
            .and_then(|r| r.split(')').next())
            .and_then(|c| c.trim().parse::<i64>().ok());
        return if code == Some(0) {
            Health::Good
        } else {
            Health::Bad
        };
    }
    if s.contains("health: starting") || s.starts_with("created") || s.starts_with("paused") {
        return Health::Wait;
    }
    if s.starts_with("up") || s == "running" {
        return Health::Good;
    }
    Health::Wait
}

/// Header cells of a table whose columns are 2+ spaces apart: (name, first char index).
fn header_cols(line: &str) -> Vec<(String, usize)> {
    let c: Vec<char> = line.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        if c[i] == ' ' {
            i += 1;
            continue;
        }
        let start = i;
        while i < c.len() && !(c[i] == ' ' && (i + 1 >= c.len() || c[i + 1] == ' ')) {
            i += 1;
        }
        out.push((c[start..i].iter().collect(), start));
    }
    out
}

fn cell(line: &[char], cols: &[(String, usize)], k: usize) -> String {
    let start = cols[k].1.min(line.len());
    let end = cols.get(k + 1).map_or(line.len(), |c| c.1.min(line.len()));
    line[start..end]
        .iter()
        .collect::<String>()
        .trim()
        .to_string()
}

/// Compiled `ok` / `fail` patterns.
#[derive(Clone, Debug, Default)]
struct Rules {
    ok: Vec<regex::Regex>,
    fail: Vec<regex::Regex>,
}

/// Compiles one pattern of a command (bounded size); the error in plain words.
pub fn compile(p: &str) -> Result<regex::Regex, String> {
    if p.chars().count() > MAX_PATTERN {
        return Err(format!("a pattern is at most {MAX_PATTERN} characters"));
    }
    regex::RegexBuilder::new(p)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| format!("pattern {p:?} is not a valid regex: {e}"))
}

fn compile_all(ps: &[String]) -> Result<Vec<regex::Regex>, String> {
    if ps.len() > MAX_PATTERNS {
        return Err(format!("at most {MAX_PATTERNS} patterns"));
    }
    ps.iter().map(|p| compile(p)).collect()
}

/// Reads the output of one watch, line by line.
#[derive(Clone, Debug)]
pub struct Watcher {
    parser: Parser,
    rules: Rules,
    once: bool,
    pod_cols: Option<PodCols>,
    pods: BTreeMap<String, Pod>,
    docker_cols: Vec<(String, usize)>,
    ctrs: BTreeMap<String, Ctr>,
    json: String,
    json_full: bool,
    hit: Option<(State, String)>,
    exit: Option<i32>,
    /// The summary of the run before (shown until this run says something).
    prev: Option<Summary>,
    /// Counts the rows set by lines (see [`Watcher::mark`]).
    seq: u64,
}

impl Watcher {
    /// A watcher for `parser`; `once` makes a non-zero exit fail whatever the output said.
    pub fn new(parser: Parser, ok: &[String], fail: &[String], once: bool) -> Result<Self, String> {
        Ok(Self {
            parser,
            rules: Rules {
                ok: compile_all(ok)?,
                fail: compile_all(fail)?,
            },
            once,
            pod_cols: None,
            pods: BTreeMap::new(),
            docker_cols: vec![],
            ctrs: BTreeMap::new(),
            json: String::new(),
            json_full: false,
            hit: None,
            exit: None,
            prev: None,
            seq: 0,
        })
    }

    pub fn parser(&self) -> Parser {
        self.parser
    }

    /// A new run starts: what this run reads replaces the last run's, which shows until then.
    pub fn reset(&mut self) {
        let prev = self.current().or(self.prev.take());
        self.pod_cols = None;
        self.pods.clear();
        self.docker_cols.clear();
        self.ctrs.clear();
        self.json.clear();
        self.json_full = false;
        self.hit = None;
        self.exit = None;
        self.prev = prev;
    }

    /// A point in the line stream. Take it before a one-shot `kubectl get pods` starts and pass
    /// it to [`Watcher::reconcile`]: rows a watch line set after it are newer than the snapshot.
    pub fn mark(&self) -> u64 {
        self.seq
    }

    /// Replaces the pod rows by a snapshot (`lines` of a one-shot `kubectl get pods` with the
    /// same selectors): rows the snapshot does not hold are dropped (a `-w` table never says
    /// a pod was deleted); rows a watch line set after `since` stay. `false`: not a pods
    /// watch, or the snapshot is not a pod table (nothing changes).
    pub fn reconcile(&mut self, lines: &[&str], since: u64) -> bool {
        if self.parser != Parser::KubectlPods {
            return false;
        }
        let mut t = self.clone();
        t.pod_cols = None;
        t.pods.clear();
        t.json.clear();
        for l in lines {
            t.feed_pods(l);
        }
        if !t.json.is_empty() {
            return false;
        }
        if t.pod_cols.is_none() {
            // No header: an empty namespace says so; anything else is not a table.
            if !lines.iter().any(|l| l.starts_with("No resources found")) || self.pod_cols.is_none()
            {
                return false;
            }
        }
        self.pods
            .retain(|k, p| t.pods.contains_key(k) || p.at > since);
        for (k, p) in t.pods {
            match self.pods.get(&k) {
                Some(o) if o.at > since => {}
                _ => {
                    self.pods.insert(k, Pod { at: 0, ..p });
                }
            }
        }
        self.pod_cols = self.pod_cols.or(t.pod_cols);
        true
    }

    /// One output line (no newline).
    pub fn feed(&mut self, line: &str) {
        // Rules apply to every parser; a `fail` match wins over an `ok` match on one line.
        if self.rules.fail.iter().any(|r| r.is_match(line)) {
            self.hit = Some((State::Failed, line.trim().to_string()));
        } else if self.rules.ok.iter().any(|r| r.is_match(line)) {
            self.hit = Some((State::Ok, line.trim().to_string()));
        }
        match self.parser {
            Parser::KubectlPods => self.feed_pods(line),
            Parser::KubectlRollout => self.feed_rollout(line),
            Parser::DockerPs => self.feed_docker(line),
            Parser::Rules | Parser::None => {}
        }
    }

    /// The run ended with `code`.
    pub fn finish(&mut self, code: i32) {
        self.exit = Some(code);
        if !self.json.trim().is_empty() {
            self.try_json();
        }
    }

    fn feed_pods(&mut self, line: &str) {
        let t = line.trim_start();
        if t.starts_with('{') || !self.json.is_empty() {
            self.push_json(line);
            return;
        }
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.is_empty() {
            return;
        }
        if w.contains(&"NAME") && w.contains(&"STATUS") && w.contains(&"READY") {
            self.pod_cols = pod_cols(line);
            return;
        }
        let Some(c) = self.pod_cols else { return };
        // `--output-watch-events` puts the event first.
        let (w, deleted) = match w[0] {
            "DELETED" => (&w[1..], true),
            "ADDED" | "MODIFIED" => (&w[1..], false),
            _ => (&w[..], false),
        };
        let get = |i: usize| w.get(i).copied().unwrap_or_default();
        let ns = c.ns.map(get);
        let name = get(c.name);
        if name.is_empty() {
            return;
        }
        let key = match ns {
            Some(n) => format!("{n}/{name}"),
            None => name.to_string(),
        };
        self.seq += 1;
        if deleted {
            self.pods.remove(&key);
            return;
        }
        let (restarts, restarts_text, after) = match c.restarts {
            Some(r) => {
                let n = get(r).parse().unwrap_or(0);
                let mut t = get(r).to_string();
                let mut j = r + 1;
                if get(j).starts_with('(') {
                    while j < w.len() {
                        t.push(' ');
                        t.push_str(w[j]);
                        j += 1;
                        if w[j - 1].ends_with(')') {
                            break;
                        }
                    }
                }
                (n, t, j - (r + 1))
            }
            None => (0, String::new(), 0),
        };
        let age = c
            .age
            .map(|a| get(a + after))
            .unwrap_or_default()
            .to_string();
        if self.pods.len() >= MAX_ROWS * 4 && !self.pods.contains_key(&key) {
            return;
        }
        self.pods.insert(
            key,
            Pod {
                ready: get(c.ready).to_string(),
                status: get(c.status).to_string(),
                restarts,
                restarts_text,
                age,
                at: self.seq,
            },
        );
    }

    fn push_json(&mut self, line: &str) {
        if self.json_full {
            return;
        }
        if self.json.len() + line.len() > MAX_JSON {
            self.json_full = true;
            self.json.clear();
            return;
        }
        self.json.push_str(line);
        self.json.push('\n');
        // A document ends with a `}` at the start of a line (kubectl's indent).
        if line.starts_with('}') {
            self.try_json();
        }
    }

    fn try_json(&mut self) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&self.json) else {
            return;
        };
        self.json.clear();
        match self.parser {
            Parser::KubectlPods => {
                if let Some(items) = v["items"].as_array() {
                    self.pods.clear();
                    for p in items.iter().take(MAX_ROWS * 4) {
                        self.json_pod(p);
                    }
                } else if v["kind"] == "Pod" || v["metadata"].is_object() {
                    self.json_pod(&v);
                }
            }
            Parser::DockerPs => self.json_ctr(&v),
            _ => {}
        }
    }

    fn json_pod(&mut self, p: &serde_json::Value) {
        let Some(name) = p["metadata"]["name"].as_str() else {
            return;
        };
        let cs = p["status"]["containerStatuses"].as_array();
        let total = cs.map_or(0, Vec::len);
        let ready = cs.map_or(0, |c| c.iter().filter(|c| c["ready"] == true).count());
        let restarts: u64 = cs.map_or(0, |c| {
            c.iter().filter_map(|c| c["restartCount"].as_u64()).sum()
        });
        let reason = cs.and_then(|c| {
            c.iter().find_map(|c| {
                (c["state"]["waiting"]["reason"].as_str())
                    .or(c["state"]["terminated"]["reason"].as_str())
            })
        });
        let status = if p["metadata"]["deletionTimestamp"].is_string() {
            "Terminating"
        } else {
            reason
                .or(p["status"]["reason"].as_str())
                .or(p["status"]["phase"].as_str())
                .unwrap_or("Unknown")
        };
        self.pods.insert(
            name.to_string(),
            Pod {
                ready: format!("{ready}/{total}"),
                status: status.to_string(),
                restarts,
                restarts_text: restarts.to_string(),
                age: String::new(),
                at: self.seq,
            },
        );
    }

    fn feed_rollout(&mut self, line: &str) {
        let t = line.trim();
        if t.is_empty() {
            return;
        }
        let low = t.to_ascii_lowercase();
        let st = if low.starts_with("error") || low.contains("exceeded its progress deadline") {
            State::Failed
        } else if low.contains("successfully rolled out") {
            State::Ok
        } else if low.starts_with("waiting for") {
            State::Waiting
        } else {
            return;
        };
        let text = match (st, t.split_once(": ")) {
            (State::Waiting, Some((_, r))) => r.trim_end_matches('.').to_string(),
            _ => t.trim_start_matches("error: ").to_string(),
        };
        // A rule hit is kept apart; the rollout line is the parser's own.
        self.ctrs.clear();
        self.ctrs.insert(
            String::new(),
            Ctr {
                status: text,
                health: match st {
                    State::Failed => Health::Bad,
                    State::Ok => Health::Good,
                    _ => Health::Wait,
                },
            },
        );
    }

    fn feed_docker(&mut self, line: &str) {
        let t = line.trim_start();
        if t.starts_with('{') {
            self.json = t.to_string();
            self.try_json();
            self.json.clear();
            return;
        }
        if t.is_empty() {
            return;
        }
        let up = line.to_ascii_uppercase();
        if line == up && up.contains("STATUS") && (up.contains("NAME") || up.contains("IMAGE")) {
            self.docker_cols = header_cols(line);
            return;
        }
        if self.docker_cols.is_empty() {
            return;
        }
        let c: Vec<char> = line.chars().collect();
        let at = |k: &str| self.docker_cols.iter().position(|(n, _)| n == k);
        let (Some(st), Some(nm)) = (at("STATUS"), at("NAMES").or(at("NAME")).or(at("SERVICE")))
        else {
            return;
        };
        let name = cell(&c, &self.docker_cols, nm);
        let status = cell(&c, &self.docker_cols, st);
        if name.is_empty() || (self.ctrs.len() >= MAX_ROWS && !self.ctrs.contains_key(&name)) {
            return;
        }
        let health = docker_health(&status);
        self.ctrs.insert(name, Ctr { status, health });
    }

    fn json_ctr(&mut self, v: &serde_json::Value) {
        let name = (v["Name"].as_str())
            .or(v["Names"].as_str())
            .or(v["Service"].as_str());
        let Some(name) = name else { return };
        let status = (v["Status"].as_str())
            .or(v["State"].as_str())
            .unwrap_or("unknown")
            .to_string();
        let mut health = docker_health(&status);
        match v["Health"].as_str() {
            Some("unhealthy") => health = Health::Bad,
            Some("starting") if health == Health::Good => health = Health::Wait,
            _ => {}
        }
        if self.ctrs.len() < MAX_ROWS || self.ctrs.contains_key(name) {
            self.ctrs.insert(name.to_string(), Ctr { status, health });
        }
    }

    /// What this run has said so far (`None`: nothing yet).
    fn current(&self) -> Option<Summary> {
        let mut s = match self.parser {
            Parser::KubectlPods => self.pods_summary(),
            Parser::DockerPs => self.docker_summary(),
            Parser::KubectlRollout => (self.ctrs.get("")).map(|c| Summary {
                state: health_of(c.health),
                needs: c.health == Health::Bad,
                text: c.status.clone(),
                ..Summary::default()
            }),
            Parser::Rules | Parser::None => None,
        };
        // A `fail` pattern overrides; an `ok` pattern speaks only when the parser did not.
        match (&self.hit, &mut s) {
            (Some((State::Failed, l)), Some(s)) => {
                s.state = State::Failed;
                s.needs = true;
                s.text = format!("{} · {l}", s.text);
            }
            (Some((st, l)), None) => {
                s = Some(Summary {
                    state: *st,
                    needs: *st == State::Failed,
                    text: l.clone(),
                    ..Summary::default()
                });
            }
            _ => {}
        }
        if let Some(code) = self.exit {
            let failed = code != 0 && (self.once || self.parser == Parser::KubectlRollout);
            if failed {
                let s = s.get_or_insert_with(Summary::default);
                s.state = State::Failed;
                s.needs = true;
                if s.text.is_empty() {
                    s.text = format!("exited {code}");
                }
            } else if code == 0 && self.once && s.is_none() && self.parser != Parser::None {
                s = Some(Summary {
                    state: State::Done,
                    text: "exited 0".into(),
                    ..Summary::default()
                });
            }
        }
        s.map(|mut s| {
            s.text = cap(&s.text, MAX_TEXT);
            s
        })
    }

    /// What the watch says now: this run's reading, else the last run's.
    pub fn summary(&self) -> Option<Summary> {
        self.current().or_else(|| self.prev.clone())
    }

    fn pods_summary(&self) -> Option<Summary> {
        if self.pods.is_empty() {
            return self.pod_cols.map(|_| Summary {
                state: State::Waiting,
                text: "no pods".into(),
                head: vec![],
                ..Summary::default()
            });
        }
        let mut rows: Vec<(Health, &String, &Pod)> = (self.pods.iter())
            .map(|(k, p)| (pod_health(&p.status, &p.ready), k, p))
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)));
        let worst = rows[0].0;
        let n = rows.len();
        let ready = (rows.iter())
            .filter(|(_, _, p)| {
                p.status == "Running" && pod_health(&p.status, &p.ready) == Health::Good
            })
            .count();
        let restarts: u64 = rows.iter().map(|(_, _, p)| p.restarts).sum();
        // The statuses that are not "fine", most urgent first, with their counts.
        let mut odd: Vec<(Health, String, usize)> = vec![];
        for (h, _, p) in &rows {
            if *h == Health::Good {
                continue;
            }
            match odd.iter_mut().find(|o| o.1 == p.status) {
                Some(o) => o.2 += 1,
                None => odd.push((*h, p.status.clone(), 1)),
            }
        }
        let plural = |k: usize, w: &str| format!("{k} {w}{}", if k == 1 { "" } else { "s" });
        let mut parts = vec![plural(n, "pod"), format!("{ready} ready")];
        parts.extend(odd.iter().take(2).map(|(_, s, k)| format!("{k} {s}")));
        if restarts > 0 {
            parts.push(plural(restarts as usize, "restart"));
        }
        let has_age = rows.iter().any(|(_, _, p)| !p.age.is_empty());
        let mut head: Vec<String> = ["NAME", "READY", "STATUS", "RESTARTS"]
            .map(String::from)
            .to_vec();
        if has_age {
            head.push("AGE".into());
        }
        let rows = (rows.iter().take(MAX_ROWS))
            .map(|(_, k, p)| {
                let mut r = vec![
                    cap(k, MAX_CELL),
                    cap(&p.ready, MAX_CELL),
                    cap(&p.status, MAX_CELL),
                    cap(&p.restarts_text, MAX_CELL),
                ];
                if has_age {
                    r.push(cap(&p.age, MAX_CELL));
                }
                r
            })
            .collect();
        Some(Summary {
            state: health_of(worst),
            needs: worst == Health::Bad,
            text: parts.join(" · "),
            head,
            rows,
        })
    }

    fn docker_summary(&self) -> Option<Summary> {
        if self.ctrs.is_empty() {
            return (!self.docker_cols.is_empty() || self.exit.is_some()).then(|| Summary {
                state: State::Waiting,
                text: "no containers".into(),
                ..Summary::default()
            });
        }
        let mut rows: Vec<(&String, &Ctr)> = self.ctrs.iter().collect();
        rows.sort_by(|a, b| a.1.health.cmp(&b.1.health).then(a.0.cmp(b.0)));
        let worst = rows[0].1.health;
        let n = rows.len();
        let up = (rows.iter())
            .filter(|(_, c)| c.health == Health::Good)
            .count();
        let bad = rows.iter().filter(|(_, c)| c.health == Health::Bad).count();
        let wait = n - up - bad;
        let mut parts = vec![
            format!("{n} container{}", if n == 1 { "" } else { "s" }),
            format!("{up} up"),
        ];
        if bad > 0 {
            parts.push(format!("{bad} bad ({})", first_word(&rows[0].1.status)));
        }
        if wait > 0 {
            parts.push(format!("{wait} waiting"));
        }
        Some(Summary {
            state: health_of(worst),
            needs: worst == Health::Bad,
            text: parts.join(" · "),
            head: vec!["NAME".into(), "STATUS".into()],
            rows: (rows.iter().take(MAX_ROWS))
                .map(|(k, c)| vec![cap(k, MAX_CELL), cap(&c.status, MAX_CELL)])
                .collect(),
        })
    }
}

fn first_word(s: &str) -> String {
    let l = s.to_ascii_lowercase();
    if l.contains("unhealthy") {
        return "unhealthy".into();
    }
    s.split_whitespace().next().unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    fn run(p: Parser, text: &str, code: Option<i32>) -> Summary {
        let mut w = Watcher::new(p, &[], &[], false).unwrap();
        for l in text.lines() {
            w.feed(l);
        }
        if let Some(c) = code {
            w.finish(c);
        }
        w.summary().expect("a summary")
    }

    const PODS_W: &str = include_str!("../tests/fixtures/watch/kubectl_pods_w.txt");
    const PODS_WIDE: &str = include_str!("../tests/fixtures/watch/kubectl_pods_wide.txt");
    const PODS_JSON: &str = include_str!("../tests/fixtures/watch/kubectl_pods.json");
    const ROLL_OK: &str = include_str!("../tests/fixtures/watch/kubectl_rollout_ok.txt");
    const ROLL_FAIL: &str = include_str!("../tests/fixtures/watch/kubectl_rollout_fail.txt");
    const COMPOSE: &str = include_str!("../tests/fixtures/watch/docker_compose_ps.txt");
    const COMPOSE_JSON: &str = include_str!("../tests/fixtures/watch/docker_compose_ps.jsonl");
    const DOCKER: &str = include_str!("../tests/fixtures/watch/docker_ps.txt");

    #[test]
    fn detects_from_argv() {
        let d = |s: &str| detect(&argv(s));
        assert_eq!(d("kubectl get pods -n demo -w"), Some(Parser::KubectlPods));
        assert_eq!(d("kubectl -n demo get po"), Some(Parser::KubectlPods));
        assert_eq!(
            d("/usr/local/bin/kubectl get pod -o json"),
            Some(Parser::KubectlPods)
        );
        assert_eq!(
            d("kubectl rollout status deploy/widgets-api -n demo"),
            Some(Parser::KubectlRollout)
        );
        assert_eq!(d("docker compose ps"), Some(Parser::DockerPs));
        assert_eq!(d("docker-compose ps"), Some(Parser::DockerPs));
        assert_eq!(d("docker ps -a"), Some(Parser::DockerPs));
        assert_eq!(d("kubectl logs -f widgets-api"), None);
        assert_eq!(d("tail -f app.log"), None);
        // No shell is looked into.
        assert_eq!(d("sh -c kubectl get pods"), None);
        assert_eq!(
            Parser::resolve(None, &argv("tail -f x"), true),
            Some(Parser::Rules)
        );
        assert_eq!(Parser::resolve(Some("nope"), &[], false), None);
    }

    #[test]
    fn kubectl_watch_lines_replace_the_pod_and_go_bad() {
        let s = run(Parser::KubectlPods, PODS_W, None);
        assert_eq!(s.state, State::Failed);
        assert!(s.needs);
        assert_eq!(s.text, "3 pods · 2 ready · 1 CrashLoopBackOff · 1 restart");
        assert_eq!(s.head, ["NAME", "READY", "STATUS", "RESTARTS", "AGE"]);
        assert_eq!(s.rows.len(), 3);
        // Worst first.
        assert_eq!(
            s.rows[0],
            [
                "widgets-worker-6b7c8d9f-p4r5s",
                "0/1",
                "CrashLoopBackOff",
                "1 (3s ago)",
                "15s"
            ]
        );
    }

    const PODS_SNAP: &str = include_str!("../tests/fixtures/watch/kubectl_pods_snapshot.txt");

    fn lines(s: &str) -> Vec<&str> {
        s.lines().collect()
    }

    #[test]
    fn a_snapshot_drops_pods_the_watch_never_said_were_deleted() {
        let mut w = Watcher::new(Parser::KubectlPods, &[], &[], false).unwrap();
        for l in PODS_W.lines() {
            w.feed(l);
        }
        assert_eq!(w.summary().unwrap().rows.len(), 3);
        let m = w.mark();
        assert!(w.reconcile(&lines(PODS_SNAP), m));
        let s = w.summary().unwrap();
        assert_eq!(s.text, "2 pods · 2 ready");
        assert!(!s.needs);
        assert_eq!(s.state, State::Ok);
    }

    #[test]
    fn a_snapshot_never_overrides_a_newer_line_and_adds_missing_rows() {
        let mut w = Watcher::new(Parser::KubectlPods, &[], &[], false).unwrap();
        w.feed("NAME   READY   STATUS    RESTARTS   AGE");
        w.feed("widgets-api-7d9f8b6c5-x2k4p   1/1   Running   0   3h");
        let m = w.mark();
        // A pod created after the snapshot was taken stays.
        w.feed("widgets-web-5c8d7f9b4-m8n2q   0/1   Pending   0   1s");
        assert!(w.reconcile(&lines(PODS_SNAP), m));
        let s = w.summary().unwrap();
        assert_eq!(s.rows.len(), 2);
        assert!(
            s.rows
                .iter()
                .any(|r| r[0].starts_with("widgets-web") && r[2] == "Pending")
        );
        assert!(!s.rows.iter().any(|r| r[0].starts_with("widgets-worker")));
    }

    #[test]
    fn an_empty_snapshot_clears_and_junk_changes_nothing() {
        let mut w = Watcher::new(Parser::KubectlPods, &[], &[], false).unwrap();
        for l in PODS_W.lines() {
            w.feed(l);
        }
        let m = w.mark();
        assert!(!w.reconcile(&["error: the server is down"], m));
        assert_eq!(w.summary().unwrap().rows.len(), 3);
        assert!(w.reconcile(&["No resources found in demo namespace."], m));
        assert_eq!(w.summary().unwrap().text, "no pods");
        let mut n = Watcher::new(Parser::DockerPs, &[], &[], false).unwrap();
        assert!(!n.reconcile(&lines(PODS_SNAP), 0));
    }

    #[test]
    fn reconcile_argv_is_derived_by_words_or_not_at_all() {
        let d = |s: &str| reconcile_argv(&argv(s));
        assert_eq!(
            d("kubectl get pods -n demo -w -l app=widgets"),
            Some(argv("kubectl get pods -n demo -l app=widgets"))
        );
        assert_eq!(
            d("kubectl -n demo get po --watch -o wide"),
            Some(argv("kubectl -n demo get po -o wide"))
        );
        assert_eq!(
            d("/usr/bin/kubectl get pods -A -w --context=demo"),
            Some(argv("/usr/bin/kubectl get pods -A --context=demo"))
        );
        // Not a watch, not pods, events carry deletions, other outputs, unknown flags.
        assert_eq!(d("kubectl get pods -n demo"), None);
        assert_eq!(d("kubectl get deploy -w"), None);
        assert_eq!(d("kubectl get pods -w --output-watch-events"), None);
        assert_eq!(d("kubectl get pods -w -o json"), None);
        assert_eq!(d("kubectl get pods -w --token abc"), None);
        assert_eq!(d("kubectl get pods -w --no-headers"), None);
        assert_eq!(d("kubectl get pods -w -n"), None);
        // Words stay words: nothing is expanded, no shell runs.
        assert_eq!(
            d("kubectl get pods -w $HOME;x"),
            Some(argv("kubectl get pods $HOME;x"))
        );
        assert_eq!(d("sh -c kubectl"), None);
    }

    #[test]
    fn kubectl_creating_then_running_is_waiting_then_ok() {
        let first: String = PODS_W.lines().take(4).collect::<Vec<_>>().join("\n");
        let s = run(Parser::KubectlPods, &first, None);
        assert_eq!(s.state, State::Waiting);
        assert!(!s.needs);
        assert!(s.text.contains("1 ContainerCreating"), "{}", s.text);
        let ok = "NAME READY STATUS RESTARTS AGE\nwidgets-api-1 1/1 Running 0 1m\n";
        let s = run(Parser::KubectlPods, ok, None);
        assert_eq!((s.state, s.needs), (State::Ok, false));
        assert_eq!(s.text, "1 pod · 1 ready");
    }

    #[test]
    fn kubectl_wide_all_namespaces() {
        let s = run(Parser::KubectlPods, PODS_WIDE, Some(0));
        assert_eq!(s.state, State::Waiting);
        assert_eq!(s.text, "4 pods · 2 ready · 1 Pending · 2 restarts");
        assert_eq!(s.rows[0][0], "demo/widgets-db-0");
        let web = s
            .rows
            .iter()
            .find(|r| r[0].ends_with("web-5c8d7f9b4-m8n2q"))
            .unwrap();
        assert_eq!(web[3], "2 (40m ago)");
        assert_eq!(web[4], "3h");
    }

    #[test]
    fn kubectl_json_list() {
        let s = run(Parser::KubectlPods, PODS_JSON, Some(0));
        assert_eq!(s.state, State::Failed);
        assert!(s.needs);
        assert_eq!(
            s.text,
            "3 pods · 1 ready · 1 CrashLoopBackOff · 1 Pending · 4 restarts"
        );
        assert_eq!(
            s.rows[0],
            [
                "widgets-worker-6b7c8d9f-p4r5s",
                "0/1",
                "CrashLoopBackOff",
                "4"
            ]
        );
    }

    #[test]
    fn rollout_waits_then_ok_or_fails() {
        let mut w = Watcher::new(Parser::KubectlRollout, &[], &[], true).unwrap();
        w.feed(ROLL_OK.lines().next().unwrap());
        let s = w.summary().unwrap();
        assert_eq!(s.state, State::Waiting);
        assert_eq!(s.text, "1 of 3 updated replicas are available");
        let s = run(Parser::KubectlRollout, ROLL_OK, Some(0));
        assert_eq!((s.state, s.needs), (State::Ok, false));
        let s = run(Parser::KubectlRollout, ROLL_FAIL, Some(1));
        assert_eq!((s.state, s.needs), (State::Failed, true));
        assert_eq!(
            s.text,
            "deployment \"widgets-api\" exceeded its progress deadline"
        );
    }

    #[test]
    fn compose_table_by_column_offsets() {
        let s = run(Parser::DockerPs, COMPOSE, Some(0));
        assert_eq!(s.state, State::Failed);
        assert!(s.needs);
        assert_eq!(s.text, "3 containers · 1 up · 2 bad (unhealthy)");
        assert_eq!(s.rows[0], ["widgets-db-1", "Up 2 hours (unhealthy)"]);
        assert_eq!(
            s.rows[1],
            ["widgets-worker-1", "Restarting (1) 5 seconds ago"]
        );
        assert_eq!(s.rows[2], ["widgets-api-1", "Up 2 hours (healthy)"]);
    }

    #[test]
    fn docker_ps_and_json_lines() {
        let s = run(Parser::DockerPs, DOCKER, Some(0));
        assert_eq!((s.state, s.needs), (State::Ok, false));
        assert_eq!(s.text, "2 containers · 2 up");
        assert_eq!(s.rows[0][0], "widgets-api-1");
        let s = run(Parser::DockerPs, COMPOSE_JSON, Some(0));
        assert_eq!(s.state, State::Waiting);
        assert_eq!(s.text, "2 containers · 1 up · 1 waiting");
    }

    #[test]
    fn rules_last_match_wins_and_fail_needs_you() {
        let mut w = Watcher::new(
            Parser::Rules,
            &["listening on".into()],
            &["(?i)panic|error".into()],
            false,
        )
        .unwrap();
        assert_eq!(w.summary(), None);
        w.feed("widgets: listening on :8080");
        assert_eq!(w.summary().unwrap().state, State::Ok);
        w.feed("thread main panicked: oh no");
        let s = w.summary().unwrap();
        assert_eq!((s.state, s.needs), (State::Failed, true));
        assert_eq!(s.text, "thread main panicked: oh no");
        w.feed("widgets: listening on :8080");
        assert_eq!(w.summary().unwrap().state, State::Ok);
    }

    #[test]
    fn once_exit_code_counts() {
        let mut w = Watcher::new(Parser::Rules, &[], &[], true).unwrap();
        w.finish(0);
        assert_eq!(w.summary().unwrap().state, State::Done);
        let mut w = Watcher::new(Parser::DockerPs, &[], &[], true).unwrap();
        for l in DOCKER.lines() {
            w.feed(l);
        }
        w.finish(2);
        let s = w.summary().unwrap();
        assert_eq!((s.state, s.needs), (State::Failed, true));
        // `none` stays silent: the service glyphs speak.
        let mut w = Watcher::new(Parser::None, &[], &[], false).unwrap();
        w.feed("x");
        w.finish(3);
        assert_eq!(w.summary(), None);
    }

    #[test]
    fn reset_keeps_the_last_run_until_the_next_says_something() {
        let mut w = Watcher::new(Parser::DockerPs, &[], &[], true).unwrap();
        for l in DOCKER.lines() {
            w.feed(l);
        }
        w.finish(0);
        w.reset();
        assert_eq!(w.summary().unwrap().text, "2 containers · 2 up");
        w.feed(COMPOSE.lines().next().unwrap());
        w.feed(COMPOSE.lines().nth(2).unwrap());
        assert_eq!(
            w.summary().unwrap().text,
            "1 container · 0 up · 1 bad (unhealthy)"
        );
    }

    #[test]
    fn bad_patterns_are_refused() {
        assert!(Watcher::new(Parser::Rules, &["(".into()], &[], false).is_err());
        assert!(Watcher::new(Parser::Rules, &["x".repeat(201)], &[], false).is_err());
        let many: Vec<String> = (0..17).map(|i| i.to_string()).collect();
        assert!(Watcher::new(Parser::Rules, &many, &[], false).is_err());
    }

    #[test]
    fn bounded() {
        let mut w = Watcher::new(Parser::KubectlPods, &[], &[], false).unwrap();
        w.feed("NAME READY STATUS RESTARTS AGE");
        for i in 0..1000 {
            w.feed(&format!("widgets-{i} 1/1 Running 0 1m"));
        }
        let s = w.summary().unwrap();
        assert_eq!(s.rows.len(), MAX_ROWS);
        // A JSON document that never ends is dropped, not kept.
        let mut w = Watcher::new(Parser::KubectlPods, &[], &[], false).unwrap();
        w.feed("{");
        let big = "x".repeat(1 << 16);
        for _ in 0..80 {
            w.feed(&big);
        }
        assert!(w.json.is_empty() && w.json_full);
    }
}
