// SPDX-License-Identifier: AGPL-3.0-or-later
//! Opening a file: a model (STL/3MF/OBJ) or a saved project.
//!
//! Both go through `nextlayer-hfw`. A project is preferred for `.3mf` because HFW's
//! project format is a 3MF archive; a plain 3MF mesh fails that read and is imported as
//! a model instead, so one command line opens either.

use std::path::Path;

use nextlayer_core::ModelMesh;
use nextlayer_hfw::load_model;
use nextlayer_hfw::project::{ProjectFile, ProjectObject, open_any_default};

/// What a file turned out to be.
pub enum Opened {
    /// One mesh, placed by the application on the plate.
    Model { name: String, mesh: ModelMesh },
    /// A saved plate: objects with the placements they were saved with.
    Project(Vec<ProjectObject>),
    /// A saved document: every plate, with its name and its lock (D82), and what it was set up
    /// to print on (D101).
    Document(nextlayer_hfw::project::OpenedProject),
}

/// Name to show for a path: the file name, or the whole path if it has none.
pub fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Loads a model through HFW and returns its display name and mesh.
pub fn load(path: impl AsRef<Path>) -> Result<(String, ModelMesh), String> {
    let path = path.as_ref();
    let mesh = load_model(path).map_err(|error| error.to_string())?;
    Ok((display_name(path), mesh))
}

/// Opens a model or a project, deciding by what HFW can read.
pub fn open(path: impl AsRef<Path>) -> Result<Opened, String> {
    let path = path.as_ref();
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("3mf"))
    {
        // This application's container first, then bare HFW projects: both are `.3mf` zips,
        // and only the manifest tells them apart.
        match open_any_default(path) {
            Ok(ProjectFile::Document(opened)) if !opened.plates.is_empty() => {
                return Ok(Opened::Document(opened));
            }
            Ok(ProjectFile::Plate(objects)) if !objects.is_empty() => {
                return Ok(Opened::Project(objects));
            }
            // Falling through is deliberate: a plain 3MF is a mesh, not a broken
            // project, and the importer below is the right reader for it.
            _ => {}
        }
    }
    let (name, mesh) = load(path)?;
    Ok(Opened::Model { name, mesh })
}
