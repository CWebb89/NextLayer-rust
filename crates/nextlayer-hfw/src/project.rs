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
use nextlayer_core::{Document, ModelMesh, Placement};

use crate::from_mesh;
use crate::slice::{SliceError, plate_from_document};

/// One object read back from a project file.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectObject {
    pub name: String,
    pub mesh: ModelMesh,
    pub placement: Placement,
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

/// One plate inside a project file: what it is called, whether it is read-only, and what is
/// on it.
#[derive(Clone, Debug)]
pub struct ProjectPlate {
    pub name: String,
    pub locked: bool,
    pub objects: Vec<ProjectObject>,
}

/// The archive's own manifest: the plate list, and which plate was in front.
#[derive(serde::Serialize, serde::Deserialize)]
struct Manifest {
    version: u32,
    active: usize,
    plates: Vec<ManifestPlate>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ManifestPlate {
    name: String,
    locked: bool,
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
) -> Result<usize, ProjectError> {
    let mut manifest = Manifest {
        version: 1,
        active: document.active_plate_index(),
        plates: Vec::with_capacity(document.plates().len()),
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
            });
            payloads.push(None);
            continue;
        };
        objects += hfw_plate.len();
        manifest.plates.push(ManifestPlate {
            name: plate.name().to_owned(),
            locked: plate.locked(),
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
pub fn open_document(path: &Path, settings: &Settings) -> Result<Vec<ProjectPlate>, ProjectError> {
    use std::io::Read;
    let file = std::fs::File::open(path)
        .map_err(|error| ProjectError::Empty(format!("{}: {error}", path.display())))?;
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        // Not a zip: a bare HFW project, which is what every save before D82 was.
        let plate = Plate::open_project(path, settings.clone())?;
        return Ok(vec![ProjectPlate {
            name: DEFAULT_PROJECT_PLATE_NAME.to_string(),
            locked: false,
            objects: objects_from_plate(&plate)?,
        }]);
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
            objects,
        });
    }
    if plates.is_empty() {
        return Err(ProjectError::Empty(
            "the project holds no plates".to_string(),
        ));
    }
    Ok(plates)
}

/// What a project file turned out to be.
pub enum ProjectFile {
    /// This application's container: several plates, with their names and locks.
    Document(Vec<ProjectPlate>),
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
        });
    }
    Ok(objects)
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
