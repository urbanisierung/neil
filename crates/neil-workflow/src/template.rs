//! `${{ path }}` substitution. Paths only (no expressions); values come from the run
//! context JSON (`inputs`, `steps`, `event`, `run`, `workflow`).
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static TPL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\{\{\s*([^}]*?)\s*\}\}").unwrap());
static PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_-]*(\.[A-Za-z0-9_-]+)*$").unwrap());

pub fn has_template(s: &str) -> bool {
    s.contains("${{")
}

/// Every path referenced in `s`; an ill-formed one is an error.
pub fn paths(s: &str) -> Result<Vec<String>, String> {
    let mut out = vec![];
    for c in TPL.captures_iter(s) {
        let p = c[1].to_string();
        if !PATH.is_match(&p) {
            return Err(format!("bad template path {p:?}"));
        }
        out.push(p);
    }
    if TPL.replace_all(s, "").contains("${{") {
        return Err(format!("unclosed template in {s:?}"));
    }
    Ok(out)
}

pub fn lookup<'a>(ctx: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(ctx, |v, k| v.get(k))
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        o => o.to_string(),
    }
}

/// Render; unknown path is an error, or (`placeholder`) shows as `<path>`.
pub fn render(s: &str, ctx: &Value, placeholder: bool) -> Result<String, String> {
    paths(s)?;
    let mut err = None;
    let out = TPL.replace_all(s, |c: &regex::Captures| {
        let p = &c[1];
        match lookup(ctx, p) {
            Some(v) => text(v),
            None if placeholder => format!("<{p}>"),
            None => {
                err.get_or_insert_with(|| format!("unknown value {p:?}"));
                String::new()
            }
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok(out.into_owned()),
    }
}

/// Render every string inside a TOML value, skipping top-level `raw` keys.
pub fn render_table(
    t: &toml::Table,
    raw: &[&str],
    ctx: &Value,
    placeholder: bool,
) -> Result<toml::Table, String> {
    fn go(v: &toml::Value, ctx: &Value, ph: bool) -> Result<toml::Value, String> {
        Ok(match v {
            toml::Value::String(s) => toml::Value::String(render(s, ctx, ph)?),
            toml::Value::Array(a) => {
                toml::Value::Array(a.iter().map(|x| go(x, ctx, ph)).collect::<Result<_, _>>()?)
            }
            toml::Value::Table(t) => toml::Value::Table(
                t.iter()
                    .map(|(k, x)| Ok((k.clone(), go(x, ctx, ph)?)))
                    .collect::<Result<_, String>>()?,
            ),
            o => o.clone(),
        })
    }
    t.iter()
        .map(|(k, v)| {
            let v = if raw.contains(&k.as_str()) {
                v.clone()
            } else {
                go(v, ctx, placeholder)?
            };
            Ok((k.clone(), v))
        })
        .collect()
}

/// All strings in a TOML value (for static path checks), skipping top-level `raw` keys.
pub fn strings<'a>(t: &'a toml::Table, raw: &[&str]) -> Vec<&'a str> {
    fn go<'a>(v: &'a toml::Value, out: &mut Vec<&'a str>) {
        match v {
            toml::Value::String(s) => out.push(s),
            toml::Value::Array(a) => a.iter().for_each(|x| go(x, out)),
            toml::Value::Table(t) => t.values().for_each(|x| go(x, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    for (k, v) in t {
        if !raw.contains(&k.as_str()) {
            go(v, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn renders_paths() {
        let c = json!({"inputs": {"pr": "a/b#1"}, "steps": {"x": {"outputs": {"n": 3}}}});
        assert_eq!(
            render("fix ${{ inputs.pr }} n=${{steps.x.outputs.n}}", &c, false).unwrap(),
            "fix a/b#1 n=3"
        );
        assert!(render("${{ inputs.nope }}", &c, false).is_err());
        assert_eq!(
            render("${{ inputs.nope }}", &c, true).unwrap(),
            "<inputs.nope>"
        );
        assert!(paths("${{ a + b }}").is_err());
        assert!(paths("${{ a").is_err());
        assert_eq!(paths("x ${{ a.b }}").unwrap(), vec!["a.b"]);
    }
}
