//! Which line type the cabin's wall beads carry in this application's toolpath.
//!
//! The preview draws the cabin's wall band in one colour the Feature type card reports as a
//! fraction of a percent, so either the role of those beads or the card's arithmetic is wrong.
//! This asks the toolpath directly: for one layer, every role that has a bead in the cabin's
//! footprint, with how much of it there is, and the whole-model tally the card should match.
//!
//!   NEXTLAYER_CABIN_MODEL=~/downloads/3DBenchy.stl NEXTLAYER_CABIN_LAYER=53 \\
//!       cargo test -p nextlayer-hfw --test cabin_roles -- --ignored --nocapture

use std::collections::BTreeMap;
use std::path::PathBuf;

use nextlayer_core::{Document, ToolpathRole};
use nextlayer_hfw::load_model;
use nextlayer_hfw::slice::{Profile, slice_document};

fn model() -> PathBuf {
    match std::env::var_os("NEXTLAYER_CABIN_MODEL") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/cube_20.stl"),
    }
}

fn layer_index() -> usize {
    std::env::var("NEXTLAYER_CABIN_LAYER")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(53)
}

#[test]
#[ignore = "diagnostic: every role with a bead on one layer, and where"]
fn roles_on_one_layer() {
    let path = model();
    let mesh = load_model(&path).expect("the model loads");
    let mut document = Document::new();
    document.add("model.stl", mesh);
    // The slice's own settings path: two loops, from the profile's wall width. A preset this test
    // cannot read is not the point — the role of the cabin's beads is.
    let profile = Profile::from_config(Default::default()).expect("the default profile resolves");
    let result = slice_document(&document, &profile).expect("the model slices");
    let toolpath = &result.toolpath;
    let layer = layer_index() as u32;
    // Sorted by role index, so the table reads in the legend's order.
    let mut totals: BTreeMap<usize, (ToolpathRole, usize, f64, [f32; 4])> = BTreeMap::new();
    for bead in toolpath.moves.iter().filter(|m| m.layer == layer) {
        let entry = totals.entry(bead.role.index()).or_insert((
            bead.role,
            0,
            0.0,
            [
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
            ],
        ));
        entry.1 += 1;
        entry.2 += f64::from(bead.width_start_mm) * f64::from(bead.length_mm());
        entry.3[0] = entry.3[0].min(bead.start.x.min(bead.end.x));
        entry.3[1] = entry.3[1].max(bead.start.x.max(bead.end.x));
        entry.3[2] = entry.3[2].min(bead.start.y.min(bead.end.y));
        entry.3[3] = entry.3[3].max(bead.start.y.max(bead.end.y));
    }
    println!("\n=== {} layer {layer} ===", path.display());
    for (role, moves, area, b) in totals.values() {
        println!(
            "  {:<22} {moves:>5} moves, {area:8.2} mm², x {:.2}..{:.2}, y {:.2}..{:.2}",
            role.label(),
            b[0],
            b[1],
            b[2],
            b[3]
        );
    }
    let mut all: BTreeMap<usize, (ToolpathRole, usize, f64)> = BTreeMap::new();
    for bead in &toolpath.moves {
        let entry = all.entry(bead.role.index()).or_insert((bead.role, 0, 0.0));
        entry.1 += 1;
        entry.2 += f64::from(bead.width_start_mm) * f64::from(bead.length_mm());
    }
    let total: f64 = all.values().map(|(_, _, a)| a).sum();
    println!("whole toolpath, {total:.2} mm² of bead:");
    for (role, moves, area) in all.values() {
        println!(
            "  {:<22} {moves:>6} moves, {area:9.2} mm², {:5.2} %",
            role.label(),
            100.0 * area / total.max(1e-9)
        );
    }
}
