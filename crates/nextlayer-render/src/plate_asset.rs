// SPDX-License-Identifier: AGPL-3.0-or-later
//! The plate's artwork: a bed picture the renderer paints onto the plate's top face.
//!
//! The Qt application gets this from the printer profile: `assets/bed/voron24_350_bed.png` in
//! its own repository is a photograph-like image of the PEI sheet with the grid, the
//! manufacturer's logo and the plate's name already printed into it. That file is licensed
//! with that application (AGPL), so it is **not** copied into this repository. Instead the
//! renderer looks for one in a place the owner controls:
//!
//! ```text
//! $NEXTLAYER_BED_DIR, if set
//! otherwise ~/.local/share/nextlayer-rust/bed/
//! ```
//!
//! Any `*.png` there is used, preferring a name containing `bed`. With no file the plate is
//! drawn flat with the generated line grid, which is what every earlier screenshot shows.
//!
//! Why a directory rather than a bundled asset: the artwork belongs to the printer, not to the
//! application. A Voron's bed picture is Voron's; a Prusa's is Prusa's. Making it a runtime
//! input means the repository carries no third-party image and the owner can drop in the
//! picture for each machine.

use std::path::{Path, PathBuf};

/// RGBA8 pixels, rows top to bottom, plus the size the GPU needs.
#[derive(Clone, Debug, PartialEq)]
pub struct PlateTexture {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl PlateTexture {
    /// A 1x1 opaque white image. The renderer binds this when there is no artwork, so the
    /// shader's texture binding is always valid and the branch on [`crate::scene::NO_UV`]
    /// decides which surfaces sample it.
    pub fn white() -> Self {
        Self {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        }
    }

    /// Decodes a PNG of any colour type into RGBA8.
    pub fn from_png(bytes: &[u8]) -> Result<Self, String> {
        let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|error| format!("not a readable PNG: {error}"))?;
        let rgba = decoded.to_rgba8();
        let (width, height) = (rgba.width(), rgba.height());
        if width == 0 || height == 0 {
            return Err("the image has no pixels".to_string());
        }
        Ok(Self {
            width,
            height,
            rgba: rgba.into_raw(),
        })
    }

    /// Bytes of GPU texture memory this image needs, for the documentation and tests.
    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }
}

/// Where the artwork is looked for.
///
/// Public so the documentation, the tests and a status message can name the same place the
/// renderer reads.
pub fn bed_asset_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NEXTLAYER_BED_DIR").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".local/share/nextlayer-rust/bed")
}

/// The image file that would be used, if the directory holds one.
///
/// Prefers a name containing `bed`, then the first `*.png` in name order, so a directory with
/// one file (the common case) behaves predictably and a directory with several does not depend
/// on the filesystem's ordering.
pub fn bed_asset_path(dir: &Path) -> Option<PathBuf> {
    let mut pngs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
        })
        .collect();
    pngs.sort();
    let preferred = pngs
        .iter()
        .find(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| stem.to_ascii_lowercase().contains("bed"))
        })
        .cloned();
    preferred.or_else(|| pngs.into_iter().next())
}

/// The printer's own plate mesh, if the bed directory holds one.
///
/// Qt loads a `bed_model` mesh from the printer profile and draws it as the plate
/// (`Viewport.qml:850-880`). The file belongs to the printer, so it is read from the same
/// directory as the bed picture and never committed (D188).
pub fn plate_mesh_path(dir: &Path) -> Option<PathBuf> {
    let mut stls: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("stl"))
        })
        .collect();
    stls.sort();
    let preferred = stls
        .iter()
        .find(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| stem.to_ascii_lowercase().contains("plate"))
        })
        .cloned();
    preferred.or_else(|| stls.into_iter().next())
}
/// Reads the artwork, if there is any. Never an error: a missing or broken image is a plate
/// drawn flat, not a failed application.
/// The printer's plate mesh, decoded, if the bed directory holds one.
///
/// Never an error: a missing or unreadable mesh is the generated slab, not a failed window.
pub fn load_plate_mesh() -> Option<nextlayer_core::ModelMesh> {
    let path = plate_mesh_path(&bed_asset_dir())?;
    nextlayer_hfw::load_model(path).ok()
}
pub fn load_plate_texture() -> Option<PlateTexture> {
    let path = bed_asset_path(&bed_asset_dir())?;
    let bytes = std::fs::read(&path).ok()?;
    PlateTexture::from_png(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2x2 PNG, encoded here so the test needs no fixture file.
    fn tiny_png() -> Vec<u8> {
        let mut bytes = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut bytes);
        image::ImageEncoder::write_image(
            encoder,
            &[
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
            2,
            2,
            image::ExtendedColorType::Rgba8,
        )
        .expect("encode");
        bytes
    }

    #[test]
    fn a_png_decodes_to_the_pixels_it_was_encoded_from() {
        let texture = PlateTexture::from_png(&tiny_png()).expect("decode");
        assert_eq!((texture.width, texture.height), (2, 2));
        assert_eq!(texture.byte_len(), 16);
        assert_eq!(&texture.rgba[0..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn a_file_that_is_not_a_png_is_reported_rather_than_panicking() {
        let error = PlateTexture::from_png(b"this is text, not an image").err();
        assert!(error.is_some(), "a bad file must be an error");
    }

    #[test]
    fn the_loader_prefers_a_name_that_says_bed() {
        let dir = std::env::temp_dir().join(format!("nl-bed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        for name in ["aaa.png", "voron24_350_bed.png"] {
            std::fs::write(dir.join(name), tiny_png()).expect("write");
        }
        let chosen = bed_asset_path(&dir).expect("a png");
        assert_eq!(chosen.file_name().unwrap(), "voron24_350_bed.png");
        let texture =
            PlateTexture::from_png(&std::fs::read(&chosen).expect("read")).expect("decode");
        assert_eq!((texture.width, texture.height), (2, 2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_directory_has_no_artwork() {
        let dir = std::env::temp_dir().join(format!("nl-bed-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        assert!(bed_asset_path(&dir).is_none());
        assert!(bed_asset_path(&dir.join("missing")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
