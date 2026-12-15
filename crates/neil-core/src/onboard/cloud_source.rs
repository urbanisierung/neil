//! The `[[source]] kind = "cloud_discovery"` block the in-app guide ("Try cloud discovery")
//! adds and the `status_ref` switch it flips. Pure text in, text out: the shell writes the
//! result through the checked writer (validate, `.bak`, undo). Idempotent: a file that has the
//! source is returned unchanged (`None`).
use toml_edit::{DocumentMut, Item, value};

pub const KIND: &str = "cloud_discovery";

/// The block "Add it" appends.
pub const BLOCK: &str = "[[source]]\nid = \"cloud\"\nkind = \"cloud_discovery\"\nevery_secs = 60\n";

fn sources(doc: &DocumentMut) -> impl Iterator<Item = &toml_edit::Table> {
    doc.get("source")
        .and_then(Item::as_array_of_tables)
        .into_iter()
        .flat_map(|a| a.iter())
        .filter(|t| t.get("kind").and_then(Item::as_str) == Some(KIND))
}

/// `(has a cloud_discovery source, its status_ref is on)` of a config file's text.
pub fn facts(text: &str) -> (bool, bool) {
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return (false, false);
    };
    let mut it = sources(&doc).peekable();
    let has = it.peek().is_some();
    let on = it.any(|t| t.get("status_ref").and_then(Item::as_bool) == Some(true));
    (has, on)
}

/// The file text with the source added; `None` when it already has one. `existing`: the user
/// config, or `None` for no file.
///
/// # Errors
/// The existing text does not parse as TOML, or a source with id `cloud` of another kind
/// is there.
pub fn add(existing: Option<&str>) -> Result<Option<String>, String> {
    let text = existing.unwrap_or_default();
    let doc: DocumentMut = text.parse().map_err(|e| format!("neil.toml: {e}"))?;
    if sources(&doc).next().is_some() {
        return Ok(None);
    }
    let taken = doc
        .get("source")
        .and_then(Item::as_array_of_tables)
        .is_some_and(|a| {
            a.iter()
                .any(|t| t.get("id").and_then(Item::as_str) == Some("cloud"))
        });
    let block = if taken {
        BLOCK.replace("id = \"cloud\"", "id = \"cloud-discovery\"")
    } else {
        BLOCK.to_string()
    };
    let mut out = text.to_string();
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(&block);
    Ok(Some(out))
}

/// The file text with `status_ref` set on the cloud_discovery source(s); `None` when it
/// already has that value. Errors when there is no such source.
///
/// # Errors
/// No parseable file or no cloud_discovery source.
pub fn set_status_ref(existing: &str, on: bool) -> Result<Option<String>, String> {
    let mut doc: DocumentMut = existing.parse().map_err(|e| format!("neil.toml: {e}"))?;
    let mut found = false;
    let mut changed = false;
    if let Some(a) = doc.get_mut("source").and_then(Item::as_array_of_tables_mut) {
        for t in a
            .iter_mut()
            .filter(|t| t.get("kind").and_then(Item::as_str) == Some(KIND))
        {
            found = true;
            if t.get("status_ref").and_then(Item::as_bool).unwrap_or(false) != on {
                t.insert("status_ref", value(on));
                changed = true;
            }
        }
    }
    if !found {
        return Err("there is no cloud_discovery source yet".into());
    }
    Ok(changed.then(|| doc.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_to_nothing_loads_and_is_a_cloud_source() {
        let t = add(None).unwrap().unwrap();
        let cfg = crate::config::load_str(&t).unwrap();
        let s = cfg.source.iter().find(|s| s.kind == KIND).unwrap();
        assert_eq!(
            (s.id.as_str(), s.every_secs, s.status_ref),
            ("cloud", 60, false)
        );
        assert_eq!(facts(&t), (true, false));
    }

    #[test]
    fn add_keeps_the_file_and_is_idempotent() {
        let base = "[[source]]\nid = \"prs\"\nkind = \"github_pr\"";
        let t = add(Some(base)).unwrap().unwrap();
        assert!(t.starts_with(base));
        let cfg = crate::config::load_str(&t).unwrap();
        assert_eq!(cfg.source.len(), 2);
        assert_eq!(add(Some(&t)).unwrap(), None);
    }

    #[test]
    fn add_picks_a_free_id() {
        let base = "[[source]]\nid = \"cloud\"\nkind = \"github_pr\"\n";
        let t = add(Some(base)).unwrap().unwrap();
        let cfg = crate::config::load_str(&t).unwrap();
        assert!(cfg.source.iter().any(|s| s.id == "cloud-discovery"));
    }

    #[test]
    fn add_refuses_broken_toml() {
        assert!(add(Some("[[source")).is_err());
    }

    #[test]
    fn status_ref_toggles_and_is_idempotent() {
        let t = add(None).unwrap().unwrap();
        let on = set_status_ref(&t, true).unwrap().unwrap();
        assert_eq!(facts(&on), (true, true));
        assert!(crate::config::load_str(&on).unwrap().source[0].status_ref);
        assert_eq!(set_status_ref(&on, true).unwrap(), None);
        let off = set_status_ref(&on, false).unwrap().unwrap();
        assert_eq!(facts(&off), (true, false));
        assert!(set_status_ref("[global]\n", true).is_err());
    }
}
