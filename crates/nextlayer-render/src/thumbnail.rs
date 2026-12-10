// SPDX-License-Identifier: AGPL-3.0-or-later
//! The plate's picture, for a G-code file's `; thumbnail` blocks.
//!
//! The printer's own front end (Mainsail) draws the file's thumbnail in its job card, and without
//! one it draws an empty box. OrcaSlicer writes two blocks into the file's prologue —
//! `; THUMBNAIL_BLOCK_START`, a `; thumbnail begin 48x48 <bytes>` line, base64 in `; `-prefixed
//! 78-character lines, `; thumbnail end`, `; THUMBNAIL_BLOCK_END` — and repeats it at 300x300.
//! The numbers in this file (transparent background, the part's teal, the fit) were measured from
//! `~/downloads/3DBenchy_PLA_39m45s.gcode`, a file OrcaSlicer 2.5.3 wrote, rather than guessed:
//! its corner pixel is `(0, 0, 0, 0)`, its part fills a 183 x 198 px box of the 300 px square, and
//! its inked pixels run from `(20, 88, 82)` to `(36, 155, 144)`.
//!
//! **Why a software rasteriser.** A thumbnail is written while saving a file, with no window, no
//! surface and no reason to own a GPU context in a save path: the viewport's renderer draws into
//! a texture somebody else owns. A z-buffered triangle fill is deterministic, testable with no
//! GPU, and fast enough — the Benchy's 225 706 triangles fill a 300x300 image in a few
//! milliseconds.

use glam::Vec3;

/// The background: transparent, with the part drawn over it.
const BACKGROUND: [u8; 4] = [0, 0, 0, 0];

/// The part's base colour, from the reference file's lightest inked pixel.
const PART: [f32; 3] = [36.0, 155.0, 144.0];

/// What fraction of the square the part's projected box fills on its longer side.
///
/// 0.66: the reference's 300x300 block fits the Benchy into 183 x 198 pixels of 300.
const FIT: f32 = 0.66;

/// One triangle of the plate, in millimetres: model space, already placed.
pub type Triangle = [Vec3; 3];

/// Renders the plate's triangles at `size` pixels square and encodes the result as PNG.
///
/// The camera is the reference's: an isometric three-quarter view, orthographic, the part
/// centred and fitted. An empty plate is a transparent square — the caller decides whether that
/// is worth writing.
pub fn png(triangles: &[Triangle], size: u32) -> Result<Vec<u8>, String> {
    let pixels = render(triangles, size)?;
    encode_png(&pixels, size)
}

/// The image itself, RGBA8, `size * size * 4` bytes, top row first.
pub fn render(triangles: &[Triangle], size: u32) -> Result<Vec<u8>, String> {
    if size == 0 || size > 4096 {
        return Err(format!("a thumbnail of {size} pixels has no size"));
    }
    let mut colour = vec![BACKGROUND; (size * size) as usize];
    let Some((centre, radius)) = bounds(triangles) else {
        return Ok(flatten(&colour));
    };
    let _ = radius;
    // The frame of an isometric view: the eye sits up and to the front-right, which is the angle
    // the reference's own thumbnails are taken from.
    let eye = Vec3::new(0.82, -0.57, 0.62).normalize();
    let right = eye.cross(Vec3::Z).normalize();
    let up = right.cross(eye).normalize();
    // Two passes: the first finds how big the part is on screen, the second draws it fitted. A
    // bounding sphere would be simpler and would leave a tall thin part like the Benchy small in
    // a square frame, which is exactly what the first attempt did (13 % coverage against the
    // reference's 22 %).
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for triangle in triangles {
        for vertex in triangle {
            let offset = *vertex - centre;
            let x = offset.dot(right);
            let y = offset.dot(up);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let widest = (max_x - min_x).max(max_y - min_y).max(1e-3);
    let scale = size as f32 * FIT / widest;
    let middle_x = (min_x + max_x) * 0.5;
    let middle_y = (min_y + max_y) * 0.5;
    let half = size as f32 * 0.5;
    let mut depth = vec![f32::INFINITY; (size * size) as usize];
    // The light is the camera's own, a little above and to the left: a plate lit from directly
    // behind reads as a silhouette, and one lit from below reads as a mistake.
    let light = (eye + right * -0.35 + up * 0.55).normalize();
    for triangle in triangles {
        let normal = (triangle[1] - triangle[0]).cross(triangle[2] - triangle[0]);
        let area = normal.length();
        if !area.is_finite() || area < 1e-9 {
            continue;
        }
        let normal = normal / area;
        let facing = normal.dot(eye).abs();
        let shade = 0.55 + 0.45 * (0.55 * facing + 0.45 * normal.dot(light).abs().powf(0.8));
        let rgb = part_colour(shade);
        // Screen space: x to the right, y down from the top of the image, z toward the eye.
        let mut projected = [(0.0f32, 0.0f32, 0.0f32); 3];
        for (index, vertex) in triangle.iter().enumerate() {
            let offset = *vertex - centre;
            projected[index] = (
                half + (offset.dot(right) - middle_x) * scale,
                half - (offset.dot(up) - middle_y) * scale,
                offset.dot(eye),
            );
        }
        fill(&mut colour, &mut depth, size, &projected, rgb);
    }
    Ok(flatten(&colour))
}

/// The part's colour under one shade factor.
fn part_colour(shade: f32) -> [u8; 4] {
    let shade = shade.clamp(0.0, 1.0);
    [
        (PART[0] * shade).clamp(0.0, 255.0) as u8,
        (PART[1] * shade).clamp(0.0, 255.0) as u8,
        (PART[2] * shade).clamp(0.0, 255.0) as u8,
        255,
    ]
}

/// Centre and radius of the bounding sphere of every triangle, or `None` for a plate with none.
fn bounds(triangles: &[Triangle]) -> Option<(Vec3, f32)> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for triangle in triangles {
        for vertex in triangle {
            min = min.min(*vertex);
            max = max.max(*vertex);
        }
    }
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    let centre = (min + max) * 0.5;
    let radius = (max - min).length() * 0.5;
    Some((centre, radius))
}

/// Fills one projected triangle into the colour and depth buffers, keeping the nearest pixel.
fn fill(
    colour: &mut [[u8; 4]],
    depth: &mut [f32],
    size: u32,
    projected: &[(f32, f32, f32); 3],
    rgba: [u8; 4],
) {
    let limit = size as f32;
    let (x0, y0, z0) = projected[0];
    let (x1, y1, z1) = projected[1];
    let (x2, y2, z2) = projected[2];
    let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
    if area.abs() < 1e-6 {
        return;
    }
    let min_x = x0.min(x1).min(x2).floor().max(0.0) as i32;
    let max_x = x0.max(x1).max(x2).ceil().min(limit - 1.0) as i32;
    let min_y = y0.min(y1).min(y2).floor().max(0.0) as i32;
    let max_y = y0.max(y1).max(y2).ceil().min(limit - 1.0) as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let w0 = ((x1 - px) * (y2 - py) - (x2 - px) * (y1 - py)) / area;
            let w1 = ((x2 - px) * (y0 - py) - (x0 - px) * (y2 - py)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * z0 + w1 * z1 + w2 * z2;
            let index = (y as u32 * size + x as u32) as usize;
            // Smaller z is nearer the eye: z is measured toward it.
            if z < depth[index] {
                depth[index] = z;
                colour[index] = rgba;
            }
        }
    }
}

fn flatten(colour: &[[u8; 4]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(colour.len() * 4);
    for pixel in colour {
        out.extend_from_slice(pixel);
    }
    out
}

/// Encodes RGBA8 pixels as a PNG.
fn encode_png(pixels: &[u8], size: u32) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(pixels, size, size, image::ExtendedColorType::Rgba8)
        .map_err(|error| format!("could not encode the thumbnail: {error}"))?;
    Ok(out)
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64, standard alphabet with `=` padding - the encoding the block's payload uses.
///
/// Hand-written because it is forty lines and a dependency for it would be a dependency for
/// one call site; the test below checks it against the vectors it has to agree with.
pub fn base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let a = chunk[0] as u32;
        let b = chunk.get(1).copied().unwrap_or(0) as u32;
        let c = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (a << 16) | (b << 8) | c;
        out.push(ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// How wide one base64 line of a thumbnail block is, after the `; ` prefix.
///
/// 78, measured from a file OrcaSlicer 2.5.3 wrote (`3DBenchy_PLA_39m45s.gcode`, whose block
/// lines are 80 characters including the `; `).
pub const LINE_WIDTH: usize = 78;

/// The blocks for one file: Orca's prologue, for every size given, in the order given.
pub fn blocks(images: &[(u32, Vec<u8>)]) -> String {
    let mut out = String::new();
    for (size, png) in images {
        let payload = base64(png);
        out.push_str("; THUMBNAIL_BLOCK_START\n");
        out.push('\n');
        out.push_str(";\n");
        out.push_str(&format!(
            "; thumbnail begin {size}x{size} {}\n",
            payload.len()
        ));
        for line in payload.as_bytes().chunks(LINE_WIDTH) {
            out.push_str("; ");
            out.push_str(std::str::from_utf8(line).unwrap_or_default());
            out.push('\n');
        }
        out.push_str("; thumbnail end\n");
        out.push_str("; THUMBNAIL_BLOCK_END\n");
        out.push('\n');
    }
    out
}

/// The G-code with the thumbnail blocks inserted after its leading comment prologue.
///
/// OrcaSlicer puts its blocks after `; HEADER_BLOCK_END` and before the executable part. This
/// engine's own prologue is a run of `;` header lines followed by the first command, so the
/// blocks go there: after every leading comment and blank line, before the first line that
/// makes the machine do something. A file with no comments gets them at the top.
///
/// **Comments only.** Nothing inserted here changes what the machine is asked to do, which is
/// why the caller can keep saying the file it wrote is the file HFW verified - and why the test
/// checks that removing the blocks gives the verified text back character for character.
pub fn insert(gcode: &str, blocks: &str) -> String {
    if blocks.is_empty() {
        return gcode.to_owned();
    }
    let mut offset = 0;
    for line in gcode.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with(';') || trimmed.trim().is_empty() {
            offset += line.len();
            continue;
        }
        break;
    }
    let mut out = String::with_capacity(gcode.len() + blocks.len());
    out.push_str(&gcode[..offset]);
    out.push_str(blocks);
    out.push_str(&gcode[offset..]);
    out
}

/// The same text with every thumbnail block removed - the inverse of [`insert`].
///
/// Used by the tests that check a written file is still the verified G-code: the blocks are
/// comments and nothing else, so removing them has to give the verifier's own text back.
pub fn strip(gcode: &str) -> String {
    const START: &str = "; THUMBNAIL_BLOCK_START\n";
    const END: &str = "; THUMBNAIL_BLOCK_END\n";
    let mut out = String::with_capacity(gcode.len());
    let mut rest = gcode;
    while let Some(start) = rest.find(START) {
        out.push_str(&rest[..start]);
        let Some(after) = rest[start..].find(END) else {
            // A block that never ends is left as it is: a half-written file is not this
            // function's to guess about.
            out.push_str(&rest[start..]);
            return out;
        };
        let mut next = start + after + END.len();
        // One blank line separates a block from what follows it, and `blocks` writes it, so
        // removing a block takes it too.
        if rest[next..].starts_with('\n') {
            next += 1;
        }
        rest = &rest[next..];
    }
    out.push_str(rest);
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_agrees_with_the_vectors_the_format_is_defined_by() {
        // RFC 4648's own examples, which is what every base64 reader in the world agrees on.
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        // A PNG's own signature, which is what a real payload starts with.
        assert_eq!(base64(&[0x89, 0x50, 0x4e, 0x47]), "iVBORw==");
    }

    #[test]
    fn a_block_is_orcas_block_line_for_line() {
        // The shape of the block in 3DBenchy_PLA_39m45s.gcode, which is the file this format
        // has to satisfy: header, a lone `;`, the begin line, `; `-prefixed payload at 78
        // characters a line, `; thumbnail end`, the closing marker, a blank line.
        let block = blocks(&[(48, vec![0u8; 3])]);
        let lines: Vec<&str> = block.lines().collect();
        assert_eq!(lines[0], "; THUMBNAIL_BLOCK_START");
        assert_eq!(lines[1], "");
        assert_eq!(lines[2], ";");
        assert_eq!(lines[3], "; thumbnail begin 48x48 4");
        assert_eq!(lines[4], "; AAAA");
        assert_eq!(lines[5], "; thumbnail end");
        assert_eq!(lines[6], "; THUMBNAIL_BLOCK_END");
        assert_eq!(lines[7], "");
    }

    #[test]
    fn the_payload_wraps_at_78_characters_after_the_comment_prefix() {
        let png = vec![7u8; 200];
        let block = blocks(&[(300, png)]);
        let payload: Vec<&str> = block
            .lines()
            .filter(|line| line.starts_with("; "))
            .filter(|line| !line.starts_with("; T") && !line.contains("thumbnail"))
            .collect();
        assert!(payload.len() > 2, "one line cannot wrap");
        for line in &payload[..payload.len() - 1] {
            assert_eq!(line.len(), LINE_WIDTH + 2, "line: {line:?}");
        }
        let declared = block
            .lines()
            .find(|line| line.contains("thumbnail begin"))
            .and_then(|line| line.rsplit(' ').next())
            .and_then(|count| count.parse::<usize>().ok())
            .expect("the begin line declares a length");
        let actual: usize = payload.iter().map(|line| line.len() - 2).sum();
        assert_eq!(declared, actual, "the declared length is not the payload's");
    }

    #[test]
    fn the_blocks_land_after_the_prologue_and_change_no_command() {
        let gcode = "; generated by hfw\n; layers = 240\n\nG90\nM83\n";
        let block = "; THUMBNAIL_BLOCK_START\n; THUMBNAIL_BLOCK_END\n";
        let with = insert(gcode, block);
        assert!(with.starts_with("; generated by hfw\n; layers = 240\n\n"));
        assert!(with.contains("G90\nM83\n"));
        // Removing the block gives the verified text back, byte for byte.
        assert_eq!(with.replacen(block, "", 1), gcode);
        // A file that begins with a command still gets a valid file.
        assert_eq!(insert("G28\n", "; B\n"), "; B\nG28\n");
    }

    #[test]
    fn a_cube_is_drawn_with_a_transparent_background_and_the_references_teal() {
        // Eight corners of a 20 mm cube; every face as two triangles. The picture must have the
        // part in the middle, a transparent corner, and the reference's inked colours.
        let triangles = cube();
        let size = 48;
        let pixels = render(&triangles, size).expect("render");
        assert_eq!(pixels.len(), (size * size * 4) as usize);
        let at = |x: u32, y: u32| {
            let index = ((y * size + x) * 4) as usize;
            [
                pixels[index],
                pixels[index + 1],
                pixels[index + 2],
                pixels[index + 3],
            ]
        };
        assert_eq!(at(0, 0), BACKGROUND, "the corner is not transparent");
        let middle = at(size / 2, size / 2);
        assert_eq!(middle[3], 255, "the middle of the part is transparent");
        // The reference's ink runs (20, 88, 82) .. (36, 155, 144): ours must stay on that line.
        assert!(middle[1] > middle[0] && middle[2] > middle[0], "{middle:?}");
        assert!(middle[1] >= 88 && middle[1] <= 155, "{middle:?}");
        // And it is a PNG a decoder reads back at the size it was asked for.
        let png = png(&triangles, size).expect("png");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        let decoded = image::load_from_memory(&png).expect("decode").to_rgba8();
        assert_eq!(decoded.dimensions(), (size, size));
    }

    #[test]
    fn the_part_fills_the_frame_the_way_the_references_picture_does() {
        // The reference's 300x300 block puts the Benchy in a 183 x 198 px box, 0.66 of the
        // square on its longer side. A sphere-fitted camera left it at 13 % of the pixels against
        // the reference's 22 %, so this measures the projected box instead of trusting the fit.
        let size = 300;
        let pixels = render(&cube(), size).expect("render");
        let mut min_x = size;
        let mut max_x = 0;
        let mut min_y = size;
        let mut max_y = 0;
        let mut inked = 0;
        for y in 0..size {
            for x in 0..size {
                let index = ((y * size + x) * 4) as usize;
                if pixels[index + 3] == 0 {
                    continue;
                }
                inked += 1;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
        let span_x = (max_x - min_x) as f32 / size as f32;
        let span_y = (max_y - min_y) as f32 / size as f32;
        // The longer side of the projection is the one fitted, so that is the one to measure;
        // the other is smaller by the part's own proportions (0.72 for this cube at this angle).
        let span = span_x.max(span_y);
        assert!(
            (span - FIT).abs() < 0.03,
            "the part spans {span:.2} of the square, expected {FIT} (x {span_x:.2}, y {span_y:.2})"
        );
        assert!(span_x.min(span_y) < FIT, "x {span_x:.2}, y {span_y:.2}");
        // A cube seen from the reference's angle covers roughly a sixth of the square.
        let coverage = inked as f32 / (size * size) as f32;
        assert!(coverage > 0.12 && coverage < 0.35, "coverage {coverage:.2}");
    }

    #[test]
    fn an_empty_plate_is_a_plain_transparent_square_rather_than_an_error() {
        let pixels = render(&[], 8).expect("render");
        assert_eq!(pixels.len(), 8 * 8 * 4);
        for pixel in pixels.chunks(4) {
            assert_eq!(pixel, &BACKGROUND);
        }
        assert!(
            render(&[], 0).is_err(),
            "a zero-pixel image is not an image"
        );
    }

    /// A 20 mm cube, every face as two triangles.
    fn cube() -> Vec<Triangle> {
        let corners = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(20.0, 0.0, 0.0),
            Vec3::new(20.0, 20.0, 0.0),
            Vec3::new(0.0, 20.0, 0.0),
            Vec3::new(0.0, 0.0, 20.0),
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::new(20.0, 20.0, 20.0),
            Vec3::new(0.0, 20.0, 20.0),
        ];
        let faces: [[usize; 4]; 6] = [
            [0, 1, 2, 3],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        let mut triangles = Vec::new();
        for face in faces {
            triangles.push([corners[face[0]], corners[face[1]], corners[face[2]]]);
            triangles.push([corners[face[0]], corners[face[2]], corners[face[3]]]);
        }
        triangles
    }
}
