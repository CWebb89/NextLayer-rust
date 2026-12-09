//! Diagnostic: how the plan groups a layer's beads into paths, and whether a path's beads are
//! contiguous. Written to answer "is a break in a drawn wall the plan's or the renderer's?".
//!
//!   NEXTLAYER_CABIN_MODEL=~/downloads/3DBenchy.stl cargo test -p nextlayer-hfw \
//!       --test path_contiguity -- --ignored --nocapture

use std::collections::BTreeMap;
use std::path::PathBuf;

use nextlayer_core::Document;
use nextlayer_hfw::load_model;
use nextlayer_hfw::slice::{Profile, slice_document};

#[test]
#[ignore = "diagnostic: path grouping and contiguity on one layer"]
fn paths_on_one_layer() {
    let path = std::env::var_os("NEXTLAYER_CABIN_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/cube_20.stl")
        });
    let layer: u32 = std::env::var("NEXTLAYER_CABIN_LAYER")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(160);
    let mesh = load_model(&path).expect("the model loads");
    let mut document = Document::new();
    document.add("model.stl", mesh);
    let profile = Profile::from_config(Default::default()).expect("profile");
    let result = slice_document(&document, &profile).expect("slices");
    let tp = &result.toolpath;

    let moves: Vec<_> = tp.moves.iter().filter(|m| m.layer == layer).collect();
    println!(
        "\n=== {} layer {layer}: {} beads ===",
        path.display(),
        moves.len()
    );

    // per role: how many beads, how many distinct paths, how often the next bead of the same path
    // does not start where the previous ended, and how many beads are short.
    let mut by_role: BTreeMap<usize, (String, usize, usize, usize, usize, usize)> = BTreeMap::new();
    for (i, m) in moves.iter().enumerate() {
        let entry =
            by_role
                .entry(m.role.index())
                .or_insert((m.role.label().to_owned(), 0, 0, 0, 0, 0));
        entry.1 += 1;
        if m.length_mm() < 0.25 * m.max_width_mm() {
            entry.4 += 1;
        }
        if m.length_mm() < 0.1 {
            entry.5 += 1;
        }
        if i + 1 < moves.len() {
            let next = moves[i + 1];
            if next.role == m.role && next.path == m.path {
                let gap = m.end.distance(next.start);
                if gap > 0.01 {
                    entry.3 += 1;
                }
            }
        }
    }
    let mut paths: BTreeMap<(usize, u32), Vec<f32>> = BTreeMap::new();
    for m in &moves {
        paths
            .entry((m.role.index(), m.path))
            .or_default()
            .push(m.length_mm());
    }
    for (role, (name, count, _p, gaps, short, tiny)) in by_role {
        let path_count = paths.keys().filter(|(r, _)| *r == role).count();
        println!(
            "  {name:<22} beads {count:>4}  paths {path_count:>4}  gaps-in-path {gaps:>3}  \
             short<0.25w {short:>3}  tiny<0.1mm {tiny:>3}"
        );
    }
    // the widest path: its beads
    let (key, lengths) = paths.iter().max_by_key(|(_, v)| v.len()).expect("one path");
    println!(
        "  widest path: role {} path {} — {} beads, lengths {:?}",
        key.0,
        key.1,
        lengths.len(),
        &lengths[..lengths.len().min(12)]
    );
    // beads of one role, to see whether the plan made each its own path
    if let Ok(want) = std::env::var("NEXTLAYER_CABIN_ROLE") {
        println!("  --- beads of role {want:?} ---");
        for m in moves.iter().filter(|m| m.role.label() == want) {
            println!(
                "    path {:>3} ({:8.3},{:8.3}) -> ({:8.3},{:8.3}) len {:6.3} w {:.3}",
                m.path,
                m.start.x,
                m.start.y,
                m.end.x,
                m.end.y,
                m.length_mm(),
                m.width_start_mm
            );
        }
    }
    // every vertex of that path, so a corner can be found and aimed at
    for m in moves
        .iter()
        .filter(|m| m.role.index() == key.0 && m.path == key.1)
    {
        println!(
            "    ({:8.3},{:8.3}) -> ({:8.3},{:8.3}) len {:6.3}",
            m.start.x,
            m.start.y,
            m.end.x,
            m.end.y,
            m.length_mm()
        );
    }
}
