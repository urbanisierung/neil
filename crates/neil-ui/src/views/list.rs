//! The list every hub view shares (plan 3 §3.1): `j/k` move, `[` `]` page the inspector,
//! `/` filters through a [`LineEdit`], `h/l` fold a group, `v` cycles the list mode. The
//! state lives per view and survives switching; the rows come from the view's data.
use crate::keymap::Action;
use crate::lineedit::LineEdit;
use neil_core::SessionId;
use std::collections::BTreeSet;

/// One row of a view's list. A `header` row starts a group; the rows after it carry its key
/// in `group` and fold away with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// Stable key (a PR `repo#n`, a date, a section id).
    pub key: String,
    pub text: String,
    /// Quieter second column (repo, age, state).
    pub detail: String,
    /// The group header this row belongs to (`None`: top level).
    pub group: Option<String>,
    pub header: bool,
    /// The session this row belongs to: `enter` selects it and goes to Sessions (unless the
    /// view handles `enter` itself).
    pub session: Option<SessionId>,
}

impl Row {
    pub fn new(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            text: text.into(),
            ..Self::default()
        }
    }
}

/// A visible row with its place in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowView {
    pub row: Row,
    pub selected: bool,
    /// A folded header.
    pub folded: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListState {
    /// Index of the selected row among the visible rows.
    pub sel: usize,
    /// The filter (its text applies while typed, and after `enter`).
    pub filter: LineEdit,
    /// The filter is being typed (`Mode::ViewEdit`).
    pub editing: bool,
    /// Folded group keys.
    pub folded: BTreeSet<String>,
    /// List mode (`v` cycles through the modes a view has).
    pub mode: usize,
    /// First inspector block shown (`[` / `]`).
    pub insp_top: usize,
}

impl ListState {
    pub fn filter_text(&self) -> &str {
        &self.filter.text
    }
}

/// Rows left after the filter (a header stays while one of its rows matches) and folds.
pub fn visible(rows: &[Row], st: &ListState) -> Vec<Row> {
    let q = st.filter.text.trim().to_lowercase();
    let hit = |r: &Row| {
        q.is_empty() || r.text.to_lowercase().contains(&q) || r.detail.to_lowercase().contains(&q)
    };
    rows.iter()
        .filter(|r| {
            if r.header {
                hit(r)
                    || rows
                        .iter()
                        .any(|c| c.group.as_ref() == Some(&r.key) && hit(c))
            } else {
                hit(r) && r.group.as_ref().is_none_or(|g| !st.folded.contains(g))
            }
        })
        .cloned()
        .collect()
}

/// The visible rows with the selection marked.
pub fn view(rows: &[Row], st: &ListState) -> Vec<RowView> {
    let vis = visible(rows, st);
    let sel = st.sel.min(vis.len().saturating_sub(1));
    vis.into_iter()
        .enumerate()
        .map(|(i, row)| RowView {
            folded: row.header && st.folded.contains(&row.key),
            selected: i == sel,
            row,
        })
        .collect()
}

/// The selected row, if any.
pub fn selected(rows: &[Row], st: &ListState) -> Option<Row> {
    let vis = visible(rows, st);
    vis.get(st.sel.min(vis.len().saturating_sub(1))).cloned()
}

/// What a list key did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Handled inside the list.
    Done,
    /// `/`: the filter is now in edit (the caller sets `Mode::ViewEdit`).
    StartEdit,
    /// `enter` on this row.
    Open(Row),
    /// `o` on this row.
    OpenBrowser(Row),
    /// `esc` with nothing left to peel.
    Bottom,
}

/// The list's share of an action; `None`: not a list key. `modes` is how many list modes
/// the view has.
pub fn reduce(st: &mut ListState, rows: &[Row], a: &Action, modes: usize) -> Option<Outcome> {
    let n = visible(rows, st).len();
    let clamp = |i: i64| i.clamp(0, n.saturating_sub(1) as i64) as usize;
    let out = match a {
        Action::SelectDown => {
            st.sel = clamp(st.sel as i64 + 1);
            st.insp_top = 0;
            Outcome::Done
        }
        Action::SelectUp => {
            st.sel = clamp(st.sel as i64 - 1);
            st.insp_top = 0;
            Outcome::Done
        }
        Action::SelectBy(d) => {
            st.sel = clamp(st.sel as i64 + i64::from(*d));
            st.insp_top = 0;
            Outcome::Done
        }
        Action::InspScroll(d) => {
            st.insp_top = (st.insp_top as i64 + i64::from(*d)).max(0) as usize;
            Outcome::Done
        }
        Action::FoldTree | Action::UnfoldTree => {
            let fold = matches!(a, Action::FoldTree);
            let vis = visible(rows, st);
            if let Some(r) = vis.get(st.sel.min(n.saturating_sub(1))) {
                let key = if r.header {
                    Some(r.key.clone())
                } else {
                    r.group.clone()
                };
                if let Some(k) = key {
                    if fold {
                        st.folded.insert(k.clone());
                    } else {
                        st.folded.remove(&k);
                    }
                    // Keep the selection on the group's header.
                    if let Some(i) = visible(rows, st).iter().position(|r| r.key == k) {
                        st.sel = i;
                    }
                }
            }
            Outcome::Done
        }
        Action::Filter => {
            st.editing = true;
            st.filter.cursor = st.filter.text.len();
            Outcome::StartEdit
        }
        Action::ClearFilter => {
            st.filter = LineEdit::default();
            st.sel = 0;
            Outcome::Done
        }
        Action::ListMode => {
            st.mode = (st.mode + 1) % modes.max(1);
            st.sel = 0;
            Outcome::Done
        }
        Action::Cancel => {
            if st.filter.text.is_empty() {
                Outcome::Bottom
            } else {
                st.filter = LineEdit::default();
                st.sel = 0;
                Outcome::Done
            }
        }
        Action::AnswerEnter | Action::Submit => match selected(rows, st) {
            Some(r) if r.header => {
                if !st.folded.remove(&r.key) {
                    st.folded.insert(r.key.clone());
                }
                Outcome::Done
            }
            Some(r) => Outcome::Open(r),
            None => Outcome::Done,
        },
        Action::OpenPr => match selected(rows, st) {
            Some(r) => Outcome::OpenBrowser(r),
            None => Outcome::Done,
        },
        _ => return None,
    };
    Some(out)
}

/// A key while the filter is in edit. `true`: the edit ended (commit or cancel).
pub fn edit_key(st: &mut ListState, c: &crate::keymap::KeyChord, typed: Option<&str>) -> bool {
    use crate::lineedit::Outcome as O;
    let printable =
        typed.filter(|t| !c.ctrl && !c.alt && !t.is_empty() && !t.chars().any(char::is_control));
    let out = match printable {
        Some(t) => {
            st.filter.insert_text(t);
            O::Edited
        }
        None => st.filter.handle(c),
    };
    match out {
        O::Edited => {
            st.sel = 0;
            false
        }
        O::Commit => {
            st.editing = false;
            true
        }
        O::Cancel => {
            st.filter = LineEdit::default();
            st.editing = false;
            st.sel = 0;
            true
        }
        O::Moved | O::Ignored | O::Copied | O::Paste | O::External => false,
    }
}

/// The prefix of a title group header's key ([`group_titles`]).
pub const TITLE_GROUP: &str = "title:";

/// Title groups of the sessions lens (S2, [`crate::title_group`]): top-level rows whose texts
/// share their first words (3 or more of them) get a header `fix flaky test … (4)` at the
/// place of the first one, and follow it in their order with only their own rest as text.
/// Headers, rows in a group already and the other rows stay as they are.
pub fn group_titles(rows: Vec<Row>) -> Vec<Row> {
    use crate::title_group as tg;
    let top: Vec<usize> = (0..rows.len())
        .filter(|&i| !rows[i].header && rows[i].group.is_none())
        .collect();
    let texts: Vec<&str> = top.iter().map(|&i| rows[i].text.as_str()).collect();
    let groups = tg::group(&texts);
    if groups.is_empty() {
        return rows;
    }
    // Row index -> (group, is first member).
    let mut of: Vec<Option<(usize, bool)>> = vec![None; rows.len()];
    for (g, x) in groups.iter().enumerate() {
        for (j, &m) in x.members.iter().enumerate() {
            of[top[m]] = Some((g, j == 0));
        }
    }
    let mut out = Vec::with_capacity(rows.len() + groups.len());
    let mut taken = vec![false; rows.len()];
    for i in 0..rows.len() {
        if taken[i] {
            continue;
        }
        let Some((g, true)) = of[i] else {
            out.push(rows[i].clone());
            continue;
        };
        let x = &groups[g];
        let key = format!("{TITLE_GROUP}{:016x}", x.key);
        out.push(Row {
            key: key.clone(),
            text: tg::label(&rows[i].text, x.words, x.members.len()),
            header: true,
            ..Row::default()
        });
        for &m in &x.members {
            let r = &rows[top[m]];
            taken[top[m]] = true;
            out.push(Row {
                text: tg::rest(&r.text, x.words).to_string(),
                group: Some(key.clone()),
                ..r.clone()
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similar_session_titles_fold_under_one_header() {
        let rows: Vec<Row> = [
            "fix flaky test in parser",
            "Add retries",
            "fix flaky test in cache",
            "fix flaky test in lexer",
        ]
        .iter()
        .enumerate()
        .map(|(i, t)| Row::new(format!("s{i}"), *t))
        .collect();
        let out = group_titles(rows);
        let v: Vec<(&str, &str, bool)> = out
            .iter()
            .map(|r| (r.key.as_str(), r.text.as_str(), r.header))
            .collect();
        assert_eq!(v[0].1, "fix flaky test in … (3)");
        assert!(v[0].2 && v[0].0.starts_with(TITLE_GROUP));
        assert_eq!(
            v[1..].iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(),
            [
                ("s0", "parser"),
                ("s2", "cache"),
                ("s3", "lexer"),
                ("s1", "Add retries")
            ]
        );
        assert!(
            out[1..4]
                .iter()
                .all(|r| r.group.as_ref() == Some(&out[0].key))
        );
        // Folding the header hides the members.
        let mut st = ListState::default();
        st.folded.insert(out[0].key.clone());
        assert_eq!(visible(&out, &st).len(), 2);
    }
}
