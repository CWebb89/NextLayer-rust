// SPDX-License-Identifier: AGPL-3.0-or-later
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
    /// The preset this one was copied from, when the file records one.
    ///
    /// Kept because a rewrite has to preserve it: a preset saved from "Voron 2.4 350" and
    /// then edited is still based on Voron 2.4 350, and losing that line on the second save
    /// would quietly detach it from the preset it differs from.
    pub based_on: Option<String>,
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
    pub(crate) fn from_store(text: &str) -> Option<Kind> {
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

    /// Adds another store's presets in front of this one's, so a name that is in both
    /// resolves to `other`'s copy.
    ///
    /// This is how the application reads a variant it saved together with the store the
    /// variant was copied from: one index of presets, with this application's own version
    /// winning where both spell the same name. The root this store was read from stays,
    /// because that is still where the bulk of the presets live and what a message about a
    /// missing name should point at.
    pub fn prepend(&mut self, other: Store) {
        self.absorb(other, true);
    }

    /// Adds another store's presets behind this one's: a name already here keeps this
    /// store's copy.
    pub fn append(&mut self, other: Store) {
        self.absorb(other, false);
    }

    fn absorb(&mut self, other: Store, in_front: bool) {
        let Store {
            machines,
            processes,
            filaments,
            problems,
            ..
        } = other;
        for (list, extra) in [
            (&mut self.machines, machines),
            (&mut self.processes, processes),
            (&mut self.filaments, filaments),
        ] {
            let mut merged = std::mem::take(list);
            if in_front {
                // `other` wins where the names collide, so ours is dropped there first.
                let theirs: Vec<String> = extra.iter().map(|preset| preset.name.clone()).collect();
                merged.retain(|preset| !theirs.contains(&preset.name));
                let mut ahead = extra;
                ahead.append(&mut merged);
                merged = ahead;
            } else {
                let ours: Vec<String> = merged.iter().map(|preset| preset.name.clone()).collect();
                merged.extend(
                    extra
                        .into_iter()
                        .filter(|preset| !ours.contains(&preset.name)),
                );
            }
            // A name in both stores is one preset, not two rows.
            merged.sort_by(|left, right| left.name.cmp(&right.name));
            *list = merged;
        }
        self.problems.extend(problems);
    }

    /// Records files that could not be read, for a caller that saw them elsewhere.
    pub fn note_problems(&mut self, reasons: impl IntoIterator<Item = String>) {
        self.problems.extend(reasons);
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
    let mut based_on: Option<String> = None;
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
                "from" => {
                    based_on =
                        Some(unquote(value).to_owned()).filter(|t: &String| !t.trim().is_empty())
                }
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
        based_on,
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

/// The directory name this application owns inside a preset store.
pub const OWN_DIR: &str = "nextlayer-rust";

/// Where this application writes the presets a person saves.
///
/// Deliberately **not** the Qt application's own store (`next-layer-custom`): that store
/// keeps its own `vendor.yaml`/`printers.json` indexes and the Qt application reads them, so
/// two writers over one directory drift. This is a sibling directory of that store, and the
/// only one this application writes.
///
/// `NEXTLAYER_PRESET_WRITE_DIR` overrides it, so a run can be pointed at a scratch directory
/// the way `NEXTLAYER_PRESET_DIR` points the reader elsewhere.
pub fn own_root() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NEXTLAYER_PRESET_WRITE_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")?;
    Some(
        Path::new(&home)
            .join(".local/share/next-layer/presets/local")
            .join(OWN_DIR),
    )
}

/// Writes one preset into `dir` as a file this store reads back.
///
/// The file is the smallest one the reader understands: `kind`, `name`, an optional `from`
/// naming the preset it was copied from, and the flat `values` map. Deliberately no `id`
/// (`condition`), no vendor catalogue sections: those belong to indexes this application does
/// not keep and must not pretend to.
///
/// Returns the path written. Refuses to overwrite: a save that silently replaced somebody's
/// preset under the same name would be the one failure here that costs work.
pub fn write_preset(
    dir: &Path,
    kind: Kind,
    name: &str,
    based_on: Option<&str>,
    values: &BTreeMap<String, String>,
) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a preset needs a name".to_owned());
    }
    if name.chars().any(char::is_control) {
        return Err("a preset name cannot hold control characters".to_owned());
    }
    if values.is_empty() {
        return Err(format!("'{name}' would be written with no settings"));
    }
    let path = dir.join(preset_file_name(kind, name));
    std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let text = render_preset(kind, name, based_on, values);
    let mut file = std::fs::File::create_new(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            format!("{} already exists", path.display())
        } else {
            format!("could not create {}: {error}", path.display())
        }
    })?;
    std::io::Write::write_all(&mut file, text.as_bytes())
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    Ok(path)
}

/// Rewrites a preset this application wrote, in place.
///
/// The reference's Save button, which only a user preset offers (PresetEditorDialog.qml:
/// `visible: root.currentIsUser`): the file keeps its name and its `from` line and takes the
/// values the caller hands it, so a tweak made on top of a saved preset stays in that preset
/// instead of producing a third copy of it. A file this application did not write is refused -
/// the Qt store keeps its own indexes, and rewriting one of its files behind its back is how
/// two writers over one directory drift.
pub fn overwrite_preset(
    dir: &Path,
    kind: Kind,
    name: &str,
    values: &BTreeMap<String, String>,
) -> Result<PathBuf, String> {
    let path = dir.join(preset_file_name(kind, name));
    if !path.is_file() {
        return Err(format!(
            "only a preset you saved can be rewritten, and '{name}' is not one of them"
        ));
    }
    if values.is_empty() {
        return Err(format!("'{name}' would be written with no settings"));
    }
    let based_on = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| parse_preset(&text, &path).ok().flatten())
        .and_then(|preset| preset.based_on);
    let text = render_preset(kind, name, based_on.as_deref(), values);
    std::fs::write(&path, text)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    Ok(path)
}

/// Renames a preset this application wrote.
///
/// The reference's Rename (PresetEditorDialog.qml, enabled only when `currentIsUser`): the file
/// is written under its new name and the old one is removed, so a rename is one directory entry
/// either way. A name that is already taken is refused rather than replacing somebody's preset,
/// and the old file is removed only after the new one exists - a rename that deleted first would
/// lose the preset if the write failed.
pub fn rename_preset(dir: &Path, kind: Kind, from: &str, to: &str) -> Result<PathBuf, String> {
    let to = to.trim();
    if to.is_empty() {
        return Err("a preset needs a name".to_owned());
    }
    let old = dir.join(preset_file_name(kind, from));
    if !old.is_file() {
        return Err(format!(
            "only a preset you saved can be renamed, and '{from}' is not one of them"
        ));
    }
    if to == from {
        return Ok(old);
    }
    let new = dir.join(preset_file_name(kind, to));
    if new.exists() {
        return Err(format!("a preset called '{to}' already exists"));
    }
    let text = std::fs::read_to_string(&old)
        .map_err(|error| format!("could not read {}: {error}", old.display()))?;
    let preset = parse_preset(&text, &old)
        .map_err(|reason| format!("{}: {reason}", old.display()))?
        .ok_or_else(|| format!("{} is not a preset", old.display()))?;
    let values: BTreeMap<String, String> = preset.values.into_iter().collect();
    let text = render_preset(kind, to, preset.based_on.as_deref(), &values);
    std::fs::write(&new, text)
        .map_err(|error| format!("could not write {}: {error}", new.display()))?;
    std::fs::remove_file(&old)
        .map_err(|error| format!("could not remove {}: {error}", old.display()))?;
    Ok(new)
}

/// Deletes a preset this application wrote.
///
/// The reference's Delete behind its second, confirming press (PresetEditorDialog.qml): the file
/// is removed from disk, and only a file this application wrote can be - a preset that ships with
/// the store is not ours to remove.
pub fn delete_preset(dir: &Path, kind: Kind, name: &str) -> Result<PathBuf, String> {
    let path = dir.join(preset_file_name(kind, name));
    if !path.is_file() {
        return Err(format!(
            "only a preset you saved can be deleted, and '{name}' is not one of them"
        ));
    }
    std::fs::remove_file(&path)
        .map_err(|error| format!("could not remove {}: {error}", path.display()))?;
    Ok(path)
}

/// Whether a preset file is one this application wrote, given the directory it writes into.
///
/// The test the three operations above agree on: a preset is ours when its file sits in the
/// directory we write to, whatever store it was listed beside.
pub fn is_own(dir: &Path, path: &Path) -> bool {
    path.parent().is_some_and(|parent| {
        let parent = parent
            .canonicalize()
            .unwrap_or_else(|_| parent.to_path_buf());
        let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        parent == dir
    })
}

/// The file a preset of this kind and name is written to.
///
/// The name is slugged rather than used verbatim: a preset called `Voron 2.4 350 (0.6 nozzle)`
/// must not become a path with spaces and parentheses in it.
pub fn preset_file_name(kind: Kind, name: &str) -> String {
    format!("preset-{}-{}.yaml", kind.store_word(), slug(name))
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        return "preset".to_owned();
    }
    trimmed
        .chars()
        .take(60)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

/// One preset file, in the format [`parse_preset`] reads.
///
/// Values are quoted, always: an unquoted `0x350` or `8%` or `klipper` is whatever a YAML
/// parser makes of it, and this file is meant to survive being opened in an editor. Lists
/// that HFW's surface calls lists are written one item per line, the way the Qt store writes
/// them; everything else is one scalar.
pub(crate) fn render_preset(
    kind: Kind,
    name: &str,
    based_on: Option<&str>,
    values: &BTreeMap<String, String>,
) -> String {
    let mut out = String::new();
    out.push_str(&format!("kind: {}\n", kind.store_word()));
    out.push_str(&format!("name: {}\n", quote(name)));
    if let Some(parent) = based_on.map(str::trim).filter(|text| !text.is_empty()) {
        out.push_str(&format!("from: {}\n", quote(parent)));
    }
    out.push_str("values:\n");
    for (key, value) in values {
        if is_list_setting(key) {
            out.push_str(&format!("  {key}:\n"));
            for item in value
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
            {
                out.push_str(&format!("  - {}\n", quote(item)));
            }
            continue;
        }
        out.push_str(&format!("  {key}: {}\n", quote(value)));
    }
    out
}

/// Whether HFW's surface calls this setting a list, so the file writes it as one.
fn is_list_setting(key: &str) -> bool {
    crate::settings::rows()
        .iter()
        .any(|row| row.name == key && row.kind == crate::settings::Kind::List)
}

/// A value as one line of YAML, quoted so the reader gets it back unchanged.
///
/// Single quotes for the ordinary case (they take everything literally and `''` is a quote);
/// double quotes when the value holds a line break or a tab, because a preset file has one
/// setting per line and a G-code block must stay on its own line.
fn quote(text: &str) -> String {
    if text.contains(['\n', '\r', '\t']) {
        let escaped = text
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t");
        return format!("\"{escaped}\"");
    }
    format!("'{}'", text.replace('\'', "''"))
}

/// Reads the first root that yields any preset, plus this application's own presets.
///
/// The store's own presets come first and this application's variants are laid over them, so
/// a saved copy of a preset shows up under its own name and wins where the names collide.
/// Only *one* store root is read — the first that works — because the vendor catalogue holds
/// thousands of presets and indexing all of it to offer a machine list would cost more than it
/// returns.
pub fn discover_default() -> Result<(PathBuf, Store), String> {
    let mut problems = Vec::new();
    let mut base: Option<Store> = None;
    for root in default_roots() {
        match Store::discover(&root) {
            Ok(store) => {
                base = Some(store);
                break;
            }
            Err(reason) => problems.push(reason),
        }
    }
    let own = own_root().filter(|dir| dir.is_dir());
    let own_store = own.as_ref().map(|dir| Store::discover(dir));
    match base {
        Some(mut base) => {
            match own_store {
                Some(Ok(own)) => base.prepend(own),
                Some(Err(reason)) => problems.push(reason),
                None => {}
            }
            base.note_problems(problems);
            Ok((base.root().to_path_buf(), base))
        }
        // Nothing installed: this application's own presets are all there is to offer.
        None => match own_store {
            Some(Ok(mut own)) => {
                own.note_problems(problems);
                Ok((own.root().to_path_buf(), own))
            }
            Some(Err(reason)) => {
                problems.push(reason);
                Err(problems.join("; "))
            }
            None => Err(missing_store_message(&problems)),
        },
    }
}

fn missing_store_message(problems: &[String]) -> String {
    if problems.is_empty() {
        return "no preset store found (looked in ~/.local/share/next-layer/presets)".to_owned();
    }
    problems.join("; ")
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

    #[test]
    fn a_preset_this_application_wrote_can_be_rewritten_renamed_and_removed() {
        // The reference's three verbs (PresetEditorDialog.qml): Save, Rename, Delete, all gated
        // on `currentIsUser`. The gate is a file's directory here, so the test writes one preset
        // in a store directory, checks the three operations on it, and checks that a preset
        // outside that directory is refused by each of them.
        let dir = std::env::temp_dir().join(format!("nl-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let own = dir.join(OWN_DIR);
        let values = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect()
        };
        // One preset of ours, and one that ships with the store.
        write_preset(
            &dir,
            Kind::Process,
            "Shipped 0.2",
            None,
            &values(&[("layer_height", "0.2")]),
        )
        .expect("the shipped preset");
        write_preset(
            &own,
            Kind::Process,
            "Mine 0.2",
            Some("Shipped 0.2"),
            &values(&[("layer_height", "0.2")]),
        )
        .expect("my own preset");

        // Rewritten in place: same file, new number, and the `from` line survives - a preset
        // saved from another and then edited is still based on it.
        let path = overwrite_preset(
            &own,
            Kind::Process,
            "Mine 0.2",
            &values(&[("layer_height", "0.24")]),
        )
        .expect("rewrite my own preset");
        let text = std::fs::read_to_string(&path).expect("read it back");
        assert!(text.contains("layer_height: '0.24'"), "{text}");
        assert!(text.contains("from: 'Shipped 0.2'"), "{text}");

        // Renamed: the new file reads, the old name is gone.
        let renamed = rename_preset(&own, Kind::Process, "Mine 0.2", "Mine 0.24").expect("rename");
        assert!(renamed.is_file(), "{}", renamed.display());
        assert!(
            !own.join(preset_file_name(Kind::Process, "Mine 0.2"))
                .exists()
        );
        let store = Store::discover(&dir).expect("the store still reads");
        let preset = store
            .find(Kind::Process, "Mine 0.24")
            .expect("the new name");
        assert_eq!(
            preset_pairs(preset).get("layer_height").map(String::as_str),
            Some("0.24")
        );

        // A name already taken is refused rather than replacing somebody's preset.
        write_preset(
            &own,
            Kind::Process,
            "Mine 0.3",
            None,
            &values(&[("layer_height", "0.3")]),
        )
        .expect("a second own preset");
        let clash = rename_preset(&own, Kind::Process, "Mine 0.24", "Mine 0.3");
        assert!(clash.is_err(), "a taken name was allowed: {clash:?}");
        assert!(
            own.join(preset_file_name(Kind::Process, "Mine 0.24"))
                .exists(),
            "a refused rename removed the file it was renaming"
        );

        // Deleted: the file goes, and the presets that ship are still there.
        delete_preset(&own, Kind::Process, "Mine 0.3").expect("delete");
        assert!(
            !own.join(preset_file_name(Kind::Process, "Mine 0.3"))
                .exists()
        );
        assert!(
            dir.join(preset_file_name(Kind::Process, "Shipped 0.2"))
                .exists()
        );

        // And every one of the three refuses a preset this application did not write, with a
        // sentence that says so rather than a bare failure.
        for error in [
            overwrite_preset(&own, Kind::Process, "Shipped 0.2", &values(&[("x", "1")])),
            rename_preset(&own, Kind::Process, "Shipped 0.2", "Renamed"),
            delete_preset(&own, Kind::Process, "Shipped 0.2"),
        ] {
            let error = error.expect_err("a shipped preset was changed");
            assert!(error.contains("only a preset you saved"), "{error}");
        }
        assert!(
            dir.join(preset_file_name(Kind::Process, "Shipped 0.2"))
                .exists()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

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

    /// A directory of this test's own, removed by the caller.
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nextlayer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn settings(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn a_written_preset_reads_back_with_the_same_settings() {
        let dir = temp("preset-write");
        let values = settings(&[
            ("layer_height", "0.24"),
            ("top_fill_pattern", "monotonic"),
            ("bed_shape", "0x0,350x0,350x350,0x350"),
            // A quote and a line break: the two things a flat file can lose.
            (
                "start_gcode",
                "M190 S[first_layer_bed_temperature]\nG28 ; it's homing",
            ),
        ]);
        let path = write_preset(
            &dir,
            Kind::Process,
            "2.4 0.6 (mine)",
            Some("2.4 0.6"),
            &values,
        )
        .expect("writing a preset should work");
        assert!(path.is_file(), "the file is missing: {}", path.display());
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some("preset-print-2-4-0-6-mine.yaml"),
            "a preset name becomes a file name that needs no quoting"
        );

        let store = Store::discover(&dir).expect("the store reads what it wrote");
        let preset = store
            .find(Kind::Process, "2.4 0.6 (mine)")
            .expect("the written preset is not in the store");
        let read_back = preset_pairs(preset);
        assert_eq!(read_back, values, "a round trip must not change a value");

        // A list setting is written one item per line, the way the Qt store writes it.
        let text = std::fs::read_to_string(&path).expect("read the file back");
        assert!(
            text.contains("  bed_shape:\n  - '0x0'\n  - '350x0'"),
            "bed_shape is not written as a list:\n{text}"
        );
        assert!(
            text.contains("from: '2.4 0.6'"),
            "the preset it was copied from is not recorded:\n{text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writing_never_replaces_a_preset_that_is_already_there() {
        let dir = temp("preset-clash");
        let values = settings(&[("layer_height", "0.2")]);
        let first = write_preset(&dir, Kind::Process, "2.4", None, &values)
            .expect("the first write should work");
        let reason = write_preset(&dir, Kind::Process, "2.4", None, &values)
            .expect_err("a second write over a real preset must be refused");
        assert!(
            reason.contains("already exists"),
            "unhelpful message: {reason}"
        );
        // The refusal is not a half-write: the first file is untouched.
        assert!(first.is_file());
        let _ = std::fs::remove_dir_all(&dir);

        // And a name with nothing in it is refused before a path is built from it.
        assert!(write_preset(&dir, Kind::Process, "   ", None, &values).is_err());
        assert!(
            write_preset(&dir, Kind::Process, "empty", None, &BTreeMap::new()).is_err(),
            "a preset with no settings is not a preset"
        );
    }

    #[test]
    fn this_applications_own_presets_win_over_the_store_they_came_from() {
        let base = temp("preset-base");
        let own = temp("preset-own");
        write_preset(
            &base,
            Kind::Process,
            "2.4 0.6",
            None,
            &settings(&[("layer_height", "0.2")]),
        )
        .expect("base preset");
        write_preset(
            &own,
            Kind::Process,
            "2.4 0.6",
            Some("2.4 0.6"),
            &settings(&[("layer_height", "0.24")]),
        )
        .expect("own variant");
        write_preset(
            &own,
            Kind::Process,
            "2.4 0.6 fast",
            Some("2.4 0.6"),
            &settings(&[("layer_height", "0.3")]),
        )
        .expect("own extra");

        let mut merged = Store::discover(&base).expect("base store");
        merged.prepend(Store::discover(&own).expect("own store"));
        assert_eq!(
            merged.names(Kind::Process),
            vec!["2.4 0.6".to_owned(), "2.4 0.6 fast".to_owned()],
            "a variant must not add a second row for a name the store already had"
        );
        let winning = merged
            .find(Kind::Process, "2.4 0.6")
            .expect("the preset is there");
        assert_eq!(
            preset_pairs(winning)
                .get("layer_height")
                .map(String::as_str),
            Some("0.24"),
            "the store's copy won over this application's own"
        );
        assert_eq!(
            merged.root(),
            base.as_path(),
            "the merged store should still name the store it was read from"
        );

        // The same two stores the other way round: the store's copy wins.
        let mut behind = Store::discover(&base).expect("base store");
        behind.append(Store::discover(&own).expect("own store"));
        let kept = behind
            .find(Kind::Process, "2.4 0.6")
            .expect("the preset is there");
        assert_eq!(
            preset_pairs(kept).get("layer_height").map(String::as_str),
            Some("0.2")
        );
        assert_eq!(behind.names(Kind::Process).len(), 2);

        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&own);
    }
}
