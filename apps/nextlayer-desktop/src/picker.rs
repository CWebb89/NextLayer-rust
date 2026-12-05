// SPDX-License-Identifier: AGPL-3.0-or-later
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

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Where dialogs start and where a save goes when there is no dialog.
///
/// Guessing `~/Downloads` is wrong on a machine whose user dirs say `~/downloads` — and
/// wrong is not harmless: a save then fails with "No such file or directory" naming a
/// folder the user never had. So the order is the standard one:
///
/// 1. `$XDG_DOWNLOAD_DIR`, if the environment sets it;
/// 2. `XDG_DOWNLOAD_DIR` from `~/.config/user-dirs.dirs`, which is where the desktop
///    records it (`XDG_DOWNLOAD_DIR="$HOME/downloads"` here);
/// 3. `~/Downloads` or `~/downloads`, whichever actually exists;
/// 4. the home directory itself, which at least exists.
///
/// Every candidate is resolved to a real directory: a save that cannot work is worse
/// than a save in a surprising place.
pub fn download_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let user_dirs = std::fs::read_to_string(
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.clone().map(|home| home.join(".config")))
            .unwrap_or_else(|| PathBuf::from(".config"))
            .join("user-dirs.dirs"),
    )
    .ok();
    download_dir_from(
        std::env::var_os("XDG_DOWNLOAD_DIR"),
        user_dirs.as_deref(),
        home,
    )
}

/// The decision [`download_dir`] makes, with its inputs passed in so it can be tested.
fn download_dir_from(
    explicit: Option<OsString>,
    user_dirs: Option<&str>,
    home: Option<PathBuf>,
) -> PathBuf {
    if let Some(dir) = explicit {
        let dir = PathBuf::from(dir);
        if dir.is_dir() {
            return dir;
        }
    }
    if let Some(dir) = user_dirs
        .and_then(|text| user_dir(text, "XDG_DOWNLOAD_DIR", home.as_deref()))
        .filter(|dir| dir.is_dir())
    {
        return dir;
    }
    if let Some(home) = home {
        for name in ["Downloads", "downloads"] {
            let candidate = home.join(name);
            if candidate.is_dir() {
                return candidate;
            }
        }
        return home;
    }
    PathBuf::from(".")
}

/// One `KEY="$HOME/relative"` or `KEY="/absolute"` line out of a user-dirs file.
///
/// The format is the one `xdg-user-dirs-update` writes: a key, an equals sign, and a
/// quoted path that may start with `$HOME`. Comments and other keys are ignored.
pub fn user_dir(text: &str, key: &str, home: Option<&Path>) -> Option<PathBuf> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() != key {
            continue;
        }
        let value = value.trim().trim_matches('"');
        if value.is_empty() {
            continue;
        }
        if let Some(rest) = value.strip_prefix("$HOME") {
            let rest = rest.trim_start_matches('/');
            let home = home?;
            return Some(if rest.is_empty() {
                home.to_path_buf()
            } else {
                home.join(rest)
            });
        }
        return Some(PathBuf::from(value));
    }
    None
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
    fn a_user_dirs_line_is_read_the_way_xdg_writes_it() {
        // A home directory that is not this machine's: the test is about how the line is
        // read, and a tracked file must not name somebody's `/home/<user>` (WP-01, F-02).
        let home = Path::new("/tmp/someone");
        let text = "# written by xdg-user-dirs-update\n\
                    XDG_DESKTOP_DIR=\"$HOME/\"\n\
                    XDG_DOWNLOAD_DIR=\"$HOME/downloads\"\n\
                    XDG_PICTURES_DIR=\"$HOME/pictures\"\n";
        assert_eq!(
            user_dir(text, "XDG_DOWNLOAD_DIR", Some(home)),
            Some(home.join("downloads"))
        );
        assert_eq!(
            user_dir(text, "XDG_DESKTOP_DIR", Some(home)),
            Some(home.to_path_buf()),
            "a trailing slash after $HOME is the home directory itself"
        );
        assert_eq!(
            user_dir(
                "XDG_DOWNLOAD_DIR=\"/mnt/disk/dl\"",
                "XDG_DOWNLOAD_DIR",
                Some(home)
            ),
            Some(PathBuf::from("/mnt/disk/dl")),
            "an absolute path is used as written"
        );
        assert_eq!(
            user_dir("XDG_DOWNLOAD_DIR=$HOME/dl", "XDG_DOWNLOAD_DIR", Some(home)),
            Some(home.join("dl")),
            "unquoted values are tolerated"
        );
        assert_eq!(user_dir(text, "XDG_NOPE_DIR", Some(home)), None);
        assert_eq!(
            user_dir("XDG_DOWNLOAD_DIR=\"\"", "XDG_DOWNLOAD_DIR", Some(home)),
            None
        );
    }

    #[test]
    fn the_download_directory_is_chosen_by_what_actually_exists() {
        let home = std::env::temp_dir().join(format!("nextlayer-home-{}", std::process::id()));
        let lowercase = home.join("downloads");
        std::fs::create_dir_all(&lowercase).unwrap();

        // No env, no user-dirs file: the lower-case folder is the one that exists, and
        // guessing the capitalised name would produce a path that cannot be written.
        assert_eq!(
            download_dir_from(None, None, Some(home.clone())),
            lowercase,
            "the directory has to be one that exists"
        );

        // The user-dirs file wins over the guess, and knows the real name.
        let text = "XDG_DOWNLOAD_DIR=\"$HOME/downloads\"";
        assert_eq!(
            download_dir_from(None, Some(text), Some(home.clone())),
            lowercase
        );

        // A user-dirs entry pointing somewhere that does not exist falls back, rather
        // than handing back a folder nobody can write to.
        let missing = "XDG_DOWNLOAD_DIR=\"$HOME/nope\"";
        assert_eq!(
            download_dir_from(None, Some(missing), Some(home.clone())),
            lowercase
        );

        // With nothing at all, home itself.
        let bare = home.join("bare");
        std::fs::create_dir_all(&bare).unwrap();
        assert_eq!(download_dir_from(None, None, Some(bare.clone())), bare);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn this_machines_download_directory_is_a_real_directory() {
        // The bug that produced "could not write ~/Downloads/…: No such file or
        // directory": we guessed the capitalised name. Whatever this machine calls
        // it, the answer has to be a directory that exists.
        let dir = download_dir();
        assert!(
            dir.is_dir(),
            "download_dir() returned {}, which is not a directory",
            dir.display()
        );
    }
}
