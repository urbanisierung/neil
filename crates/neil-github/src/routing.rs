use neil_core::config::{Config, Repo};

/// `*` matches any run of characters (including `/`), `?` exactly one.
pub fn glob_match(pat: &str, s: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pat.chars().collect(), s.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < t.len() {
        if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(si) = star {
            i = si + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// First `[[repos]]` (config order) whose slug or `match` glob hits the input,
/// or the input's last two path components (`/x/acme/api` → `acme/api`).
pub fn route_repo<'a>(cfg: &'a Config, slug_or_path: &str) -> Option<&'a Repo> {
    let s = slug_or_path.trim_end_matches('/');
    let mut cands = vec![s.to_string()];
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 {
        let tail = parts[parts.len() - 2..].join("/");
        if tail != s {
            cands.push(tail);
        }
    }
    cfg.repos.iter().find(|r| {
        cands
            .iter()
            .any(|c| r.slug.as_str() == c || r.match_globs.iter().any(|g| glob_match(g, c)))
    })
}
