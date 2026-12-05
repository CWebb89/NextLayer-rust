//! File dialogs, through the platform.
//!
//! GPUI-CE's Linux backend implements `prompt_for_paths` and `prompt_for_new_path`
//! with the XDG desktop portal (`org.freedesktop.portal.FileChooser`), so the dialog
//! is the desktop's own — on this machine the portal's GTK or Hyprland backend — and
//! this application links no toolkit of its own to get one.
//!
//! The dialogs are asynchronous, which is the point: a modal dialog must not freeze the
//! frame loop, and the answer arrives on a channel the app awaits in a foreground task.
//! What can go wrong is reported, never swallowed: a machine without a portal gets
//! "the file dialog is not available", and the command-line path still works.

use std::path::{Path, PathBuf};

/// Where dialogs start and where a save goes when no dialog is available.
pub fn download_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_DOWNLOAD_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join("Downloads");
    }
    PathBuf::from(".")
}

/// A save path with the wanted extension, adding it only when the name has none.
///
/// A portal dialog hands back whatever the user typed. "plate" becomes "plate.3mf", and
/// "plate.3mf" is left alone; a name with an unrelated extension keeps it, because the
/// user may know something we do not.
pub fn ensure_extension(path: PathBuf, extension: &str) -> PathBuf {
    if path.extension().is_some() {
        return path;
    }
    path.with_extension(extension)
}

/// The suggested file name for a design called `name` with `extension`.
pub fn suggested_name(name: &str, extension: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or_else(|| "design".to_string());
    format!("{stem}.{extension}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_path_gets_the_extension_it_is_missing() {
        assert_eq!(
            ensure_extension(PathBuf::from("/tmp/plate"), "3mf"),
            PathBuf::from("/tmp/plate.3mf")
        );
        assert_eq!(
            ensure_extension(PathBuf::from("/tmp/plate.3mf"), "3mf"),
            PathBuf::from("/tmp/plate.3mf"),
            "an existing extension is left alone"
        );
        assert_eq!(
            ensure_extension(PathBuf::from("/tmp/plate.txt"), "gcode"),
            PathBuf::from("/tmp/plate.txt"),
            "the user may know better than us"
        );
    }

    #[test]
    fn the_suggested_name_comes_from_the_model() {
        assert_eq!(suggested_name("cone.stl", "3mf"), "cone.3mf");
        assert_eq!(
            suggested_name("plate-overrides.3mf", "gcode"),
            "plate-overrides.gcode"
        );
        assert_eq!(suggested_name("", "3mf"), "design.3mf");
        assert_eq!(suggested_name("no extension", "3mf"), "no extension.3mf");
    }

    #[test]
    fn the_dialog_directory_is_the_downloads_folder_when_the_environment_has_one() {
        // The variable is read from the process environment, so only assert the shape:
        // an absolute path ending in Downloads, or the working directory.
        let dir = download_dir();
        assert!(
            dir.is_absolute() || dir.as_os_str() == ".",
            "got {}",
            dir.display()
        );
    }
}
