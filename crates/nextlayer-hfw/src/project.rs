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
