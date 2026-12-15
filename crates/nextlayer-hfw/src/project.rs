// SPDX-License-Identifier: AGPL-3.0-or-later
//! Project files: the plate as a 3MF document, so a session can be reopened.
//!
//! HFW owns the format (`Plate::to_project` / `from_project`, a 3MF archive with the
//! placement stored beside the geometry rather than baked into it). This module only
//! maps our document in and out of it:
//!
//! - **Saving** builds a plate from the document (the same `plate_from_document` the
//!   slicer uses, so what is saved is what would print) and writes it.
//! - **Opening** reads the plate and turns each object back into our shape: flat-shaded
//!   millimetre triangles plus the `Placement` that says where it stands.
//!
//! What a project does *not* carry yet: the printer/process/filament selection. That
//! is the profile, and profile selection is the application's; a reopened file takes
//! the profile the panel currently shows. HFW's file does carry the plate's settings
//! block, which is why opening asks for settings as a layer rather than inventing
//! them.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::Path;

use hfw_engine::{MeshTransform, Settings};
use hfw_plate::{Plate, PlateError};
use nextlayer_core::{
    Bed, Document, ForeignReason, ForeignSetting, ModelMesh, ObjectSettings, Placement,
};

use crate::from_mesh;
use crate::slice::{SliceError, plate_from_document};

/// One object read back from a project file.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectObject {
    pub name: String,
    pub mesh: ModelMesh,
    pub placement: Placement,
    /// Whether the object is printed. HFW's project keeps a hidden object with
    /// `enabled = false` (its format version 10) rather than dropping it, so hiding a part
    /// survives save and reopen (D98).
    pub visible: bool,
    /// What the part prints differently from the plate: its own settings, its layer heights and
    /// whatever a foreign file carried (D99). HFW's project format already stores all three.
    pub settings: ObjectSettings,
}

/// Why a project could not be read or written.
#[derive(Debug)]
pub enum ProjectError {
    /// HFW refused the file or the plate.
    Plate(PlateError),
    /// An object came back without geometry, or could not be converted.
    Empty(String),
    /// The document or the profile could not become a plate.
    Slice(SliceError),
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectError::Plate(error) => write!(f, "{error}"),
            ProjectError::Empty(message) => write!(f, "{message}"),
            ProjectError::Slice(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ProjectError {}

impl From<PlateError> for ProjectError {
    fn from(error: PlateError) -> Self {
        ProjectError::Plate(error)
    }
}

impl From<SliceError> for ProjectError {
    fn from(error: SliceError) -> Self {
        ProjectError::Slice(error)
    }
}

/// Writes the document to `path` and returns how many objects went into the file.
///
/// An empty plate is refused rather than written: a project with nothing in it is a
/// file the user would open expecting their work.
pub fn save_project(
    document: &Document,
    settings: &Settings,
    path: &Path,
) -> Result<usize, ProjectError> {
    let Some(plate) = plate_from_document(document, settings)? else {
        return Err(ProjectError::Empty(
            "nothing to save: the plate is empty".to_string(),
        ));
    };
    plate.save_project(path)?;
    Ok(plate.len())
}

/// One plate inside a project file: what it is called, whether it is read-only, what is on it,
/// and the bed it was laid out on.
///
/// The bed is `None` for every file written before D97 and for a bare HFW project: those were
/// saved from whatever printer profile was open, and the caller falls back to the profile it is
/// showing rather than guessing a size the file never recorded.
#[derive(Clone, Debug)]
pub struct ProjectPlate {
    pub name: String,
    pub locked: bool,
    pub bed: Option<Bed>,
    pub objects: Vec<ProjectObject>,
}

/// The version this module writes. 2 added the bed per plate (D97); 3 added the print setup
/// (D101). Older files still open: a missing field is `None`, never a guess.
const MANIFEST_VERSION: u32 = 3;

/// The archive's own manifest: the plate list, which plate was in front, and what the document
/// was set up to print on.
#[derive(serde::Serialize, serde::Deserialize)]
struct Manifest {
    version: u32,
    active: usize,
    plates: Vec<ManifestPlate>,
    /// The printer, process and filament the document was saved with (D101).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    print_setup: Option<PrintSetup>,
}

/// What a project was set up to print on: the three preset names.
///
/// Qt's `print_setup { printer, process, filament }` (`PlateDocument.cpp:3326-3331`), carried for
/// the same reason: a project holds plates laid out for one machine, and opening it on another
/// machine's profile slices it with the wrong nozzle, the wrong bed and the wrong temperatures
/// (D101). Names, not values: the values live in the presets, which are the user's.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PrintSetup {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub printer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub process: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filament: String,
}

impl PrintSetup {
    /// Whether the file named anything at all. A setup of three empty names is what a file from
    /// before D101 has, and the caller should not act on it.
    pub fn is_empty(&self) -> bool {
        self.printer.is_empty() && self.process.is_empty() && self.filament.is_empty()
    }

    /// The setup as a sentence, for a panel that has to say what the file was for.
    pub fn description(&self) -> String {
        let parts: Vec<&str> = [&self.printer, &self.process, &self.filament]
            .into_iter()
            .map(String::as_str)
            .filter(|name| !name.is_empty())
            .collect();
        if parts.is_empty() {
            "no printer recorded".to_string()
        } else {
            parts.join(" · ")
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ManifestPlate {
    name: String,
    locked: bool,
    /// The bed this plate is laid out on (D97).
    ///
    /// A project used to reopen onto whatever printer the panel was showing — 220 mm for a
    /// 350 mm bed, which quietly moved every object outside the plate it was saved on. `None` is
    /// what a version 1 file says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bed: Option<ManifestBed>,
}

/// A bed as it goes into the manifest: millimetres, and the unusable margin around the edge.
#[derive(serde::Serialize, serde::Deserialize)]
struct ManifestBed {
    width_mm: f32,
    depth_mm: f32,
    margin_mm: f32,
}

impl ManifestBed {
    fn from_bed(bed: Bed) -> Self {
        Self {
            width_mm: bed.width_mm,
            depth_mm: bed.depth_mm,
            margin_mm: bed.margin_mm,
        }
    }

    fn bed(&self) -> Bed {
        Bed {
            width_mm: self.width_mm,
            depth_mm: self.depth_mm,
            margin_mm: self.margin_mm,
        }
    }
}

/// The name of the entry one plate's HFW project lives in.
fn plate_entry(index: usize) -> String {
    format!("plate-{}.3mf", index + 1)
}

/// The manifest's name inside the archive.
const MANIFEST: &str = "meta.json";

/// Writes every plate of the document into one project file (D82).
///
/// The container is a zip holding `meta.json` (the plate list, its names and locks, the active
/// index) and one **HFW project per plate** in `plate-N.3mf`. Each plate's payload is HFW's own
/// format, so nothing about a single plate is invented here; the archive only adds the list
/// around them. Returns how many objects went into the file.
pub fn save_document(
    document: &Document,
    settings: &Settings,
    path: &Path,
    setup: Option<&PrintSetup>,
) -> Result<usize, ProjectError> {
    let mut manifest = Manifest {
        version: MANIFEST_VERSION,
        active: document.active_plate_index(),
        plates: Vec::with_capacity(document.plates().len()),
        print_setup: setup.filter(|setup| !setup.is_empty()).cloned(),
    };
    let mut payloads = Vec::with_capacity(document.plates().len());
    let mut objects = 0;
    for plate in document.plates() {
        let Some(hfw_plate) = crate::slice::plate_from_plate(plate, settings)? else {
            // An empty plate is kept as a list entry with no payload: Qt saves its empty
            // plates too, and a project that silently dropped one would renumber the rest.
            manifest.plates.push(ManifestPlate {
                name: plate.name().to_owned(),
                locked: plate.locked(),
                bed: Some(ManifestBed::from_bed(plate.bed())),
            });
            payloads.push(None);
            continue;
        };
        objects += hfw_plate.len();
        manifest.plates.push(ManifestPlate {
            name: plate.name().to_owned(),
            locked: plate.locked(),
            bed: Some(ManifestBed::from_bed(plate.bed())),
        });
        payloads.push(Some(hfw_plate.to_project().map_err(nextlayer_plate_error)?));
    }
    if objects == 0 {
        return Err(ProjectError::Empty(
            "nothing to save: every plate is empty".to_string(),
        ));
    }

    let file = std::fs::File::create(path)
        .map_err(|error| ProjectError::Empty(format!("{}: {error}", path.display())))?;
    let mut archive = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let meta = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| ProjectError::Empty(format!("the manifest is not JSON: {error}")))?;
    zip_write(&mut archive, MANIFEST, &meta, options)?;
    for (index, payload) in payloads.iter().enumerate() {
        if let Some(payload) = payload {
            zip_write(&mut archive, &plate_entry(index), payload, options)?;
        }
    }
    archive
        .finish()
        .map_err(|error| ProjectError::Empty(format!("{}: {error}", path.display())))?;
    Ok(objects)
}

fn zip_write(
    archive: &mut zip::ZipWriter<std::fs::File>,
    name: &str,
    bytes: &[u8],
    options: zip::write::SimpleFileOptions,
) -> Result<(), ProjectError> {
    use std::io::Write;
    archive
        .start_file(name, options)
        .map_err(|error| ProjectError::Empty(format!("{name}: {error}")))?;
    archive
        .write_all(bytes)
        .map_err(|error| ProjectError::Empty(format!("{name}: {error}")))
}

fn nextlayer_plate_error(error: hfw_plate::PlateError) -> ProjectError {
    ProjectError::Plate(error)
}

/// Reads a project file: this application's container, or a bare HFW project from an older
/// save or from another tool.
pub fn open_document(path: &Path, settings: &Settings) -> Result<OpenedProject, ProjectError> {
    use std::io::Read;
    let file = std::fs::File::open(path)
        .map_err(|error| ProjectError::Empty(format!("{}: {error}", path.display())))?;
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        // Not a zip: a bare HFW project, which is what every save before D82 was.
        let plate = Plate::open_project(path, settings.clone())?;
        return Ok(OpenedProject {
            plates: vec![ProjectPlate {
                name: DEFAULT_PROJECT_PLATE_NAME.to_string(),
                locked: false,
                // A bare HFW project never recorded a bed: it is read against the profile the
                // caller passed, which is what it was sliced with.
                bed: None,
                objects: objects_from_plate(&plate)?,
            }],
            // Nor a print setup: it came from this application, and a bare HFW project predates
            // the manifest entirely.
            setup: None,
        });
    };
    let manifest: Manifest = match archive.by_name(MANIFEST) {
        Ok(mut entry) => {
            let mut text = String::new();
            entry
                .read_to_string(&mut text)
                .map_err(|error| ProjectError::Empty(format!("{MANIFEST}: {error}")))?;
            serde_json::from_str(&text)
                .map_err(|error| ProjectError::Empty(format!("{MANIFEST}: {error}")))?
        }
        Err(_) => {
            return Err(ProjectError::Empty(format!(
                "{} has no {MANIFEST}: it is not a project this application wrote",
                path.display()
            )));
        }
    };
    if manifest.version > MANIFEST_VERSION {
        return Err(ProjectError::Empty(format!(
            "{} was written by a newer version of this application (manifest version {}; this \
             one reads up to {MANIFEST_VERSION})",
            path.display(),
            manifest.version
        )));
    }
    let mut plates = Vec::with_capacity(manifest.plates.len());
    for (index, entry) in manifest.plates.iter().enumerate() {
        let mut objects = Vec::new();
        if let Ok(mut member) = archive.by_name(&plate_entry(index)) {
            let mut bytes = Vec::new();
            member
                .read_to_end(&mut bytes)
                .map_err(|error| ProjectError::Empty(format!("plate {}: {error}", index + 1)))?;
            let plate = Plate::from_project(&bytes, settings.clone())?;
            objects = objects_from_plate(&plate)?;
        }
        plates.push(ProjectPlate {
            name: entry.name.clone(),
            locked: entry.locked,
            bed: entry.bed.as_ref().map(ManifestBed::bed),
            objects,
        });
    }
    if plates.is_empty() {
        return Err(ProjectError::Empty(
            "the project holds no plates".to_string(),
        ));
    }
    Ok(OpenedProject {
        plates,
        setup: manifest.print_setup.filter(|setup| !setup.is_empty()),
    })
}

/// A project read from a file: its plates, and what it was set up to print on.
#[derive(Clone, Debug)]
pub struct OpenedProject {
    pub plates: Vec<ProjectPlate>,
    /// `None` for a version 1 or 2 file, or a bare HFW project (D101).
    pub setup: Option<PrintSetup>,
}

/// What a project file turned out to be.
pub enum ProjectFile {
    /// This application's container: several plates, with their names and locks.
    Document(OpenedProject),
    /// A bare HFW project — one plate's objects, as every save before D82 wrote.
    Plate(Vec<ProjectObject>),
}

/// Reads a project file of either kind, deciding by what is in it rather than by its name.
///
/// The extension cannot tell them apart: both are `.3mf` archives, and the container is a zip
/// of zips. What can is the manifest entry the container writes.
pub fn open_any(path: &Path, settings: &Settings) -> Result<ProjectFile, ProjectError> {
    if is_container(path) {
        return Ok(ProjectFile::Document(open_document(path, settings)?));
    }
    Ok(ProjectFile::Plate(open_project(path, settings)?))
}

/// [`open_any`] with this adapter's default plate settings, for the paths that open a file
/// before a profile is chosen (the command line, the file dialog).
pub fn open_any_default(path: &Path) -> Result<ProjectFile, ProjectError> {
    open_any(path, &Settings::new(0.45, 2))
}

/// Whether a file is this application's container rather than a bare project.
pub fn is_container(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return false;
    };
    archive.by_name(MANIFEST).is_ok()
}

/// What the active plate is called when a bare HFW project is opened: the same name a new
/// document's first plate has, because that is what the file was.
pub const DEFAULT_PROJECT_PLATE_NAME: &str = "Plate 1";

/// Reads a project file, returning its objects in plate order.
pub fn open_project(path: &Path, settings: &Settings) -> Result<Vec<ProjectObject>, ProjectError> {
    let plate = Plate::open_project(path, settings.clone())?;
    objects_from_plate(&plate)
}

/// Reads a project file using this adapter's default plate settings.
///
/// A caller that has a profile passes its settings to [`open_project`]; this exists for
/// the paths that only need the geometry and placements (opening a file from a command
/// line before a profile is chosen). The settings affect the plate's *slicing* block,
/// not the objects, so nothing about the reopened geometry depends on them.
pub fn open_project_default(path: &Path) -> Result<Vec<ProjectObject>, ProjectError> {
    open_project(path, &Settings::new(0.45, 2))
}

/// Turns a plate's objects into the application's shape.
///
/// Geometry is stored in each object's own frame with the placement beside it, so a
/// reopened file keeps the transform a panel edits instead of coming back already
/// rotated, with a zero transform.
pub fn objects_from_plate(plate: &Plate) -> Result<Vec<ProjectObject>, ProjectError> {
    let mut objects = Vec::with_capacity(plate.len());
    for object in plate.objects() {
        let name = object.name().to_owned();
        let Some(mesh) = from_mesh(object.mesh()) else {
            return Err(ProjectError::Empty(format!(
                "'{name}' has no geometry in the file"
            )));
        };
        objects.push(ProjectObject {
            name,
            mesh,
            placement: placement_from_hfw(object.placement()),
            visible: object.enabled(),
            settings: settings_from_object(object),
        });
    }
    Ok(objects)
}

/// One object's own print recipe, out of the engine's object (D99).
///
/// The engine holds the settings as a whole [`Settings`] plus the set of keys that were
/// overridden, so the override list is rebuilt from the keys and `key_value` — the engine's own
/// inverse of `apply_key`, which is what keeps a value it wrote from coming back as text it
/// cannot read.
fn settings_from_object(object: &hfw_plate::PlateObject) -> ObjectSettings {
    let mut settings = ObjectSettings {
        layer_heights: object.layer_heights().to_vec(),
        paint: nextlayer_core::paint::Paint {
            support: object.paint().support.clone(),
            seam: object.paint().seam.clone(),
        },
        ..ObjectSettings::default()
    };
    if let Some(effective) = object.settings() {
        for key in object.overrides() {
            if let Ok(value) = effective.key_value(key) {
                settings.overrides.push((key.to_owned(), value));
            }
        }
    }
    for foreign in object.foreign_settings() {
        settings.foreign.push(ForeignSetting {
            key: foreign.key().to_owned(),
            value: foreign.value().to_owned(),
            reason: match foreign.reason() {
                hfw_plate::ForeignRefusal::UnknownName => ForeignReason::UnknownName,
                hfw_plate::ForeignRefusal::UnusableValue => ForeignReason::UnusableValue,
            },
        });
    }
    settings
}

/// HFW's transform as the application's placement: the inverse of
/// `slice::placement_to_hfw`, a field copy because both documents state the same order.
pub fn placement_from_hfw(transform: MeshTransform) -> Placement {
    Placement {
        translation_mm: glam::Vec3::new(
            transform.translation_mm[0] as f32,
            transform.translation_mm[1] as f32,
            transform.translation_mm[2] as f32,
        ),
        rotation_deg: glam::Vec3::new(
            transform.rotation_degrees[0] as f32,
            transform.rotation_degrees[1] as f32,
            transform.rotation_degrees[2] as f32,
        ),
        scale: glam::Vec3::new(
            transform.scale[0] as f32,
            transform.scale[1] as f32,
            transform.scale[2] as f32,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_model;
    use std::path::PathBuf;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
    }

    /// Plate settings for the round trip: the values do not matter to the file's
    /// geometry, only that a plate can be built.
    fn settings() -> Settings {
        Settings::new(0.45, 2)
    }

    fn scratch(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nextlayer-project-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("scratch dir");
        path
    }

    fn placed_document() -> Document {
        let mesh = load_model(fixtures().join("models/cube_20mm_binary.stl")).expect("cube");
        let mut document = Document::new();
        document.add_placed(
            "first.stl",
            mesh.clone(),
            Placement::translated(glam::Vec3::new(40.0, 60.0, 0.0)),
        );
        let second = document.add_placed(
            "second.stl",
            mesh,
            Placement {
                translation_mm: glam::Vec3::new(150.0, 150.0, 0.0),
                rotation_deg: glam::Vec3::new(0.0, 0.0, 45.0),
                scale: glam::Vec3::splat(1.5),
            },
        );
        document.select(Some(second));
        document
    }

    /// A document with two plates on different beds, which is the case D97 is about: a project
    /// saved on a 350 mm printer and reopened while a 120 mm profile is showing.
    fn two_plates_on_different_beds() -> Document {
        let mesh = load_model(fixtures().join("models/cube_20mm_binary.stl")).expect("cube");
        let mut document = Document::new();
        document.set_bed(Bed {
            width_mm: 350.0,
            depth_mm: 350.0,
            margin_mm: 2.0,
        });
        document.add_placed(
            "big.stl",
            mesh.clone(),
            Placement::translated(glam::Vec3::new(40.0, 60.0, 0.0)),
        );
        let second = document.add_plate();
        document.set_active_plate(second);
        document.set_bed(Bed {
            width_mm: 120.0,
            depth_mm: 120.0,
            margin_mm: 2.0,
        });
        document.add_placed(
            "small.stl",
            mesh,
            Placement::translated(glam::Vec3::new(20.0, 20.0, 0.0)),
        );
        document
    }

    #[test]
    fn every_plate_keeps_its_own_bed_across_save_and_reopen() {
        // D97. Before this the bed was not in the file at all, so a project saved on a 350 mm
        // printer reopened onto whatever bed the *current profile* had — 220 by default, and
        // every object sitting outside the plate it was laid out on.
        let dir = scratch("beds");
        let path = dir.join("beds.3mf");
        let document = two_plates_on_different_beds();
        save_document(&document, &settings(), &path, None).expect("save");

        // Reopened on a *different* profile: only the file can say what the beds were.
        let plates = match open_any(&path, &Settings::new(0.4, 3)).expect("open") {
            ProjectFile::Document(opened) => opened.plates,
            ProjectFile::Plate(_) => panic!("a container was read as a bare project"),
        };
        assert_eq!(plates.len(), 2);
        assert_eq!(plates[0].bed.map(|bed| bed.width_mm), Some(350.0));
        assert_eq!(plates[1].bed.map(|bed| bed.width_mm), Some(120.0));
        assert_eq!(plates[1].bed.map(|bed| bed.depth_mm), Some(120.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_parts_own_recipe_survives_save_and_reopen() {
        // D99. The engine's project format has stored per-object settings, layer heights and
        // kept foreign settings since its version 10/11; what was missing was this adapter and
        // the document in front of it. Here the three go in, come back out of the file, and
        // reach the engine's plate.
        let dir = scratch("object-settings");
        let path = dir.join("recipe.3mf");
        let mut document = Document::new();
        let mesh = load_model(fixtures().join("models/cube_20mm_binary.stl")).expect("cube");
        let id = document.add_placed(
            "recipe.stl",
            mesh.clone(),
            Placement::translated(glam::Vec3::new(60.0, 60.0, 0.0)),
        );
        assert!(document.set_object_setting(id, "walls", "5"));
        assert!(document.set_object_setting(id, "infill_density", "35%"));
        assert!(document.set_layer_heights(id, vec![(0.0, 0.2), (6.0, 0.3)]));
        let mut support = vec![0; mesh.triangle_count()];
        support[0] = 1;
        if support.len() > 2 {
            support[2] = 2;
        }
        assert!(document.set_object_paint(
            id,
            nextlayer_core::paint::PaintChannel::Support,
            support.clone()
        ));
        save_document(&document, &settings(), &path, None).expect("save");

        let plates = match open_any(&path, &settings()).expect("open") {
            ProjectFile::Document(opened) => opened.plates,
            ProjectFile::Plate(_) => panic!("a container was read as a bare project"),
        };
        let recipe = plates[0]
            .objects
            .iter()
            .find(|object| object.name == "recipe.stl")
            .expect("the object")
            .settings
            .clone();
        assert_eq!(recipe.value("walls"), Some("5"), "the wall count came back");
        assert_eq!(
            recipe.value("infill_density"),
            Some("35%"),
            "and so did the density, in the engine's spelling"
        );
        assert_eq!(recipe.layer_heights, vec![(0.0, 0.2), (6.0, 0.3)]);
        assert_eq!(
            recipe.paint.support, support,
            "the painted support facets came back"
        );

        // What another slicer wrote and this one cannot use, exactly as an import keeps it: it
        // is not applied, it goes into the engine's object, and the engine's own writer puts it
        // back in the file.
        let mut loaded: Vec<nextlayer_core::LoadedObject> = plates[0]
            .objects
            .iter()
            .map(|object| nextlayer_core::LoadedObject {
                name: object.name.clone(),
                mesh: object.mesh.clone(),
                placement: object.placement,
                visible: object.visible,
                settings: object.settings.clone(),
            })
            .collect();
        loaded[0]
            .settings
            .foreign
            .push(nextlayer_core::ForeignSetting {
                key: "some_other_slicer_key".to_owned(),
                value: "17".to_owned(),
                reason: nextlayer_core::ForeignReason::UnknownName,
            });
        let mut imported = Document::new();
        assert!(imported.load_plates(vec![nextlayer_core::LoadedPlate {
            name: plates[0].name.clone(),
            locked: plates[0].locked,
            bed: plates[0].bed,
            objects: loaded,
        }]));
        let kept = imported
            .objects()
            .first()
            .expect("the object")
            .settings
            .foreign
            .clone();
        assert_eq!(kept.len(), 1, "the document keeps it");

        // And all three reach the engine's plate, which is what a slice reads.
        let engine = crate::slice::plate_from_document(&imported, &settings())
            .expect("a plate")
            .expect("one object at least");
        let object = engine.objects().first().expect("the object");
        assert_eq!(
            object.overrides().count(),
            2,
            "the two settings are overrides"
        );
        assert_eq!(object.layer_heights(), &[(0.0, 0.2), (6.0, 0.3)]);
        assert_eq!(object.paint().support, support);
        assert_eq!(object.foreign_settings().len(), 1);
        assert!(
            object.overrides().all(|key| key != "some_other_slicer_key"),
            "a setting this engine refused is never applied"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_records_what_it_was_set_up_to_print_on() {
        // D101, Qt's `print_setup { printer, process, filament }`. Names, not values: the values
        // are the presets, which are the user's.
        let dir = scratch("setup");
        let path = dir.join("setup.3mf");
        let mut document = Document::new();
        let mesh = load_model(fixtures().join("models/cube_20mm_binary.stl")).expect("cube");
        document.add_placed(
            "part.stl",
            mesh,
            Placement::translated(glam::Vec3::new(60.0, 60.0, 0.0)),
        );
        let setup = PrintSetup {
            printer: "Voron 2.4 350".to_owned(),
            process: "0.24 Quality".to_owned(),
            filament: "ASA".to_owned(),
        };
        save_document(&document, &settings(), &path, Some(&setup)).expect("save");
        let opened = match open_any(&path, &settings()).expect("open") {
            ProjectFile::Document(opened) => opened,
            ProjectFile::Plate(_) => panic!("a container was read as a bare project"),
        };
        let read = opened.setup.expect("the file names its setup");
        assert_eq!(read, setup);
        assert_eq!(read.description(), "Voron 2.4 350 · 0.24 Quality · ASA");

        // A file written without one — this application before D101, or a bare HFW project —
        // reads back `None`, never an invented name.
        let bare = dir.join("bare.3mf");
        save_document(&document, &settings(), &bare, None).expect("save");
        let opened = match open_any(&bare, &settings()).expect("open") {
            ProjectFile::Document(opened) => opened,
            ProjectFile::Plate(_) => panic!("a container was read as a bare project"),
        };
        assert!(opened.setup.is_none(), "no setup was written, none is read");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_2_manifest_still_opens_without_a_setup() {
        // The version guard has to let the two older shapes through: 1 (no beds) and 2 (beds, no
        // setup). This writes a version 2 file by hand, the way the previous build did.
        let dir = scratch("manifest-v2");
        let path = dir.join("v2.3mf");
        let mut document = Document::new();
        let mesh = load_model(fixtures().join("models/cube_20mm_binary.stl")).expect("cube");
        document.add_placed(
            "part.stl",
            mesh,
            Placement::translated(glam::Vec3::new(60.0, 60.0, 0.0)),
        );
        let full = dir.join("full.3mf");
        save_document(&document, &settings(), &full, None).expect("save");

        // Rebuild the archive with `version: 2`, which is what the previous build wrote.
        let source = std::fs::read(&full).expect("read");
        let mut archive =
            zip::ZipArchive::new(std::io::Cursor::new(source.clone())).expect("archive");
        let mut payload = Vec::new();
        {
            use std::io::Read;
            let mut entry = archive.by_name("plate-1.3mf").expect("plate");
            entry.read_to_end(&mut payload).expect("payload");
        }
        drop(archive);
        let v2 = br#"{"version":2,"active":0,"plates":[{"name":"Plate 1","locked":false}]}"#;
        let file = std::fs::File::create(&path).expect("create");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("meta.json", options).expect("meta");
        {
            use std::io::Write;
            writer.write_all(v2).expect("meta bytes");
            writer.start_file("plate-1.3mf", options).expect("plate");
            writer.write_all(&payload).expect("plate bytes");
        }
        writer.finish().expect("finish");

        let opened = match open_any(&path, &settings()).expect("a version 2 file opens") {
            ProjectFile::Document(opened) => opened,
            ProjectFile::Plate(_) => panic!("a container was read as a bare project"),
        };
        assert_eq!(opened.plates.len(), 1);
        assert!(opened.setup.is_none(), "version 2 never recorded one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hidden_object_survives_save_and_reopen_and_is_not_printed() {
        // D98. Qt's project writer *drops* an invisible object (`projectObjects` skips it); HFW's
        // format keeps it with `enabled = false`, and its slicer leaves a disabled object out of
        // the job — so hiding a part here is reversible and the print is still right.
        let dir = scratch("hidden");
        let path = dir.join("hidden.3mf");
        let mut document = Document::new();
        let mesh = load_model(fixtures().join("models/cube_20mm_binary.stl")).expect("cube");
        let id = document.add_placed(
            "hidden.stl",
            mesh.clone(),
            Placement::translated(glam::Vec3::new(40.0, 60.0, 0.0)),
        );
        document.add_placed(
            "shown.stl",
            mesh,
            Placement::translated(glam::Vec3::new(90.0, 60.0, 0.0)),
        );
        assert!(document.set_visible(id, false));
        save_document(&document, &settings(), &path, None).expect("save");

        let plates = match open_any(&path, &settings()).expect("open") {
            ProjectFile::Document(opened) => opened.plates,
            ProjectFile::Plate(_) => panic!("a container was read as a bare project"),
        };
        assert_eq!(plates[0].objects.len(), 2, "both objects are in the file");
        let hidden = plates[0]
            .objects
            .iter()
            .find(|object| object.name == "hidden.stl")
            .expect("the hidden object");
        assert!(!hidden.visible, "it comes back hidden");
        assert!(
            plates[0]
                .objects
                .iter()
                .filter(|object| object.visible)
                .count()
                == 1
        );

        // The engine's own plate carries the flag, so the job skips it.
        let engine = crate::slice::plate_from_document(&document, &settings())
            .expect("a plate")
            .expect("one object at least");
        let enabled: Vec<bool> = engine
            .objects()
            .iter()
            .map(|object| object.enabled())
            .collect();
        assert_eq!(enabled, vec![false, true]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_1_manifest_still_opens_and_has_no_bed_to_offer() {
        // Files written before D97 have no `bed` in their manifest. They must open, and they must
        // say "the file does not know" rather than invent a size: the caller falls back to the
        // printer profile, which is what those files were written from.
        use std::io::{Read, Write};

        let dir = scratch("v1");
        let path = dir.join("v1.3mf");
        let document = two_plates_on_different_beds();
        save_document(&document, &settings(), &path, None).expect("save");

        // Rewrite the manifest as version 1 wrote it: no bed, version 1, same plates.
        let file = std::fs::File::open(&path).expect("open the archive");
        let mut archive = zip::ZipArchive::new(file).expect("zip");
        let mut payload = Vec::new();
        {
            let mut member = archive.by_name("plate-1.3mf").expect("payload");
            member.read_to_end(&mut payload).expect("read");
        }
        let v1 = br#"{"version":1,"active":0,"plates":[{"name":"Plate 1","locked":false}]}"#;
        let out = std::fs::File::create(&path).expect("rewrite");
        let mut writer = zip::ZipWriter::new(out);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("meta.json", options).expect("meta");
        writer.write_all(v1).expect("meta bytes");
        writer.start_file("plate-1.3mf", options).expect("plate");
        writer.write_all(&payload).expect("plate bytes");
        writer.finish().expect("finish");

        let plates = match open_any(&path, &settings()).expect("a version 1 file opens") {
            ProjectFile::Document(opened) => opened.plates,
            ProjectFile::Plate(_) => panic!("a container was read as a bare project"),
        };
        assert_eq!(plates.len(), 1);
        assert!(plates[0].bed.is_none(), "the file never recorded a bed");
        assert_eq!(plates[0].objects.len(), 1, "the objects are still there");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_manifest_from_the_future_is_refused_by_version() {
        // The version is not decoration: a file this build cannot fully read should say so
        // instead of opening halfway.
        use std::io::Write;

        let dir = scratch("future");
        let path = dir.join("future.3mf");
        let document = placed_document();
        save_document(&document, &settings(), &path, None).expect("save");

        let file = std::fs::File::create(&path).expect("rewrite");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("meta.json", options).expect("meta");
        writer
            .write_all(br#"{"version":99,"active":0,"plates":[]}"#)
            .expect("meta bytes");
        writer.finish().expect("finish");

        let Err(error) = open_any(&path, &settings()) else {
            panic!("a file written by a newer version must not open");
        };
        let message = error.to_string();
        assert!(message.contains("version 99"), "{message}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_project_reopens_with_the_same_objects_and_placements() {
        let dir = scratch("round-trip");
        let path = dir.join("plate.3mf");
        let document = placed_document();

        let saved = save_project(&document, &settings(), &path).expect("save");
        assert_eq!(saved, 2);
        assert!(path.exists(), "no file was written");

        let objects = open_project(&path, &settings()).expect("open");
        assert_eq!(objects.len(), 2, "object count changed");
        for (before, after) in document.objects().iter().zip(&objects) {
            assert_eq!(after.name, before.name, "name changed");
            assert_eq!(
                after.mesh.triangle_count(),
                before.mesh.triangle_count(),
                "geometry changed for {}",
                before.name
            );
            assert!(
                (after.placement.translation_mm - before.placement.translation_mm).length() < 1e-3,
                "placement changed for {}: {:?} vs {:?}",
                before.name,
                after.placement.translation_mm,
                before.placement.translation_mm
            );
            for axis in 0..3 {
                assert!(
                    (after.placement.rotation_deg[axis] - before.placement.rotation_deg[axis])
                        .abs()
                        < 1e-3,
                    "rotation changed on axis {axis}"
                );
                assert!(
                    (after.placement.scale[axis] - before.placement.scale[axis]).abs() < 1e-3,
                    "scale changed on axis {axis}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_plate_is_not_written() {
        let dir = scratch("empty");
        let path = dir.join("nothing.3mf");
        let error =
            save_project(&Document::new(), &settings(), &path).expect_err("nothing to save");
        assert!(error.to_string().contains("empty"), "error was {error}");
        assert!(!path.exists(), "an empty project was written anyway");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_something_that_is_not_a_project_says_so() {
        let dir = scratch("not-a-project");
        let path = dir.join("model.stl");
        std::fs::write(&path, "solid x\nendsolid x\n").unwrap();
        let error = open_project(&path, &settings()).expect_err("not a project");
        let message = error.to_string();
        assert!(
            message.contains("3MF") || message.contains("ZIP") || message.contains("model"),
            "unhelpful message: {message}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hfws_own_project_fixture_opens() {
        // A file this application did not write: HFW's own project fixture, which is
        // what the Qt NextLayer saves.
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/plate-overrides.3mf");
        let objects = open_project(&path, &settings()).expect("HFW's project should open");
        assert!(!objects.is_empty(), "no objects in the fixture");
        assert!(
            objects
                .iter()
                .all(|object| object.mesh.triangle_count() > 0),
            "an object came back without geometry"
        );
    }
}
