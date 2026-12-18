// SPDX-License-Identifier: AGPL-3.0-or-later
//! Importing a preset somebody already has, in the slicer that wrote it.
//!
//! The point of this module is that a person does not have to retype a profile. An
//! OrcaSlicer or PrusaSlicer file goes in, a preset in this application's own store comes
//! out, and the file is never read again: no folder is watched and nothing is linked.
//!
//! Two things make this more than a copy. HFW reports, per key, whether it applied the
//! value, applied part of it, recognised the name without implementing it, could not read
//! the value, or does not know the name at all — so an import can say what it dropped
//! instead of doing it silently, which is the failure mode both reference slicers have when
//! they import each other. And the values written down are the ones HFW actually applied,
//! in the vocabulary the preset reader understands, so the preset slices as it was saved.
//!
//! A **layer** is not a profile: OrcaSlicer's own preset export is a diff against a parent
//! that lives inside the slicer's application directory. What this reads is a file that
//! carries its own numbers — an exported config, or the config block a slicer writes into
//! its G-code. A file whose `inherits` names a parent this machine cannot see imports the
//! keys it has and reports the rest, which is what the intake report is for.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hfw_config::dialect::Preset;
use hfw_config::{Intake, PrinterConfig};

use crate::library::{self, Kind};

/// What an imported file gave this application, and what it could not use.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    /// A shared NextLayer YAML is copied as settings, not translated by the dialect reader.
    pub native: bool,
    /// Which of the three preset lists it belongs in.
    pub kind: Kind,
    /// What the preset is called: the file's own name, else the file's stem.
    pub name: String,
    /// The preset it came from, recorded so the file says where its numbers began.
    pub based_on: Option<String>,
    /// The settings HFW applied, as the preset reader spells them.
    pub values: BTreeMap<String, String>,
    /// How many keys landed in each intake class.
    pub applied: usize,
    /// Keys read with a meaning that differs here.
    pub partial: usize,
    /// Keys whose name is part of the dialect and behaviour is not implemented yet.
    pub recognised: usize,
    /// Keys whose value spelling this engine could not read.
    pub unconverted: usize,
    /// Keys that are not part of the dialect at all.
    pub unknown: usize,
    /// Every key that was not applied, with the class that says why.
    pub gaps: Vec<(String, String)>,
    /// Anything the reader wanted to say about the file as a whole.
    pub warnings: Vec<String>,
}

impl Imported {
    /// One line a panel can show beside the import.
    pub fn summary(&self) -> String {
        if self.native {
            return format!(
                "{}: {} saved settings (NextLayer)",
                self.name,
                self.values.len()
            );
        }
        format!(
            "{}: {} applied, {} partial, {} recognised, {} unconverted, {} unknown of {} keys",
            self.name,
            self.applied,
            self.partial,
            self.recognised,
            self.unconverted,
            self.unknown,
            self.applied + self.partial + self.recognised + self.unconverted + self.unknown
        )
    }

    /// Whether every key in the file reached the configuration.
    pub fn is_complete(&self) -> bool {
        self.partial == 0 && self.recognised == 0 && self.unconverted == 0 && self.unknown == 0
    }
}

/// Reads a preset file into the values that apply here, and the report of the rest.
///
/// Besides a shared NextLayer YAML, the file may be either dialect's: `key = value` or a JSON object of the same names,
/// which is the same pair of shapes `--preset` accepts.
pub fn read(path: &Path) -> Result<Imported, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
    {
        let preset = library::parse_preset(&text, path)?
            .ok_or_else(|| "Expected a NextLayer preset with a kind and settings".to_owned())?;
        let kind = Kind::from_store(&preset.kind)
            .ok_or_else(|| format!("Unknown preset kind: {}", preset.kind))?;
        let values = library::preset_pairs(&preset);
        return Ok(Imported {
            native: true,
            kind,
            name: preset.name,
            based_on: preset.based_on,
            applied: values.len(),
            values,
            partial: 0,
            recognised: 0,
            unconverted: 0,
            unknown: 0,
            gaps: Vec::new(),
            warnings: Vec::new(),
        });
    }
    let preset = Preset::parse(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    let (_config, report) = PrinterConfig::from_preset(&preset);

    let given: BTreeMap<&str, &str> = preset
        .entries()
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let mut values = BTreeMap::new();
    let mut gaps = Vec::new();
    let mut warnings = report.warnings().to_vec();
    if let Some(parent) = preset.inherits() {
        warnings.push(format!(
            "Only settings in this file are included, not those inherited from {parent}."
        ));
    }
    let declared = declared_kind(&text);
    let mut unknown = 0;
    for (key, intake) in report.entries() {
        match intake {
            Intake::Applied | Intake::Partial => {
                if matches!(intake, Intake::Partial) {
                    warnings.push(format!("{key}: partially supported"));
                }
                if let Some(value) = given.get(key) {
                    values.insert(key.to_owned(), (*value).to_owned());
                }
            }
            // The engine doesn't use this setting, but the importer does: it's metadata.
            Intake::Unknown if key == "type" && declared.is_some() => {}
            _ => {
                unknown += usize::from(matches!(intake, Intake::Unknown));
                gaps.push((key.to_owned(), class_word(intake).to_owned()));
            }
        }
    }

    let stem = path
        .file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "imported".to_owned());
    Ok(Imported {
        native: false,
        kind: declared.unwrap_or_else(|| inferred_kind(&given)),
        name: if preset.name().is_empty() {
            stem
        } else {
            preset.name().to_owned()
        },
        based_on: Some(
            preset
                .inherits()
                .map(|parent| format!("{parent} (imported)"))
                .unwrap_or_else(|| format!("imported from {}", file_name(path))),
        ),
        applied: report.count(Intake::Applied),
        partial: report.count(Intake::Partial),
        recognised: report.count(Intake::Recognised),
        unconverted: report.count(Intake::Unconverted),
        unknown,
        values,
        gaps,
        warnings,
    })
}

/// Reads every preset-looking file in a configuration directory (OrcaSlicer, Bambu,
/// PrusaSlicer or SuperSlicer), returning the presets this engine can use and one line
/// for each file it refused. A whole directory is how the reference slicers hand their
/// presets over; each file is read by the same dialect reader as a single import.
pub fn read_folder(dir: &Path) -> (Vec<Imported>, Vec<String>) {
    let mut files = Vec::new();
    collect_preset_files(dir, &mut files);
    files.sort();
    let mut imported = Vec::new();
    let mut refused = Vec::new();
    for path in files {
        match read(&path) {
            Ok(preset) if preset.values.is_empty() => {
                refused.push(format!(
                    "{}: nothing in it this engine can express",
                    file_name(&path)
                ));
            }
            Ok(preset) if preset.name.trim().is_empty() => {
                refused.push(format!("{}: the preset has no name", file_name(&path)));
            }
            Ok(preset) => imported.push(preset),
            Err(error) => refused.push(format!("{}: {error}", file_name(&path))),
        }
    }
    (imported, refused)
}

fn collect_preset_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            collect_preset_files(&path, files);
            continue;
        }
        if !kind.is_file() {
            continue;
        }
        let preset_file = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                matches!(
                    extension.to_ascii_lowercase().as_str(),
                    "json" | "ini" | "yaml" | "yml"
                )
            });
        if preset_file {
            files.push(path);
        }
    }
}

/// Writes an imported preset into a store directory and returns the file it wrote.
pub fn save(dir: &Path, imported: &Imported) -> Result<PathBuf, String> {
    library::write_preset(
        dir,
        imported.kind,
        &imported.name,
        imported.based_on.as_deref(),
        &imported.values,
    )
}

/// Which of the three lists a preset belongs in.
///
/// A preset that names its kind is believed; one that does not is read from the keys only
/// one kind carries, because a resolved config block has no type field at all.
fn declared_kind(text: &str) -> Option<Kind> {
    let word = serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("type")
                .and_then(|kind| kind.as_str())
                .map(str::to_owned)
        });
    match word?.trim().to_ascii_lowercase().as_str() {
        "filament" | "material" => Some(Kind::Filament),
        "printer" | "machine" => Some(Kind::Machine),
        "process" | "print" => Some(Kind::Process),
        _ => None,
    }
}

fn inferred_kind(given: &BTreeMap<&str, &str>) -> Kind {
    let has = |name: &str| given.contains_key(name);
    if has("filament_type") || has("filament_flow_ratio") || has("hot_plate_temp") {
        return Kind::Filament;
    }
    if has("printable_area")
        || has("bed_shape")
        || has("machine_start_gcode")
        || has("max_print_height")
    {
        return Kind::Machine;
    }
    Kind::Process
}

fn class_word(intake: Intake) -> &'static str {
    match intake {
        Intake::Applied => "applied",
        Intake::Partial => "partial",
        Intake::Recognised => "recognised",
        Intake::Unconverted => "unconverted",
        Intake::Unknown => "unknown",
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORCA_FILAMENT: &str = r#"{
        "type": "filament", "name": "Voron 2.4 PLA", "from": "User",
        "inherits": "Generic PLA @System",
        "nozzle_temperature": ["215", "220"], "hot_plate_temp": ["65"],
        "filament_flow_ratio": ["0.969", "nil"], "pressure_advance": ["0.05"],
        "support_style": "default", "fuzzy_skin": "disabled_fuzzy",
        "zaa_enabled": "0"
    }"#;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nl-import-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn an_orca_filament_preset_imports_its_numbers_and_names_what_it_dropped() {
        let dir = scratch("filament");
        let path = dir.join("pla.json");
        std::fs::write(&path, ORCA_FILAMENT).expect("write");
        let imported = read(&path).expect("reads");

        assert_eq!(imported.kind, Kind::Filament);
        assert_eq!(imported.name, "Voron 2.4 PLA");
        assert_eq!(imported.unconverted, 0, "{:?}", imported.gaps);
        assert_eq!(
            imported
                .values
                .get("nozzle_temperature")
                .map(String::as_str),
            Some("215,220"),
            "a per-extruder list is kept as the reader spells it, comma-joined; the reader takes entry zero"
        );
        assert!(
            imported.unknown >= 1,
            "an Orca-only name is unknown, not silently applied: {:?}",
            imported.gaps
        );
        assert!(imported.values.contains_key("support_style"));
        assert!(
            imported
                .gaps
                .iter()
                .any(|(key, class)| key == "zaa_enabled" && class == "unknown"),
            "{:?}",
            imported.gaps
        );
        assert!(!imported.is_complete());
        assert!(imported.summary().contains("unknown"));
    }

    #[test]
    fn a_resolved_profile_without_a_type_is_read_from_its_keys() {
        let dir = scratch("resolved");
        let path = dir.join("voron24-resolved.ini");
        std::fs::write(
            &path,
            "layer_height = 0.2
wall_loops = 2
sparse_infill_density = 10%
             nozzle_temperature = 215
hot_plate_temp = 65
printable_area = 0x0,350x0,350x350,0x350
",
        )
        .expect("write");
        let imported = read(&path).expect("reads");
        assert_eq!(imported.kind, Kind::Filament);
        assert!(imported.applied >= 3, "{}", imported.summary());

        let process = dir.join("print.ini");
        std::fs::write(
            &process,
            "layer_height = 0.2
wall_loops = 2
",
        )
        .expect("write");
        assert_eq!(read(&process).expect("reads").kind, Kind::Process);

        let machine = dir.join("machine.ini");
        std::fs::write(
            &machine,
            "printable_area = 0x0,350x0,350x350,0x350
",
        )
        .expect("write");
        assert_eq!(read(&machine).expect("reads").kind, Kind::Machine);
    }

    #[test]
    fn an_imported_preset_reads_back_out_of_the_store() {
        let dir = scratch("store");
        let path = dir.join("pla.json");
        std::fs::write(&path, ORCA_FILAMENT).expect("write");
        let imported = read(&path).expect("reads");
        let store_dir = dir.join("store");
        std::fs::create_dir_all(&store_dir).expect("store dir");
        save(&store_dir, &imported).expect("writes");

        let store = library::Store::discover(&store_dir).expect("the store reads it");
        let found = store
            .find(Kind::Filament, "Voron 2.4 PLA")
            .expect("the imported preset is in the store");
        let nozzle = found
            .values
            .iter()
            .find(|(key, _)| key == "nozzle_temperature")
            .map(|(_, value)| value.as_str());
        assert_eq!(nozzle, Some("215,220"));
    }

    #[test]
    fn a_configuration_directory_reads_its_presets_and_names_what_it_refused() {
        let dir = scratch("folder");
        let nested = dir.join("user").join("process");
        std::fs::create_dir_all(&nested).expect("nested dir");
        std::fs::write(nested.join("pla.json"), ORCA_FILAMENT).expect("write");
        std::fs::write(
            dir.join("resolved.ini"),
            "layer_height = 0.2
wall_loops = 2
",
        )
        .expect("write");
        std::fs::write(dir.join("broken.json"), "{ not json").expect("write");
        std::fs::write(dir.join("notes.txt"), "ignored").expect("write");
        let (imported, refused) = read_folder(&dir);
        assert_eq!(imported.len(), 2, "two presets in the folder, one nested");
        assert!(
            imported.iter().any(|preset| preset.kind == Kind::Filament),
            "the nested filament file was read"
        );
        assert!(
            imported.iter().any(|preset| preset.kind == Kind::Process),
            "the resolved profile was read"
        );
        assert_eq!(refused.len(), 1, "broken.json is refused: {refused:?}");
        assert!(refused[0].contains("broken.json"));
    }

    #[test]
    fn a_name_the_store_already_has_is_refused_rather_than_replaced() {
        let dir = scratch("dup");
        let path = dir.join("pla.json");
        std::fs::write(&path, ORCA_FILAMENT).expect("write");
        let imported = read(&path).expect("reads");
        save(&dir, &imported).expect("first write");
        let second = save(&dir, &imported).expect_err("the second write is refused");
        assert!(second.contains("already exists"), "{second}");
    }
}
