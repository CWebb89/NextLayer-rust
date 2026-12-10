// SPDX-License-Identifier: AGPL-3.0-or-later
//! The product mark, coloured by the theme that is on screen.

use std::sync::{Arc, Mutex, OnceLock};

use gpui::{ImageSource, RenderImage};

use crate::theme::Palette;

/// The mask the window draws: the owner's artwork with its background taken out (D183).
///
/// Embedded rather than loaded from disk. A clone, a package and a test all have the bytes the
/// tool measured, and a missing file cannot turn the header's mark into a blank square.
const MASK: &[u8] = include_bytes!("../assets/brand/next-layer-mark.png");

/// The box the header draws the mark in, in pixels.
///
/// Qt draws it at `Type.iconStandalone * 2` — 44 px — beside a 22 px heading (`Header.qml:49-55`).
/// This header is the same 56 px tall, so the same 44 px box is used and the artwork is fitted into
/// it: the mask is wider than it is tall, so the height binds and the widths follow.
pub const MARK_BOX: f32 = 44.0;

/// The decoded mask: width, height, and one alpha byte per pixel.
struct Mask {
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}

/// The mask, decoded once for the life of the process.
fn mask() -> &'static Mask {
    static MASK_IMAGE: OnceLock<Mask> = OnceLock::new();
    MASK_IMAGE.get_or_init(|| match image::load_from_memory(MASK) {
        Ok(image) => {
            let rgba = image.to_rgba8();
            let (width, height) = rgba.dimensions();
            Mask {
                width,
                height,
                alpha: rgba.pixels().map(|pixel| pixel[3]).collect(),
            }
        }
        Err(error) => {
            // A decode failure cannot be recovered from when the header draws, and must not be
            // silent: the startup line reports it through `available`.
            eprintln!("brand: the embedded mark did not decode: {error}");
            Mask {
                width: 1,
                height: 1,
                alpha: vec![0],
            }
        }
    })
}

/// Whether the embedded mark decoded, for the startup line.
pub fn available() -> bool {
    let mask = mask();
    mask.width > 1 && mask.height > 1
}

/// The mark, tinted with the palette's accent, as an image the header can draw.
///
/// The mask's alpha is the artwork's own luminance and the colour is the accent: the mark is one
/// ink, the way a logotype is, and which ink is the theme's decision. Under `Scheme::Matugen` that
/// accent comes from the wallpaper's palette, so the mark follows the desktop (D183).
///
/// The tinted image is cached per accent colour. A theme change therefore costs one image, and a
/// repaint — which happens at the frame rate — costs nothing.
pub fn mark(palette: &Palette) -> ImageSource {
    static TINTED: OnceLock<Mutex<std::collections::HashMap<u32, Arc<RenderImage>>>> =
        OnceLock::new();
    let cache = TINTED.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    {
        let cache = cache.lock().expect("the brand cache is never poisoned");
        if let Some(image) = cache.get(&palette.primary) {
            return ImageSource::Render(image.clone());
        }
    }
    let mask = mask();
    let red = ((palette.primary >> 16) & 0xff) as u8;
    let green = ((palette.primary >> 8) & 0xff) as u8;
    let blue = (palette.primary & 0xff) as u8;
    let mut rgba = Vec::with_capacity((mask.width * mask.height * 4) as usize);
    for level in mask.alpha.iter() {
        // One ink, shaded by the artwork's own anti-aliasing: a soft edge is a lower alpha, not a
        // paler colour, which is what keeps the strokes crisp on any background.
        //
        // **BGRA, not RGBA.** GPUI's `RenderImage` takes its bytes in BGRA order - the crate's own
        // test paints `#38BDF8` and expects `[F8, BD, 38, FF]` - and a buffer written the other way
        // round draws a peach mark blue. The first capture of this header taught that (D183).
        rgba.extend_from_slice(&[blue, green, red, *level]);
    }
    let buffer =
        image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(mask.width, mask.height, rgba)
            .expect("the mask is exactly width * height * 4 bytes, and it was built here");
    // The wrapper the printer's page uses for a frame too: an `image` buffer in a `RenderImage`.
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
    cache
        .lock()
        .expect("the brand cache is never poisoned")
        .insert(palette.primary, image.clone());
    ImageSource::Render(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_mark_decodes_and_has_the_artists_proportions() {
        // The tool crops to the artwork and scales its long edge to 128 px; the source's art box
        // is 1031x713, so the mark is 128x89. A wrong size here means the wrong file was shipped.
        let mask = mask();
        assert!(available(), "the embedded mark did not decode");
        assert_eq!((mask.width, mask.height), (128, 89));
        // And it is a drawing, not a filled rectangle: the art covers about a third of its box.
        let covered = mask.alpha.iter().filter(|level| **level > 0).count();
        let share = covered as f64 / (mask.width * mask.height) as f64;
        assert!(
            (0.2..0.5).contains(&share),
            "the mask covers {:.0}% of its box",
            share * 100.0
        );
    }

    #[test]
    fn the_mark_is_one_ink_in_bgra_so_the_accent_is_the_colour_that_draws() {
        // The point of a mask: every pixel carries the accent's colour and the artwork's own
        // alpha, so the same bytes draw in Catppuccin and in the owner's matugen palette.
        let palette = crate::theme::Scheme::Catppuccin.palette();
        let ImageSource::Render(image) = mark(&palette) else {
            panic!("the mark is a rendered image");
        };
        let again = match mark(&palette) {
            ImageSource::Render(again) => again,
            _ => panic!("rendered"),
        };
        assert!(
            std::ptr::eq(Arc::as_ptr(&image), Arc::as_ptr(&again)),
            "the second call reuses the tinted image"
        );
        // And the bytes are BGRA: GPUI reads [B, G, R, A], so the accent's blue channel comes
        // first. Writing RGBA drew a peach mark blue, which a capture caught (D183).
        let bytes = image.as_bytes(0).expect("the image has one frame");
        let red = ((palette.primary >> 16) & 0xff) as u8;
        let green = ((palette.primary >> 8) & 0xff) as u8;
        let blue = (palette.primary & 0xff) as u8;
        for pixel in bytes.as_chunks::<4>().0 {
            assert_eq!(
                pixel[..3],
                [blue, green, red],
                "a pixel is the accent in BGRA"
            );
        }
        assert!(
            bytes.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 255),
            "the artwork's solid strokes are opaque"
        );
    }
}
