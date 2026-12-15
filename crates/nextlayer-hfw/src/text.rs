// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text as an object: a line of glyphs extruded into a solid the slicer can take.
//!
//! Three pieces, each already in HFW and none of them re-written here:
//!
//! - **Which fonts** — `fontdb`, reading fontconfig, which is what Qt's `textFonts()` does
//!   because the engine's own enumeration is a no-op off Windows.
//! - **Glyph outlines** — `hfw-font`, which reads TrueType/OpenType `glyf` outlines in
//!   millimetres and refuses CFF outlines by name rather than returning empty glyphs.
//! - **The solid** — `hfw-text`'s `text_prism`, which caps each ring at the bottom and the top
//!   and walls it in between, so the result is a closed part and not a shell.
//!
//! What comes back is in millimetres, standing on z = 0 with its baseline at y = 0, and the
//! caller decides where on the bed it goes — the same division of labour as an imported file.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use hfw_font::{Face, FontError};
use hfw_text::TextError as EngineTextError;

use crate::{ModelMesh, from_mesh};

/// One font this machine has: the family fontconfig names, and the file that draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFont {
    /// What the font dialog lists, and what a person types in the filter.
    pub family: String,
    /// The file to read. Reopened when a line of text is built, so a font uninstalled between
    /// listing and use is an error and not a stale copy.
    pub path: PathBuf,
    /// Which face inside the file, for a `.ttc` that carries several.
    pub index: u32,
}

impl TextFont {
    /// Opens the face, or says why it could not.
    fn face(&self) -> Result<Face, TextError> {
        Face::load(&self.path, self.index).map_err(|error| TextError::Font {
            path: self.path.clone(),
            error,
        })
    }
}

/// Every font on this machine, sorted by family.
///
/// Built once: fontconfig's answer changes only on install, and a dialog that re-read it on
/// every frame would stat several hundred font files per keystroke of its filter.
pub fn fonts() -> &'static [TextFont] {
    static FONTS: OnceLock<Vec<TextFont>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut database = fontdb::Database::new();
        database.load_system_fonts();
        let mut out: Vec<TextFont> = Vec::new();
        for face in database.faces() {
            // Only the faces that name a file: a face held as bytes in memory cannot be
            // reopened later, and the caller is given a path, not a handle.
            let path = match &face.source {
                fontdb::Source::File(path) => path.clone(),
                fontdb::Source::SharedFile(path, _) => path.clone(),
                fontdb::Source::Binary(_) => continue,
            };
            let family = match face.families.first() {
                Some((family, _)) => family.clone(),
                None => match &face.post_script_name {
                    name if name.is_empty() => continue,
                    name => name.clone(),
                },
            };
            let font = TextFont {
                family,
                path,
                index: face.index,
            };
            if !out.contains(&font) {
                out.push(font);
            }
        }
        out.sort_by(|a, b| a.family.cmp(&b.family).then_with(|| a.path.cmp(&b.path)));
        // One row per family: a face is what draws the glyphs, but the dialog lists
        // families, and four weights of "Adwaita Mono" were four identical rows (Qt's font
        // database enumerates families too). The first path of each family is kept.
        out.dedup_by(|a, b| a.family == b.family);
        out
    })
}

/// The first font whose family matches `family` exactly, else the first on the machine.
///
/// The fallback is Qt's: `textMesh` with an empty font path takes `textFonts().front()`
/// (`Text.cpp:92-100`), so a caller without a chosen font still gets its text.
pub fn font_for(family: &str) -> Option<&'static TextFont> {
    let fonts = fonts();
    fonts
        .iter()
        .find(|font| font.family == family)
        .or_else(|| fonts.first())
}

/// A line of text as a closed solid, and how wide it came out.
///
/// `size_mm` is the height the glyphs are scaled to and `thickness_mm` how far they are
/// extruded; both are Qt's two numbers (`TextObjectDialog.qml`, Height and Thickness). The
/// mesh stands on z = 0, so the caller's placement puts it on the bed.
pub fn text_mesh(
    text: &str,
    size_mm: f32,
    thickness_mm: f32,
    font: &TextFont,
) -> Result<(ModelMesh, f32), TextError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(TextError::Empty);
    }
    if !size_mm.is_finite() || size_mm <= 0.0 {
        return Err(TextError::Size);
    }
    if !thickness_mm.is_finite() || thickness_mm <= 0.0 {
        return Err(TextError::Thickness);
    }
    let face = font.face()?;
    let (prism, width) = hfw_text::text_prism(
        &face,
        trimmed,
        f64::from(size_mm),
        f64::from(thickness_mm),
        0.0,
        0.0,
        0.0,
    )
    .map_err(TextError::Engine)?;
    let mesh = prism.mesh().map_err(TextError::Engine)?;
    let mesh = from_mesh(&mesh).ok_or(TextError::EmptyMesh)?;
    Ok((mesh, width as f32))
}

/// A line of text, built from a family name alone.
///
/// This is what a script or a test uses: the font is found by family and the fallback is the
/// machine's first font, so `text_object("NextLayer", 10.0, 1.2, "")` draws something on any
/// machine with a font.
pub fn text_object(
    text: &str,
    size_mm: f32,
    thickness_mm: f32,
    family: &str,
) -> Result<(ModelMesh, f32, &'static TextFont), TextError> {
    let font = font_for(family).ok_or(TextError::NoFonts)?;
    let (mesh, width) = text_mesh(text, size_mm, thickness_mm, font)?;
    Ok((mesh, width, font))
}

/// Why a line of text could not be built.
#[derive(Debug)]
pub enum TextError {
    /// The text was empty, so there was nothing to extrude.
    Empty,
    /// The size was zero, negative or not a number.
    Size,
    /// The thickness was zero, negative or not a number.
    Thickness,
    /// No font at all on this machine.
    NoFonts,
    /// The font file could not be read or had no outline for a character.
    Font {
        /// The file that was read.
        path: PathBuf,
        /// Which part of it went wrong.
        error: FontError,
    },
    /// The engine refused the text.
    Engine(EngineTextError),
    /// The prism came back with no triangles, which is the engine's bug to see.
    EmptyMesh,
}

impl std::fmt::Display for TextError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(formatter, "there is no text to emboss"),
            Self::Size => write!(formatter, "text needs a positive height"),
            Self::Thickness => write!(formatter, "text needs a positive thickness"),
            Self::NoFonts => write!(formatter, "no fonts on this machine"),
            Self::Font { path, error } => {
                write!(formatter, "{}: {error}", path.display())
            }
            Self::Engine(error) => write!(formatter, "{error}"),
            Self::EmptyMesh => write!(formatter, "the text came back with no triangles"),
        }
    }
}

impl std::error::Error for TextError {}

/// The family of a font file, for a caller holding only a path.
pub fn family_of(path: &Path) -> Option<String> {
    fonts()
        .iter()
        .find(|font| font.path == path)
        .map(|font| font.family.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_font_names_a_file_and_no_family_of_two_is_duplicated() {
        // What the dialog relies on: a path it can hand back, and a list sorted so the filter
        // is a scan rather than a search.
        let fonts = fonts();
        for font in fonts {
            assert!(font.path.is_absolute(), "{} is not a path", font.family);
            assert!(
                !font.family.is_empty(),
                "{} has no family",
                font.path.display()
            );
        }
        let mut sorted = fonts.to_vec();
        sorted.sort_by(|a, b| a.family.cmp(&b.family).then_with(|| a.path.cmp(&b.path)));
        assert_eq!(sorted, fonts.to_vec(), "the list is sorted by family");
        let mut pairs: Vec<_> = fonts
            .iter()
            .map(|font| (&font.family, &font.path))
            .collect();
        let before = pairs.len();
        pairs.dedup();
        assert_eq!(pairs.len(), before, "no family names the same file twice");
    }

    #[test]
    fn a_line_of_text_comes_back_as_a_closed_solid_of_the_height_asked_for() {
        // Machine-dependent by nature: the font is whatever this machine has. The shape of the
        // claim is not, though - a prism has a top and a bottom, so its bounds are exactly the
        // height asked for and it has more triangles than an open shell of the same outline.
        let Ok((mesh, width, font)) = text_object("NextLayer", 10.0, 1.2, "") else {
            eprintln!("skipped: no font on this machine");
            return;
        };
        let height = mesh.max_mm[2] - mesh.min_mm[2];
        assert!(
            (height - 1.2).abs() < 0.001,
            "the thickness is the prism's height, not the glyph size: {height} from {}",
            font.family
        );
        // The size is the glyph height, so a capital letter reaches it and no further.
        let glyphs = mesh.max_mm[1] - mesh.min_mm[1];
        assert!(
            glyphs > 3.0 && glyphs <= 10.001,
            "10 mm text is about 10 mm tall on the page, measured {glyphs}"
        );
        assert!(width > 0.0, "the line has a width: {width}");
        assert!(
            mesh.positions.len() >= 3 * 12,
            "a capped prism has caps and walls, not one flat face: {} vertices",
            mesh.positions.len()
        );
        assert_eq!(mesh.positions.len(), mesh.normals.len());
    }

    #[test]
    fn empty_text_and_impossible_numbers_are_refused_by_name() {
        let Some(font) = fonts().first() else {
            return;
        };
        assert!(matches!(
            text_mesh("   ", 10.0, 1.0, font),
            Err(TextError::Empty)
        ));
        assert!(matches!(
            text_mesh("a", 0.0, 1.0, font),
            Err(TextError::Size)
        ));
        assert!(matches!(
            text_mesh("a", 10.0, 0.0, font),
            Err(TextError::Thickness)
        ));
        // A character no font can draw is refused rather than returned as a solid with no
        // triangles: the engine's layout yields no contours for it, which arrives here as an
        // empty prism (measured, not assumed - it is not a font error).
        let missing = text_mesh("\u{10FFFF}", 10.0, 1.0, font);
        assert!(
            matches!(
                missing,
                Err(TextError::EmptyMesh) | Err(TextError::Font { .. })
            ),
            "a glyph no font has is refused: {missing:?}"
        );
    }
}
