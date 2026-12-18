// SPDX-License-Identifier: AGPL-3.0-or-later
//! Slicing: the document on the bed, through HFW, to verified G-code.
//!
//! This is Stage 5 in one place. Three steps, in the order HFW wants them:
//!
//! 1. [`Profile`] resolves a printer/process/filament preset bundle into the one
//!    `PrinterConfig` a job is written with, plus the `Settings` a slice is planned
//!    with. Both come from HFW, so a number means the same thing here as it does in
//!    `hfw`.
//! 2. [`plate_from_document`] copies the application's objects into an
//!    `hfw_plate::Plate`. Each object's `Placement` becomes HFW's `MeshTransform`,
//!    which documents the same order (`T * Rz * Ry * Rx * S`) — that is what makes
//!    "the transform you see is the transform that slices" true rather than
//!    hopeful.
//! 3. [`slice_document`] plans the plate, writes G-code and **verifies** it with
//!    HFW's own checker. A writer that returns is not evidence; the report is.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::Path;
use std::time::Instant;

use hfw_config::{Bundle, Kind, PrinterConfig};
use hfw_engine::{MeshTransform, Paint as HfwPaint, PlateOrder, Settings};
use hfw_gcode::VerifyReport;
use hfw_mesh::{Mesh, Point3, Triangle};
use hfw_plate::{Plate, PlateError};
use nextlayer_core::{Document, ModelMesh, Object, Toolpath};

/// A preset bundle the interface can offer: what machines, processes and materials
/// it holds, and how to resolve one of each into a [`Profile`].
///
/// This exists so the application never names a preset by guesswork and never keeps
/// its own copy of a bundle's contents: the list comes from HFW, and resolving a
/// selection is HFW's own layering.
pub struct PresetLibrary {
    root: std::path::PathBuf,
    /// The directory this application writes saved presets into. `None` for a library with
    /// nowhere to write (a bundle directory that is not a store).
    write_dir: Option<std::path::PathBuf>,
    backend: Backend,
    /// Files the store could not read, for the panel to report rather than hide.
    problems: Vec<String>,
}

/// Where a library's presets came from.
///
/// Two formats, because two applications wrote them: HFW's own bundle (Orca/PrusaSlicer
/// JSON/INI) and the Qt NextLayer's YAML store, which is where this machine's real profiles
/// live. Everything above this enum talks about names and resolved profiles, so the panel
/// cannot tell them apart — which is the point.
enum Backend {
    Bundle(Bundle),
    Store(crate::library::Store),
}

impl Backend {
    /// The YAML store this library read, when it read one. A bundle has no files of its own to
    /// edit, so nothing that changes a preset can work on it.
    fn store(&self) -> Option<&crate::library::Store> {
        match self {
            Backend::Store(store) => Some(store),
            Backend::Bundle(_) => None,
        }
    }
}

impl PresetLibrary {
    /// Indexes a directory, whichever of the two formats it holds.
    ///
    /// The YAML store is tried first: a directory that holds `kind: printer` presets is one,
    /// and HFW's bundle reader would find no `machine/` sections in it and report an empty
    /// bundle — which reads as "no presets" rather than "wrong reader".
    pub fn discover(root: impl AsRef<Path>) -> Result<Self, SliceError> {
        let root = root.as_ref().to_path_buf();
        let mut problems = Vec::new();
        match crate::library::Store::discover(&root) {
            Ok(store) => {
                problems.extend(store.problems().iter().cloned());
                return Ok(Self {
                    // A saved preset goes into this application's own directory inside the
                    // store it was pointed at, which is where a later read of that store
                    // finds it again.
                    write_dir: Some(root.join(crate::library::OWN_DIR)),
                    root,
                    backend: Backend::Store(store),
                    problems,
                });
            }
            Err(reason) => problems.push(reason),
        }
        let bundle = Bundle::discover(&root).map_err(|error| {
            SliceError::Profile(format!(
                "{}: {error} (also not a preset store: {})",
                root.display(),
                problems.join("; ")
            ))
        })?;
        problems.extend(bundle.warnings().iter().cloned());
        Ok(Self {
            root,
            // A bundle is somebody's installed preset set, not a directory this application
            // owns; saving into it would write a second format beside the first.
            write_dir: None,
            backend: Backend::Bundle(bundle),
            problems,
        })
    }

    /// The library this machine has, in the order that finds a person's own profiles first.
    ///
    /// `NEXTLAYER_BUNDLE` still wins, so a run can be pointed at any directory; then the Qt
    /// application's store; then the demo bundle this repository ships, which a clone always
    /// has and which is what a machine with no profiles of its own gets.
    pub fn discover_default() -> Result<Self, SliceError> {
        if let Some(dir) = std::env::var_os("NEXTLAYER_BUNDLE") {
            return Self::discover(dir);
        }
        match crate::library::discover_default() {
            Ok((root, store)) => {
                let problems = store.problems().to_vec();
                Ok(Self {
                    root,
                    // Where a person's saved variants go: a directory of this application's
                    // own beside the store they were copied from, never inside it.
                    write_dir: crate::library::own_root(),
                    backend: Backend::Store(store),
                    problems,
                })
            }
            Err(reason) => {
                let root = default_demo_bundle();
                match Self::discover(&root) {
                    Ok(library) => Ok(library),
                    Err(demo) => Err(SliceError::Profile(format!(
                        "no presets found: {reason}; {:?}: {demo}",
                        root
                    ))),
                }
            }
        }
    }

    /// Writes one scope's settings into this application's own preset directory.
    ///
    /// `based_on` is the preset the settings were copied from, recorded in the file so the
    /// next person to open it can see where the numbers came from. The values are the ones the
    /// caller wants written down — the panel passes the scope's settings with the person's
    /// changes folded in, so a saved preset slices exactly as the panel showed.
    ///
    /// A name the library already offers is refused rather than overwritten: a save that
    /// replaced somebody's preset is the one failure here that costs work.
    pub fn save_preset(
        &self,
        kind: crate::library::Kind,
        name: &str,
        based_on: Option<&str>,
        values: &std::collections::BTreeMap<String, String>,
    ) -> Result<std::path::PathBuf, SliceError> {
        let Some(dir) = &self.write_dir else {
            return Err(SliceError::Profile(format!(
                "{} is a preset bundle, not a store, so it has nowhere to save a preset",
                self.root.display()
            )));
        };
        let name = name.trim();
        if self.names(kind).iter().any(|existing| existing == name) {
            return Err(SliceError::Profile(format!(
                "a {} preset called '{name}' already exists",
                kind.store_word()
            )));
        }
        crate::library::write_preset(dir, kind, name, based_on, values).map_err(SliceError::Profile)
    }

    /// The directory this application writes into, or the error a caller shows.
    fn own_dir(&self) -> Result<&Path, SliceError> {
        self.write_dir.as_deref().ok_or_else(|| {
            SliceError::Profile(format!(
                "{} is a preset bundle, not a store, so a preset here cannot be changed",
                self.root.display()
            ))
        })
    }

    /// Whether one preset is a file this application wrote.
    ///
    /// The reference's `currentIsUser`: Save, Rename and Delete are offered for a preset a
    /// person saved and not for one that ships with the engine (PresetEditorDialog.qml). The
    /// answer is the file's own directory, not a flag in memory, so a preset that was copied
    /// into the write directory by hand is editable too.
    pub fn is_own(&self, kind: crate::library::Kind, name: &str) -> bool {
        let Some(dir) = self.write_dir.as_deref() else {
            return false;
        };
        self.backend
            .store()
            .and_then(|store| store.find(kind, name))
            .is_some_and(|preset| crate::library::is_own(dir, &preset.path))
    }

    /// Share the saved settings, never pending edits or unrelated contents of the source file.
    pub fn shared_preset(&self, kind: crate::library::Kind, name: &str) -> Result<String, String> {
        let preset = self
            .backend
            .store()
            .and_then(|store| store.find(kind, name))
            .filter(|preset| {
                self.write_dir()
                    .is_some_and(|dir| crate::library::is_own(dir, &preset.path))
            })
            .ok_or_else(|| format!("Only a preset you saved can be shared: {name}"))?;
        Ok(crate::library::render_preset(
            kind,
            &preset.name,
            preset.based_on.as_deref(),
            &crate::library::preset_pairs(preset),
        ))
    }

    /// Rewrites a preset this application wrote, in place (the reference's Save).
    pub fn overwrite_preset(
        &self,
        kind: crate::library::Kind,
        name: &str,
        values: &std::collections::BTreeMap<String, String>,
    ) -> Result<std::path::PathBuf, SliceError> {
        let dir = self.own_dir()?;
        if !self.is_own(kind, name) {
            return Err(SliceError::Profile(format!(
                "only a preset you saved can be rewritten, and '{name}' is not one of them"
            )));
        }
        crate::library::overwrite_preset(dir, kind, name, values).map_err(SliceError::Profile)
    }

    /// Renames a preset this application wrote (the reference's Rename).
    pub fn rename_preset(
        &self,
        kind: crate::library::Kind,
        from: &str,
        to: &str,
    ) -> Result<std::path::PathBuf, SliceError> {
        let dir = self.own_dir()?;
        crate::library::rename_preset(dir, kind, from, to).map_err(SliceError::Profile)
    }

    /// Deletes a preset this application wrote (the reference's Delete).
    pub fn delete_preset(
        &self,
        kind: crate::library::Kind,
        name: &str,
    ) -> Result<std::path::PathBuf, SliceError> {
        let dir = self.own_dir()?;
        crate::library::delete_preset(dir, kind, name).map_err(SliceError::Profile)
    }

    /// The directory a saved preset would be written to, for a panel that asks first.
    pub fn write_dir(&self) -> Option<&Path> {
        self.write_dir.as_deref()
    }

    /// The directory the presets came from, for the panel.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Files that could not be read, with the reason.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// Machine names, in the library's order.
    pub fn machines(&self) -> Vec<String> {
        self.names(crate::library::Kind::Machine)
    }

    /// Process (print settings) names.
    pub fn processes(&self) -> Vec<String> {
        self.names(crate::library::Kind::Process)
    }

    /// Filament names.
    pub fn filaments(&self) -> Vec<String> {
        self.names(crate::library::Kind::Filament)
    }

    /// Values from one saved preset, never the plate's composed profile or live edits.
    /// The YAML store records explicit keys. HFW exposes bundle entries by resolution
    /// of a single name (which can include inherited entries in a vendor bundle).
    pub fn preset_values(
        &self,
        kind: crate::library::Kind,
        name: &str,
    ) -> Result<std::collections::BTreeMap<String, String>, String> {
        match &self.backend {
            Backend::Store(store) => store
                .find(kind, name)
                .map(crate::library::preset_pairs)
                .ok_or_else(|| format!("Unknown {} preset: {name}", kind.store_word())),
            Backend::Bundle(bundle) => bundle
                .resolve(bundle_kind(kind), name)
                .map(|resolved| resolved.preset().entries().iter().cloned().collect())
                .map_err(|err| err.to_string()),
        }
    }

    fn names(&self, kind: crate::library::Kind) -> Vec<String> {
        match &self.backend {
            Backend::Bundle(bundle) => bundle
                .names(bundle_kind(kind))
                .into_iter()
                .map(str::to_owned)
                .collect(),
            Backend::Store(store) => store.names(kind),
        }
    }

    /// The values the three presets spell out, for a settings panel to show.
    ///
    /// A setting absent from the map has no value in the presets and is shown at the
    /// engine's default instead.
    pub fn values(
        &self,
        machine: &str,
        process: &str,
        filament: &str,
    ) -> Result<std::collections::BTreeMap<String, String>, SliceError> {
        match &self.backend {
            Backend::Bundle(bundle) => {
                crate::settings::bundle_values(bundle, machine, process, filament)
            }
            Backend::Store(store) => store_values(store, machine, process, filament),
        }
    }

    /// Layers one machine, process and material into a profile, with a panel's own
    /// numbers on top.
    pub fn resolve_with(
        &self,
        machine: &str,
        process: &str,
        filament: &str,
        overrides: &crate::settings::Overrides,
    ) -> Result<Profile, SliceError> {
        match &self.backend {
            Backend::Bundle(bundle) => {
                crate::settings::bundle_profile(bundle, machine, process, filament, overrides)
            }
            Backend::Store(_) => {
                let values = self.values(machine, process, filament)?;
                let mut preset = crate::library::Preset {
                    kind: "printer".to_owned(),
                    name: machine.to_owned(),
                    values: values.into_iter().collect(),
                    path: std::path::PathBuf::new(),
                    based_on: None,
                };
                preset.values.sort();
                let preset = merge(&preset, overrides);
                let (config, _report) = hfw_config::PrinterConfig::from_preset(&preset);
                let config = hfw_config::PrinterConfig {
                    name: machine.to_owned(),
                    ..config
                };
                Profile::from_config(config)
            }
        }
    }

    /// Layers one machine, process and material into a profile.
    pub fn resolve(
        &self,
        machine: &str,
        process: &str,
        filament: &str,
    ) -> Result<Profile, SliceError> {
        match &self.backend {
            Backend::Bundle(bundle) => {
                let loaded = bundle
                    .load(machine, process, filament)
                    .map_err(SliceError::Config)?;
                Profile::from_config(loaded.into_config())
            }
            Backend::Store(_) => self.resolve_with(
                machine,
                process,
                filament,
                &crate::settings::Overrides::new(),
            ),
        }
    }
}

fn bundle_kind(kind: crate::library::Kind) -> Kind {
    match kind {
        crate::library::Kind::Machine => Kind::Machine,
        crate::library::Kind::Process => Kind::Process,
        crate::library::Kind::Filament => Kind::Filament,
    }
}

/// The demo bundle this repository ships, for a machine with no profiles of its own.
fn default_demo_bundle() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle")
}

/// The three presets of a YAML store, layered the way HFW layers a bundle: the machine
/// first, then the material, then the print settings, so a process value wins over a
/// filament value and both win over the machine's.
fn store_values(
    store: &crate::library::Store,
    machine: &str,
    process: &str,
    filament: &str,
) -> Result<std::collections::BTreeMap<String, String>, SliceError> {
    let mut values = std::collections::BTreeMap::new();
    for (kind, name) in [
        (crate::library::Kind::Machine, machine),
        (crate::library::Kind::Filament, filament),
        (crate::library::Kind::Process, process),
    ] {
        let preset = store.find(kind, name).ok_or_else(|| {
            SliceError::Profile(format!(
                "'{name}' is not one of the {} presets in {}",
                match kind {
                    crate::library::Kind::Machine => "machine",
                    crate::library::Kind::Process => "process",
                    crate::library::Kind::Filament => "filament",
                },
                store.name_or_root()
            ))
        })?;
        for (key, value) in crate::library::preset_pairs(preset) {
            values.insert(key, value);
        }
    }
    Ok(values)
}

/// A store preset with the panel's own numbers on top.
fn merge(
    preset: &crate::library::Preset,
    overrides: &crate::settings::Overrides,
) -> hfw_config::Preset {
    let mut merged: std::collections::BTreeMap<String, String> =
        preset.values.iter().cloned().collect();
    for (name, value) in overrides.entries() {
        merged.insert(name.to_owned(), value.to_owned());
    }
    let pairs: Vec<(String, String)> = merged.into_iter().collect();
    hfw_config::Preset::from_pairs(pairs)
}

impl std::fmt::Debug for PresetLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PresetLibrary")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

/// Everything a slice needs that is not geometry: the printer, the process and the
/// material, resolved from a preset bundle.
///
/// Cloned into the worker thread: a slice holds a profile of its own, so changing
/// the selected profile cannot reach a slice that is already running.
#[derive(Clone, Debug)]
pub struct Profile {
    config: PrinterConfig,
    settings: Settings,
}

impl Profile {
    /// Resolves three preset names from a bundle directory.
    pub fn from_bundle(
        root: impl AsRef<Path>,
        machine: &str,
        process: &str,
        filament: &str,
    ) -> Result<Self, SliceError> {
        let bundle = Bundle::discover(root.as_ref()).map_err(SliceError::Config)?;
        let loaded = bundle
            .load(machine, process, filament)
            .map_err(SliceError::Config)?;
        Self::from_config(loaded.into_config())
    }

    /// Builds the slice settings from a resolved printer configuration.
    ///
    /// `Settings::apply_printer` is the one reader every front end uses, so the
    /// extrusion width, wall count, layer limits and speeds are exactly what the
    /// profile says rather than a second set of numbers this application invented.
    pub fn from_config(config: PrinterConfig) -> Result<Self, SliceError> {
        if !config.layer_height.is_finite() || config.layer_height <= 0.0 {
            return Err(SliceError::Profile(format!(
                "profile '{}' has no usable layer height ({})",
                config.name, config.layer_height
            )));
        }
        // apply_printer sets the nominal width but leaves the bead limits and brim
        // pitch from Settings::new. A zero wall width inherits the line width.
        let width = if config.wall_width > 0.0 {
            config.wall_width
        } else {
            config.line_width
        };
        let mut settings = Settings::new(width.max(0.1), 2);
        settings.apply_printer(&config);
        // Measure overhang on every slice, whatever the profile says about dynamic speeds and fans.
        // apply_printer only asks for it when the profile would act on the number, and then the plan
        // carries no unsupported share at all — so the preview could not colour an Overhang wall,
        // which is a role both references have and the Benchy has plenty of. The measurement is one
        // coverage test per layer, and the slice already draws that line for its first-layer and
        // bridge decisions.
        settings.measure_overhang = true;
        Ok(Self { config, settings })
    }

    /// The printer configuration the G-code is written with.
    pub fn config(&self) -> &PrinterConfig {
        &self.config
    }

    /// The plan settings the slice is computed with.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// First layer height, in millimetres.
    pub fn first_layer_height_mm(&self) -> f64 {
        if self.config.first_layer_height > 0.0 {
            self.config.first_layer_height
        } else {
            self.config.layer_height
        }
    }

    /// Layer height, in millimetres.
    pub fn layer_height_mm(&self) -> f64 {
        self.config.layer_height
    }

    /// The plate this profile prints on, in millimetres: `(width, depth)`.
    ///
    /// The application's frame has its origin at the plate's front-left corner, which
    /// is the frame a profile's `bed_shape` uses. A profile that centres its origin
    /// instead (`origin_center`) cannot be drawn by this viewport yet, so it is
    /// refused with a message rather than sliced in the wrong frame.
    pub fn bed_mm(&self) -> Result<(f32, f32), SliceError> {
        if self.config.origin_center {
            return Err(SliceError::Profile(format!(
                "'{}' centres its bed origin; this viewport draws beds from the front-left \
                 corner, so the frame would disagree with the G-code",
                self.config.name
            )));
        }
        let width = self.config.bed_x;
        let depth = self.config.bed_y;
        if !(width.is_finite() && depth.is_finite() && width > 0.0 && depth > 0.0) {
            return Err(SliceError::Profile(format!(
                "'{}' has no usable bed size ({width} x {depth} mm)",
                self.config.name
            )));
        }
        Ok((width as f32, depth as f32))
    }

    /// The strip around the plate this profile cannot print in, in millimetres.
    ///
    /// HFW's writer refuses a plate whose skirt leaves the bed outline, with a 2 mm
    /// safety margin on top. This mirrors that rule (HFW keeps its own copy private)
    /// so the viewport's "on the plate" matches what will actually be written: the
    /// alternative is a part that looks fine and fails to slice.
    pub fn plate_margin_mm(&self) -> f32 {
        let cfg = &self.config;
        let bead = cfg.line_width.max(0.0);
        let skirt = if cfg.skirt_loops > 0 {
            cfg.skirt_distance + cfg.skirt_loops as f64 * bead
        } else {
            0.0
        };
        let brim = if cfg.adhesion_brim_loops() > 0 {
            cfg.brim_gap + cfg.adhesion_brim_loops() as f64 * bead
        } else {
            0.0
        };
        (skirt.max(brim) + 2.0) as f32
    }

    /// How to name this profile in the interface: machine / process / material.
    pub fn label(&self) -> String {
        format!(
            "{} · {:.2} mm layers · infill {:.0}%",
            self.config.name,
            self.config.layer_height,
            self.settings
                .infill
                .as_ref()
                .map(|infill| infill.density * 100.0)
                .unwrap_or(0.0)
        )
    }

    /// Print sequence, as the profile asks for it.
    pub fn order(&self) -> PlateOrder {
        match self.config.print_sequence {
            hfw_config::PrintSequence::ByObject => PlateOrder::ByObject,
            _ => PlateOrder::ByLayer,
        }
    }
}

/// What a slice produced, in the shapes the interface needs.
#[derive(Debug)]
pub struct SliceResult {
    /// Layers in the job.
    pub layers: usize,
    /// The planned beads, ready to draw: real widths, roles, layer table.
    pub toolpath: Toolpath,
    /// The G-code file contents.
    pub gcode: String,
    /// HFW's independent check of that text against the profile.
    pub report: VerifyReport,
    /// Filament consumed, in millimetres (from the report).
    pub filament_mm: f64,
    /// Estimated print time, in seconds (from the report).
    pub est_seconds: f64,
    /// Wall-clock milliseconds spent planning and writing.
    pub elapsed_ms: f64,
}

impl SliceResult {
    /// One line for the status bar: what to print and how long it takes.
    pub fn summary(&self) -> String {
        let minutes = self.est_seconds / 60.0;
        let length = if minutes >= 60.0 {
            format!("{:.1} h", minutes / 60.0)
        } else {
            format!("{minutes:.0} min")
        };
        format!(
            "{} layers · {:.2} m filament · ~{length}",
            self.layers,
            self.filament_mm / 1000.0
        )
    }

    /// True when HFW's verification found nothing to complain about.
    pub fn is_verified(&self) -> bool {
        self.report.errors.is_empty()
    }

    /// One line about the check itself, for a panel that has room for more than a
    /// summary but not for a table.
    pub fn verification(&self) -> String {
        if self.is_verified() {
            format!(
                "verified: {} layers, {} moves, {} warnings",
                self.report.layers,
                self.report.moves,
                self.report.warnings.len()
            )
        } else {
            format!("HFW rejected the file: {}", self.report.errors.join("; "))
        }
    }
}

/// Why a slice could not be produced.
#[derive(Debug)]
pub enum SliceError {
    /// The preset bundle could not be read or resolved.
    Config(hfw_config::ConfigError),
    /// HFW refused the plate, an object or the layer heights.
    Plate(PlateError),
    /// HFW refused to write G-code.
    Gcode(hfw_gcode::GcodeError),
    /// An object's triangles could not become an HFW mesh.
    Mesh(hfw_mesh::MeshError),
    /// The document or the profile cannot be sliced as it stands.
    Profile(String),
    /// HFW planned no layers at all.
    Empty,
}

impl fmt::Display for SliceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SliceError::Config(error) => write!(f, "could not resolve the profile: {error}"),
            SliceError::Plate(error) => write!(f, "HFW refused the plate: {error}"),
            SliceError::Gcode(error) => write!(f, "HFW could not write G-code: {error}"),
            SliceError::Mesh(error) => write!(f, "HFW refused a mesh: {error}"),
            SliceError::Profile(message) => write!(f, "{message}"),
            SliceError::Empty => write!(f, "the slice produced no layers"),
        }
    }
}

impl std::error::Error for SliceError {}

impl From<PlateError> for SliceError {
    fn from(error: PlateError) -> Self {
        SliceError::Plate(error)
    }
}

impl From<hfw_gcode::GcodeError> for SliceError {
    fn from(error: hfw_gcode::GcodeError) -> Self {
        SliceError::Gcode(error)
    }
}

impl From<hfw_mesh::MeshError> for SliceError {
    fn from(error: hfw_mesh::MeshError) -> Self {
        SliceError::Mesh(error)
    }
}

/// Converts a document mesh into HFW's indexed, nanometre mesh.
///
/// Three vertices per triangle, no welding: our triangles are already
/// de-duplicated per face (flat shading keeps three vertices per triangle), so
/// welding would only merge corners that must stay separate for the engine's
/// topology checks. Coordinates go back to `i64` nanometres with rounding, the
/// inverse of the conversion at import time.
pub fn mesh_to_hfw(mesh: &ModelMesh) -> Result<Mesh, hfw_mesh::MeshError> {
    let count = mesh.positions.len();
    let mut vertices = Vec::with_capacity(count);
    let mut triangles = Vec::with_capacity(count / 3);
    for (index, position) in mesh.positions.iter().enumerate() {
        vertices.push(Point3::new(
            mm_to_nm(position[0]),
            mm_to_nm(position[1]),
            mm_to_nm(position[2]),
        ));
        if index % 3 == 2 {
            let base = (index - 2) as u32;
            triangles.push(Triangle([base, base + 1, base + 2]));
        }
    }
    Mesh::new(vertices, triangles)
}

/// Millimetres to HFW's integer nanometres.
fn mm_to_nm(mm: f32) -> i64 {
    (f64::from(mm) * 1_000_000.0).round() as i64
}

/// The application placement as HFW's transform.
///
/// Both documents state the same order — scale, then rotation about X, Y, Z, then
/// translation — so this is a field copy. The test below pins that down rather
/// than trusting the two doc comments to keep agreeing.
pub fn placement_to_hfw(object: &Object) -> MeshTransform {
    let placement = object.placement;
    MeshTransform {
        scale: [
            f64::from(placement.scale.x),
            f64::from(placement.scale.y),
            f64::from(placement.scale.z),
        ],
        rotation_degrees: [
            f64::from(placement.rotation_deg.x),
            f64::from(placement.rotation_deg.y),
            f64::from(placement.rotation_deg.z),
        ],
        translation_mm: [
            f64::from(placement.translation_mm.x),
            f64::from(placement.translation_mm.y),
            f64::from(placement.translation_mm.z),
        ],
    }
}

/// Copies the document onto an HFW plate.
///
/// Returns `None` when the document holds no objects: an empty plate is not an
/// error, it is simply not something to slice.
pub fn plate_from_document(
    document: &Document,
    settings: &Settings,
) -> Result<Option<Plate>, SliceError> {
    plate_from_objects(document.objects(), settings)
}

/// Copies one plate's objects onto an HFW plate, for the plates that are not active.
pub fn plate_from_plate(
    plate: &nextlayer_core::Plate,
    settings: &Settings,
) -> Result<Option<Plate>, SliceError> {
    plate_from_objects(plate.objects(), settings)
}

fn plate_from_objects(
    objects: &[Object],
    settings: &Settings,
) -> Result<Option<Plate>, SliceError> {
    if objects.is_empty() {
        return Ok(None);
    }
    let mut plate = Plate::new(settings.clone());
    for object in objects {
        let mesh = mesh_to_hfw(&object.mesh)?;
        // `add_positioned` tells HFW the placement is deliberate, so arranging the
        // plate later cannot silently move what the user placed.
        let id = plate.add_positioned(object.name.clone(), mesh)?;
        let placed = plate.object_mut(id).ok_or(SliceError::Profile(
            "the plate lost an object it had just accepted".to_string(),
        ))?;
        placed.set_placement(placement_to_hfw(object));
        // A hidden object travels into the file and into the engine with `enabled = false`:
        // HFW's own job skips it (D98), which is Qt's rule — hidden is not printed — and it
        // means a save keeps the part instead of dropping it.
        placed.set_enabled(object.visible);
        // The part's own print recipe (D99). Overrides go on after the object exists, the way
        // the engine expects them: the first one clones the plate's settings onto the object, so
        // the order cannot silently drop an earlier key.
        for (key, value) in &object.settings.overrides {
            plate.set_object_setting(id, key, value).map_err(|error| {
                SliceError::Profile(format!(
                    "'{}' cannot be sliced with {key} = {value}: {error}",
                    object.name
                ))
            })?;
        }
        // What a foreign file carried was already refused once. It is not applied here — it is
        // carried on the object so a save writes it back out, which is what keeps another
        // slicer's settings from being deleted by ours (D99).
        if !object.settings.foreign.is_empty() {
            let held = plate.object_mut(id).ok_or(SliceError::Profile(
                "the plate lost an object it had just accepted".to_string(),
            ))?;
            for foreign in &object.settings.foreign {
                held.record_foreign(
                    foreign.key.clone(),
                    foreign.value.clone(),
                    foreign_to_hfw(foreign.reason),
                );
            }
        }
        if !object.settings.layer_heights.is_empty() {
            let held = plate.object_mut(id).ok_or(SliceError::Profile(
                "the plate lost an object it had just accepted".to_string(),
            ))?;
            held.set_layer_heights(object.settings.layer_heights.clone())
                .map_err(|error| SliceError::Profile(format!("'{}': {error}", object.name)))?;
        }
        if !object.settings.paint.is_empty() {
            let held = plate.object_mut(id).ok_or(SliceError::Profile(
                "the plate lost an object it had just accepted".to_string(),
            ))?;
            held.set_paint(HfwPaint {
                support: object.settings.paint.support.clone(),
                seam: object.settings.paint.seam.clone(),
            })
            .map_err(|error| SliceError::Profile(format!("'{}': {error}", object.name)))?;
        }
    }
    Ok(Some(plate))
}

/// The engine's name for a refusal, from the document's (D99).
fn foreign_to_hfw(reason: nextlayer_core::ForeignReason) -> hfw_plate::ForeignRefusal {
    match reason {
        nextlayer_core::ForeignReason::UnknownName => hfw_plate::ForeignRefusal::UnknownName,
        nextlayer_core::ForeignReason::UnusableValue => hfw_plate::ForeignRefusal::UnusableValue,
    }
}

/// Slices the document and writes verified G-code.
pub fn slice_document(document: &Document, profile: &Profile) -> Result<SliceResult, SliceError> {
    slice_document_with_progress(document, profile, |_, _| true)
}

/// Slices the document, reporting progress and stopping when the caller says so.
///
/// `progress` is called before each object is planned, with the number planned so
/// far and how many there are. Returning `false` stops the job and yields
/// [`SliceError::Plate`]`(PlateError::Cancelled)`: a partial job is never written,
/// so a cancelled slice cannot become a file by accident.
///
/// The granularity is HFW's: one call per object, not per layer. That means a
/// cancel takes effect between objects — with one object on the plate it lands
/// after that object has been planned, not in the middle of it. Anything finer
/// needs a hook inside HFW's planner, which is a change to that repository rather
/// than something to fake here.
pub fn slice_document_with_progress(
    document: &Document,
    profile: &Profile,
    progress: impl FnMut(usize, usize) -> bool,
) -> Result<SliceResult, SliceError> {
    let started = Instant::now();
    let Some(plate) = plate_from_document(document, profile.settings())? else {
        return Err(SliceError::Empty);
    };
    let job = plate.slice_using_with_progress(
        profile.settings(),
        profile.first_layer_height_mm(),
        profile.layer_height_mm(),
        profile.order(),
        progress,
    )?;
    if job.layers.is_empty() {
        return Err(SliceError::Empty);
    }
    let name = document.objects().first().map(|object| object.name.clone());
    // A plate is written where it sits. The writer's default is to centre the print
    // on the bed (right for a single loose model in a command-line tool); for a
    // document with several objects that would collapse them onto one another, and
    // for one object it would ignore the position the user just dragged it to.
    let mut config = profile.config().clone();
    config.keep_position = true;
    let written = hfw_gcode::generate_with_extras(
        &job.layers,
        &config,
        name.as_deref(),
        &hfw_gcode::Extras {
            seam_paint: &job.seam_paint,
            markers: &job.markers,
            in_layer: &job.in_layer,
        },
    )?;
    let report = hfw_gcode::verify(&written.text, &config);
    // The preview comes from the same job the file was written from, so the picture
    // and the G-code cannot describe different plans.
    // How many layers are solid skin on the underside, so the preview can call them the role the
    // reference does (D109). The count is the profile's own, and the minimum thickness widens it
    // the same way HFW's infill pass does.
    let bottom_layers = if config.bottom_solid_min_thickness > 0.0 && config.layer_height > 0.0 {
        config
            .bottom_layers
            .max((config.bottom_solid_min_thickness / config.layer_height).ceil() as usize)
    } else {
        config.bottom_layers
    };
    // Every move the file prints comes from the writer's own plan, recorded where it was written
    // (D146). The plan already carries the skirt, brim and raft, so none is added here.
    let toolpath = crate::toolpath::toolpath_from_moves(&written.moves, bottom_layers);
    Ok(SliceResult {
        layers: job.layers.len(),
        toolpath,
        gcode: written.text,
        filament_mm: report.filament_mm,
        est_seconds: report.est_seconds,
        report,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

#[cfg(test)]
mod timing {
    //! Where a slice's time goes, phase by phase, on a real model.
    //!
    //! Ignored by default: it slices 3DBenchy for real (half a minute or more). Run it with
    //! `NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl cargo test -p nextlayer-hfw \
    //! time_benchy -- --ignored --nocapture`.
    use super::*;
    use std::path::PathBuf;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
    }

    #[test]
    #[ignore = "slices a real model; run by hand"]
    fn time_benchy() {
        let model = std::env::var("NEXTLAYER_DIAG_MODEL")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                Path::new(&std::env::var("HOME").unwrap_or_default()).join("downloads/3DBenchy.stl")
            });
        let mesh = match crate::load_model(&model) {
            Ok(mesh) => mesh,
            Err(error) => {
                eprintln!("no model at {}: {error}", model.display());
                return;
            }
        };
        let profile = Profile::from_bundle(
            fixtures().join("bundle"),
            "Demo Klipper 220",
            "0.20mm Demo",
            "Demo PLA",
        )
        .expect("the demo bundle should resolve");
        let mut document = nextlayer_core::Document::new();
        let bed = nextlayer_core::Bed::new(220.0, 220.0);
        document.set_bed(bed);
        let placement = nextlayer_core::Placement {
            translation_mm: glam::Vec3::new(110.0, 110.0, 0.0),
            ..nextlayer_core::Placement::IDENTITY
        };
        document.add_placed("benchy", mesh, placement);

        let started = std::time::Instant::now();
        let plate = plate_from_document(&document, profile.settings())
            .expect("the plate should build")
            .expect("the plate should not be empty");
        let built = started.elapsed();

        let started = std::time::Instant::now();
        let job = plate
            .slice_using(
                profile.settings(),
                profile.first_layer_height_mm(),
                profile.layer_height_mm(),
                profile.order(),
            )
            .expect("the plate should slice");
        let planned = started.elapsed();

        let started = std::time::Instant::now();
        let mut config = profile.config().clone();
        config.keep_position = true;
        let written = hfw_gcode::generate_with_extras(
            &job.layers,
            &config,
            Some("benchy"),
            &hfw_gcode::Extras {
                seam_paint: &job.seam_paint,
                markers: &job.markers,
                in_layer: &job.in_layer,
            },
        )
        .expect("the G-code should write");
        let written_at = started.elapsed();

        let started = std::time::Instant::now();
        let report = hfw_gcode::verify(&written.text, &config);
        let verified = started.elapsed();

        let started = std::time::Instant::now();
        let toolpath = crate::toolpath::toolpath_from_job(&job, 0);
        let converted = started.elapsed();

        eprintln!(
            "benchy: {} layers, {} beads, {} gcode moves, {} gcode bytes\n\
             plate build {:?}\n\
             plan        {:?}\n\
             write       {:?}\n\
             verify      {:?}   ({} layers seen)\n\
             toolpath    {:?}   ({} beads drawn)",
            job.layers.len(),
            job.layers
                .iter()
                .map(|layer| layer.paths.len())
                .sum::<usize>(),
            report.moves,
            written.text.len(),
            built,
            planned,
            written_at,
            verified,
            report.layers,
            converted,
            toolpath.moves.len(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::load_model;
    use super::*;
    use nextlayer_core::{Document, ModelMesh, Placement};
    use std::path::PathBuf;

    /// This repository's checked-in fixtures (`fixtures/README.md` says where they
    /// came from). The gate has to work on a clone, so the tests do not reach into a
    /// neighbouring HFW checkout.
    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
    }

    /// The preset names inside HFW's demo bundle, as the bundle spells them.
    const DEMO_MACHINE: &str = "Demo Klipper 220";
    const DEMO_PROCESS: &str = "0.20mm Demo";
    const DEMO_FILAMENT: &str = "Demo PLA";

    fn demo_profile() -> Profile {
        Profile::from_bundle(
            fixtures().join("bundle"),
            DEMO_MACHINE,
            DEMO_PROCESS,
            DEMO_FILAMENT,
        )
        .expect("the demo preset bundle should resolve")
    }

    fn fixture(name: &str) -> ModelMesh {
        load_model(fixtures().join("models").join(name))
            .unwrap_or_else(|error| panic!("the {name} fixture should load: {error}"))
    }

    /// Squashes a mesh's height, keeping its footprint.
    ///
    /// Slicing cost in HFW is roughly triangles x layers, and the gate slices the
    /// same model several times. A shorter model keeps the code path (plan, write,
    /// verify) and costs a fraction of the time. Raising the layer height instead is
    /// not an option: HFW refuses more than 80 % of the nozzle diameter.
    fn squashed_height(mut mesh: ModelMesh, factor: f32) -> ModelMesh {
        for position in &mut mesh.positions {
            position[2] *= factor;
        }
        mesh.min_mm[2] *= factor;
        mesh.max_mm[2] *= factor;
        mesh
    }

    fn short_cone() -> ModelMesh {
        squashed_height(fixture("cone.stl"), 0.1)
    }

    fn short_cube() -> ModelMesh {
        squashed_height(fixture("cube_20mm_binary.stl"), 0.25)
    }

    /// A placement that puts the model in the middle of HFW's demo bed.
    ///
    /// The demo machine's bed spans 0..220 mm with its origin at the front-left
    /// corner, while the document (and the viewport) still use a frame centred on
    /// the origin. Stage 5B settles which frame the application keeps; until then the
    /// tests offset by the bed centre so the object is on the bed, and the frame
    /// question stays visible instead of being papered over by a hidden recentre.
    fn on_demo_bed() -> Placement {
        Placement::translated(glam::Vec3::new(110.0, 110.0, 0.0))
    }

    fn document_with(
        mesh: ModelMesh,
        placement: Placement,
    ) -> (Document, nextlayer_core::ObjectId) {
        let mut document = Document::new();
        let id = document.add("model.stl", mesh);
        // A new object already starts at `Placement::IDENTITY`, and setting an
        // unchanged placement records nothing on purpose.
        document.set_placement(id, placement);
        (document, id)
    }

    /// The printing values reach the preview **from the file's own plan**, and the file agrees:
    /// a bead's speed is an `F` word the writer emits, its fan a `M106` duty, its temperature a
    /// `M104` target (HR-5, D174).
    ///
    /// Slices the short cube, writes the G-code, converts the writer's plan into the toolpath the
    /// preview draws, and checks the two against each other and against the text: every extruding
    /// move has a positive speed and flow, the temperature is a plausible PLA one, and every value
    /// the preview carries exists in the file it was written from.
    #[test]
    fn the_preview_carries_the_printing_values_the_file_writes() {
        let profile = demo_profile();
        let (document, _) = document_with(short_cube(), on_demo_bed());
        let plate = plate_from_document(&document, profile.settings())
            .expect("the plate should build")
            .expect("the plate should not be empty");
        let job = plate
            .slice_using(
                profile.settings(),
                profile.first_layer_height_mm(),
                profile.layer_height_mm(),
                profile.order(),
            )
            .expect("the cube should slice");
        let mut config = profile.config().clone();
        config.keep_position = true;
        let written = hfw_gcode::generate_with_extras(
            &job.layers,
            &config,
            Some("cube"),
            &hfw_gcode::Extras {
                seam_paint: &job.seam_paint,
                markers: &job.markers,
                in_layer: &job.in_layer,
            },
        )
        .expect("the G-code should write");

        // What the file says, read the way a printer reads it.
        let mut feeds: Vec<f64> = Vec::new();
        let mut fans: Vec<f64> = Vec::new();
        let mut temperatures: Vec<f64> = Vec::new();
        for word in written.text.split_whitespace() {
            if let Some(value) = word.strip_prefix('F') {
                if let Ok(feed) = value.parse::<f64>() {
                    feeds.push(feed / 60.0); // mm/min in the file, mm/s here
                }
            } else if let Some(value) = word.strip_prefix("S") {
                // M106's duty, 0..=255, and this engine prints PLA in whole percents.
                if let Ok(duty) = value.parse::<f64>()
                    && (0.0..=255.0).contains(&duty)
                {
                    fans.push(duty / 255.0 * 100.0);
                }
            }
        }
        for line in written.text.lines() {
            if let Some(rest) = line
                .strip_prefix("M104 ")
                .or_else(|| line.strip_prefix("M109 "))
            {
                for word in rest.split_whitespace() {
                    if let Some(value) = word.strip_prefix('S')
                        && let Ok(target) = value.parse::<f64>()
                    {
                        temperatures.push(target);
                    }
                }
            }
        }
        assert!(!feeds.is_empty(), "the file writes feeds");
        assert!(
            !temperatures.is_empty(),
            "the file sets a nozzle temperature"
        );

        let toolpath = crate::toolpath::toolpath_from_moves(&written.moves, 0);
        assert_eq!(
            toolpath.moves.len(),
            written.moves.moves.len(),
            "one preview move per planned move"
        );

        let near = |value: f64, haystack: &[f64]| {
            haystack
                .iter()
                .any(|candidate| (candidate - value).abs() < 0.51)
        };
        let mut extruding = 0;
        for (bead, planned) in toolpath.moves.iter().zip(written.moves.moves.iter()) {
            let speed = planned.speed;
            assert_eq!(
                bead.speed_mm_s, speed as f32,
                "the preview keeps the plan's speed"
            );
            assert_eq!(bead.flow_mm3_s, planned.flow as f32, "and its flow");
            assert_eq!(
                bead.fan_percent,
                planned.fan.clamp(0.0, 100.0) as f32,
                "and its fan"
            );
            assert_eq!(
                bead.temperature_c, planned.temperature as f32,
                "and its temperature"
            );
            if planned.kind == hfw_gcode::MoveKind::Extrude {
                extruding += 1;
                assert!(bead.speed_mm_s > 0.0, "an extruding move has a speed");
                assert!(bead.flow_mm3_s > 0.0, "an extruding move has a flow");
                assert!(
                    near(speed, &feeds),
                    "speed {speed} mm/s is not a feed the file writes"
                );
                assert!(
                    near(planned.temperature, &temperatures),
                    "nozzle {} C is not a temperature the file sets",
                    planned.temperature
                );
                if planned.fan > 0.0 {
                    assert!(
                        near(planned.fan, &fans),
                        "fan {} % is not a duty the file sets",
                        planned.fan
                    );
                }
            } else {
                assert_eq!(bead.flow_mm3_s, 0.0, "a travel deposits nothing");
            }
        }
        assert!(extruding > 100, "the cube prints beads, not only travel");

        // The layers carry the writer's own time, and the total is the job's estimate.
        let total: f32 = toolpath.layers.iter().map(|layer| layer.seconds).sum();
        assert!(total > 0.0, "layer times are not all zero");
        let estimate = written.stats.est_seconds as f32;
        assert!(
            (total - estimate).abs() <= estimate.max(1.0) * 0.05,
            "layer times sum to {total} s, the file estimates {estimate} s"
        );
    }
    #[test]
    fn the_demo_profile_carries_the_layer_heights_and_the_wall_width() {
        let profile = demo_profile();
        assert!(profile.layer_height_mm() > 0.0);
        assert!(profile.first_layer_height_mm() >= profile.layer_height_mm());
        assert!(
            profile.settings().wall.w > 0.1,
            "wall width was not applied"
        );
        assert!(!profile.config().name.is_empty());
    }

    #[test]
    fn wall_limits_and_brim_pitch_follow_the_resolved_width() {
        for (line_width, wall_width, resolved) in
            [(0.4, 0.0, 0.4), (0.5, 0.0, 0.5), (0.5, 0.42, 0.42)]
        {
            let profile = Profile::from_config(PrinterConfig {
                line_width,
                wall_width,
                ..Default::default()
            })
            .expect("valid widths");
            let wall = &profile.settings().wall;
            let expected = Settings::new(resolved, 2).wall;
            assert_eq!(wall.w, expected.w);
            assert_eq!(wall.w_min, expected.w_min);
            assert_eq!(wall.w_max, expected.w_max);
            assert_eq!(wall.h, expected.h);
            assert_eq!(profile.config().wall_width, wall_width);
        }
    }

    #[test]
    fn inheriting_the_line_width_prints_the_same_cube_as_naming_it() {
        let (document, _) = document_with(short_cube(), on_demo_bed());
        let mut config = demo_profile().config().clone();
        config.line_width = 0.4;
        let slice = |wall_width| {
            let profile = Profile::from_config(PrinterConfig {
                wall_width,
                ..config.clone()
            })
            .expect("valid profile");
            let result = slice_document(&document, &profile).expect("cube slices");
            assert!(result.is_verified());
            result
        };
        let inherited = slice(0.0);
        let explicit = slice(config.line_width);
        assert!(inherited.gcode == explicit.gcode, "different cube exports");
        assert!(
            inherited.toolpath == explicit.toolpath,
            "different previews"
        );
    }

    #[test]
    fn the_placement_and_hfws_transform_are_the_same_matrix() {
        // Both documents promise `T * Rz * Ry * Rx * S`. This is the test that keeps
        // the two promises together: what the viewport draws is what HFW slices.
        let placement = Placement {
            translation_mm: glam::Vec3::new(12.0, -7.5, 3.25),
            rotation_deg: glam::Vec3::new(15.0, 40.0, 70.0),
            scale: glam::Vec3::new(1.5, 0.75, 2.0),
        };
        let (document, id) = document_with(short_cone(), placement);
        let object = document.object(id).expect("object");
        let ours = object.transform();
        let hfw = placement_to_hfw(object).to_matrix();

        for row in 0..4 {
            for column in 0..4 {
                let expected = ours.col(column)[row];
                let actual = hfw[row * 4 + column] as f32;
                assert!(
                    (expected - actual).abs() < 1e-4,
                    "matrix [{row}][{column}]: ours {expected}, HFW {actual}"
                );
            }
        }
    }

    #[test]
    fn a_mesh_round_trips_to_hfw_in_nanometres() {
        let mesh = fixture("cone.stl");
        let hfw = mesh_to_hfw(&mesh).expect("the cone should convert");
        assert_eq!(hfw.triangle_count(), mesh.triangle_count());
        // HFW holds nanometres; the cone is 20 mm tall, so the top is 20 000 000.
        let (low, high) = hfw.z_bounds().expect("the cone has height");
        let (low, high) = (low as f64 / 1_000_000.0, high as f64 / 1_000_000.0);
        let (ours_low, ours_high) = (f64::from(mesh.min_mm[2]), f64::from(mesh.max_mm[2]));
        assert!((low - ours_low).abs() < 1e-3);
        assert!((high - ours_high).abs() < 1e-3);
    }

    #[test]
    fn a_real_model_slices_into_gcode_that_hfws_own_verifier_accepts() {
        let profile = demo_profile();
        let (document, _id) = document_with(short_cone(), on_demo_bed());

        let result = slice_document(&document, &profile).expect("the cone should slice");

        assert!(result.layers >= 8, "only {} layers", result.layers);
        assert!(result.gcode.len() > 10_000, "G-code looks empty");
        assert!(
            result.gcode.contains(";LAYER_CHANGE") || result.gcode.contains("; layer"),
            "no layer marker in the G-code"
        );
        assert!(
            result.report.errors.is_empty(),
            "HFW's verifier complained: {:?}",
            result.report.errors
        );
        assert!(
            (result.report.layers as i64 - result.layers as i64).abs() <= 1,
            "verifier counted {} layers, the job planned {}",
            result.report.layers,
            result.layers
        );
        assert!(result.filament_mm > 0.0, "no filament reported");
        assert!(result.est_seconds > 0.0, "no print time reported");
        assert!(result.is_verified());
        assert!(result.summary().contains("layers"));
        assert!(result.toolpath.move_count() > 0, "the preview has no beads");
        assert_eq!(
            result.toolpath.layer_count(),
            result.layers,
            "the preview disagrees with the job about how many layers there are"
        );
        // A bead has a width; the writer's travel, wipe, retract, unretract and seam moves do
        // not, and they are in the list beside it (D146).
        assert!(
            result
                .toolpath
                .moves
                .iter()
                .filter(|move_| move_.kind.is_extrusion())
                .all(|bead| bead.max_width_mm() > 0.0),
            "a bead has no width"
        );
        assert!(
            !result.toolpath.roles_used().is_empty(),
            "no roles in the preview"
        );
    }

    #[test]
    fn moving_an_object_moves_the_sliced_bounding_box() {
        let profile = demo_profile();
        let (still, _) = document_with(short_cube(), on_demo_bed());
        let moved_placement = Placement::translated(glam::Vec3::new(150.0, 110.0, 0.0));
        let (moved, _) = document_with(short_cube(), moved_placement);

        let a = slice_document(&still, &profile).expect("first slice");
        let b = slice_document(&moved, &profile).expect("second slice");

        let shift = b.report.bbox_min[0] - a.report.bbox_min[0];
        assert!(
            (shift - 40.0).abs() < 1.5,
            "the sliced bounding box moved {shift} mm, expected 40"
        );
        assert!(
            (b.report.bbox_min[1] - a.report.bbox_min[1]).abs() < 1e-3,
            "the object also moved in Y"
        );
        assert_eq!(
            b.layers, a.layers,
            "a translation should not change the layer count"
        );
    }

    #[test]
    fn scaling_an_object_scales_what_hfw_measures() {
        // Measured on the plate HFW built, not on the written G-code: a printed bead
        // has a width that does not scale, so the path extent is not exactly double.
        // The engine's placed bounds are the honest comparison.
        let profile = demo_profile();
        let (normal, _) = document_with(short_cube(), on_demo_bed());
        let scaled_placement = Placement {
            scale: glam::Vec3::splat(2.0),
            ..on_demo_bed()
        };
        let (scaled, _) = document_with(short_cube(), scaled_placement);

        let plate_bounds = |document: &Document| {
            let plate = plate_from_document(document, profile.settings())
                .expect("plate")
                .expect("one object");
            plate.bounds().expect("the object has bounds")
        };
        let (min_x, _, max_x, _) = plate_bounds(&normal);
        let (scaled_min_x, _, scaled_max_x, _) = plate_bounds(&scaled);
        let ratio = (scaled_max_x - scaled_min_x) / (max_x - min_x);
        assert!(
            (ratio - 2.0).abs() < 1e-3,
            "HFW measured a {ratio}x width, expected 2"
        );

        let a = slice_document(&normal, &profile).expect("first slice");
        let b = slice_document(&scaled, &profile).expect("second slice");
        assert!(
            b.layers > a.layers,
            "a taller model should need more layers ({} vs {})",
            b.layers,
            a.layers
        );
    }

    #[test]
    fn a_model_off_the_bed_is_refused_rather_than_recentred() {
        // The writer keeps plate coordinates (a plate prints where it is), so a model
        // left at the origin of a 0..220 bed is off the bed and HFW says so. Silently
        // recentring would print somewhere the user never put the part.
        let profile = demo_profile();
        let (document, _) = document_with(short_cube(), Placement::IDENTITY);
        let error = slice_document(&document, &profile).expect_err("off the bed");
        let message = error.to_string();
        assert!(
            message.contains("bed") || message.contains("outline"),
            "unexpected error: {message}"
        );
    }

    #[test]
    fn saved_bundle_values_are_scoped_to_one_name_and_kind() {
        use crate::library::Kind;
        let library = PresetLibrary::discover(fixtures().join("bundle")).unwrap();
        let values = library.preset_values(Kind::Process, DEMO_PROCESS).unwrap();
        assert_eq!(values["layer_height"], "0.2");
        assert!(!values.contains_key("nozzle_diameter"));
        assert!(library.preset_values(Kind::Machine, DEMO_PROCESS).is_err());
    }

    #[test]
    fn the_library_lists_the_bundle_and_resolves_a_selection() {
        let library = PresetLibrary::discover(fixtures().join("bundle")).expect("bundle");
        assert!(library.machines().contains(&"Demo Klipper 220".to_string()));
        assert!(library.machines().contains(&"Demo Orca 350".to_string()));
        assert_eq!(library.processes().len(), 1);
        assert_eq!(library.filaments().len(), 1);

        let profile = library
            .resolve(DEMO_MACHINE, DEMO_PROCESS, DEMO_FILAMENT)
            .expect("the demo machine resolves");
        assert_eq!(profile.bed_mm().expect("a plate"), (220.0, 220.0));
        assert!(
            profile.plate_margin_mm() >= 2.0,
            "the margin has to include the writer's safety strip, got {}",
            profile.plate_margin_mm()
        );

        let big = library
            .resolve("Demo Orca 350", DEMO_PROCESS, DEMO_FILAMENT)
            .expect("the orca machine resolves");
        assert_eq!(
            big.bed_mm().expect("a plate"),
            (350.0, 350.0),
            "the bed has to follow the profile"
        );
    }

    #[test]
    fn resolving_an_unknown_preset_is_a_readable_error() {
        let library = PresetLibrary::discover(fixtures().join("bundle")).expect("bundle");
        let error = library
            .resolve("No Such Machine", DEMO_PROCESS, DEMO_FILAMENT)
            .expect_err("nothing resolves");
        assert!(error.to_string().contains("machine"), "error was {error}");
    }

    #[test]
    fn the_profile_label_names_the_machine_and_the_layer_height() {
        let label = demo_profile().label();
        assert!(label.contains("Demo Klipper 220"), "label was {label}");
        assert!(label.contains("0.20 mm"), "label was {label}");
    }

    #[test]
    fn progress_counts_the_objects_from_zero() {
        let profile = demo_profile();
        let mut document = Document::new();
        let first = document.add("a.stl", short_cube());
        document.set_placement(first, on_demo_bed());
        let second = document.add("b.stl", short_cube());
        document.set_placement(
            second,
            Placement::translated(glam::Vec3::new(160.0, 160.0, 0.0)),
        );

        let mut calls = Vec::new();
        let result = slice_document_with_progress(&document, &profile, |planned, total| {
            calls.push((planned, total));
            true
        })
        .expect("two cubes should slice");

        assert_eq!(calls, vec![(0, 2), (1, 2)], "progress calls were {calls:?}");
        assert!(result.layers > 0);
        assert!(result.is_verified(), "errors: {:?}", result.report.errors);
    }

    #[test]
    fn cancelling_stops_the_job_and_returns_no_gcode() {
        // HFW's granularity is one call per object, so a cancel is visible as
        // "cancelled" rather than as a partial file.
        let profile = demo_profile();
        let (mut document, _) = document_with(short_cube(), on_demo_bed());
        let second = document.add("second.stl", short_cube());
        document.set_placement(
            second,
            Placement::translated(glam::Vec3::new(160.0, 160.0, 0.0)),
        );

        let error = slice_document_with_progress(&document, &profile, |_, _| false)
            .expect_err("cancelling must not produce a result");
        assert!(matches!(error, SliceError::Plate(_)), "got {error:?}");
        assert!(
            error.to_string().to_lowercase().contains("cancel"),
            "error was {error}"
        );
    }

    #[test]
    fn an_empty_plate_is_not_sliced() {
        let profile = demo_profile();
        let document = Document::new();
        let error = slice_document(&document, &profile).expect_err("nothing to slice");
        assert!(matches!(error, SliceError::Empty));
        assert!(error.to_string().contains("no layers"));
        assert!(
            plate_from_document(&document, profile.settings())
                .expect("an empty document is not an error")
                .is_none()
        );
    }

    #[test]
    fn a_missing_bundle_is_reported_rather_than_panicking() {
        let error = Profile::from_bundle(
            "/definitely/not/here",
            DEMO_MACHINE,
            DEMO_PROCESS,
            DEMO_FILAMENT,
        )
        .expect_err("no bundle there");
        assert!(matches!(error, SliceError::Config(_)));
        assert!(error.to_string().contains("profile"));
    }
}
