use neil_board::{Board, TreeNode};
use neil_core::{Light, Location, SessionId};

/// The board has a session on this machine: rows then carry a `local` / `cloud` badge
/// (an all-cloud fleet looks as it always did).
pub fn mixed_fleet(b: &Board) -> bool {
    fn any(n: &TreeNode) -> bool {
        n.location == Location::Local || n.children.iter().any(any)
    }
    b.groups.iter().flat_map(|g| &g.roots).any(any)
}

pub fn light_glyph(l: Light) -> &'static str {
    match l {
        Light::Unknown => "?",
        Light::Pending => "◌",
        Light::Grey => "○",
        _ => "●",
    }
}

pub fn light_class(l: Light) -> &'static str {
    match l {
        Light::Red => "red",
        Light::Blue => "blue",
        Light::Yellow => "yellow",
        Light::Unknown => "unknown",
        Light::Pending => "pending",
        Light::Green => "green",
        Light::Grey => "grey",
    }
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn node(n: &TreeNode, sel: Option<&SessionId>, badge: bool, out: &mut String) {
    let cls = if sel == Some(&n.id) { " sel" } else { "" };
    out.push_str(&format!(
        "<li class=\"node light-{}{}\" data-id=\"{}\"><span class=\"glyph\">{}</span> <span class=\"title\">{}</span>",
        light_class(n.light),
        cls,
        esc(n.id.as_str()),
        light_glyph(n.light),
        esc(&n.title)
    ));
    if badge {
        out.push_str(&format!(
            "<span class=\"where where-{0}\">{0}</span>",
            n.location
        ));
    }
    if n.unread > 0 {
        out.push_str(&format!("<span class=\"unread\">{}</span>", n.unread));
    }
    if !n.children.is_empty() {
        out.push_str("<ul>");
        n.children.iter().for_each(|c| node(c, sel, badge, out));
        out.push_str("</ul>");
    }
    out.push_str("</li>");
}

pub fn fleet_html(b: &Board, selected: Option<&SessionId>) -> String {
    let badge = mixed_fleet(b);
    let mut s = String::from("<ul class=\"fleet\">");
    for g in &b.groups {
        s.push_str(&format!(
            "<li class=\"group light-{}\"><span class=\"glyph\">{}</span> <span class=\"title\">{}</span><ul>",
            light_class(g.light),
            light_glyph(g.light),
            esc(&g.title)
        ));
        g.roots
            .iter()
            .for_each(|r| node(r, selected, badge, &mut s));
        s.push_str("</ul></li>");
    }
    s.push_str("</ul>");
    s
}
