//! Diagnostic: does a fill role reach over the perimeters?
//!
//! A reference slicer shrinks the solid-fill region by the perimeter width, so the fill stops one
//! bead inside the inner wall. If this engine's fill region includes the wall band, the two roles
//! claim the same place at the same height and a preview draws the fill's colour over the wall's.
//!
//!   NEXTLAYER_CABIN_MODEL=~/downloads/3DBenchy.stl NEXTLAYER_CABIN_LAYERS=33,120,165,200 \
//!       cargo test -p nextlayer-hfw --test role_overlap -- --ignored --nocapture

use std::collections::BTreeMap;
use std::path::PathBuf;

use nextlayer_core::{Document, ToolpathMove, ToolpathRole};
use nextlayer_hfw::load_model;
use nextlayer_hfw::slice::{Profile, slice_document};

/// Raster cell, millimetres: finer than the narrowest bead this engine emits.
const CELL: f32 = 0.035;

/// Roles whose material is *wall*, against which a fill's penetration is measured.
const WALL: [ToolpathRole; 3] = [
    ToolpathRole::OuterWall,
    ToolpathRole::InnerWall,
    ToolpathRole::Overhang,
];

#[test]
#[ignore = "diagnostic: fill coverage over the wall band on one layer"]
fn fill_over_wall() {
    let path = std::env::var_os("NEXTLAYER_CABIN_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/cube_20.stl")
        });
    let layers: Vec<u32> = std::env::var("NEXTLAYER_CABIN_LAYERS")
        .ok()
        .map(|list| {
            list.split(',')
                .filter_map(|v| v.trim().parse().ok())
                .collect()
        })
        .unwrap_or_else(|| {
            vec![
                std::env::var("NEXTLAYER_CABIN_LAYER")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(165),
            ]
        });
    let mesh = load_model(&path).expect("the model loads");
    let mut document = Document::new();
    document.add("model.stl", mesh);
    let profile = Profile::from_config(Default::default()).expect("profile");
    let result = slice_document(&document, &profile).expect("slices");
    let all = &result.toolpath.moves;

    for layer in layers {
        let moves: Vec<&ToolpathMove> = all.iter().filter(|m| m.layer == layer).collect();
        if moves.is_empty() {
            println!("\n=== layer {layer}: no moves ===");
            continue;
        }
        report(&path, layer, &moves);
    }
}

fn report(path: &std::path::Path, layer: u32, moves: &[&ToolpathMove]) {
    let mut lo = (f32::MAX, f32::MAX);
    let mut hi = (f32::MIN, f32::MIN);
    for m in moves {
        for p in [m.start, m.end] {
            lo = (lo.0.min(p.x), lo.1.min(p.y));
            hi = (hi.0.max(p.x), hi.1.max(p.y));
        }
    }
    let pad = 1.0;
    let cols = ((hi.0 - lo.0 + 2.0 * pad) / CELL).ceil() as usize + 1;
    let rows = ((hi.1 - lo.1 + 2.0 * pad) / CELL).ceil() as usize + 1;

    // One mask per role: a cell is set where that role's material lies.
    let mut masks: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    let mut beads: BTreeMap<usize, usize> = BTreeMap::new();
    for role in ToolpathRole::ALL {
        masks.insert(role.index(), vec![0u8; cols * rows]);
        beads.insert(
            role.index(),
            moves.iter().filter(|m| m.role == role).count(),
        );
    }

    for m in moves {
        let mask = masks.get_mut(&m.role.index()).expect("a mask per role");
        let dx = m.end.x - m.start.x;
        let dy = m.end.y - m.start.y;
        let len2 = (dx * dx + dy * dy).max(1e-9);
        let reach = 0.5 * m.max_width_mm() + 0.5 * CELL;
        let col_of = |x: f32| ((x - lo.0 + pad) / CELL).clamp(0.0, (cols - 1) as f32) as usize;
        let row_of = |y: f32| ((y - lo.1 + pad) / CELL).clamp(0.0, (rows - 1) as f32) as usize;
        let c0 = col_of(m.start.x.min(m.end.x) - reach);
        let c1 = col_of(m.start.x.max(m.end.x) + reach);
        let r0 = row_of(m.start.y.min(m.end.y) - reach);
        let r1 = row_of(m.start.y.max(m.end.y) + reach);
        for row in r0..=r1 {
            let y = lo.1 - pad + (row as f32 + 0.5) * CELL;
            for col in c0..=c1 {
                let x = lo.0 - pad + (col as f32 + 0.5) * CELL;
                // Distance from the cell's centre to the bead's centre line.
                let t = (((x - m.start.x) * dx + (y - m.start.y) * dy) / len2).clamp(0.0, 1.0);
                let px = m.start.x + t * dx;
                let py = m.start.y + t * dy;
                if (x - px).hypot(y - py) <= 0.5 * m.max_width_mm() {
                    mask[row * cols + col] = 1;
                }
            }
        }
    }

    let cell_area = CELL * CELL;
    println!("\n=== {} layer {layer}, cell {CELL} mm ===", path.display());
    for role in ToolpathRole::ALL {
        let index = role.index();
        let mask = &masks[&index];
        let count = beads[&index];
        if count == 0 {
            continue;
        }
        let mut cells = 0usize;
        let mut over = 0usize;
        for (cell, on) in mask.iter().enumerate() {
            if *on == 0 {
                continue;
            }
            cells += 1;
            if WALL
                .iter()
                .any(|w| masks[&w.index()][cell] == 1 && *w != role)
            {
                over += 1;
            }
        }
        let share = if cells > 0 {
            100.0 * over as f32 / cells as f32
        } else {
            0.0
        };
        println!(
            "  {:<22} beads {:>4}  area {:8.2} mm2  over a wall {:7.2} mm2 ({:5.1} %)",
            role.label(),
            count,
            cells as f32 * cell_area,
            over as f32 * cell_area,
            share
        );
    }
}
