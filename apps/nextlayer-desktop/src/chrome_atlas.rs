// SPDX-License-Identifier: AGPL-3.0-or-later
//! The plate's chrome as **pictures**: each button with its pill and border, the plate's name on
//! its strip, the number badge — rasterised into one atlas the renderer lays flat on the plate.
//!
//! Why a picture and not a 2D label: the Qt application draws this furniture as a quad inside
//! the bed plane, textured with the item that would otherwise sit in the 2D overlay
//! (`components/BedQuad.qml`, and `plateChrome` in `views/Viewport.qml`). A quad in the plane
//! foreshortens with the plate and is *hidden by a model standing in front of it*; a label drawn
//! over the scene is neither, which is why ours read as stickers standing up on the bed (D93).
//!
//! **The pill and its glyph are one picture**, as Qt's are (`actionContent`: a `Rectangle` and an
//! `Icon` in the same item, rendered into one texture). That is not tidiness — it is the fix for a
//! bug: drawn as two decals a tenth of a millimetre apart, the pill won or lost the depth test
//! against its own glyph depending on how far away it was, so the glyphs vanished as the camera
//! turned (D94). One picture cannot fight itself, and it brings Qt's border and disabled fill
//! along with it.
//!
//! The glyphs come from the same two fonts the 2D labels used — the interface face for text,
//! `Material Symbols Outlined` for the icons — so the shapes are the ones the Qt application
//! shows. GPUI has no way to render an element into a texture, but its text system will hand
//! back a glyph's coverage mask, and that is what this module assembles.

use gpui::{
    Font, FontWeight, GlyphRenderMode, Point, PreparedRasterStyle, RasterizedGlyphFormat,
    RenderGlyphParams, TextRun, Window, font, px,
};
use nextlayer_render::PlateTexture;

use crate::icons::ICON_FAMILY;

/// Pixels a chrome picture is drawn at, before it is wrapped onto its quad.
///
/// Qt lays its items out at 100 units and renders them at three times that; the quad on a
/// 350 mm bed is 28 mm across, so 96 px per item is ~3.4 px/mm, sharp at any zoom the viewport
/// offers without a texture per zoom level.
const BLOCK_HEIGHT: u32 = 96;

/// The widest block, in pixels: a plate name is as wide as its text, and a very long name is
/// clamped rather than folded into a second row.
const MAX_BLOCK_WIDTH: u32 = 960;

/// Transparent margin between two blocks, so linear filtering cannot sample a neighbour.
const GUTTER: u32 = 2;

/// Qt's `radius: 16` of a 100-unit button, as a fraction of the picture's shorter side.
pub const BUTTON_RADIUS: f32 = 0.16;

/// Qt's `radius: 16` with `anchors.margins: 3`: the pill is inset by 3 units of 100.
pub const BUTTON_INSET: f32 = 0.03;

/// Qt's `border.width: 1`, in units of 100 — and 4 for the ring round the lock of a locked plate.
#[cfg_attr(not(test), allow(dead_code))]
pub const BORDER_UNITS: f32 = 1.0;

/// The ring a locked plate's lock gets, in the same units.
pub const LOCKED_BORDER_UNITS: f32 = 4.0;

/// One picture in the atlas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    /// Where it samples: `[u0, v0, u1, v1]`, with `v0` the picture's **top** row.
    pub uv: [f32; 4],
    /// Width over height of the picture, so a caller sizes its quad without stretching it.
    pub aspect: f32,
}

/// What the chrome needs a picture of, with the colours it is painted in.
///
/// Colours are straight `0xRRGGBBAA`; the atlas stores them premultiplied, and the renderer
/// draws it over the plate with premultiplied alpha.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A plate's name: its strip, with the caption laid on it.
    ///
    /// The strip's aspect comes from the text's own measurement (Qt does the same through a
    /// hidden `Text`), so the glyphs are never stretched by the quad they are drawn onto.
    Name {
        text: String,
        bold: bool,
        aspect: f32,
        strip: u32,
        ink: u32,
    },
    /// A plate's number in its badge: Qt fills the active plate's badge with the accent.
    Number {
        text: String,
        fill: u32,
        border: u32,
        units: f32,
        ink: u32,
    },
    /// One of the plate's buttons: the pill, its border and the glyph on it.
    Button {
        ligature: String,
        fill: u32,
        border: u32,
        units: f32,
        ink: u32,
    },
    /// A plain rounded rectangle in white, for the caller to tint: the hover fill.
    Rounded,
}

/// Pixels of the atlas that carry any ink.
///
/// The app prints this once when the pictures are rebuilt: a text system that rasterises
/// nothing would otherwise show up as an empty plate rather than as an error.
pub fn inked_pixels(atlas: &ChromeAtlas) -> usize {
    atlas
        .image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 0)
        .count()
}

/// The chrome's pictures, in the order they were asked for, plus the image they live in.
#[derive(Clone, Debug)]
pub struct ChromeAtlas {
    pub image: PlateTexture,
    blocks: Vec<Block>,
}

impl ChromeAtlas {
    /// The picture asked for at `index`, in the order [`build`] was given its items.
    pub fn block(&self, index: usize) -> Option<Block> {
        self.blocks.get(index).copied()
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }
}

/// The widest strip a name may claim, width over height.
///
/// A very long name is drawn at this shape rather than at its own, and the quad the caller asks
/// for must take **this** value too: a quad wider than its picture stretches the letters, which
/// is the one thing the measured aspect exists to prevent.
pub fn clamp_strip(strip: f32) -> f32 {
    strip.clamp(0.5, MAX_BLOCK_WIDTH as f32 / BLOCK_HEIGHT as f32)
}

/// Width over height of `text` in the interface face, at a reference size.
///
/// Used to size a plate's name strip: the strip is `1.3 x` the text's aspect, Qt's own figure,
/// which leaves the caption some air around it.
pub fn text_aspect(window: &Window, text: &str, bold: bool) -> f32 {
    let font = interface_font(bold);
    let line = window
        .text_system()
        .layout_line(text, px(REFERENCE_SIZE), &[run(text, font)]);
    if line.width <= px(0.0) || line.ascent + line.descent <= px(0.0) {
        // An empty name still needs a strip: one that is at least a glyph wide.
        return 1.0;
    }
    let height = line.ascent + line.descent;
    (line.width / height).max(0.1)
}

/// The size text is measured at when its aspect is wanted. Any size works — the ratio does not
/// depend on it — and this one keeps the cache entries few.
const REFERENCE_SIZE: f32 = 32.0;

/// Rasterises `items` into one atlas. `None` when nothing could be drawn at all (no text system,
/// no glyphs): the caller then keeps its 2D labels rather than losing the chrome entirely.
pub fn build(window: &Window, items: &[Item]) -> Option<ChromeAtlas> {
    let mut images = Vec::with_capacity(items.len());
    for item in items {
        images.push(render_item(window, item)?);
    }
    pack(images)
}

/// One block's pixels, before packing: premultiplied linear-ish `f32` RGBA, so a caption drawn
/// over a strip composites the way Qt composites a `Text` over a `Rectangle`.
struct Pixels {
    width: u32,
    height: u32,
    rgba: Vec<[f32; 4]>,
}

impl Pixels {
    fn blank(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgba: vec![[0.0; 4]; (width * height) as usize],
        }
    }

    /// Source-over, premultiplied: one colour at one coverage onto one pixel.
    fn blend(&mut self, x: i32, y: i32, colour: [f32; 4], coverage: f32) {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return;
        }
        let source = (coverage * colour[3]).clamp(0.0, 1.0);
        if source <= 0.0 {
            return;
        }
        let at = (y as u32 * self.width + x as u32) as usize;
        let destination = self.rgba[at];
        let keep = 1.0 - source;
        self.rgba[at] = [
            colour[0] * source + destination[0] * keep,
            colour[1] * source + destination[1] * keep,
            colour[2] * source + destination[2] * keep,
            source + destination[3] * keep,
        ];
    }

    /// A rounded rectangle, or the ring between one and its inset copy.
    ///
    /// The edge is anti-aliased analytically from the rectangle's signed distance, so a border
    /// one unit of a 100-unit picture wide (Qt's `border.width: 1`) comes out even at 96 px.
    fn rounded_rect(&mut self, inset: f32, radius: f32, stroke: f32, colour: [f32; 4]) {
        let (w, h) = (self.width as f32, self.height as f32);
        let (x0, y0) = (inset, inset);
        let (x1, y1) = (w - inset, h - inset);
        for y in 0..self.height {
            for x in 0..self.width {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let outer = rounded_coverage(px, py, x0, y0, x1, y1, radius);
                let coverage = if stroke > 0.0 {
                    // The ring: covered outside the inner copy, which is inset by the stroke.
                    let inner = rounded_coverage(
                        px,
                        py,
                        x0 + stroke,
                        y0 + stroke,
                        x1 - stroke,
                        y1 - stroke,
                        (radius - stroke).max(0.0),
                    );
                    (outer - inner).max(0.0)
                } else {
                    outer
                };
                self.blend(x as i32, y as i32, colour, coverage);
            }
        }
    }
}

/// Anti-aliased coverage of the rounded rectangle `(x0, y0)…(x1, y1)` at one pixel centre.
fn rounded_coverage(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) -> f32 {
    let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let (half_x, half_y) = ((x1 - x0) * 0.5, (y1 - y0) * 0.5);
    if half_x <= 0.0 || half_y <= 0.0 {
        return 0.0;
    }
    let radius = radius.min(half_x).min(half_y);
    let qx = (x - cx).abs() - (half_x - radius);
    let qy = (y - cy).abs() - (half_y - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let distance = outside + qx.max(qy).min(0.0) - radius;
    (0.5 - distance).clamp(0.0, 1.0)
}

fn interface_font(bold: bool) -> Font {
    Font {
        weight: if bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        ..Font::default()
    }
}

fn run(text: &str, font: Font) -> TextRun {
    TextRun {
        len: text.len(),
        font,
        // White ink: the atlas is painted in colour here, and the run's colour is not used.
        color: gpui::white(),
        background_color: None,
        underline: None,
        strikethrough: None,
        letter_spacing: None,
    }
}

/// One colour as the four floats a [`Pixels::blend`] wants.
///
/// Colours spell their alpha: `0xRRGGBBAA`. A six-digit colour is a straight alpha channel and
/// nothing else — reading one as `0xRRGGBBAA` shifts every channel one byte along and paints the
/// ink cyan, which is exactly what happened the first time this was written (D94).
fn floats(colour: u32) -> [f32; 4] {
    let channel = |shift: u32| {
        let value = ((colour >> shift) & 0xff) as f32 / 255.0;
        // Linear, because that is the space the picture is composited in and the space the GPU
        // blends in: a premultiplied byte in an sRGB texture would be decoded as though the
        // *result* were a colour of its own, and a translucent fill would come out too bright.
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    [
        channel(24),
        channel(16),
        channel(8),
        (colour & 0xff) as f32 / 255.0,
    ]
}

/// Back to the sRGB the texture stores, from the linear the picture was composited in.
fn to_srgb(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// What is painted behind the ink: a rounded shape, its fill, and an optional ring inside its
/// outline — Qt's `Rectangle { color, border.width, border.color, radius }`.
struct Pill {
    inset: f32,
    radius: f32,
    fill: u32,
    ring: Option<(u32, f32)>,
}

fn render_item(window: &Window, item: &Item) -> Option<Pixels> {
    let height = BLOCK_HEIGHT;
    let (width, pill, ink, text_size, (text, font, align)) = match item {
        Item::Name {
            text,
            bold,
            aspect,
            strip,
            ink,
        } => {
            let width =
                ((height as f32 * clamp_strip(*aspect)).round() as u32).clamp(1, MAX_BLOCK_WIDTH);
            // A caption is laid on its strip at 72% of the strip's height, as Qt's is.
            let pill = Pill {
                inset: 0.0,
                radius: 0.18,
                fill: *strip,
                ring: None,
            };
            (
                width,
                Some(pill),
                *ink,
                height as f32 * 0.72,
                (text.clone(), interface_font(*bold), Align::Left),
            )
        }
        Item::Number {
            text,
            fill,
            border,
            units,
            ink,
        } => (
            height,
            Some(Pill {
                inset: 0.0,
                radius: 0.5,
                fill: *fill,
                ring: (*units > 0.0).then_some((*border, *units)),
            }),
            *ink,
            height as f32 * 0.62,
            (text.clone(), interface_font(true), Align::Center),
        ),
        Item::Button {
            ligature,
            fill,
            border,
            units,
            ink,
        } => (
            height,
            Some(Pill {
                inset: BUTTON_INSET,
                radius: BUTTON_RADIUS,
                fill: *fill,
                ring: (*units > 0.0).then_some((*border, *units)),
            }),
            *ink,
            height as f32 * 0.66,
            (ligature.clone(), font(ICON_FAMILY), Align::Center),
        ),
        Item::Rounded => (
            height,
            Some(Pill {
                inset: BUTTON_INSET,
                radius: BUTTON_RADIUS,
                fill: 0xffff_ffff,
                ring: None,
            }),
            0,
            0.0,
            (String::new(), interface_font(false), Align::Center),
        ),
    };

    let mut pixels = Pixels::blank(width, height);
    if let Some(pill) = pill {
        // One unit of 100 is a fraction of the shorter side, as Qt's 100-unit box is square.
        let short = width.min(height) as f32;
        let (inset, radius) = (pill.inset * short, pill.radius * short);
        // The fill first, then the ring *inside* the same outline, which is what a Qt
        // `Rectangle` with a border is.
        pixels.rounded_rect(inset, radius, 0.0, floats(pill.fill));
        if let Some((colour, units)) = pill.ring {
            pixels.rounded_rect(inset, radius, units / 100.0 * short, floats(colour));
        }
    }

    if text.is_empty() {
        return Some(pixels);
    }
    let size = text_size;

    let text_system = window.text_system();
    let line = text_system.layout_line(&text, px(size), &[run(&text, font)]);

    // Every glyph is rasterised first, because where the block's ink *is* decides where it
    // goes: an icon is centred on its ink, not on a line box whose ascent Material Symbols
    // reports as nearly twice its size.
    let raster_style = PreparedRasterStyle::independent(GlyphRenderMode::Grayscale);
    let mut rasters = Vec::new();
    let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for fragment in &line.paint_fragments {
        for glyph in fragment.glyphs.iter() {
            let params = RenderGlyphParams {
                font_id: fragment.font_id,
                glyph_id: glyph.id,
                font_size: fragment.font_size,
                subpixel_variant: Point::default(),
                scale_factor: 1.0,
                raster_style,
            };
            let Ok(raster) = text_system.rasterize_glyph(&params) else {
                continue;
            };
            if raster.format != RasterizedGlyphFormat::AlphaMask {
                // A colour glyph (an emoji in a plate name) has no coverage mask to tint.
                continue;
            }
            let glyph_width = raster.size.width.0.max(0) as f32;
            let glyph_height = raster.size.height.0.max(0) as f32;
            if glyph_width == 0.0 || glyph_height == 0.0 {
                continue;
            }
            let at_x = f32::from(glyph.position.x) + raster.bounds.origin.x.0 as f32;
            let at_y = f32::from(glyph.position.y) + raster.bounds.origin.y.0 as f32;
            left = left.min(at_x);
            top = top.min(at_y);
            right = right.max(at_x + glyph_width);
            bottom = bottom.max(at_y + glyph_height);
            rasters.push((at_x, at_y, raster));
        }
    }
    if rasters.is_empty() {
        return Some(pixels);
    }

    let (offset_x, offset_y) = match align {
        // A name is a caption: it starts at the strip's own left margin and sits on the line
        // box, so two names with and without descenders share a baseline.
        Align::Left => (
            height as f32 * 0.04,
            (height as f32 + f32::from(line.ascent) - f32::from(line.descent)) * 0.5,
        ),
        // A glyph in a button is centred on its own ink, which is what Qt's
        // `Icon { anchors.centerIn: parent }` does.
        Align::Center => (
            (width as f32 - (right - left)) * 0.5 - left,
            (height as f32 - (bottom - top)) * 0.5 - top,
        ),
    };

    let ink = floats(ink);
    for (at_x, at_y, raster) in &rasters {
        blit(
            &mut pixels,
            (offset_x + at_x).round() as i32,
            (offset_y + at_y).round() as i32,
            raster,
            ink,
        );
    }
    Some(pixels)
}

#[derive(Clone, Copy)]
enum Align {
    /// A caption, left aligned on its strip.
    Left,
    /// A glyph or a number, centred on its own ink.
    Center,
}

/// Copies one glyph's coverage mask into the block, source-over in the given ink.
fn blit(block: &mut Pixels, at_x: i32, at_y: i32, raster: &gpui::RasterizedGlyph, ink: [f32; 4]) {
    let width = raster.size.width.0.max(0) as u32;
    let height = raster.size.height.0.max(0) as u32;
    for row in 0..height {
        for column in 0..width {
            let coverage = raster.pixels[(row * width + column) as usize];
            if coverage == 0 {
                continue;
            }
            block.blend(
                at_x + column as i32,
                at_y + row as i32,
                ink,
                f32::from(coverage) / 255.0,
            );
        }
    }
}

/// Shelf-packs the blocks into one image, top to bottom, and records where each one landed.
fn pack(images: Vec<Pixels>) -> Option<ChromeAtlas> {
    if images.is_empty() {
        return None;
    }
    let widest = images.iter().map(|image| image.width).max()? + GUTTER * 2;
    let width = widest.max(64);

    // Every block is the same height, so one column of shelves is enough and the packing is a
    // row counter: a picture that does not fit the remaining width starts the next row.
    let mut rows: Vec<(u32, u32)> = Vec::new(); // (y, height used)
    let mut placement = Vec::with_capacity(images.len());
    let (mut cursor_x, mut row_top, mut row_height) = (GUTTER, GUTTER, 0);
    for image in &images {
        let needed = image.width + GUTTER * 2;
        if cursor_x + needed > width && row_height > 0 {
            row_top += row_height + GUTTER;
            row_height = 0;
            cursor_x = GUTTER;
        }
        placement.push((cursor_x, row_top));
        cursor_x += image.width + GUTTER;
        row_height = row_height.max(image.height);
    }
    rows.push((row_top, row_height));
    let height = row_top + row_height + GUTTER;

    let mut rgba = vec![0u8; (width * height * 4) as usize];
    let mut blocks = Vec::with_capacity(images.len());
    for (image, (x, y)) in images.iter().zip(&placement) {
        for row in 0..image.height {
            for column in 0..image.width {
                let source = image.rgba[(row * image.width + column) as usize];
                let at = (((y + row) * width + x + column) * 4) as usize;
                for (channel, value) in source.iter().enumerate() {
                    // Alpha is not sRGB-encoded; the colour channels are.
                    let encoded = if channel == 3 {
                        value.clamp(0.0, 1.0)
                    } else {
                        to_srgb(*value)
                    };
                    rgba[at + channel] = (encoded * 255.0).round() as u8;
                }
            }
        }
        blocks.push(Block {
            uv: [
                *x as f32 / width as f32,
                *y as f32 / height as f32,
                (*x + image.width) as f32 / width as f32,
                (*y + image.height) as f32 / height as f32,
            ],
            aspect: image.width as f32 / image.height as f32,
        });
    }
    Some(ChromeAtlas {
        image: PlateTexture {
            width,
            height,
            rgba,
        },
        blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{EmptyView, TestApp};

    /// Runs `f` with a window, because shaping and rasterising both need the text system.
    fn with_window<T>(f: impl FnOnce(&Window) -> T) -> T {
        let mut app = TestApp::new();
        let mut window = app.open_window(|_window, _cx| EmptyView);
        window.update(|_view, window, _cx| f(window))
    }

    fn button(ligature: &str) -> Item {
        Item::Button {
            ligature: ligature.to_owned(),
            fill: 0x322824d1,
            border: 0x6b5646e6,
            units: BORDER_UNITS,
            ink: 0xf2e6dfff,
        }
    }

    #[test]
    fn a_name_is_a_picture_the_shape_of_its_strip() {
        // What a unit test can check is the geometry: a picture exists, it samples inside the
        // image, and its shape is the quad's so the letters are never stretched. The ink
        // itself needs a real text rasteriser — the test window has a stub one that returns
        // empty glyphs — so it is checked by looking at the window (`tools/nl-cockpit shot`).
        with_window(|window| {
            let aspect = text_aspect(window, "Voron intake", true);
            assert!(aspect > 0.5, "a nine-character name measured {aspect}");
            let atlas = build(
                window,
                &[Item::Name {
                    text: "Voron intake".to_owned(),
                    bold: true,
                    aspect: aspect * 1.3,
                    strip: 0x271e1ad1,
                    ink: 0xf2e6dfff,
                }],
            )
            .expect("an atlas");
            let block = atlas.block(0).expect("one block");
            assert!(block.uv[2] > block.uv[0] && block.uv[3] > block.uv[1]);
            assert!(
                (block.aspect - clamp_strip(aspect * 1.3)).abs() < 0.01,
                "the picture's shape must be the quad's: {} vs {}",
                block.aspect,
                clamp_strip(aspect * 1.3)
            );
            assert_eq!(
                atlas.image.width * atlas.image.height * 4,
                atlas.image.rgba.len() as u32
            );
        });
    }

    #[test]
    fn a_longer_name_is_a_wider_picture() {
        with_window(|window| {
            let short = text_aspect(window, "Plate 1", false);
            let long = text_aspect(window, "Voron 2.4 intake plate", false);
            assert!(long > short, "{long} should be wider than {short}");
        });
    }

    #[test]
    fn every_button_asks_for_a_picture() {
        // The ligature itself is the real text system's business (see
        // `PlateAction::icon`); what this guards is that all eight names —
        // `lock` and `lock_open` both — produce a block the renderer can draw.
        with_window(|window| {
            for action in crate::viewport_view::PlateAction::ALL {
                for locked in [false, true] {
                    let ligature = action.icon(locked);
                    let atlas = build(window, &[button(ligature)]).expect("an atlas");
                    let block = atlas.block(0).expect("one block");
                    assert!(
                        (block.aspect - 1.0).abs() < 0.01,
                        "{ligature} is not square: {}",
                        block.aspect
                    );
                }
            }
        });
    }

    #[test]
    fn a_button_is_its_pill_and_its_glyph_in_one_picture() {
        // The bug this fixes: the pill and the glyph used to be two quads a tenth of a
        // millimetre apart, and the glyph lost the depth test as the camera turned (D94).
        // The pill is opaque everywhere the glyph is not, and the corners are outside it.
        with_window(|window| {
            let atlas = build(window, &[button("add")]).expect("an atlas");
            let image = &atlas.image;
            let block = atlas.block(0).expect("one block");
            let (x0, y0) = (block.uv[0], block.uv[1]);
            let at = |fraction_x: f32, fraction_y: f32| {
                let x = ((x0 + (block.uv[2] - x0) * fraction_x) * image.width as f32) as u32;
                let y = ((y0 + (block.uv[3] - y0) * fraction_y) * image.height as f32) as u32;
                let index = ((y * image.width + x) * 4) as usize;
                [
                    image.rgba[index],
                    image.rgba[index + 1],
                    image.rgba[index + 2],
                    image.rgba[index + 3],
                ]
            };
            // The middle of the pill carries the fill even where no glyph is drawn.
            assert!(at(0.5, 0.08)[3] > 0, "the pill's fill is missing");
            // The outer corners of the quad are outside the rounded pill.
            assert_eq!(at(0.005, 0.005)[3], 0, "a corner is filled");
            // The fill reaches the picture as the colour it was asked for: undo the sRGB
            // encoding and the premultiplication, and the hue is the input's.
            let fill = at(0.5, 0.08);
            let decode = |value: u8| {
                let value = f32::from(value) / 255.0;
                if value <= 0.040_45 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            let alpha = decode(fill[3]);
            let wanted = floats(0x3228_24d1);
            for channel in 0..2 {
                let got = decode(fill[channel]) / alpha;
                assert!(
                    (got - wanted[channel]).abs() < 0.02,
                    "channel {channel}: {got} should be {} ({fill:?})",
                    wanted[channel]
                );
            }
        });
    }

    #[test]
    fn a_disabled_button_is_painted_its_own_fill() {
        // Qt paints a button that cannot act `viewportBackground` at 55% over the plate, and
        // dims the glyph. That is a colour decision, so it lives in the picture.
        with_window(|window| {
            let disabled = Item::Button {
                ligature: "delete".to_owned(),
                fill: 0x140c098c,
                border: 0x6b5646e6,
                units: BORDER_UNITS,
                ink: 0x8a7a6e66,
            };
            let atlas = build(window, &[button("add"), disabled]).expect("an atlas");
            let image = &atlas.image;
            let first = atlas.block(0).expect("a block");
            let second = atlas.block(1).expect("a block");
            let pick = |block: &Block, fx: f32, fy: f32| {
                let x =
                    ((block.uv[0] + (block.uv[2] - block.uv[0]) * fx) * image.width as f32) as u32;
                let y =
                    ((block.uv[1] + (block.uv[3] - block.uv[1]) * fy) * image.height as f32) as u32;
                let index = ((y * image.width + x) * 4) as usize;
                image.rgba[index + 3]
            };
            // Same geometry, different fill alpha: 0x82 against 0x55 of the plate.
            assert!(
                pick(&first, 0.5, 0.08) > pick(&second, 0.5, 0.08),
                "the disabled fill should be the fainter of the two"
            );
        });
    }

    #[test]
    fn blocks_do_not_overlap() {
        with_window(|window| {
            let atlas = build(
                window,
                &[
                    Item::Name {
                        text: "Plate 1".to_owned(),
                        bold: false,
                        aspect: 3.0,
                        strip: 0x271e1ad1,
                        ink: 0xf2e6dfff,
                    },
                    Item::Number {
                        text: "1".to_owned(),
                        fill: 0x271e1ad9,
                        border: 0x6b5646e6,
                        units: BORDER_UNITS,
                        ink: 0xf2e6dfff,
                    },
                    button("add"),
                ],
            )
            .expect("an atlas");
            let blocks = atlas.blocks();
            assert_eq!(blocks.len(), 3);
            for (index, block) in blocks.iter().enumerate() {
                assert!(
                    block.uv.iter().all(|v| (0.0..=1.0).contains(v)),
                    "block {index} samples outside the image: {:?}",
                    block.uv
                );
            }
            assert!(
                blocks[0].uv[2] <= blocks[1].uv[0]
                    || blocks[1].uv[2] <= blocks[0].uv[0]
                    || blocks[0].uv[3] <= blocks[1].uv[1]
                    || blocks[1].uv[3] <= blocks[0].uv[1]
            );
        });
    }
}
