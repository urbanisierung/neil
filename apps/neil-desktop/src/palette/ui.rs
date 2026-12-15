//! Rows, actions and prompts of the two modes (`projects` = `np`, `new` = `nn`).
//! `Ui::handle` maps one host line to the lines to send back; all neil access goes through `Neil`.

use super::backend::{Neil, Project, Res};
use super::proto::{self, Req};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const CACHE_TTL: Duration = Duration::from_secs(2);
const PENDING_TTL: Duration = Duration::from_secs(600);
const OTHER: &str = "other";
const TOP: &str = "top";

pub struct Ui<'a> {
    neil: &'a dyn Neil,
    caps: RefCell<HashSet<String>>,
    cache: RefCell<Option<(Instant, Vec<Project>)>>,
    /// token → (project, task, created): the `other` directory step (10 min).
    pending: RefCell<HashMap<String, (i64, String, Instant)>>,
    next: Cell<u64>,
    pub pending_ttl: Duration,
}

type Out = Vec<Value>;

impl<'a> Ui<'a> {
    pub fn new(neil: &'a dyn Neil) -> Self {
        Self {
            neil,
            caps: RefCell::default(),
            cache: RefCell::default(),
            pending: RefCell::default(),
            next: Cell::new(1),
            pending_ttl: PENDING_TTL,
        }
    }

    fn cap(&self, c: &str) -> bool {
        self.caps.borrow().contains(c)
    }

    fn projects(&self) -> Res<Vec<Project>> {
        if let Some((t, v)) = &*self.cache.borrow()
            && t.elapsed() < CACHE_TTL
        {
            return Ok(v.clone());
        }
        let v = self.neil.list()?;
        *self.cache.borrow_mut() = Some((Instant::now(), v.clone()));
        Ok(v)
    }

    fn changed(&self) {
        *self.cache.borrow_mut() = None;
    }

    fn project(&self, id: i64) -> Res<Project> {
        self.projects()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("project {id} not found"))
    }

    /// Lines for one host line. `shutdown` is handled by the caller.
    pub fn handle(&self, r: &Req) -> Out {
        let Some(id) = r.id else {
            return match r.ty.as_str() {
                "hello" => self.hello(r),
                _ => vec![],
            };
        };
        let res = match r.ty.as_str() {
            "query" => self.query(id, r),
            "children" => self.children(id, r),
            "preview" => self.preview(id, r),
            "action" => self.action(id, r),
            _ => Ok(vec![proto::done(id, None)]),
        };
        res.unwrap_or_else(|e| vec![proto::error(id, &e)])
    }

    fn hello(&self, r: &Req) -> Out {
        *self.caps.borrow_mut() = r.caps.iter().cloned().collect();
        let f = std::path::Path::new(&r.dirs.config).join("instance");
        let name = (!r.dirs.config.is_empty())
            .then(|| std::fs::read_to_string(f).ok())
            .flatten()
            .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
            .filter(|s| !s.is_empty());
        self.neil.set_default_instance(name);
        vec![proto::ready()]
    }

    // ---- rows -----------------------------------------------------------------------------

    fn row(&self, p: &Project, prefix: &str, full: bool, score: Option<f64>, sect: bool) -> Value {
        let mut sub = p.path.clone();
        sub.push_str(&format!(" · {} activities", p.activities));
        let mut v = json!({
            "id": format!("{prefix}:{}", p.id),
            "title": p.name,
            "subtitle": sub,
            "icon": if p.depth == 0 { "▸" } else { "·" },
        });
        if let Some(s) = score {
            v["score"] = json!(s);
        }
        if p.archived {
            v["badge"] = json!({"text":"archived","tone":"warn"});
            if sect {
                v["section"] = json!("Archived");
            }
        }
        if full {
            v["preview"] = json!(true);
            if p.children > 0 {
                v["children"] = json!(true);
            }
            v["actions"] = self.actions(p);
        }
        v
    }

    fn actions(&self, p: &Project) -> Value {
        let mut del = json!({"id":"delete","title":"Delete (with sub-projects)","key":"ctrl+d","destructive":true});
        if self.cap("confirm") {
            del["confirm"] = json!(format!(
                "Delete “{}” and its {} sub-project(s)?",
                p.name, p.children
            ));
        }
        json!([
            {"id":"session","title":"New local session…","key":"ctrl+n"},
            {"id":"sub","title":"New sub-project…","key":"ctrl+shift+n"},
            {"id":"rename","title":"Rename…","key":"ctrl+r"},
            {"id":"move","title":"Move…","key":"ctrl+m"},
            {"id":"archive","title": if p.archived {"Unarchive"} else {"Archive"},"key":"alt+a"},
            del,
        ])
    }

    /// Active projects first, archived last, both in tree order.
    fn ordered(all: Vec<Project>) -> Vec<Project> {
        let (mut a, b): (Vec<_>, Vec<_>) = all.into_iter().partition(|p| !p.archived);
        a.extend(b);
        a
    }

    fn query(&self, id: u64, r: &Req) -> Res<Out> {
        let text = r.text.trim();
        let new_mode = match r.mode.as_str() {
            "projects" => false,
            "new" => true,
            _ => return Ok(vec![proto::done(id, None)]),
        };
        if r.main && text.chars().count() < 2 {
            return Ok(vec![proto::items(id, vec![], None)]);
        }
        let mut list = Self::ordered(self.projects()?);
        if new_mode {
            list.retain(|p| !p.archived);
        }
        let n = list.len();
        let rows = list
            .iter()
            .enumerate()
            .map(|(i, p)| {
                // Higher score = better: keep tree order for the empty query only.
                let score = text.is_empty().then(|| (n - i) as f64);
                let prefix = if new_mode { "n" } else { "p" };
                self.row(p, prefix, !new_mode, score, text.is_empty())
            })
            .collect();
        Ok(vec![proto::items(id, rows, Some("No projects"))])
    }

    fn children(&self, id: u64, r: &Req) -> Res<Out> {
        let pid = item_id(r)?;
        let all = self.projects()?;
        let sub = subtree(&all, pid);
        let rows = all
            .iter()
            .filter(|p| p.id != pid && sub.contains(&p.id))
            .map(|p| self.row(p, "p", true, None, false))
            .collect();
        Ok(vec![proto::items(id, rows, None)])
    }

    fn preview(&self, id: u64, r: &Req) -> Res<Out> {
        let p = self.project(item_id(r)?)?;
        let kv = vec![
            ("path".to_string(), p.path.clone()),
            ("id".into(), p.id.to_string()),
            ("repos".into(), p.repos.join(", ")),
            ("account".into(), p.account.clone().unwrap_or_default()),
            ("activities".into(), p.activities.to_string()),
            ("sub-projects".into(), p.children.to_string()),
            (
                "archived".into(),
                if p.archived { "yes" } else { "no" }.into(),
            ),
        ];
        Ok(vec![proto::preview_kv(
            id,
            r.item.as_deref().unwrap_or(""),
            &p.name,
            kv,
        )])
    }

    // ---- actions --------------------------------------------------------------------------

    fn action(&self, id: u64, r: &Req) -> Res<Out> {
        let inp = |k: &str| r.inputs.get(k).map(|s| s.trim().to_string());
        let has_inputs = !r.inputs.is_empty();
        match r.action.as_str() {
            "default" => {
                let item = r.item.as_deref().unwrap_or("");
                let p = item_id(r)?;
                if item.starts_with("n:") {
                    self.session_prompt(id, p)
                } else {
                    self.open_project(id, p)
                }
            }
            "session" => self.session_prompt(id, item_id(r)?),
            "session-go" => {
                let p = item_id(r)?;
                let task = inp("task").unwrap_or_default();
                if task.is_empty() {
                    return Err("task required".into());
                }
                let dir = inp("dir").unwrap_or_default();
                if dir == OTHER || dir.is_empty() {
                    let token = self.stash(p, task);
                    return Ok(vec![proto::prompt(
                        id,
                        "Working directory",
                        "session-path",
                        Some(&format!("s:{token}")),
                        vec![proto::step_text("path", "Absolute path", None)],
                    )]);
                }
                self.start(id, p, &dir, &task)
            }
            "session-path" => {
                let token = r
                    .item
                    .as_deref()
                    .and_then(|i| i.strip_prefix("s:"))
                    .ok_or("missing session state")?;
                let (p, task, _) = self
                    .pending
                    .borrow_mut()
                    .remove(token)
                    .filter(|(_, _, t)| t.elapsed() < self.pending_ttl)
                    .ok_or("session request expired: start again")?;
                let path = inp("path").unwrap_or_default();
                if path.is_empty() {
                    return Err("path required".into());
                }
                self.start(id, p, &path, &task)
            }
            "sub" => Ok(vec![proto::prompt(
                id,
                "New sub-project",
                "sub-go",
                r.item.as_deref(),
                vec![proto::step_text("name", "Name", None)],
            )]),
            "sub-go" => {
                let name = inp("name")
                    .filter(|n| !n.is_empty())
                    .ok_or("name required")?;
                self.neil.new_project(&name, Some(item_id(r)?))?;
                self.changed();
                Ok(vec![proto::done(id, Some(&format!("created {name}")))])
            }
            "rename" => {
                let p = self.project(item_id(r)?)?;
                Ok(vec![proto::prompt(
                    id,
                    "Rename project",
                    "rename-go",
                    r.item.as_deref(),
                    vec![proto::step_text("name", "Name", Some(&p.name))],
                )])
            }
            "rename-go" => {
                let name = inp("name")
                    .filter(|n| !n.is_empty())
                    .ok_or("name required")?;
                self.neil.rename(item_id(r)?, &name)?;
                self.changed();
                Ok(vec![proto::done(id, Some(&format!("renamed to {name}")))])
            }
            "move" => {
                let pid = item_id(r)?;
                let all = self.projects()?;
                let sub = subtree(&all, pid);
                let mut ch = vec![(TOP.to_string(), "Top level".to_string())];
                ch.extend(
                    all.iter()
                        .filter(|p| !p.archived && !sub.contains(&p.id))
                        .map(|p| (p.id.to_string(), p.path.clone())),
                );
                Ok(vec![proto::prompt(
                    id,
                    "Move to",
                    "move-go",
                    r.item.as_deref(),
                    vec![proto::step_choice("parent", "New parent", &ch)],
                )])
            }
            "move-go" => {
                let to = inp("parent").unwrap_or_default();
                let parent = parent_of(&to)?;
                self.neil.move_(item_id(r)?, parent)?;
                self.changed();
                Ok(vec![proto::done(id, Some("moved"))])
            }
            "archive" => {
                let p = self.project(item_id(r)?)?;
                self.neil.archive(p.id, p.archived)?;
                self.changed();
                let t = if p.archived { "unarchived" } else { "archived" };
                Ok(vec![proto::done(id, Some(t))])
            }
            // With cap `confirm` the host already asked; without it, ask here.
            "delete" if !has_inputs && !self.cap("confirm") => Ok(vec![proto::prompt(
                id,
                "Delete project and sub-projects",
                "delete",
                r.item.as_deref(),
                vec![proto::step_confirm(
                    "confirm",
                    "Type delete to confirm",
                    "delete",
                )],
            )]),
            "delete" => {
                if has_inputs && inp("confirm").as_deref() != Some("delete") {
                    return Err("not confirmed".into());
                }
                self.neil.rm(item_id(r)?)?;
                self.changed();
                Ok(vec![proto::done(id, Some("deleted"))])
            }
            "new-session" => {
                let ch = self.project_choices(false)?;
                Ok(vec![proto::prompt(
                    id,
                    "New local session",
                    "new-session-go",
                    None,
                    vec![proto::step_choice("project", "Project", &ch)],
                )])
            }
            "new-session-go" => {
                let p: i64 = inp("project")
                    .unwrap_or_default()
                    .parse()
                    .map_err(|_| "pick a project")?;
                self.session_prompt(id, p)
            }
            "new-project" => {
                let mut ch = vec![(TOP.to_string(), "Top level".to_string())];
                ch.extend(self.project_choices(false)?);
                Ok(vec![proto::prompt(
                    id,
                    "New project",
                    "new-project-go",
                    None,
                    vec![
                        proto::step_text("name", "Name", None),
                        proto::step_choice("parent", "Parent", &ch),
                    ],
                )])
            }
            "new-project-go" => {
                let name = inp("name")
                    .filter(|n| !n.is_empty())
                    .ok_or("name required")?;
                let parent = parent_of(&inp("parent").unwrap_or_else(|| TOP.into()))?;
                self.neil.new_project(&name, parent)?;
                self.changed();
                Ok(vec![proto::done(id, Some(&format!("created {name}")))])
            }
            "open" => {
                let link = "neil://view/sessions";
                self.open_link(id, link, None)
            }
            _ => Ok(vec![proto::done(id, None)]),
        }
    }

    fn project_choices(&self, archived: bool) -> Res<Vec<(String, String)>> {
        Ok(self
            .projects()?
            .into_iter()
            .filter(|p| archived || !p.archived)
            .map(|p| (p.id.to_string(), p.path))
            .collect())
    }

    fn stash(&self, p: i64, task: String) -> String {
        let n = self.next.get();
        self.next.set(n + 1);
        let token = format!("{n}-{}", std::process::id());
        let mut m = self.pending.borrow_mut();
        let ttl = self.pending_ttl;
        m.retain(|_, (_, _, t)| t.elapsed() < ttl);
        m.insert(token.clone(), (p, task, Instant::now()));
        token
    }

    /// Step 1 of a local session: pick the directory, type the task.
    fn session_prompt(&self, id: u64, p: i64) -> Res<Out> {
        let mut ch: Vec<(String, String)> = self
            .neil
            .dirs(p)?
            .into_iter()
            .map(|d| {
                let l = if d.label.is_empty() {
                    d.path.clone()
                } else {
                    d.label.clone()
                };
                (d.path.clone(), format!("{l}  ({})", d.path))
            })
            .collect();
        ch.push((OTHER.into(), "Type a path…".into()));
        Ok(vec![proto::prompt(
            id,
            "New local session",
            "session-go",
            Some(&format!("p:{p}")),
            vec![
                proto::step_choice("dir", "Working directory", &ch),
                proto::step_text("task", "Task", None),
            ],
        )])
    }

    fn start(&self, id: u64, p: i64, dir: &str, task: &str) -> Res<Out> {
        let r = self.neil.spawn_detach(p, dir, task)?;
        if !r.queued {
            return Err("neil did not queue the session".into());
        }
        let toast = format!("started in {dir}");
        Ok(self.after_start(id, r.running, Some(&toast)))
    }

    fn open_project(&self, id: u64, p: i64) -> Res<Out> {
        let mut link = format!("neil://project/{p}");
        if let Some(i) = self.neil.instance() {
            link.push_str(&format!("?instance={i}"));
        }
        self.open_link(id, &link, None)
    }

    fn open_link(&self, id: u64, link: &str, toast: Option<&str>) -> Res<Out> {
        let o = self.neil.open(link)?;
        Ok(self.after_start(id, o.running, toast))
    }

    /// Running instance → done. Else start Neil in a terminal (it takes the queued request or
    /// link), or tell the user to (no `terminal` cap).
    fn after_start(&self, id: u64, running: bool, toast: Option<&str>) -> Out {
        if running {
            return vec![proto::done(id, toast)];
        }
        if self.cap("terminal") {
            let mut argv = vec![self.neil.bin()];
            if let Some(i) = self.neil.instance() {
                argv.extend(["--instance".to_string(), i]);
            }
            return vec![
                proto::effect_terminal(&argv),
                proto::done(id, Some("starting Neil…")),
            ];
        }
        let mut out = vec![];
        if self.cap("clipboard") {
            out.push(proto::effect_copy("neil"));
        }
        out.push(proto::done(id, Some("queued; run neil within 5 min")));
        out
    }
}

fn item_id(r: &Req) -> Res<i64> {
    r.item
        .as_deref()
        .and_then(|i| i.split_once(':'))
        .and_then(|(_, n)| n.parse().ok())
        .ok_or_else(|| "no project selected".to_string())
}

fn parent_of(s: &str) -> Res<Option<i64>> {
    if s == TOP {
        return Ok(None);
    }
    s.parse().map(Some).map_err(|_| "pick a parent".to_string())
}

/// `id` and all its descendants.
fn subtree(all: &[Project], id: i64) -> HashSet<i64> {
    let mut s = HashSet::from([id]);
    loop {
        let n = s.len();
        for p in all {
            if p.parent_id.is_some_and(|q| s.contains(&q)) {
                s.insert(p.id);
            }
        }
        if s.len() == n {
            return s;
        }
    }
}
