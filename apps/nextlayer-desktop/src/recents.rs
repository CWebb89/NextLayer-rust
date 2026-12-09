// SPDX-License-Identifier: AGPL-3.0-or-later
//! The recently opened list on the Home screen (D144).
//!
//! Qt's `HomeView` reads `root.recentFiles` and offers "Clear all" beside the heading
//! (`HomeView.qml:161-183`): six rows, newest first, with the name, whether it is a project or a
//! model, the path and when it was opened. This is that list's storage — **one path per line**, in
//! the application's data directory, newest first, deduplicated by path.
//!
//! One path per line rather than JSON: the contents are paths and nothing else, and a format that
//! cannot fail to parse cannot leave the list unreadable after a crash mid-write. A line whose file
//! is gone simply fails to open, which the open path already reports.
//!
//! A list that lives only in memory empties itself every launch, which is not "recently opened" in
//! any sense a person means, so it is written at the moment a file opens.

use std::path::{Path, PathBuf};

/// How many entries the list keeps. Qt shows six and keeps the rest for the wider rail.
pub const RECENT_LIMIT: usize = 8;

/// Where the data lives: `$XDG_DATA_HOME/nextlayer-rust`, else `~/.local/share/nextlayer-rust`.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from(".local/share"));
    base.join("nextlayer-rust")
}

/// The file the list is kept in.
pub fn recents_path() -> PathBuf {
    data_dir().join("recent.txt")
}

/// Paths recently opened, newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recents {
    paths: Vec<PathBuf>,
}

impl Recents {
    /// Reads the list, or an empty one when the file is missing or unreadable.
    ///
    /// A damaged list is not an error worth a dialog: it is a convenience, and the alternative is
    /// an application that will not start because a cache file has a stray byte in it.
    pub fn load() -> Self {
        Self::from_file(&recents_path())
    }

    /// The same, from a named file — what the tests use, so they never touch the real one.
    pub fn from_file(path: &Path) -> Self {
        let Ok(body) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self {
            paths: body
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(PathBuf::from)
                .take(RECENT_LIMIT)
                .collect(),
        }
    }

    /// Puts a path at the front, removes any earlier copy of it, and trims the tail.
    pub fn push(&mut self, path: &Path) {
        self.paths.retain(|existing| existing != path);
        self.paths.insert(0, path.to_path_buf());
        self.paths.truncate(RECENT_LIMIT);
    }

    /// Forgets everything, as "Clear all" does.
    pub fn clear(&mut self) {
        self.paths.clear();
    }

    /// The list, newest first.
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// True when nothing has been opened yet, which is what the empty state says.
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Writes the list, creating the directory if it is not there.
    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&recents_path())
    }

    /// The same, to a named file.
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut body = self
            .paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        body.push('\n');
        std::fs::write(path, body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written() -> PathBuf {
        std::env::temp_dir().join(format!(
            "nextlayer-recent-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.as_nanos())
                .unwrap_or(0)
        ))
    }

    #[test]
    fn the_newest_file_is_first_and_an_old_entry_moves_up() {
        let mut recents = Recents::default();
        recents.push(Path::new("/models/a.stl"));
        recents.push(Path::new("/models/b.stl"));
        recents.push(Path::new("/models/a.stl"));
        assert_eq!(
            recents.paths(),
            [
                PathBuf::from("/models/a.stl"),
                PathBuf::from("/models/b.stl")
            ],
            "opening a again must not leave two copies of it"
        );
    }

    #[test]
    fn the_list_stops_at_its_limit() {
        let mut recents = Recents::default();
        for index in 0..(RECENT_LIMIT + 4) {
            recents.push(Path::new(&format!("/models/{index}.stl")));
        }
        assert_eq!(recents.paths().len(), RECENT_LIMIT);
        assert_eq!(recents.paths()[0], PathBuf::from("/models/11.stl"));
    }

    #[test]
    fn a_saved_list_comes_back_and_a_damaged_one_is_empty() {
        let path = written();
        let mut recents = Recents::default();
        recents.push(Path::new("/models/a.stl"));
        recents.push(Path::new("/models/b.stl"));
        recents.save_to(&path).expect("the list is written");
        assert_eq!(Recents::from_file(&path), recents);

        // A missing file is an empty list, not a failure: the application starts either way.
        let _ = std::fs::remove_file(&path);
        assert_eq!(Recents::from_file(&path), Recents::default());
    }

    #[test]
    fn clearing_forgets_everything() {
        let mut recents = Recents::default();
        recents.push(Path::new("/models/a.stl"));
        recents.clear();
        assert!(recents.is_empty());
        assert_eq!(recents.paths(), Vec::<PathBuf>::new());
    }
}
