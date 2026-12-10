// SPDX-License-Identifier: AGPL-3.0-or-later
//! Renders a mesh to the two thumbnail sizes, so a person can look at the picture.
//! `cargo run -p nextlayer-render --example thumbnail-look -- /path/to/model.stl`

use glam::Vec3;

fn main() {
    let path = std::env::args().nth(1).expect("a mesh path");
    let bytes = std::fs::read(&path).expect("read the mesh");
    let triangles = stl_triangles(&bytes);
    println!("{} triangles", triangles.len());
    for size in [48u32, 300] {
        let png = nextlayer_render::thumbnail::png(&triangles, size).expect("render");
        let out = format!("/tmp/thumb-{size}.png");
        std::fs::write(&out, &png).expect("write");
        println!("{out} {} bytes", png.len());
    }
}

/// Binary or ASCII STL triangles, unsorted - enough for a look, and it keeps this example
/// free of the application's importer.
fn stl_triangles(bytes: &[u8]) -> Vec<[Vec3; 3]> {
    let mut out = Vec::new();
    if bytes.len() > 84 {
        let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if 84 + count * 50 == bytes.len() {
            for index in 0..count {
                let base = 84 + index * 50 + 12;
                let mut corners = [Vec3::ZERO; 3];
                for (corner, slot) in corners.iter_mut().enumerate() {
                    let at = base + corner * 12;
                    let read = |offset: usize| {
                        f32::from_le_bytes([
                            bytes[at + offset],
                            bytes[at + offset + 1],
                            bytes[at + offset + 2],
                            bytes[at + offset + 3],
                        ])
                    };
                    *slot = Vec3::new(read(0), read(4), read(8));
                }
                out.push(corners);
            }
            return out;
        }
    }
    let text = String::from_utf8_lossy(bytes);
    let mut corners: Vec<Vec3> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if parts.next() != Some("vertex") {
            continue;
        }
        let values: Vec<f32> = parts.filter_map(|part| part.parse().ok()).collect();
        if values.len() == 3 {
            corners.push(Vec3::new(values[0], values[1], values[2]));
        }
        if corners.len() == 3 {
            out.push([corners[0], corners[1], corners[2]]);
            corners.clear();
        }
    }
    out
}
