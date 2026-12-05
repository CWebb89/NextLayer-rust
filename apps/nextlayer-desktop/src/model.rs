//! Loading a model file.
//!
//! The import itself is HFW's job (`nextlayer-hfw` wraps it). This module only
//! decides what the object is called and turns an engine error into a message the
//! status bar can show. The document assigns the id and records the add.

use std::path::Path;

use nextlayer_core::ModelMesh;
use nextlayer_hfw::load_model;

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
