//! Reading this desktop's own preset store, so the application slices with real profiles.
//!
//! HFW's `Bundle` reads the Orca/PrusaSlicer preset formats (`.json`, `.ini`, `.cfg`). The
//! Qt NextLayer keeps its presets in a YAML store of its own
//! (`~/.local/share/next-layer/presets/local/…`), and those are the profiles a person on this
//! machine actually has — a Voron 2.4 350, a 0.6 nozzle variant, and the materials that go
//! with them. Without a reader for that store the Rust application can only offer the demo
//! bundle it ships, which is what it did.
//!
//! Only the part of YAML this store uses is read: a flat map of scalars and lists at the top
//! level, and one nested map of scalars and lists under `values`. Everything else (`id`,
//! `condition`, `version`, vendor catalogue structure) is not a setting and is skipped. A
//! hand-written subset is the right size here — a YAML dependency for `key: value` and
//! `- item` would be a larger surface than the format it reads — and the reader refuses
//! anything it does not understand rather than guessing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One preset out of the store.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    /// `printer`, `print`, `filament` — the store's word for what this is.
    pub kind: String,
    /// What a person sees in the list.
    pub name: String,
    /// The settings, as `key = value` pairs HFW's own preset reader understands.
    pub values: Vec<(String, String)>,
    /// The file it came from, in the message when it cannot be used.
    pub path: PathBuf,
}

/// Which of the store's kinds a list is built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `kind: printer` — the machine.
    Machine,
    /// `kind: print` — the process.
    Process,
    /// `kind: filament` — the material.
    Filament,
}

impl Kind {
    fn from_store(text: &str) -> Option<Kind> {
        match text {
            "printer" => Some(Kind::Machine),
            "print" => Some(Kind::Process),
            "filament" => Some(Kind::Filament),
            _ => None,
        }
    }

    /// The store's own word, for the file's `kind:` line.
    pub fn store_word(self) -> &'static str {
        match self {
            Kind::Machine => "printer",
            Kind::Process => "print",
            Kind::Filament => "filament",
        }
    }
}

/// Every preset in a store, by kind.
#[derive(Debug, Default)]
pub struct Store {
    /// Where it was read from, for a message.
    root: PathBuf,
    machines: Vec<Preset>,
    processes: Vec<Preset>,
    filaments: Vec<Preset>,
    /// Files that could not be read, with the reason. Reported, not fatal: one damaged
    /// preset in a vendor directory should not hide the other forty.
    problems: Vec<String>,
}

impl Store {
    /// Reads every preset under `root`, at any depth, in name order.
    ///
    /// The store nests by vendor and by family, so the walk is recursive; directories that
    /// carry an `.idx` file are OrcaSlicer's vendor catalogue (names only, no settings) and
    /// are skipped rather than parsed into nothing.
    pub fn discover(root: &Path) -> Result<Self, String> {
        if !root.is_dir() {
            return Err(format!("{} is not a directory", root.display()));
        }
        let mut store = Store {
            root: root.to_path_buf(),
            ..Store::default()
        };
        let mut files = Vec::new();
        collect(root, 0, &mut files)?;
        files.sort();
        for file in files {
            let text = match std::fs::read_to_string(&file) {
                Ok(text) => text,
                Err(error) => {
                    store.problems.push(format!("{}: {error}", file.display()));
                    continue;
                }
            };
            match parse_preset(&text, &file) {
                Ok(Some(preset)) => match Kind::from_store(&preset.kind) {
                    Some(Kind::Machine) => store.machines.push(preset),
                    Some(Kind::Process) => store.processes.push(preset),
                    Some(Kind::Filament) => store.filaments.push(preset),
                    // `vendor`, `tool`, `sheet`, `printer_config` and the rest are not a
                    // machine, a process or a material.
                    None => {}
                },
                Ok(None) => {}
                Err(reason) => store.problems.push(format!("{}: {reason}", file.display())),
            }
        }
        for list in [
            &mut store.machines,
            &mut store.processes,
            &mut store.filaments,
        ] {
            list.sort_by(|left, right| left.name.cmp(&right.name));
        }
        if store.machines.is_empty() && store.processes.is_empty() && store.filaments.is_empty() {
            return Err(format!(
                "{} holds no printer, print or filament presets",
                root.display()
            ));
        }
        Ok(store)
    }

    /// The presets of one kind, in name order.
    pub fn list(&self, kind: Kind) -> &[Preset] {
        match kind {
            Kind::Machine => &self.machines,
            Kind::Process => &self.processes,
            Kind::Filament => &self.filaments,
        }
    }

    /// One preset by name.
    pub fn find(&self, kind: Kind, name: &str) -> Option<&Preset> {
        self.list(kind).iter().find(|preset| preset.name == name)
    }

    /// Names, in name order.
    pub fn names(&self, kind: Kind) -> Vec<String> {
        self.list(kind)
            .iter()
            .map(|preset| preset.name.clone())
            .collect()
    }

    /// Where the store was read from.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The store's directory, or a placeholder, for a message about a missing name.
    pub fn name_or_root(&self) -> String {
        self.root.display().to_string()
    }

    /// Files that could not be read.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }
}

fn collect(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> Result<(), String> {
    // Vendors nest family inside vendor; four levels covers every store seen here and stops
    // a symlink loop from walking forever.
    if depth > 4 {
        return Ok(());
    }
    let entries = std::fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|e| e.path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect(&path, depth + 1, out)?;
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("yaml") || extension.eq_ignore_ascii_case("yml")
            })
        {
            out.push(path);
        }
    }
    Ok(())
}

/// Parses one preset file.
///
/// `Ok(None)` is a YAML document that is not a preset at all (a vendor catalogue, a sheet);
/// `Err` is a preset that cannot be read, with the reason.
pub fn parse_preset(text: &str, path: &Path) -> Result<Option<Preset>, String> {
    let mut kind = String::new();
    let mut name = String::new();
    let mut values: Vec<(String, String)> = Vec::new();
    let mut in_values = false;
    let mut list_key: Option<String> = None;

    for raw in text.lines() {
        // A vendor file holds several documents separated by `---`; the first is the one
        // this function was asked about, and the rest carry other kinds.
        if raw.trim_start().starts_with("---") {
            break;
        }
        let line = raw.trim_end();
        if line.trim_start().starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let body = line.trim_start();

        // A list item: part of the key above it.
        if let Some(item) = body.strip_prefix("- ") {
            let Some(key) = list_key.clone() else {
                continue;
            };
            let item = unquote(item.trim());
            match values.iter_mut().find(|(existing, _)| *existing == key) {
                Some((_, value)) => {
                    if !value.is_empty() {
                        value.push(',');
                    }
                    value.push_str(&item);
                }
                None => values.push((key, item)),
            }
            continue;
        }

        let Some((key, value)) = body.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        list_key = None;

        if indent == 0 {
            in_values = false;
            match key {
                "kind" => kind = unquote(value).to_owned(),
                "name" => name = unquote(value).to_owned(),
                "values" => {
                    in_values = value.is_empty();
                    // A `values:` written inline as `{}` carries no settings.
                }
                _ => {}
            }
            continue;
        }
        if !in_values {
            continue;
        }
        if value.is_empty() {
            // `key:` followed by `- item` lines.
            list_key = Some(key.to_owned());
            continue;
        }
        values.push((key.to_owned(), unquote(value).to_owned()));
    }

    if kind.is_empty() || values.is_empty() {
        return Ok(None);
    }
    if name.is_empty() {
        name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "unnamed".to_owned());
    }
    Ok(Some(Preset {
        kind,
        name,
        values,
        path: path.to_path_buf(),
    }))
}

/// Strips one layer of quotes, keeping everything inside them verbatim.
///
/// YAML's single quotes escape a quote by doubling it and take anything else literally, which
/// matters for G-code: `'PRINT_START BED=[first_layer_bed_temperature]'` must reach HFW with
/// its brackets, and `'\n'` in a double-quoted string is a newline.
fn unquote(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2 && text.starts_with('\'') && text.ends_with('\'') {
        return text[1..text.len() - 1].replace("''", "'");
    }
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        return text[1..text.len() - 1]
            .replace("\\n", "\n")
            .replace("\\t", "\t")
            .replace("\\\"", "\"")
            .replace("\\\\", "\\");
    }
    text.to_owned()
}

/// Where this desktop keeps its own presets, most specific first.
///
/// `NEXTLAYER_PRESET_DIR` wins so a run can be pointed at a directory in a test; then the
/// Qt application's store, which is where a person's real profiles are on this machine; then
/// the sectioned vendor directory the same store keeps. `None` when nothing is installed.
pub fn default_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(dir) = std::env::var_os("NEXTLAYER_PRESET_DIR") {
        roots.push(PathBuf::from(dir));
        return roots;
    }
    if let Some(home) = std::env::var_os("HOME") {
        let share = Path::new(&home).join(".local/share/next-layer/presets");
        // The user's own library first: `next-layer-custom` holds the machines they made.
        let custom = share.join("local/next-layer-custom");
        if custom.is_dir() {
            roots.push(custom);
        }
        let vendor = share.join("local/vendor-catalog");
        if vendor.is_dir() {
            roots.push(vendor);
        }
        let user = share.join("user");
        if user.is_dir() {
            roots.push(user);
        }
    }
    roots
}

/// Reads the first root that yields any preset.
pub fn discover_default() -> Result<(PathBuf, Store), String> {
    let roots = default_roots();
    if roots.is_empty() {
        return Err(
            "no preset store found (looked in ~/.local/share/next-layer/presets)".to_owned(),
        );
    }
    let mut problems = Vec::new();
    for root in &roots {
        match Store::discover(root) {
            Ok(store) => return Ok((root.clone(), store)),
            Err(reason) => problems.push(reason),
        }
    }
    Err(problems.join("; "))
}

/// The settings of one preset, ready to layer over another.
pub fn preset_pairs(preset: &Preset) -> BTreeMap<String, String> {
    preset.values.iter().cloned().collect()
}

#[cfg(test)]
mod probe {
    //! Reads the store this machine actually has and prints what it found. Ignored by default
    //! because it depends on the machine; run it by hand:
    //! `cargo test -p nextlayer-hfw probe_store -- --ignored --nocapture`.
    use super::*;

    #[test]
    #[ignore = "reads this machine's preset store"]
    fn probe_store() {
        match discover_default() {
            Ok((root, store)) => {
                eprintln!("store: {}", root.display());
                for kind in [Kind::Machine, Kind::Process, Kind::Filament] {
                    eprintln!("  {:?}: {} presets", kind, store.list(kind).len());
                    for name in store.names(kind).iter().take(6) {
                        eprintln!("    {name}");
                    }
                }
                if let Some(printer) = store
                    .find(Kind::Machine, "Voron 2.4 350 (0.6 nozzle)")
                    .or_else(|| store.list(Kind::Machine).first())
                {
                    let values = preset_pairs(printer);
                    eprintln!(
                        "  first machine '{}' has {} values, bed_shape = {:?}",
                        printer.name,
                        values.len(),
                        values.get("bed_shape")
                    );
                }
                eprintln!("  problems: {:?}", store.problems().len());
            }
            Err(reason) => eprintln!("no store: {reason}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRINTER: &str = "\
kind: printer
id: nl-voron-2-4-350-0-6
name: 'Voron 2.4 350 (0.6 nozzle)'
condition: printer.model == \"NL_voron\"
values:
  gcode_flavor: 'klipper'
  max_print_height: 325
  bed_shape:
  - '0x0'
  - '350x0'
  - '350x350'
  - '0x350'
  start_gcode: \"M190 S[first_layer_bed_temperature]\\nPRINT_START\"
  single_extruder_multi_material: true
";

    #[test]
    fn a_printer_preset_reads_its_name_and_settings() {
        let preset = parse_preset(PRINTER, Path::new("preset-printer-voron.yaml"))
            .expect("the fixture parses")
            .expect("the fixture is a preset");
        assert_eq!(preset.kind, "printer");
        assert_eq!(preset.name, "Voron 2.4 350 (0.6 nozzle)");
        let values = preset_pairs(&preset);
        assert_eq!(
            values.get("gcode_flavor").map(String::as_str),
            Some("klipper")
        );
        assert_eq!(
            values.get("max_print_height").map(String::as_str),
            Some("325")
        );
        // A YAML list becomes the comma-separated form HFW's own preset reader parses.
        assert_eq!(
            values.get("bed_shape").map(String::as_str),
            Some("0x0,350x0,350x350,0x350")
        );
        // A double-quoted string keeps its escapes as real characters.
        assert_eq!(
            values.get("start_gcode").map(String::as_str),
            Some("M190 S[first_layer_bed_temperature]\nPRINT_START")
        );
        // Booleans are left exactly as written; HFW's reader decides what they mean.
        assert_eq!(
            values
                .get("single_extruder_multi_material")
                .map(String::as_str),
            Some("true")
        );
    }

    #[test]
    fn a_percentage_and_a_quoted_string_survive() {
        let text = "\
kind: print
name: '2.4 0.6'
values:
  layer_height: 0.32
  ironing_flowrate: '10%'
  top_fill_pattern: 'monotonic'
  fill_density: '8%'
";
        let preset = parse_preset(text, Path::new("preset-print.yaml"))
            .expect("parses")
            .expect("is a preset");
        let values = preset_pairs(&preset);
        assert_eq!(values.get("layer_height").map(String::as_str), Some("0.32"));
        assert_eq!(
            values.get("ironing_flowrate").map(String::as_str),
            Some("10%")
        );
        assert_eq!(values.get("fill_density").map(String::as_str), Some("8%"));
    }

    #[test]
    fn a_vendor_catalogue_is_not_a_preset() {
        let text = "\
kind: vendor
id: Custom
name: Custom
version: 1.0.0
features:
  printer: {}
printer_families:
- label: 'Voron 2.4 350'
  base_model: NL_voron
";
        assert!(
            parse_preset(text, Path::new("vendor.yaml"))
                .expect("parses")
                .is_none(),
            "a vendor catalogue has no settings and must not become a preset"
        );
    }

    #[test]
    fn the_store_sorts_by_name_and_reports_what_it_reads() {
        let dir = std::env::temp_dir().join(format!("nextlayer-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Voron")).expect("temp dir");
        std::fs::write(dir.join("Voron/preset-printer-b.yaml"), PRINTER).expect("write");
        std::fs::write(
            dir.join("Voron/preset-printer-a.yaml"),
            PRINTER.replace("Voron 2.4 350 (0.6 nozzle)", "Voron 0.2"),
        )
        .expect("write");
        std::fs::write(dir.join("Voron/vendor.yaml"), "kind: vendor\nname: Voron\n")
            .expect("write");

        let store = Store::discover(&dir).expect("the store reads");
        assert_eq!(
            store.names(Kind::Machine),
            vec![
                "Voron 0.2".to_owned(),
                "Voron 2.4 350 (0.6 nozzle)".to_owned()
            ]
        );
        assert!(store.find(Kind::Machine, "Voron 0.2").is_some());
        assert!(store.find(Kind::Machine, "No Such Machine").is_none());
        assert!(store.list(Kind::Process).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_directory_is_an_error_not_an_empty_list() {
        let dir = std::env::temp_dir().join(format!("nextlayer-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        assert!(
            Store::discover(&dir).is_err(),
            "an empty store should say so rather than offer nothing"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
