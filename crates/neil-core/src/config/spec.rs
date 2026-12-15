//! The JSON Schema of the config file and of workflow files (`docs/neil.schema.json`).
//!
//! The file is generated from the real types by `crates/neil-schema` (schemars derives,
//! plus the copy in [`super::docs::FIELDS`]); a test there fails when it is stale. The
//! binary only embeds the committed text, so the derives cost nothing at run time.
//!
//! Paths are dotted, as in [`super::docs`]: arrays of tables add no segment
//! (`subscription.kind`), map keys are any name or a placeholder (`profiles.work.label`,
//! `profiles.<p>.label`), `[...]` index parts are ignored (`subscription[gh].repos`), and a
//! leading `workflow` addresses a workflow file (`workflow.step.prompt`).

use serde_json::Value;

/// `docs/neil.schema.json`, JSON Schema draft 2020-12.
pub const SCHEMA_JSON: &str = include_str!("../../../../docs/neil.schema.json");

/// The `$defs` entry describing a workflow file.
pub const WORKFLOW_DEF: &str = "Workflow";

/// The parsed schema.
pub fn schema() -> Value {
    serde_json::from_str(SCHEMA_JSON).expect("docs/neil.schema.json is valid JSON")
}

/// One segment of a resolved path, for writing examples back as TOML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seg {
    pub key: String,
    /// The value under `key` is an array of tables (`[[key]]`).
    pub array: bool,
}

/// A path resolved in the schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// JSON pointer of the node as written at its parent (before `$ref` is followed).
    pub pointer: String,
    /// The segments as they are spelled in TOML.
    pub trail: Vec<Seg>,
    /// The path addresses a workflow file, not the config.
    pub workflow: bool,
}

fn esc(k: &str) -> String {
    k.replace('~', "~0").replace('/', "~1")
}

/// Follow `$ref` and a nullable `anyOf: [X, null]` to the schema that has the children.
pub fn deref(root: &Value, mut ptr: String) -> (String, &Value) {
    for _ in 0..16 {
        let node = root.pointer(&ptr).unwrap_or(&Value::Null);
        if let Some(r) = node.get("$ref").and_then(Value::as_str) {
            ptr = r.trim_start_matches('#').to_string();
            continue;
        }
        if let Some(arr) = node.get("anyOf").and_then(Value::as_array) {
            let non_null: Vec<usize> = (0..arr.len())
                .filter(|i| arr[*i].get("type").and_then(Value::as_str) != Some("null"))
                .collect();
            if non_null.len() == 1 {
                ptr = format!("{ptr}/anyOf/{}", non_null[0]);
                continue;
            }
        }
        return (ptr, node);
    }
    (ptr.clone(), root.pointer(&ptr).unwrap_or(&Value::Null))
}

fn is_array(node: &Value) -> bool {
    node.get("items").is_some()
}

/// Strip `[...]` index parts: `subscription[gh].repos` is `subscription.repos`.
fn clean(path: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in path.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Child `seg` of the (dereferenced) node at `ptr`, as the child's own pointer.
fn child(root: &Value, ptr: &str, node: &Value, seg: &str) -> Option<String> {
    let plural = format!("{seg}s");
    let singular = seg.strip_suffix('s').unwrap_or(seg).to_string();
    for name in [seg, plural.as_str(), singular.as_str()] {
        if node.get("properties").and_then(|p| p.get(name)).is_some() {
            return Some(format!("{ptr}/properties/{}", esc(name)));
        }
    }
    for key in ["oneOf", "anyOf", "allOf"] {
        if let Some(arr) = node.get(key).and_then(Value::as_array) {
            for i in 0..arr.len() {
                let (bp, b) = deref(root, format!("{ptr}/{key}/{i}"));
                if let Some(p) = child(root, &bp, b, seg) {
                    return Some(p);
                }
            }
        }
    }
    if node
        .get("additionalProperties")
        .is_some_and(Value::is_object)
    {
        return Some(format!("{ptr}/additionalProperties"));
    }
    None
}

/// Resolve a dotted key path (see the module docs). `None` when no such key exists.
pub fn lookup(root: &Value, path: &str) -> Option<Found> {
    let path = clean(path.trim());
    let mut segs = path.split('.').filter(|s| !s.is_empty()).peekable();
    let workflow = segs.peek() == Some(&"workflow");
    let mut ptr = if workflow {
        segs.next();
        format!("/$defs/{WORKFLOW_DEF}")
    } else {
        String::new()
    };
    let mut trail: Vec<Seg> = Vec::new();
    for seg in segs {
        let (mut dp, mut node) = deref(root, ptr.clone());
        if is_array(node) {
            if let Some(last) = trail.last_mut() {
                last.array = true;
            }
            (dp, node) = deref(root, format!("{dp}/items"));
        }
        ptr = child(root, &dp, node, seg)?;
        let key = if ptr.ends_with("/additionalProperties") {
            seg.to_string()
        } else {
            ptr.rsplit('/')
                .next()
                .unwrap_or(seg)
                .replace("~1", "/")
                .replace("~0", "~")
        };
        trail.push(Seg { key, array: false });
    }
    let (_, last) = deref(root, ptr.clone());
    if let Some(l) = trail.last_mut() {
        // An array of tables (`[[subscription]]`), not an array of plain values.
        l.array = last
            .get("items")
            .map(|i| deref_value(root, i))
            .is_some_and(|i| i.get("properties").is_some());
    }
    Some(Found {
        pointer: ptr,
        trail,
        workflow,
    })
}

fn deref_value<'a>(root: &'a Value, v: &'a Value) -> &'a Value {
    match v.get("$ref").and_then(Value::as_str) {
        Some(r) => root.pointer(r.trim_start_matches('#')).unwrap_or(v),
        None => v,
    }
}

/// The JSON type words of a node (`string`, `integer`, `array of string`, `one of: ...`).
pub fn type_word(root: &Value, ptr: &str) -> String {
    let (dp, node) = deref(root, ptr.to_string());
    if let Some(t) = node.get("type") {
        let ts: Vec<&str> = match t {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        let ts: Vec<&str> = ts.into_iter().filter(|t| *t != "null").collect();
        if ts == ["array"] {
            return format!("array of {}", type_word(root, &format!("{dp}/items")));
        }
        if ts == ["object"]
            && node
                .get("additionalProperties")
                .is_some_and(Value::is_object)
        {
            return format!(
                "table of name -> {}",
                type_word(root, &format!("{dp}/additionalProperties"))
            );
        }
        if !ts.is_empty() {
            return ts.join(" | ");
        }
    }
    if node.get("enum").is_some() || node.get("const").is_some() {
        return "string".into();
    }
    if let Some(arr) = node.get("oneOf").or_else(|| node.get("anyOf")) {
        let n = arr.as_array().map_or(0, Vec::len);
        if allowed(root, ptr).is_some() {
            return "string".into();
        }
        return format!("one of {n} shapes");
    }
    "any".into()
}

/// Allowed literal values (`enum`, `const`, or a `oneOf` of constants), if the node is closed.
pub fn allowed(root: &Value, ptr: &str) -> Option<Vec<Value>> {
    let (_, node) = deref(root, ptr.to_string());
    if let Some(e) = node.get("enum").and_then(Value::as_array) {
        return Some(e.clone());
    }
    if let Some(c) = node.get("const") {
        return Some(vec![c.clone()]);
    }
    let arr = node.get("oneOf").and_then(Value::as_array)?;
    let mut out = Vec::new();
    for b in arr {
        let b = deref_value(root, b);
        match (b.get("const"), b.get("enum").and_then(Value::as_array)) {
            (Some(c), _) => out.push(c.clone()),
            (None, Some(e)) => out.extend(e.iter().cloned()),
            _ => return None,
        }
    }
    Some(out)
}

/// The first of `description` on the node itself, then on its target.
pub fn description(root: &Value, ptr: &str) -> Option<String> {
    let own = root.pointer(ptr)?;
    let (_, target) = deref(root, ptr.to_string());
    [own, target]
        .into_iter()
        .find_map(|n| n.get("description").and_then(Value::as_str))
        .map(str::to_string)
}

/// Lookup in `node`, then in its target: `default`, `examples`, ...
pub fn get<'a>(root: &'a Value, ptr: &str, key: &str) -> Option<&'a Value> {
    let own = root.pointer(ptr)?;
    own.get(key)
        .or_else(|| deref(root, ptr.to_string()).1.get(key))
}

/// Child keys a table or array-of-tables node accepts, sorted.
pub fn children(root: &Value, ptr: &str) -> Vec<String> {
    let (mut dp, mut node) = deref(root, ptr.to_string());
    if is_array(node) {
        (dp, node) = deref(root, format!("{dp}/items"));
    }
    let mut out: Vec<String> = node
        .get("properties")
        .and_then(Value::as_object)
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default();
    for key in ["oneOf", "anyOf"] {
        for i in 0..node.get(key).and_then(Value::as_array).map_or(0, Vec::len) {
            out.extend(children(root, &format!("{dp}/{key}/{i}")));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A value as TOML at its place: `subscription.kind = "github"` becomes
/// `[[subscription]]\nkind = "github"`. Map placeholders (`<p>`) are written as `example`.
pub fn as_toml(trail: &[Seg], value: &Value) -> Option<String> {
    let mut v: toml::Value = toml::Value::try_from(value).ok()?;
    if trail.is_empty() {
        return toml::to_string(&v).ok();
    }
    for (i, s) in trail.iter().enumerate().rev() {
        let key = if s.key.starts_with('<') {
            "example".to_string()
        } else {
            s.key.clone()
        };
        // The last segment's own value is already an array when it is one.
        if s.array && i + 1 != trail.len() {
            v = toml::Value::Array(vec![v]);
        }
        let mut t = toml::Table::new();
        t.insert(key, v);
        v = toml::Value::Table(t);
    }
    toml::to_string(&v).ok()
}
