// SPDX-License-Identifier: AGPL-3.0-or-later
//! The recently opened list on the Home screen (D144, D145).
//!
//! Qt's `HomeView` reads `root.recentFiles`: name, whether it is a project or a model, the path
//! and **when** it was opened (`HomeView.qml:226-330`). Each row draws an icon — `folder_special`
//! for a project, `deployed_code` for a model — not a thumbnail. This is that list's storage — one
//! entry per line, `path<TAB>unix-seconds`, newest first, deduplicated by path, written the moment
//! a file opens.
//!
//! One line per entry rather than JSON: the contents are a path and a number, and a format that
//! cannot fail to parse cannot leave the list unreadable after a crash mid-write. A line written by
//! an older build has no tab and simply carries no time.
//!
//! The stamp is **relative** ("3h ago") rather than Qt's absolute "2026-12-09 11:34". An absolute
//! stamp needs the local time zone, and this application has no time-zone source it can trust; a
//! relative one is exact without one. The difference is recorded in D145.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// One file that has been opened, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// Seconds since the Unix epoch, or `None` for an entry written before times were kept.
    pub at: Option<u64>,
}

impl Entry {
    /// The name a Home row leads with: the file's own name.
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }

    /// Whether this is a saved project rather than a model, which is what the row's second column
    /// says (`model · /path` against `project · /path`).
    pub fn is_project(&self) -> bool {
        nextlayer_hfw::project::is_container(&self.path)
    }

    /// `project` or `model`, Qt's own words.
    pub fn kind(&self) -> &'static str {
        if self.is_project() {
            "project"
        } else {
            "model"
        }
    }

    /// The row glyph: Qt's `HomeView` draws `folder_special` for a project and
    /// `deployed_code` for a model (`HomeView.qml:254-259`).
    pub fn icon(&self) -> &'static str {
        recent_icon(self.is_project())
    }

    /// The row's second line: a project says only "project"; a model says
    /// "model  ·  /path" with Qt's two spaces around the dot (`HomeView.qml:279`).
    pub fn subtitle(&self) -> String {
        recent_subtitle(self.kind(), &self.path)
    }
}

fn recent_icon(project: bool) -> &'static str {
    if project {
        "folder_special"
    } else {
        "deployed_code"
    }
}

fn recent_subtitle(kind: &str, path: &Path) -> String {
    if kind == "project" {
        "project".to_string()
    } else {
        format!("{kind}  ·  {}", path.display())
    }
}

/// Paths recently opened, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recents {
    entries: Vec<Entry>,
}

impl Recents {
    /// Reads the list, or an empty one when the file is missing or unreadable.
    ///
    /// A missing list is not an error worth a dialog: it is a convenience, and an application that
    /// will not start because a cache file is absent would be a worse one.
    pub fn load() -> Self {
        Self::from_file(&recents_path())
    }

    /// The same, from a named file — what the tests use, so they never touch the real one.
    pub fn from_file(path: &Path) -> Self {
        let Ok(body) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self {
            entries: body
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|line| match line.split_once('\t') {
                    Some((path, time)) => Entry {
                        path: PathBuf::from(path),
                        at: time.trim().parse::<u64>().ok(),
                    },
                    None => Entry {
                        path: PathBuf::from(line),
                        at: None,
                    },
                })
                .take(RECENT_LIMIT)
                .collect(),
        }
    }

    /// Puts a path at the front, stamped now, removes any earlier copy of it, and trims the tail.
    pub fn record(&mut self, path: &Path) {
        self.push_entry(Entry {
            path: path.to_path_buf(),
            at: Some(now()),
        });
    }

    /// The same, with the time given: what the tests use, so a stamp is checkable.
    pub fn push_entry(&mut self, entry: Entry) {
        self.entries.retain(|existing| existing.path != entry.path);
        self.entries.insert(0, entry);
        self.entries.truncate(RECENT_LIMIT);
    }

    /// Drops one path, as a row's close button does. Returns whether it was there.
    pub fn forget(&mut self, path: &Path) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.path != path);
        self.entries.len() != before
    }

    /// Forgets everything, as "Clear all" does.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The list, newest first.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// True when nothing has been opened yet, which is what the empty state says.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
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
            .entries
            .iter()
            .map(|entry| match entry.at {
                Some(at) => format!("{}\t{at}", entry.path.display()),
                None => entry.path.display().to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        body.push('\n');
        std::fs::write(path, body)
    }
}

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// `at` as a person reads it: "just now", "12m ago", "3h ago", "2d ago".
///
/// Absolute time is Qt's (`2026-12-09 11:34`); a relative stamp needs no time zone and cannot be
/// wrong by the offset of one. A clock that went backwards is reported as "just now" rather than as
/// a negative age.
pub fn stamp(at: Option<u64>, now: u64) -> String {
    let Some(at) = at else {
        return String::new();
    };
    let seconds = now.saturating_sub(at);
    match seconds {
        0..=59 => "just now".to_string(),
        60..=3_599 => format!("{}m ago", seconds / 60),
        3_600..=86_399 => format!("{}h ago", seconds / 3_600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written() -> PathBuf {
        std::env::temp_dir().join(format!(
            "nextlayer-recent-{}-{}.txt",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|time| time.as_nanos())
                .unwrap_or(0)
        ))
    }

    fn at(path: &str, when: u64) -> Entry {
        Entry {
            path: PathBuf::from(path),
            at: Some(when),
        }
    }

    #[test]
    fn the_newest_file_is_first_and_an_old_entry_moves_up() {
        let mut recents = Recents::default();
        recents.push_entry(at("/models/a.stl", 10));
        recents.push_entry(at("/models/b.stl", 20));
        recents.push_entry(at("/models/a.stl", 30));
        assert_eq!(
            recents.entries(),
            [at("/models/a.stl", 30), at("/models/b.stl", 20)],
            "opening a again must not leave two copies of it, and it moves to the front"
        );
    }

    #[test]
    fn the_list_stops_at_its_limit() {
        let mut recents = Recents::default();
        for index in 0..(RECENT_LIMIT + 4) {
            recents.push_entry(at(&format!("/models/{index}.stl"), index as u64));
        }
        assert_eq!(recents.entries().len(), RECENT_LIMIT);
        assert_eq!(recents.entries()[0].path, PathBuf::from("/models/11.stl"));
    }

    #[test]
    fn a_saved_list_comes_back_with_its_times_and_a_missing_one_is_empty() {
        let path = written();
        let mut recents = Recents::default();
        recents.push_entry(at("/models/a.stl", 1_700_000_000));
        recents.push_entry(Entry {
            path: PathBuf::from("/models/old.stl"),
            at: None,
        });
        recents.save_to(&path).expect("the list is written");
        assert_eq!(Recents::from_file(&path), recents, "times survive the file");

        let _ = std::fs::remove_file(&path);
        assert_eq!(Recents::from_file(&path), Recents::default());
    }

    #[test]
    fn a_stamp_reads_as_an_age() {
        let now = 1_700_000_000u64;
        assert_eq!(stamp(Some(now - 5), now), "just now");
        assert_eq!(stamp(Some(now - 12 * 60), now), "12m ago");
        assert_eq!(stamp(Some(now - 3 * 3_600), now), "3h ago");
        assert_eq!(stamp(Some(now - 2 * 86_400), now), "2d ago");
        assert_eq!(
            stamp(Some(now + 500), now),
            "just now",
            "a clock that went back"
        );
        assert_eq!(stamp(None, now), "", "an entry from before times were kept");
    }

    #[test]
    fn a_row_says_whether_it_is_a_project_or_a_model() {
        assert_eq!(at("/models/a.stl", 0).kind(), "model");
        assert!(!at("/models/a.stl", 0).is_project());
        assert_eq!(at("/models/a.stl", 0).name(), "a.stl");
    }

    #[test]
    fn clearing_forgets_everything() {
        let mut recents = Recents::default();
        recents.push_entry(at("/models/a.stl", 1));
        recents.clear();
        assert!(recents.is_empty());
        assert_eq!(recents.entries(), []);
    }

    #[test]
    fn forgetting_one_file_leaves_the_rest_in_order() {
        let mut recents = Recents::default();
        recents.push_entry(at("/models/a.stl", 10));
        recents.push_entry(at("/models/b.stl", 20));
        recents.push_entry(at("/models/c.stl", 30));
        assert!(recents.forget(Path::new("/models/b.stl")));
        assert_eq!(
            recents.entries(),
            [at("/models/c.stl", 30), at("/models/a.stl", 10)]
        );
        assert!(!recents.forget(Path::new("/models/b.stl")));
    }

    #[test]
    fn a_row_picks_qt_s_icon_and_second_line() {
        assert_eq!(recent_icon(true), "folder_special");
        assert_eq!(recent_icon(false), "deployed_code");
        assert_eq!(
            recent_subtitle("project", Path::new("/p/a.nextproj")),
            "project"
        );
        assert_eq!(
            recent_subtitle("model", Path::new("/p/a.stl")),
            "model  ·  /p/a.stl"
        );
        assert_eq!(at("/models/a.stl", 0).icon(), "deployed_code");
        assert_eq!(at("/models/a.stl", 0).subtitle(), "model  ·  /models/a.stl");
    }
}
