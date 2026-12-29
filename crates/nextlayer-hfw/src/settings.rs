// SPDX-License-Identifier: AGPL-3.0-or-later
//! The engine's settings surface, as a panel reads it, and the overrides a panel sets.
//!
//! HFW publishes its own settings surface — one row per setting it is expected to
//! understand, with the value type, the default, the unit, where a panel files it and
//! whether this engine honours it. `hfw_config::surface::json()` is that document, and
//! `surface_table::ROWS` is the same data as Rust constants. This module reads the
//! **document**, not the constants, because the document also carries the engine's
//! default value and the sub-category each setting belongs to, and a panel that cannot
//! show a default or group its rows is a panel nobody can use.
//!
//! Extra Orca editors keep their preset keys. A key HFW recognizes can affect the
//! slice even without a published row. Missing and unrecognized settings can still
//! be saved with the preset; only non-applicable rows are read-only.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::OnceLock;

use hfw_config::Bundle;
use hfw_config::PrinterConfig;

use crate::slice::{Profile, SliceError};

/// The value type of a setting, as the surface names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `bool` — a toggle.
    Boolean,
    /// `int`, `optional<int>` — whole numbers.
    Integer,
    /// `double`, `Percentage` — a number, with a unit when the row carries one.
    Number,
    /// `FloatOrPercentage` — a number, or a percentage, or a `%` expression.
    NumberOrPercent,
    /// `str`, `engine` — free text, including G-code.
    Text,
    /// `EnumWrapper` — one of a fixed set the surface does not enumerate here.
    Choice,
    /// `vec<double>`, `vec<str>`, `vec<Vec2d>` — a comma-separated list.
    List,
}

impl Kind {
    fn parse(text: &str) -> Kind {
        match text {
            "bool" => Kind::Boolean,
            "int" | "optional<int>" => Kind::Integer,
            "double" | "Percentage" => Kind::Number,
            "FloatOrPercentage" => Kind::NumberOrPercent,
            "EnumWrapper" => Kind::Choice,
            kind if kind.starts_with("vec<") => Kind::List,
            _ => Kind::Text,
        }
    }

    /// How the row's editor should look, in one word, for the panel to match on.
    pub fn editor(self) -> &'static str {
        match self {
            Kind::Boolean => "toggle",
            Kind::Integer | Kind::Number | Kind::NumberOrPercent => "number",
            Kind::Choice | Kind::Text => "text",
            Kind::List => "list",
        }
    }

    /// Checks a value the person typed, without applying it.
    ///
    /// Deliberately permissive about *meaning* (a wall count of 900 is legal) and
    /// strict about *shape*: a number that will not parse is the one mistake worth
    /// catching at the keyboard, because the engine would otherwise reject it later
    /// with a message about the preset.
    pub fn validate(self, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("nothing typed".to_owned());
        }
        match self {
            Kind::Boolean => match text.to_ascii_lowercase().as_str() {
                "1" | "0" | "true" | "false" | "on" | "off" => Ok(()),
                _ => Err(format!("'{text}' is not a yes or no (try 1 or 0)")),
            },
            Kind::Integer => parse_integer(text)
                .map(|_| ())
                .ok_or_else(|| format!("'{text}' is not a whole number")),
            Kind::Number => parse_number(text)
                .map(|_| ())
                .ok_or_else(|| format!("'{text}' is not a number")),
            Kind::NumberOrPercent => {
                let bare = text.strip_suffix('%').unwrap_or(text).trim();
                parse_number(bare)
                    .map(|_| ())
                    .ok_or_else(|| format!("'{text}' is neither a number nor a percentage"))
            }
            Kind::Choice | Kind::Text => Ok(()),
            Kind::List => {
                let mut count = 0;
                for part in text.split(',') {
                    let part = part.trim();
                    if part.is_empty() {
                        return Err(format!("'{text}' has an empty item"));
                    }
                    // A list of points is `x y` pairs or `x,y`; accept either by
                    // splitting on whitespace too, and require numbers only when every
                    // item looks numeric. Strings (`start_gcode` lists) pass through.
                    if part.parse::<f64>().is_err()
                        && !part.split_whitespace().all(|w| w.parse::<f64>().is_ok())
                    {
                        return Ok(()); // a list of words: nothing to check
                    }
                    count += 1;
                }
                if count == 0 {
                    return Err("the list is empty".to_owned());
                }
                Ok(())
            }
        }
    }

    /// A value in the form the preset file wants: `1`/`0` for a toggle, the number
    /// as typed otherwise.
    pub fn normalize(self, text: &str) -> String {
        let text = text.trim();
        match self {
            Kind::Boolean => match text.to_ascii_lowercase().as_str() {
                "1" | "true" | "on" => "1".to_owned(),
                _ => "0".to_owned(),
            },
            _ => text.to_owned(),
        }
    }
}

/// One setting, as HFW's surface describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingRow {
    /// The dialect spelling a preset file and this panel use.
    pub name: String,
    /// The key this engine uses, when it differs (`""` when it does not).
    pub hfw: String,
    /// Where a panel files it: `Print`, `Filament`, `Printer`, `Engine`, ...
    pub location: String,
    /// The sub-category, as the surface spells it: `Print_Infill`, `Filament_Cooling`.
    pub category: String,
    /// The engine's default, already printed the way the surface prints it.
    pub default: String,
    /// The unit the value is in, or `""`.
    pub unit: String,
    /// `applied`, `partial`, `missing`, `orca` (preset only) or `n/a`.
    pub status: String,
    /// The value type.
    pub kind: Kind,
    /// Whether a panel may set it on one object rather than on the whole job.
    pub per_object: bool,
    /// The reference's short title, drawn under a heading that carries the context:
    /// `Max` beneath `Layer height` (HR-1). Empty when the reference states none.
    pub label: String,
    /// The reference's unambiguous title, when it states one: `Max layer height`.
    pub full_label: String,
}

impl SettingRow {
    /// Whether this engine honours the setting at all.
    ///
    /// `partial` is honoured (the engine reads it, possibly not everywhere), so it
    /// stays editable and is marked; `missing` and `n/a` are not.
    pub fn is_applied(&self) -> bool {
        matches!(self.status.as_str(), "applied" | "partial")
    }

    /// Whether the panel draws an editor for the row.
    ///
    /// The owner asked for the full OrcaSlicer settings surface: engine-`missing` rows and
    /// Orca-only rows are editable so presets carry them; only `n/a` stays a read-only note.
    pub fn is_editable(&self) -> bool {
        matches!(
            self.status.as_str(),
            "applied" | "partial" | "missing" | "orca"
        )
    }

    /// The row's title: the reference's own, else the key split into words.
    ///
    /// HR-1. The reference publishes two titles per setting and draws the short one
    /// under a heading that already says what the section is about — `Max`, `Min`,
    /// `Perimeters` — which is why its panel fits eleven rows where this one fitted
    /// eight with `Max layer height` on the same line. Deriving the title from the key
    /// is the fallback, not the rule: the surface carries the reference's strings
    /// precisely so a renamed key cannot drift from the panel it is imitating.
    pub fn label(&self) -> String {
        if !self.label.is_empty() {
            return self.label.clone();
        }
        if !self.full_label.is_empty() {
            return self.full_label.clone();
        }
        prettify(&self.name)
    }

    /// The unambiguous title, for a tooltip or a search result.
    pub fn full_label(&self) -> String {
        if !self.full_label.is_empty() {
            return self.full_label.clone();
        }
        self.label()
    }

    /// The sub-category as a heading: `Print_LayersSurfaces` → `Layers Surfaces`.
    pub fn group(&self) -> String {
        prettify_category(&self.category)
    }
}

/// Every setting the engine's surface carries, in the order a panel draws them:
/// location, then the engine's sub-category, then name.
///
/// The sub-category is part of the sort on purpose. Sorted by name alone, `arc_fitting`
/// (Precision slicing) is followed by `automatic_extrusion_widths` (Extrusion retraction)
/// and the next Precision-slicing row a hundred rows later: one panel section scattered
/// down the page, which is what the first draft drew.
///
/// Parsed once: the document is a `&'static str` compiled into
/// `hfw_config`, so this is a 40 KB read of a string that is already in the binary.
pub fn rows() -> &'static [SettingRow] {
    static ROWS: OnceLock<Vec<SettingRow>> = OnceLock::new();
    ROWS.get_or_init(|| {
        let mut rows = parse_surface(hfw_config::surface::json());
        for mut panel in parse_orca_extra() {
            // A panel alias can acquire a published engine row (first-layer support gap).
            // Keep the existing preset key, typed editor and Print scope, not a second
            // free-text row in Engine. HFW owns the capability information.
            if !panel.hfw.is_empty()
                && let Some(engine) = rows.iter_mut().find(|row| row.name == panel.hfw)
            {
                panel.status.clone_from(&engine.status);
                panel.per_object = engine.per_object;
                *engine = panel;
            } else {
                rows.push(panel);
            }
        }
        sort_rows(&mut rows);
        rows
    })
}

/// Extra Orca editors. HFW's applied alias table can recognize a panel key
/// even when its native setting is absent from the published surface.
const ORCA_EXTRA: &str = include_str!("../assets/orca-extra.json");

fn parse_orca_extra() -> Vec<SettingRow> {
    let Ok(document) = serde_json::from_str::<serde_json::Value>(ORCA_EXTRA) else {
        return Vec::new();
    };
    let Some(map) = document.as_object() else {
        return Vec::new();
    };
    let mut rows: Vec<SettingRow> = map
        .iter()
        .map(|(name, entry)| {
            let field = |key: &str| {
                entry
                    .get(key)
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_owned()
            };
            let label = field("label");
            let native = hfw_config::native_for(name);
            SettingRow {
                name: name.clone(),
                hfw: native.unwrap_or_default().to_owned(),
                location: crate::layout::location_of(name)
                    .unwrap_or("Orca")
                    .to_owned(),
                category: "Hidden".to_owned(),
                default: field("default"),
                unit: field("unit"),
                status: if native.is_some() { "applied" } else { "orca" }.to_owned(),
                kind: Kind::parse(&field("kind")),
                per_object: false,
                label: label.clone(),
                full_label: label,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

fn sort_rows(rows: &mut [SettingRow]) {
    rows.sort_by(|a, b| {
        order_of(&a.location)
            .cmp(&order_of(&b.location))
            .then_with(|| category_order(&a.category).cmp(&category_order(&b.category)))
            .then_with(|| a.category.cmp(&b.category))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// One setting by name.
///
/// The panel draws a page from the layout's names, so it looks settings up by name on every
/// frame; scanning the entire surface per visible row would repeat work.
pub fn row(name: &str) -> Option<&'static SettingRow> {
    static BY_NAME: OnceLock<BTreeMap<&'static str, &'static SettingRow>> = OnceLock::new();
    BY_NAME
        .get_or_init(|| rows().iter().map(|row| (row.name.as_str(), row)).collect())
        .get(name)
        .copied()
}

/// The locations a panel can show, in the order HFW's surface lists them.
///
/// Only locations that carry at least one setting are returned, so a panel loops over
/// this and never draws an empty tab.
pub fn locations() -> &'static [String] {
    static LOCATIONS: OnceLock<Vec<String>> = OnceLock::new();
    LOCATIONS.get_or_init(|| {
        let mut out: Vec<String> = Vec::new();
        for row in rows() {
            if !out.contains(&row.location) {
                out.push(row.location.clone());
            }
        }
        out.sort_by_key(|location| order_of(location));
        out
    })
}

/// Where a category sorts inside its location.
///
/// `Hidden` and `Uncategorised` are the surface's two dustbins: settings that exist but
/// belong to no section a person browses. Alphabetically they would head the page — nine
/// Print settings nobody looks for, above `Bed adhesion` — so they go last, where a search
/// or a deliberate scroll finds them.
fn category_order(category: &str) -> (usize, &str) {
    match category {
        "Hidden" => (2, ""),
        "Uncategorised" => (1, ""),
        _ => (0, ""),
    }
}

fn order_of(location: &str) -> usize {
    match location {
        "Print" => 0,
        "Filament" => 1,
        "Printer" => 2,
        "Engine" => 3,
        "Object" => 4,
        "Tool" => 5,
        "Project" => 6,
        "Volume" => 7,
        _ => 8,
    }
}

fn parse_surface(text: &str) -> Vec<SettingRow> {
    let Ok(document) = serde_json::from_str::<serde_json::Value>(text) else {
        // The document is generated and compiled into HFW; a parse failure means it is
        // damaged, not that a preset is wrong. An empty panel with no rows is the only
        // honest answer, and `surface_stable` in the tests is what catches it.
        return Vec::new();
    };
    let Some(list) = document.get("settings").and_then(|value| value.as_array()) else {
        return Vec::new();
    };
    let mut rows: Vec<SettingRow> = list
        .iter()
        .filter_map(|entry| {
            let field = |key: &str| {
                entry
                    .get(key)
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_owned()
            };
            let name = field("name");
            if name.is_empty() {
                return None;
            }
            Some(SettingRow {
                name,
                hfw: field("hfw"),
                location: field("location"),
                category: field("category"),
                default: entry
                    .get("default")
                    .map(|value| match value {
                        serde_json::Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default(),
                unit: field("unit"),
                status: field("status"),
                label: field("label"),
                full_label: field("full_label"),
                kind: Kind::parse(&field("type")),
                per_object: entry
                    .get("per_object")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
            })
        })
        .collect();
    sort_rows(&mut rows);
    rows
}

fn parse_number(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

fn parse_integer(text: &str) -> Option<i64> {
    let text = text.trim();
    text.parse::<i64>().ok().or_else(|| {
        parse_number(text)
            .filter(|value| value.fract() == 0.0)
            .map(|value| value as i64)
    })
}

fn prettify(name: &str) -> String {
    let words: Vec<&str> = name.split('_').filter(|word| !word.is_empty()).collect();
    let mut out = String::new();
    for (index, word) in words.iter().enumerate() {
        if index == 0 {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(chars.as_str());
            }
            continue;
        }
        out.push(' ');
        if word.len() <= 3 && word.chars().all(|c| c.is_ascii_alphabetic()) {
            // `xy`, `a`, `mm` read as words, not as acronyms: `sparse infill` not
            // `sparse Infill`.
            out.push_str(&word.to_ascii_lowercase());
        } else {
            out.push_str(word);
        }
    }
    out
}

/// `Print_LayersSurfaces` → `Layers Surfaces`, `Engine only` → `Engine only`.
fn prettify_category(category: &str) -> String {
    let tail = match category.split_once('_') {
        Some((_, tail)) => tail,
        None => category,
    };
    // Split CamelCase: a boundary is a capital following a lower-case letter.
    let mut spaced = String::new();
    let mut previous_lower = false;
    for ch in tail.chars() {
        if ch.is_uppercase() && previous_lower {
            spaced.push(' ');
        }
        spaced.push(ch);
        previous_lower = ch.is_lowercase();
    }
    let words: Vec<String> = spaced
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect();
    words.join(" ")
}

/// The settings a person has changed, by dialect name, ready to layer over a preset.
///
/// Values are kept as the text that was typed: HFW's own preset reader is the thing
/// that parses `40%` or `1,2,3` or a G-code block, and converting here would mean
/// keeping a second copy of those rules.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overrides {
    values: BTreeMap<String, String>,
}

impl Overrides {
    /// No changes: the profile slices exactly as its presets say.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets a value, checked against the setting's own type first.
    ///
    /// Returns the reason a value was refused, so the row that owns the editor can say
    /// what is wrong where the person is looking rather than in a banner elsewhere.
    pub fn set(&mut self, name: &str, text: &str) -> Result<(), String> {
        let canonical = surface_name(name).or_else(|| {
            rows()
                .iter()
                .find(|row| row.name == name)
                .map(|row| row.name.as_str())
        });
        let Some(canonical) = canonical else {
            return Err(format!("'{name}' is not a setting this engine knows"));
        };
        let Some(row) = rows().iter().find(|row| row.name == canonical) else {
            return Err(format!("'{name}' is not a setting this engine knows"));
        };
        if !row.is_editable() {
            return Err(format!(
                "this setting cannot be edited here '{name}' ({})",
                row.status
            ));
        }
        row.kind.validate(text)?;
        self.values
            .insert(canonical.to_owned(), row.kind.normalize(text));
        Ok(())
    }

    /// Removes one change, putting the setting back to its preset value.
    pub fn reset(&mut self, name: &str) -> bool {
        let canonical = surface_name(name).unwrap_or(name);
        self.values.remove(canonical).is_some()
    }

    /// Removes every change in one location (`Print`, `Filament`, ...).
    pub fn reset_location(&mut self, location: &str) -> usize {
        let names: Vec<String> = rows()
            .iter()
            .filter(|row| row.location == location && self.values.contains_key(&row.name))
            .map(|row| row.name.clone())
            .collect();
        for name in &names {
            self.values.remove(name);
        }
        names.len()
    }

    /// Removes every change.
    pub fn reset_all(&mut self) {
        self.values.clear();
    }

    /// One change, for the panel's row.
    pub fn get(&self, name: &str) -> Option<&str> {
        let canonical = surface_name(name).unwrap_or(name);
        self.values.get(canonical).map(String::as_str)
    }

    /// Whether this setting has been changed.
    pub fn is_set(&self, name: &str) -> bool {
        let canonical = surface_name(name).unwrap_or(name);
        self.values.contains_key(canonical)
    }

    /// How many settings this location has changed, for its tab.
    pub fn count_in(&self, location: &str) -> usize {
        self.values
            .keys()
            .filter(|name| {
                rows()
                    .iter()
                    .any(|row| &&row.name == name && row.location == location)
            })
            .count()
    }

    /// How many settings have been changed.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// True when nothing has been changed.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The changes as preset pairs, in name order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// The changes as an HFW preset, ready to layer over a resolved profile.
    pub fn preset(&self) -> hfw_config::Preset {
        let pairs: Vec<(String, String)> = self
            .values
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        hfw_config::Preset::from_pairs(pairs)
    }
}

/// The surface's own name for a setting, whatever dialect spotted it first.
///
/// Three spellings for one setting is the normal case, not the exception: the surface
/// calls it `perimeters`, PrusaSlicer calls it `perimeters` too, OrcaSlicer writes
/// `wall_loops`, and this engine's own key is `walls`. A panel must show one row for it,
/// read the value out of a preset written in any of those spellings, and hand a name back
/// the engine will resolve, so everything is translated to the surface's name on the way
/// in. Returns `None` for a name nothing knows.
pub fn surface_name(name: &str) -> Option<&'static str> {
    // The surface's own spelling, first: it is what the panel shows.
    if let Some(row) = rows().iter().find(|row| row.name == name) {
        return Some(row.name.as_str());
    }
    // An engine key (`walls`) names the row whose `hfw` is that key.
    if let Some(row) = rows().iter().find(|row| bare_hfw(row) == Some(name)) {
        return Some(row.name.as_str());
    }
    // A dialect spelling (`wall_loops`) names this engine's key, which names the row.
    let native = hfw_config::native_for(name)?;
    rows()
        .iter()
        .find(|row| row.name == native || bare_hfw(row) == Some(native))
        .map(|row| row.name.as_str())
}

/// The engine key a row carries, when the row carries one.
///
/// The `hfw` column is documentation for many rows (`"wall_width — outer bead width; …"`)
/// and a bare key for the rest, so only a bare key is usable as a lookup.
fn bare_hfw(row: &SettingRow) -> Option<&str> {
    let text = row.hfw.as_str();
    let is_key = !text.is_empty()
        && text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_');
    is_key.then_some(text)
}

/// One resolved value per setting, for a panel that must show what will slice.
///
/// Reads the *composed preset* rather than the typed `PrinterConfig`: the preset still
/// carries the spelling the person sees and the value in the units the file used, which
/// is what an editor should show. A setting absent from the map has no value in the
/// presets and falls back to the engine's default.
pub fn resolved_values(
    root: impl AsRef<std::path::Path>,
    machine: &str,
    process: &str,
    filament: &str,
) -> Result<BTreeMap<String, String>, SliceError> {
    let bundle = Bundle::discover(root.as_ref()).map_err(SliceError::Config)?;
    bundle_values(&bundle, machine, process, filament)
}

/// [`resolved_values`] against a bundle that is already discovered, so a panel that
/// already holds a [`crate::slice::PresetLibrary`] does not re-read the directory.
pub fn bundle_values(
    bundle: &Bundle,
    machine: &str,
    process: &str,
    filament: &str,
) -> Result<BTreeMap<String, String>, SliceError> {
    let composed = bundle
        .compose(machine, process, filament)
        .map_err(SliceError::Config)?;
    // Keyed by the surface's own name, so a preset written as `wall_loops` fills the row
    // the panel calls `perimeters` rather than being invisible.
    Ok(composed
        .preset()
        .entries()
        .iter()
        .map(|(key, value)| {
            let name = surface_name(key).unwrap_or(key.as_str()).to_owned();
            (name, value.clone())
        })
        .collect())
}

/// A profile with the panel's changes layered over it.
///
/// Kept here, next to [`Overrides`], so there is one place that knows the order: the
/// presets first, the person's numbers on top, and HFW's own reader doing the parsing.
pub fn resolve_with(
    root: impl AsRef<std::path::Path>,
    machine: &str,
    process: &str,
    filament: &str,
    overrides: &Overrides,
) -> Result<Profile, SliceError> {
    let bundle = Bundle::discover(root.as_ref()).map_err(SliceError::Config)?;
    bundle_profile(&bundle, machine, process, filament, overrides)
}

/// [`resolve_with`] against a bundle that is already discovered.
pub fn bundle_profile(
    bundle: &Bundle,
    machine: &str,
    process: &str,
    filament: &str,
    overrides: &Overrides,
) -> Result<Profile, SliceError> {
    let composed = bundle
        .compose(machine, process, filament)
        .map_err(SliceError::Config)?;
    let preset = if overrides.is_empty() {
        composed.preset().clone()
    } else {
        overrides.preset().with_base(composed.preset())
    };
    let (config, _report) = PrinterConfig::from_preset(&preset);
    let config = PrinterConfig {
        // The machine's name, not the last preset's: the `; printer =` line in the
        // G-code and the profile name in a log both mean the machine.
        name: machine.to_owned(),
        ..config
    };
    Profile::from_config(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The panel's row count is the engine's, and the documents quote the same number.
    ///
    /// `README.md`, `settings_page.rs` and six comments in `layout.rs`/`settings.rs` said "383"
    /// until 2026-12-08 — a number measured before HFW grew the two internal-bridge settings
    /// (HFW DECISION-22), so every one of them was stale and nothing noticed. A document number
    /// that no test reads drifts the moment the engine grows, which is what this test exists to
    /// stop: it fails when HFW's surface changes size, and the message names the files to update.
    #[test]
    fn the_row_count_is_the_engines_and_the_documents_quote_it() {
        let parsed: serde_json::Value =
            serde_json::from_str(hfw_config::surface::json()).expect("the surface is JSON");
        let published = parsed["counts"]["settings"]
            .as_u64()
            .expect("the surface counts its own settings") as usize;
        // Count distinct editors reached from published names, not statuses:
        // some applied panel aliases have no separate entry in the surface.
        let engine_rows = parsed["settings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| surface_name(entry["name"].as_str().unwrap()).expect("unmapped setting"))
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        assert_eq!(
            engine_rows, published,
            "the panel parsed {engine_rows} of the {published} settings the engine publishes — \
             one is being dropped, which hides it from every preset"
        );
        assert_eq!(
            published, 375,
            "the engine publishes {published} settings now. Check the layout and docs/STATE.md"
        );
    }

    #[test]
    fn the_surface_parses_into_rows_with_defaults_and_groups() {
        let rows = rows();
        assert!(
            rows.len() > 350,
            "only {} settings parsed out of HFW's surface",
            rows.len()
        );
        let layer_height = rows
            .iter()
            .find(|row| row.name == "layer_height")
            .expect("layer_height is not in the surface");
        assert_eq!(layer_height.location, "Print");
        assert_eq!(layer_height.kind, Kind::Number);
        assert_eq!(layer_height.unit, "mm");
        assert!(layer_height.is_applied());
        assert!(
            !layer_height.group().is_empty(),
            "layer_height has no group heading"
        );
        // Every row must be usable by a panel: a name, a location, a status.
        for row in rows {
            assert!(!row.name.is_empty());
            assert!(!row.location.is_empty(), "{} has no location", row.name);
            assert!(
                matches!(
                    row.status.as_str(),
                    "applied" | "partial" | "missing" | "orca" | "n/a"
                ),
                "{} has status '{}'",
                row.name,
                row.status
            );
        }
    }

    #[test]
    fn the_dustbins_sort_last_in_their_location() {
        let print: Vec<&SettingRow> = rows()
            .iter()
            .filter(|row| row.location == "Print")
            .collect();
        let first = print.first().expect("Print has settings");
        assert_ne!(first.category, "Hidden", "a hidden setting heads the page");
        let last = print.last().expect("Print has settings");
        assert!(
            matches!(last.category.as_str(), "Hidden" | "Uncategorised"),
            "the last Print section is '{}', not a dustbin",
            last.category
        );
    }

    #[test]
    fn a_panel_section_is_contiguous() {
        // Every row of a category has to sit next to the others, or a page of sections
        // repeats the same heading down the screen.
        let mut seen: Vec<(&str, &str)> = Vec::new();
        for row in rows() {
            let key = (row.location.as_str(), row.category.as_str());
            if seen.last() != Some(&key) {
                assert!(
                    !seen.contains(&key),
                    "{} ({}) is split into more than one section",
                    row.name,
                    row.category
                );
                seen.push(key);
            }
        }
    }

    #[test]
    fn the_locations_are_ordered_and_never_empty() {
        let locations = locations();
        assert_eq!(locations.first().map(String::as_str), Some("Print"));
        assert!(locations.contains(&"Engine".to_owned()));
        for location in locations {
            assert!(
                rows().iter().any(|row| &row.location == location),
                "'{location}' is listed with no settings under it"
            );
        }
    }

    #[test]
    fn labels_and_group_headings_read_as_words() {
        let row = SettingRow {
            name: "fill_angle".to_owned(),
            hfw: String::new(),
            location: "Print".to_owned(),
            category: "Print_Infill".to_owned(),
            default: "45".to_owned(),
            unit: "°".to_owned(),
            status: "applied".to_owned(),
            kind: Kind::Number,
            per_object: false,
            label: String::new(),
            full_label: String::new(),
        };
        assert_eq!(row.label(), "Fill angle");
        assert_eq!(row.group(), "Infill");
        // HR-1: the reference's title wins over the derived one, and the derived one is
        // only the fallback.
        let mut titled = row.clone();
        titled.label = "Max".to_owned();
        titled.full_label = "Max layer height".to_owned();
        assert_eq!(titled.label(), "Max");
        assert_eq!(titled.full_label(), "Max layer height");
        let mut full_only = row.clone();
        full_only.full_label = "Only full".to_owned();
        assert_eq!(full_only.label(), "Only full");
        let mut layers = row.clone();
        layers.category = "Print_LayersSurfaces".to_owned();
        assert_eq!(layers.group(), "Layers Surfaces");
    }

    #[test]
    fn a_typed_value_is_checked_against_its_type() {
        assert!(Kind::Boolean.validate("1").is_ok());
        assert!(Kind::Boolean.validate("yes").is_err());
        assert_eq!(Kind::Boolean.normalize("true"), "1");
        assert_eq!(Kind::Boolean.normalize("off"), "0");

        assert!(Kind::Number.validate("0.2").is_ok());
        assert!(Kind::Number.validate("two tenths").is_err());

        assert!(Kind::Integer.validate("3").is_ok());
        assert!(Kind::Integer.validate("0.5").is_err());

        assert!(Kind::NumberOrPercent.validate("40%").is_ok());
        assert!(Kind::NumberOrPercent.validate("0.4").is_ok());
        assert!(Kind::NumberOrPercent.validate("40%%").is_err());

        assert!(Kind::List.validate("0,1,2").is_ok());
        assert!(Kind::List.validate("0,,2").is_err());
        assert!(Kind::List.validate("a,b").is_ok());

        assert!(Kind::Text.validate("").is_err());
        assert!(Kind::Text.validate("M104 S200").is_ok());
    }

    #[test]
    fn an_override_is_stored_normalised_and_can_be_undone() {
        let mut overrides = Overrides::new();
        assert!(overrides.is_empty());
        overrides
            .set("layer_height", "0.25")
            .expect("layer_height should accept 0.25");
        assert_eq!(overrides.get("layer_height"), Some("0.25"));
        assert!(overrides.is_set("layer_height"));
        assert_eq!(overrides.len(), 1);

        // A value of the wrong shape is refused, and the row keeps what it had.
        assert!(
            overrides.set("layer_height", "thick").is_err(),
            "a non-number was accepted for a number"
        );
        assert_eq!(overrides.get("layer_height"), Some("0.25"));

        // A name this engine does not know is refused rather than passed to HFW.
        assert!(overrides.set("not_a_setting", "1").is_err());

        // D233: engine-missing and Orca-only rows are editable so presets carry the full
        // Orca surface; only n/a stays read-only.
        let missing = rows()
            .iter()
            .find(|row| row.status == "missing")
            .expect("the surface reports no unimplemented setting");
        assert!(
            overrides.set(&missing.name, "1").is_ok(),
            "{} is reported missing but was refused",
            missing.name
        );
        overrides.reset(&missing.name);
        let orca = rows()
            .iter()
            .find(|row| row.status == "orca")
            .expect("there are Orca-only rows");
        assert!(
            overrides.set(&orca.name, &orca.default).is_ok(),
            "{} is Orca-only but was refused",
            orca.name
        );
        overrides.reset(&orca.name);
        let na = rows()
            .iter()
            .find(|row| row.status == "n/a")
            .expect("the surface reports n/a rows");
        assert!(
            overrides.set(&na.name, "1").is_err(),
            "{} is n/a but was accepted",
            na.name
        );

        assert!(overrides.reset("layer_height"));
        assert!(!overrides.reset("layer_height"));
        assert!(overrides.is_empty());
    }

    #[test]
    fn resetting_a_location_leaves_the_others_alone() {
        let mut overrides = Overrides::new();
        overrides.set("layer_height", "0.25").expect("layer_height");
        let printer_row = rows()
            .iter()
            .find(|row| row.location == "Printer" && row.kind == Kind::Number && row.is_applied())
            .expect("no numeric printer setting in the surface")
            .name
            .clone();
        overrides
            .set(&printer_row, "1")
            .expect("printer setting should accept 1");

        assert_eq!(overrides.count_in("Print"), 1);
        assert_eq!(overrides.count_in("Printer"), 1);
        assert_eq!(overrides.reset_location("Print"), 1);
        assert_eq!(overrides.count_in("Print"), 0);
        assert_eq!(overrides.count_in("Printer"), 1);
    }

    #[test]
    fn one_setting_has_one_row_whichever_dialect_spotted_it() {
        // The surface calls it `perimeters`; OrcaSlicer writes `wall_loops`; this engine's
        // own key is `walls`. A panel that did not translate would show three rows for one
        // setting and read none of them.
        assert_eq!(surface_name("perimeters"), Some("perimeters"));
        assert_eq!(surface_name("wall_loops"), Some("perimeters"));
        assert_eq!(surface_name("walls"), Some("perimeters"));
        assert_eq!(surface_name("not_a_setting_at_all"), None);

        // A preset value written in the Orca spelling fills the row the panel shows.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        let values = resolved_values(root, "Demo Klipper 220", "0.20mm Demo", "Demo PLA")
            .expect("the demo bundle should resolve");
        assert_eq!(
            values.get("perimeters").map(String::as_str),
            Some("3"),
            "the demo process sets wall_loops = 3, which is the perimeters row"
        );

        // And an override typed in either spelling lands on the same row.
        let mut overrides = Overrides::new();
        overrides
            .set("wall_loops", "4")
            .expect("wall_loops should be accepted");
        assert_eq!(overrides.get("perimeters"), Some("4"));
        assert_eq!(overrides.get("wall_loops"), Some("4"));
        overrides
            .set("perimeters", "5")
            .expect("perimeters should be accepted");
        assert_eq!(overrides.len(), 1, "two spellings became two changes");
        assert_eq!(overrides.get("wall_loops"), Some("5"));
    }

    #[test]
    fn bridge_and_support_panel_aliases_reach_the_sliced_profile() {
        let mut overrides = Overrides::new();
        for (name, value) in [
            ("orca_bridge_line_width", "125%"),
            ("orca_bridge_density", "50%"),
            ("orca_internal_bridge_angle", "73"),
            ("orca_internal_bridge_flow", "0.85"),
            ("orca_thick_internal_bridges", "0"),
            ("orca_max_bridge_length", "12.5"),
            ("orca_support_expansion", "-0.25"),
            ("orca_support_object_first_layer_gap", "0.75"),
            ("orca_support_bottom_interface_spacing", "1.25"),
        ] {
            let native = hfw_config::native_for(name).expect("HFW alias");
            assert_eq!(surface_name(native), Some(name));
            let editor = row(name).unwrap();
            assert!(editor.is_applied() && editor.is_editable(), "{name}");
            assert_eq!(editor.location, "Print");
            overrides.set(name, value).unwrap();
            assert_eq!(overrides.get(native), Some(value));
        }
        assert_eq!(overrides.len(), 9);
        overrides.set("support_material", "1").unwrap();
        assert!(!row("orca_internal_bridge_density").unwrap().is_applied());
        overrides.set("support_interface_top_layers", "4").unwrap();
        overrides
            .set("support_interface_bottom_layers", "-1")
            .unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        let profile = resolve_with(
            root,
            "Demo Klipper 220",
            "0.20mm Demo",
            "Demo PLA",
            &overrides,
        )
        .unwrap();
        let config = profile.config();
        assert_eq!(config.bridge_line_width, config.nozzle_diameter * 1.25);
        assert_eq!(config.bridge_density, 0.5);
        assert_eq!(config.internal_bridge_angle, Some(73));
        assert_eq!(config.internal_bridge_flow, Some(0.85));
        assert_eq!(config.thick_internal_bridges, Some(false));
        assert_eq!(config.max_bridge_length, 12.5);
        assert_eq!(config.support_expansion, -0.25);
        assert_eq!(config.support_object_first_layer_gap, Some(0.75));
        assert_eq!(config.support_bottom_interface_spacing, 1.25);
        assert_eq!(config.support_interface_layers, 4);
        assert!(config.support_bottom_follows_top);
        let support = profile
            .settings()
            .support
            .as_ref()
            .expect("support enabled");
        assert_eq!(support.bottom_depth(), 4);
        assert_eq!(support.first_layer_xy_gap, Some(0.75));
        assert_eq!(support.expansion, -0.25);
    }

    #[test]
    fn an_override_reaches_the_profile_that_will_be_sliced() {
        // The point of the whole module: a number typed in the panel must be the
        // number HFW slices with, not a copy kept for display.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        let (root, machine, process, filament) =
            (root, "Demo Klipper 220", "0.20mm Demo", "Demo PLA");

        let before = resolve_with(&root, machine, process, filament, &Overrides::new())
            .expect("the demo bundle should resolve");
        let stock = before.layer_height_mm();

        let mut overrides = Overrides::new();
        overrides
            .set("layer_height", "0.30")
            .expect("layer_height should accept 0.30");
        let after = resolve_with(&root, machine, process, filament, &overrides)
            .expect("the demo bundle should resolve with an override");
        assert_ne!(stock, 0.30, "the fixture already slices at 0.30 mm");
        assert_eq!(after.layer_height_mm(), 0.30);
        // And nothing else moved: the override is one key, not a new profile.
        assert_eq!(after.config().name, before.config().name);
        assert_eq!(after.config().bed_x, before.config().bed_x);
    }

    #[test]
    fn the_resolved_values_are_the_presets_own_spelling() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        let values = resolved_values(root, "Demo Klipper 220", "0.20mm Demo", "Demo PLA")
            .expect("the demo bundle should resolve");
        // The checked-in demo presets are deliberately small (a dozen keys each), so
        // most rows will show the engine's default rather than a preset
        // value. That is the honest shape of a demo bundle, and the panel has to look
        // right with it — which is why the value map is the presets' spelling, not a
        // table filled in with defaults.
        assert!(
            values.len() >= 20,
            "only {} values came back from the presets",
            values.len()
        );
        assert_eq!(
            values.get("layer_height").map(String::as_str),
            Some("0.2"),
            "the composed preset should carry the process' own value"
        );
        assert!(
            values.contains_key("bed_shape"),
            "the machine's own keys should be in the resolved values"
        );
    }

    #[test]
    fn an_override_becomes_a_preset_that_layers_over_one() {
        let mut overrides = Overrides::new();
        overrides.set("layer_height", "0.25").expect("layer_height");
        let base = hfw_config::Preset::from_pairs(vec![
            ("layer_height".to_owned(), "0.2".to_owned()),
            ("fill_angle".to_owned(), "45".to_owned()),
        ]);
        let merged = overrides.preset().with_base(&base);
        let entries: BTreeMap<&str, &str> = merged
            .entries()
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        assert_eq!(entries.get("layer_height"), Some(&"0.25"));
        assert_eq!(
            entries.get("fill_angle"),
            Some(&"45"),
            "an override dropped a setting it did not touch"
        );
    }
}
