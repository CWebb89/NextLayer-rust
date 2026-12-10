// SPDX-License-Identifier: AGPL-3.0-or-later
//! The panel's topology: pages named after the print, sections inside them.
//!
//! `assets/settings-layout.json` is the Qt application's own data file (23 KB): three
//! scopes → 8 / 8 / 7 pages → sections → 352 settings, keyed by HFW's setting names. It is
//! data rather than QML, so it is copied rather than re-derived (`docs/HARVEST.md`), and it
//! is what turns this panel from 370 rows in the engine's vocabulary into eight pages named
//! after the part being printed (D72).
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

struct Layout {
    pages: BTreeMap<&'static str, Vec<Page>>,
    places: BTreeMap<&'static str, (&'static Page, &'static Section)>,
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
                }
            }
        }
        pages.insert(tab, built.to_vec());
    }

    Layout { pages, places }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings;
    use std::collections::BTreeSet;

    #[test]
    fn the_layout_is_the_reference_frame_s_topology() {
        // The numbers in `docs/HARVEST.md` and the Qt panel: 8 / 8 / 7 pages holding
        // 219 / 68 / 65 settings. A regenerated layout moves these; that is a decision,
        // not a surprise.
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
            vec![("process", 8, 219), ("filament", 8, 68), ("printer", 7, 65)]
        );
        assert_eq!(pages("process")[0].title, "Surface");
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
        // The layout is the Qt application own data file and cannot be edited here, so the
        // names it carries that this engine has retired or renamed are listed: the row is
        // dropped rather than drawn empty. Each is a setting HFW no longer publishes.
        const GONE_FROM_THE_ENGINE: [&str; 3] = [
            "small_perimeter_speed",
            "support_material_threshold",
            "pressure_advance_value",
        ];
        unknown.retain(|name| !GONE_FROM_THE_ENGINE.contains(name));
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
    /// Three are `n/a` multi-material rows the engine does not implement; the rest are the
    /// surface's `Engine only` group, per-object and per-volume rows (Qt edits those in its
    /// object dialog), and `nozzle_diameter`, which Qt carries on the machine preset.
    /// `internal_bridge_speed` and `internal_bridge_acceleration` are here because **Qt's panel
    /// has no such control**: the keys are new in the engine (HFW DECISION-22) and the reference
    /// application predates them, so putting them on a page would draw a control the app this
    /// project is measured against does not have. The list is explicit so that a setting added to
    /// the engine cannot silently vanish from every page: it fails this test instead.
    ///
    /// Kept in step with the engine: the HFW pin this application builds against decides which
    /// of these exist at all, so a bump that renames or retires one shows up here first.
    const NOT_PLACED: [&str; 22] = [
        "exclude_object",
        "extruder",
        "extruder_colour",
        "filament_flush_speed",
        "filament_flush_volume",
        "gantry_height",
        "infill_combination_max_layer_height",
        "internal_bridge_acceleration",
        "internal_bridge_speed",
        "mmu_segmented_region_interlocking_depth",
        "mmu_segmented_region_max_width",
        "nozzle_diameter",
        "print_sequence",
        "single_extruder_multi_material_priming",
        "slow_down_layer_time",
        "slow_down_min_speed",
        "support_threshold_angle",
        "wipe_distance",
        "wipe_into_infill",
        "wipe_into_objects",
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
    fn a_setting_knows_which_page_and_section_draws_it() {
        let (page, section) = place_of("layer_height").expect("layer_height is on a page");
        assert_eq!((page.key, page.title), ("surface", "Surface"));
        assert_eq!(section.title, "Layer height");
        let (page, section) = place_of("fill_density").expect("fill_density is on a page");
        assert_eq!(page.title, "Structure");
        assert_eq!(section.title, "Infill");
        assert_eq!(place_of("not_a_setting"), None);
        // The layout files settings by what they mean, not by HFW's location: this one's
        // surface location is Printer and Qt draws it on a process page.
        assert_eq!(
            place_of("elefant_foot_compensation").map(|(page, section)| (page.key, section.title)),
            Some(("surface", "Precision"))
        );
    }
}
