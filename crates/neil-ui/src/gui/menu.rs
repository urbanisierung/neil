//! The menu panel (stage-spec §9.6; PLAN task 9.3). Mapping only: the find text, the map
//! and the rows come from `crate::stage::menu`; the keys go through the stage reducer.
//!
//! One `Menu` component. Its prop is the view-model's [`Menu`] (`PartialEq`, the list is an
//! `Arc`), so dioxus skips the panel while the state is unchanged. The map is the empty
//! state; typed text shows the name list, windowed to [`ROWS`] rows, so the panel is
//! bounded by construction (about 30 nodes for the field and frame, at most 5 per row, and
//! the map's rows are the registry's).
//!
//! The band (§9.6; PLAN task 12.3): while the strip names an item the panel shows it
//! under the find field, with the strip's two chords (`crate::stage::strip::band`). It is
//! a reminder like the map: the chords do the same with the panel closed, and a click on
//! the band does nothing. At most 12 nodes.
use super::widgets::TextField;
use crate::stage::menu::{self, Menu as MenuVm};
use crate::stage::strip::{Band, StripTone};
use dioxus::prelude::*;

/// Rows of the name list drawn at once (32 px each).
pub const ROWS: usize = 12;

/// The first row of the window: the whole list while it fits, else the window that keeps
/// the chosen row in view, at the bottom once it has scrolled.
pub fn window_start(chosen: usize, total: usize) -> usize {
    let last = total.saturating_sub(ROWS);
    (chosen + 1).saturating_sub(ROWS).min(last)
}

/// The class of the band: the strip's own look (`neil.css`), by the kind of its item.
fn band_class(t: StripTone) -> &'static str {
    match t {
        StripTone::Stuck | StripTone::Stale | StripTone::Warn => "stage-strip stuck menu-band",
        StripTone::Ask => "stage-strip ask menu-band",
        _ => "stage-strip menu-band",
    }
}

/// The band: the boxed kind with its mark, the item, repo and age, the two chords.
fn band_el(b: &Band) -> Element {
    let label = format!("the strip names: {} {}", b.boxed, b.title);
    rsx! {
        div { class: band_class(b.tone), role: "status", aria_label: "{label}",
            span { class: "stage-skind",
                if let Some(m) = b.mark { span { class: super::stage::mark_class(m) } }
                "{b.boxed}"
            }
            span { class: "stage-stitle", "{b.title}" }
            span { class: "stage-stext", "{b.text}" }
            span { class: "spacer" }
            for c in b.chips.iter() {
                span { key: "{c.action}", class: "menu-band-key",
                    span { class: "kbd", "{c.cap}" }
                    span { class: "menu-map-label", "{c.label}" }
                }
            }
        }
    }
}

/// The menu: find field, the band when the strip names an item, then the map (empty
/// field) or the name list.
#[component]
pub fn Menu(menu: MenuVm, band: Option<Band>) -> Element {
    let map = menu.shows_map().then(menu::map);
    let rows: Vec<_> = if map.is_none() {
        // No chosen row: nothing is drawn as chosen, `Enter` does nothing (task 9.2).
        let start = window_start(menu.row.unwrap_or(0), menu.hits.len());
        (menu.rows())
            .enumerate()
            .skip(start)
            .take(ROWS)
            .map(|(i, r)| (menu.row == Some(i), r.clone()))
            .collect()
    } else {
        vec![]
    };
    let total = menu.hits.len();
    let hidden = total.saturating_sub(window_start(menu.row.unwrap_or(0), total) + ROWS);
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette menu-panel", role: "menu", aria_label: "Menu",
                div { class: "palette-input",
                    TextField { edit: menu.find.clone(), placeholder: "find".to_string(), cols: 56 }
                }
                if let Some(b) = band.as_ref() { {band_el(b)} }
                if let Some(groups) = map {
                    div { class: "menu-map",
                        for g in groups.into_iter() {
                            div { key: "{g.name}", class: "menu-col",
                                div { class: "menu-head", "{g.name}" }
                                for (chord, label) in g.rows.into_iter() {
                                    div { key: "{chord}", class: "menu-map-row", role: "menuitem",
                                        span { class: "kbd", "{chord}" }
                                        span { class: "menu-map-label", "{label}" }
                                    }
                                }
                            }
                        }
                    }
                } else if rows.is_empty() {
                    div { class: "palette-empty", "{menu::NOTHING_FOUND}" }
                } else {
                    div { class: "palette-list",
                        for (on , r) in rows.into_iter() {
                            div {
                                key: "{r.label}{r.detail}",
                                class: if on { "pal on" } else { "pal" },
                                role: "menuitem",
                                aria_selected: on,
                                span { class: "pal-label", "{r.label}" }
                                span { class: "pal-detail", "{r.detail}" }
                                if let Some(c) = r.chord.as_ref() {
                                    span { class: "kbd", "{c.label()}" }
                                }
                            }
                        }
                    }
                    if hidden > 0 { div { class: "palette-more", "+{hidden} more" } }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::{
        keys::act,
        menu::{MenuRow, Target},
    };
    use std::sync::Arc;

    #[test]
    fn window_keeps_the_chosen_row_in_view() {
        assert_eq!(window_start(0, 5), 0);
        assert_eq!(window_start(4, 5), 0);
        assert_eq!(window_start(ROWS - 1, 500), 0);
        assert_eq!(window_start(ROWS, 500), 1);
        assert_eq!(window_start(499, 500), 500 - ROWS);
    }

    fn html(vm: MenuVm, band: Option<Band>) -> String {
        #[component]
        fn Host(vm: MenuVm, band: Option<Band>) -> Element {
            rsx! { div { id: "host", Menu { menu: vm, band } } }
        }
        let mut doc = dioxus_native::DioxusDocument::new(
            VirtualDom::new_with_props(Host, HostProps { vm, band }),
            Default::default(),
        );
        doc.initial_build();
        let d = doc.inner.borrow();
        let id = d.query_selector("#host").unwrap().expect("host");
        d.get_node(id).unwrap().outer_html()
    }

    fn empty() -> MenuVm {
        MenuVm {
            find: crate::lineedit::LineEdit::new(false),
            row: None,
            hits: vec![],
            entries: Arc::new(vec![]),
            searches: 0,
            from_terminal: None,
            armed: false,
        }
    }

    /// §9.6: the band shows the item the strip names with the strip's two chords, over
    /// the map and over the name list; with no item named there is none.
    #[test]
    fn the_band_shows_the_strips_item_and_its_two_chords() {
        use crate::stage::{keys::Scope, pane::chip_of};
        let chips = ["ctrl+shift+l", "ctrl+shift+n"]
            .map(|c| chip_of(Scope::Menu, &c.parse().unwrap()).expect("bound in the panel"));
        let band = Band {
            tone: StripTone::Ask,
            boxed: "ask",
            mark: Some(crate::rail::Mark::Blocked),
            title: "Rotate the auth tokens".into(),
            text: "acme/api · 4m · +1 more".into(),
            chips: chips.to_vec(),
        };
        let none = html(empty(), None);
        assert!(!none.contains("menu-band"));
        let page = html(empty(), Some(band.clone()));
        for w in [
            "stage-strip ask menu-band",
            "Rotate the auth tokens",
            "acme/api · 4m · +1 more",
            "Ctrl+Shift+L",
            "look",
            "Ctrl+Shift+N",
            "not now",
            "menu-map",
        ] {
            assert!(page.contains(w), "{w:?} not in the panel");
        }
        assert!(count(&page) - count(&none) <= 12);
        // The band stays over the name list.
        let mut vm = empty();
        vm.find.text = "zz".into();
        vm.find.cursor = 2;
        let page = html(vm, Some(band));
        assert!(page.contains("menu-band") && page.contains("Nothing found."));
    }

    fn count(html: &str) -> usize {
        html.matches('<').count() - html.matches("</").count()
    }

    #[test]
    fn panel_stays_under_600_nodes() {
        let rows: Vec<_> = (0..5000)
            .map(|i| MenuRow {
                label: format!("row {i}"),
                detail: "session · repo".into(),
                chord: Some(crate::KeyChord::plain("k")),
                target: Target::Command(&act::NEW_SESSION),
            })
            .collect();
        let mut vm = MenuVm {
            find: crate::lineedit::LineEdit::new(false),
            row: Some(2500),
            hits: (0..rows.len()).collect(),
            entries: Arc::new(rows),
            searches: 0,
            from_terminal: None,
            armed: false,
        };
        vm.find.text = "row".into();
        vm.find.cursor = 3;
        let list = count(&html(vm.clone(), None));
        assert!(list <= 600, "name list: {list} nodes");
        vm.find.text.clear();
        vm.find.cursor = 0;
        let map = count(&html(vm, None));
        assert!(map <= 600, "map: {map} nodes");
    }
}
