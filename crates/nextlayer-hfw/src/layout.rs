// SPDX-License-Identifier: AGPL-3.0-or-later
//! The panel's topology: OrcaSlicer's pages, sections inside them.
//!
//! `assets/settings-layout.json` follows OrcaSlicer 2.5's UI: three scopes — the process
//! sidebar (Quality, Strength, Speed, Support, Multimaterial, Others) and the Printer
//! Settings / Filament Settings dialogs — with Orca's section headings and setting order.
//! Keys are HFW's setting names; a `labels` map carries Orca's short row titles where they
//! differ from HFW's longer surface titles.
//!
//! Parsed once at first use and leaked: the file is compiled into this binary, the parse is
//! a single pass, and every caller wants a `&'static` slice of it.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::Value;

/// The layout file, as data.
const JSON: &str = include_str!("../assets/settings-layout.json");

/// One section of a page: Qt's heading and the settings under it, in display order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub settings: &'static [&'static str],
}

/// One page: what the strip above the rows lists and what the scroll draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub key: &'static str,
    pub title: &'static str,
    pub sections: &'static [Section],
}

impl Page {
    /// The settings of this page, section by section.
    pub fn settings(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.sections
            .iter()
            .flat_map(|section| section.settings.iter().copied())
    }

    /// How many settings the page holds.
    pub fn len(&self) -> usize {
        self.settings().count()
    }

    /// Whether the page has no settings at all.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A row's display label, when the layout overrides the engine's own title (Orca's short
/// titles under a section heading: `Default` under `Line width`).
pub fn label_of(name: &str) -> Option<&'static str> {
    parse().labels.get(name).copied()
}

/// The three scopes, named the way the layout file names them.
pub const TABS: [&str; 3] = ["process", "filament", "printer"];

/// The pages of one scope, in the order Qt draws them.
///
/// An unknown tab is an empty slice rather than a panic: a caller asking for a scope this
/// file does not describe has a bug to see, not a window to lose.
pub fn pages(tab: &str) -> &'static [Page] {
    parse().pages.get(tab).map(Vec::as_slice).unwrap_or(&[])
}

/// The layout's tab for one of HFW's locations: `Print` is the process page, and a filament
/// and a machine have their own pages because they are their own presets.
pub fn tab_for_location(location: &str) -> Option<&'static str> {
    match location {
        "Print" => Some("process"),
        "Filament" => Some("filament"),
        "Printer" => Some("printer"),
        _ => None,
    }
}

/// Where a setting is drawn: its page and its section, or `None` when the layout does not
/// place it.
///
/// The layout moves settings between tabs rather than mirroring HFW's locations: `speed`
/// lives on a process page whatever the surface calls it. So this, not `row.location`, is
/// what the panel files a setting under.
pub fn place_of(name: &str) -> Option<(&'static Page, &'static Section)> {
    parse().places.get(name).copied()
}

/// Whether the layout places this setting anywhere.
pub fn places(name: &str) -> bool {
    place_of(name).is_some()
}

/// The layout tab a setting is drawn on: `process`, `filament` or `printer`.
pub fn tab_of(name: &str) -> Option<&'static str> {
    parse().tabs.get(name).copied()
}

/// The preset location an Orca-only row belongs to, for saving it with that preset.
pub fn location_of(name: &str) -> Option<&'static str> {
    match tab_of(name)? {
        "process" => Some("Print"),
        "filament" => Some("Filament"),
        "printer" => Some("Printer"),
        _ => None,
    }
}

struct Layout {
    pages: BTreeMap<&'static str, Vec<Page>>,
    places: BTreeMap<&'static str, (&'static Page, &'static Section)>,
    tabs: BTreeMap<&'static str, &'static str>,
    labels: BTreeMap<&'static str, &'static str>,
}

fn parse() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(build)
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

fn build() -> Layout {
    let document: Value = serde_json::from_str(JSON).expect("the layout file is JSON");
    let mut pages: BTreeMap<&'static str, Vec<Page>> = BTreeMap::new();
    let mut places: BTreeMap<&'static str, (&'static Page, &'static Section)> = BTreeMap::new();
    let mut tabs: BTreeMap<&'static str, &'static str> = BTreeMap::new();
    let labels: BTreeMap<&'static str, &'static str> = document
        .get("labels")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| value.as_str().map(|label| (leak(key), leak(label))))
                .collect()
        })
        .unwrap_or_default();

    for tab in TABS {
        let listed = document
            .get("tabs")
            .and_then(|tabs| tabs.get(tab))
            .and_then(Value::as_array)
            .unwrap_or_else(|| panic!("the layout file has no {tab} tab"));
        let mut built: Vec<Page> = Vec::with_capacity(listed.len());
        for page in listed {
            let mut sections: Vec<Section> = Vec::new();
            for section in page
                .get("sections")
                .and_then(Value::as_array)
                .unwrap_or(&Vec::new())
            {
                let names: Vec<&'static str> = section
                    .get("settings")
                    .and_then(Value::as_array)
                    .map(|names| names.iter().filter_map(Value::as_str).map(leak).collect())
                    .unwrap_or_default();
                sections.push(Section {
                    title: leak(section.get("title").and_then(Value::as_str).unwrap_or("")),
                    settings: Box::leak(names.into_boxed_slice()),
                });
            }
            built.push(Page {
                key: leak(page.get("key").and_then(Value::as_str).unwrap_or("")),
                title: leak(page.get("title").and_then(Value::as_str).unwrap_or("")),
                sections: Box::leak(sections.into_boxed_slice()),
            });
        }
        let built: &'static [Page] = Box::leak(built.into_boxed_slice());
        for page in built {
            for section in page.sections {
                for name in section.settings {
                    // Two pages holding one setting would draw it twice and let the strip
                    // claim it is on both; the gate pins that instead of guessing.
                    places.insert(name, (page, section));
                    tabs.insert(name, tab);
                }
            }
        }
        pages.insert(tab, built.to_vec());
    }

    Layout {
        pages,
        places,
        tabs,
        labels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings;
    use std::collections::BTreeSet;

    #[test]
    fn the_layout_is_the_reference_frame_s_topology() {
        // OrcaSlicer's tabs: six process tabs, five Filament Settings tabs and six
        // Printer Settings tabs. The process panel carries Orca's 380 rows plus the 45
        // engine settings Orca 2.5 has no row for, all drawn on their nearest Orca page.
        let counts: Vec<(&str, usize, usize)> = TABS
            .iter()
            .map(|tab| {
                (
                    *tab,
                    pages(tab).len(),
                    pages(tab).iter().map(Page::len).sum::<usize>(),
                )
            })
            .collect();
        assert_eq!(
            counts,
            vec![("process", 6, 457), ("filament", 5, 68), ("printer", 6, 86)]
        );
        let process: Vec<&str> = pages("process").iter().map(|page| page.title).collect();
        assert_eq!(
            process,
            vec![
                "Quality",
                "Strength",
                "Speed",
                "Support",
                "Multimaterial",
                "Others"
            ]
        );
        let filament: Vec<&str> = pages("filament").iter().map(|page| page.title).collect();
        assert_eq!(
            filament,
            vec!["Filament", "Cooling", "Advanced", "Multimaterial", "Notes"]
        );
        let printer: Vec<&str> = pages("printer").iter().map(|page| page.title).collect();
        assert_eq!(
            printer,
            vec![
                "Basic information",
                "Motion ability",
                "Extruder",
                "Multimaterial",
                "Machine G-code",
                "Notes",
            ]
        );
    }

    #[test]
    fn every_setting_the_layout_names_is_a_setting_the_engine_has() {
        // A published name this engine does not carry would draw an empty row, and a row
        // nobody can fill is worse than a missing one.
        let known: BTreeSet<&str> = settings::rows()
            .iter()
            .map(|row| row.name.as_str())
            .collect();
        let mut unknown = Vec::new();
        for tab in TABS {
            for name in pages(tab).iter().flat_map(Page::settings) {
                if !known.contains(name) {
                    unknown.push(name);
                }
            }
        }
        assert!(unknown.is_empty(), "unknown settings: {unknown:?}");
    }

    #[test]
    fn no_setting_is_drawn_on_two_pages() {
        let mut seen = BTreeSet::new();
        for tab in TABS {
            for name in pages(tab).iter().flat_map(Page::settings) {
                assert!(seen.insert(name), "{name} is placed twice");
            }
        }
    }

    /// The engine settings the layout places nowhere, named one by one.
    ///
    /// The only ones left are the `n/a` rows: per-object, project-wide and engine
    /// bookkeeping entries the side panel cannot edit. Every applied setting in scope is on
    /// a page, so the sidebar covers the engine's whole surface without a search.
    const NOT_PLACED: [&str; 6] = [
        "extruder",
        "extruder_colour",
        "filament_flush_speed",
        "filament_flush_volume",
        "wiping_volumes_matrix",
        "wiping_volumes_use_custom_matrix",
    ];

    #[test]
    fn the_settings_the_layout_does_not_place_are_named_one_by_one() {
        let mut unplaced: Vec<&str> = settings::rows()
            .iter()
            .map(|row| row.name.as_str())
            .filter(|name| !places(name))
            .collect();
        unplaced.sort_unstable();
        let mut expected = NOT_PLACED.to_vec();
        expected.sort_unstable();
        assert_eq!(
            unplaced, expected,
            "a setting is in no page: add it to the layout, or say here why not"
        );
    }

    #[test]
    fn the_support_page_is_orcas_and_keeps_unimplemented_rows_disabled() {
        let (page, _) = place_of("support_material").expect("support_material is placed");
        assert_eq!(page.title, "Support");
        let titles: Vec<&str> = page.sections.iter().map(|section| section.title).collect();
        assert_eq!(
            titles,
            vec![
                "Support",
                "Raft",
                "Filament for Supports",
                "Support ironing",
                "Advanced",
                "Tree supports",
            ]
        );
        assert_eq!(page.len(), 64);
        let row = settings::row("orca_support_ironing").expect("the Orca row exists");
        assert!(row.is_editable());
        assert_eq!(row.status, "orca");
        assert_eq!(label_of("orca_support_ironing"), Some("Support ironing"));
    }

    #[test]
    fn a_setting_knows_which_page_and_section_draws_it() {
        let (page, section) = place_of("layer_height").expect("layer_height is on a page");
        assert_eq!((page.key, page.title), ("quality", "Quality"));
        assert_eq!(section.title, "Layer height");
        let (page, section) = place_of("fill_density").expect("fill_density is on a page");
        assert_eq!(page.title, "Strength");
        assert_eq!(section.title, "Infill");
        assert_eq!(place_of("not_a_setting"), None);
        // The layout files settings by what they mean, not by HFW's location: this one's
        // surface location is Printer and Orca draws it on a process page.
        assert_eq!(
            place_of("elefant_foot_compensation").map(|(page, section)| (page.key, section.title)),
            Some(("quality", "Precision"))
        );
        // Orca's short titles replace HFW's long surface titles.
        assert_eq!(label_of("extrusion_width"), Some("Default"));
        assert_eq!(label_of("layer_height"), None);
    }
}
