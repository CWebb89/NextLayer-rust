// SPDX-License-Identifier: AGPL-3.0-or-later
//! HFW's planned job as preview geometry: beads with a real width and a role.
//!
//! HFW keeps the plan as polylines with a width per vertex (`hfw_walls::Line`), and
//! its writer decides from the path's `kind` what to call each bead. The preview uses
//! the *same* function (`hfw_gcode::feature_of`), so a colour in the viewport and a
//! `;TYPE:` comment in the file cannot disagree about what is being printed.
//!
//! What is deliberately not here: travel moves, retractions, seams and speed ramps.
//! They are the writer's, not the plan's; the plan is wax, and the preview shows wax.

use hfw_engine::{Job, Path as HfwPath};
use nextlayer_core::{Toolpath, ToolpathLayer, ToolpathMove, ToolpathRole};

/// Converts a planned job into preview geometry.
///
/// One bead per segment, a closed path contributing its closing segment too, so the
/// preview shows the loop the printer will actually close.
pub fn toolpath_from_job(job: &Job) -> Toolpath {
    let mut moves = Vec::new();
    let mut layers = Vec::with_capacity(job.layers.len());

    for (index, layer) in job.layers.iter().enumerate() {
        let first_move = moves.len() as u32;
        let z = layer.print_z as f32;
        for path in &layer.paths {
            push_path(&mut moves, path, z, index as u32);
        }
        layers.push(ToolpathLayer {
            print_z: z,
            bottom_z: layer.bottom_z as f32,
            first_move,
            move_count: moves.len() as u32 - first_move,
        });
    }

    Toolpath { layers, moves }
}

/// Appends one polyline's segments, respecting per-vertex widths.
fn push_path(moves: &mut Vec<ToolpathMove>, path: &HfwPath, z: f32, layer: u32) {
    if path.pts.len() < 2 {
        return;
    }
    let role = role_of(path);
    let width_at = |index: usize| -> f32 {
        // HFW fills one width per vertex. A short list would be a bug in the plan;
        // falling back to the last known value keeps the preview drawing instead of
        // panicking in the middle of a slice.
        let width = path
            .width
            .get(index)
            .or_else(|| path.width.last())
            .copied()
            .unwrap_or(0.0);
        width.max(0.0) as f32
    };

    let count = path.pts.len();
    let segments = if path.closed { count } else { count - 1 };
    for index in 0..segments {
        let next = (index + 1) % count;
        let start = path.pts[index];
        let end = path.pts[next];
        let width_start_mm = width_at(index);
        let width_end_mm = width_at(next);
        if width_start_mm <= 0.0 && width_end_mm <= 0.0 {
            // A zero-width path deposits nothing; drawing it would invent plastic.
            continue;
        }
        moves.push(ToolpathMove {
            start: glam::Vec3::new(start.x as f32, start.y as f32, z),
            end: glam::Vec3::new(end.x as f32, end.y as f32, z),
            width_start_mm,
            width_end_mm,
            role,
            layer,
        });
    }
}

/// The preview role for a path, using HFW's own classifier.
fn role_of(path: &HfwPath) -> ToolpathRole {
    match hfw_gcode::feature_of(path.kind) {
        hfw_gcode::Feature::Skirt => ToolpathRole::Skirt,
        hfw_gcode::Feature::Brim => ToolpathRole::Brim,
        hfw_gcode::Feature::Bridge => ToolpathRole::Bridge,
        hfw_gcode::Feature::Support => ToolpathRole::Support,
        hfw_gcode::Feature::SupportInterface => ToolpathRole::SupportInterface,
        hfw_gcode::Feature::Outer => ToolpathRole::OuterWall,
        hfw_gcode::Feature::Inner => ToolpathRole::InnerWall,
        hfw_gcode::Feature::Thin => ToolpathRole::Thin,
        hfw_gcode::Feature::Solid => ToolpathRole::Solid,
        hfw_gcode::Feature::TopSolid => ToolpathRole::TopSolid,
        hfw_gcode::Feature::Sparse => ToolpathRole::Sparse,
        hfw_gcode::Feature::Ironing => ToolpathRole::Ironing,
        hfw_gcode::Feature::Custom => ToolpathRole::Custom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hfw_engine::{PathKind, PlannedSlice as PlannedLayer, V2};

    fn path(points: &[(f64, f64)], width: f64, closed: bool, kind: PathKind) -> HfwPath {
        HfwPath {
            pts: points.iter().map(|(x, y)| V2::new(*x, *y)).collect(),
            width: vec![width; points.len()],
            closed,
            kind,
            flow: 1.0,
            overhang: 0.0,
            object: 0,
        }
    }

    fn layer(index: usize, z: f64, paths: Vec<HfwPath>) -> PlannedLayer {
        PlannedLayer {
            index,
            bottom_z: z - 0.2,
            slice_z: z - 0.1,
            print_z: z,
            reference: Vec::new(),
            paths,
            counts: Default::default(),
            vase: false,
            first: index == 0,
        }
    }

    fn job(layers: Vec<PlannedLayer>) -> Job {
        Job {
            mesh_diagnostics: Default::default(),
            repair: Default::default(),
            layers,
            metrics: Vec::new(),
            volume: (0.0, 0.0),
            stats: Default::default(),
            worst_layer_ms: 0.0,
            worst_layer: 0,
            skipped: Vec::new(),
            markers: Vec::new(),
            in_layer: Vec::new(),
            seam_paint: Vec::new(),
        }
    }

    #[test]
    fn an_open_path_becomes_one_bead_per_segment() {
        let toolpath = toolpath_from_job(&job(vec![layer(
            0,
            0.2,
            vec![path(
                &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)],
                0.45,
                false,
                PathKind::Side(0),
            )],
        )]));
        assert_eq!(toolpath.move_count(), 2);
        assert_eq!(toolpath.layers.len(), 1);
        assert_eq!(toolpath.moves[0].role, ToolpathRole::OuterWall);
        assert!((toolpath.moves[0].width_start_mm - 0.45).abs() < 1e-5);
        assert!((toolpath.moves[0].start.z - 0.2).abs() < 1e-5);
        assert!((toolpath.moves[1].end.y - 10.0).abs() < 1e-5);
    }

    #[test]
    fn a_closed_path_contributes_its_closing_segment() {
        let toolpath = toolpath_from_job(&job(vec![layer(
            0,
            0.2,
            vec![path(
                &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
                0.5,
                true,
                PathKind::Side(1),
            )],
        )]));
        assert_eq!(toolpath.move_count(), 4, "a square loop is four beads");
        assert_eq!(toolpath.moves[3].end, toolpath.moves[0].start);
        assert_eq!(toolpath.moves[0].role, ToolpathRole::InnerWall);
    }

    #[test]
    fn widths_are_kept_per_end_because_beads_taper() {
        let mut tapered = path(&[(0.0, 0.0), (10.0, 0.0)], 0.4, false, PathKind::Infill);
        tapered.width = vec![0.3, 0.8];
        let toolpath = toolpath_from_job(&job(vec![layer(0, 0.2, vec![tapered])]));
        assert!((toolpath.moves[0].width_start_mm - 0.3).abs() < 1e-5);
        assert!((toolpath.moves[0].width_end_mm - 0.8).abs() < 1e-5);
    }

    #[test]
    fn the_layer_table_matches_the_planned_layers() {
        let toolpath = toolpath_from_job(&job(vec![
            layer(
                0,
                0.2,
                vec![path(
                    &[(0.0, 0.0), (10.0, 0.0)],
                    0.45,
                    false,
                    PathKind::Side(0),
                )],
            ),
            layer(
                1,
                0.4,
                vec![
                    path(&[(0.0, 0.0), (10.0, 0.0)], 0.45, false, PathKind::Side(0)),
                    path(&[(0.0, 5.0), (10.0, 5.0)], 0.45, false, PathKind::Infill),
                ],
            ),
        ]));
        assert_eq!(toolpath.layer_count(), 2);
        assert_eq!(toolpath.layers[0].move_count, 1);
        assert_eq!(toolpath.layers[1].first_move, 1);
        assert_eq!(toolpath.layers[1].move_count, 2);
        assert!((toolpath.layers[1].print_z - 0.4).abs() < 1e-5);
        assert!(
            (toolpath.layers[1].bottom_z - 0.2).abs() < 1e-5,
            "the layer bottom is what gives a bead its thickness"
        );
        assert_eq!(
            toolpath.roles_used(),
            vec![ToolpathRole::OuterWall, ToolpathRole::Sparse]
        );
    }

    #[test]
    fn zero_width_segments_are_not_drawn() {
        let mut invisible = path(&[(0.0, 0.0), (10.0, 0.0)], 0.0, false, PathKind::Infill);
        invisible.width = vec![0.0, 0.0];
        let toolpath = toolpath_from_job(&job(vec![layer(0, 0.2, vec![invisible])]));
        assert_eq!(
            toolpath.move_count(),
            0,
            "nothing is deposited, nothing is drawn"
        );
    }

    #[test]
    fn a_short_width_list_falls_back_instead_of_panicking() {
        let mut short = path(
            &[(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)],
            0.4,
            false,
            PathKind::Infill,
        );
        short.width = vec![0.4];
        let toolpath = toolpath_from_job(&job(vec![layer(0, 0.2, vec![short])]));
        assert_eq!(toolpath.move_count(), 2);
        assert!((toolpath.moves[1].width_end_mm - 0.4).abs() < 1e-5);
    }
}

#[cfg(test)]
mod diagnose_benchy {
    use crate::load_model;
    use nextlayer_core::Placement;
    use std::collections::BTreeMap;

    /// Slices a model on the demo profile and reports what the *plan* looks like: how
    /// many beads per role, their widths, and the spacings between wall loops. This is
    /// the tool that answered "is the blockiness the engine or the renderer?": a plan
    /// with 0.4 mm beads spaced 0.4 mm tiles exactly, so the renderer is at fault, not
    /// HFW.
    ///
    /// Run it with
    /// `NEXTLAYER_DIAG_MODEL=~/Downloads/3DBenchy.stl \
    ///  cargo test -p nextlayer-hfw diagnose_benchy -- --ignored --nocapture`.
    /// A cube has four straight sides, so the spacing between wall loops is readable
    /// directly: the perpendicular offsets of one side's beads, sorted.
    #[test]
    #[ignore]
    fn wall_loop_spacing_on_a_cube() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let mesh = load_model(diagnostic_model()).expect("the diagnostic model should load");
        let mut document = nextlayer_core::Document::new();
        let id = document.add("cube.stl", mesh);
        document.set_placement(
            id,
            Placement::translated(glam::Vec3::new(100.0, 100.0, 0.0)),
        );
        let profile = crate::slice::Profile::from_bundle(
            root.join("bundle"),
            "Demo Klipper 220",
            "0.20mm Demo",
            "Demo PLA",
        )
        .expect("profile");
        let result = crate::slice::slice_document(&document, &profile).expect("slice");
        let toolpath = &result.toolpath;
        let layer = toolpath.layer(20).expect("layer");
        println!("layer 20 beads {}", layer.move_count);
        // beads whose path runs along +X (the cube's sides) and near y = 100 (a fixed side)
        let mut offsets: Vec<f32> = Vec::new();
        for bead in toolpath.moves.iter().filter(|bead| bead.layer == 20) {
            let along = (bead.end - bead.start).normalize_or_zero();
            if along.x.abs() > 0.95 && (bead.start.x - 100.0).abs() < 30.0 {
                offsets.push(bead.start.y - 100.0);
            }
        }
        offsets.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut unique: Vec<f32> = Vec::new();
        for offset in &offsets {
            if unique
                .last()
                .is_none_or(|last: &f32| (last - offset).abs() > 0.02)
            {
                unique.push(*offset);
            }
        }
        println!("distinct y offsets from 100: {:?}", unique);
        let mut differences: Vec<f32> = unique.windows(2).map(|pair| pair[1] - pair[0]).collect();
        differences.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("spacings between wall loops: {:?}", differences);
    }

    /// Do beads of one role tile exactly, or leave a gap a preview would draw as a stripe?
    ///
    /// This is the measurement behind D102: on the Benchy's top surface the perpendicular gap
    /// between adjacent parallel beads of one role is **-0.000 mm** — they tile exactly, so a
    /// renderer that draws each bead at its printed width produces one flat slab. The stripes a
    /// reference previewer shows are therefore a *rendering* choice (a seam or a grooved bead),
    /// not a fact of the plan.
    ///
    /// Run it with
    /// `NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl \
    ///  cargo test -p nextlayer-hfw do_beads_tile -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn do_beads_tile() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let mesh = load_model(diagnostic_model()).expect("model");
        let mut document = nextlayer_core::Document::new();
        let id = document.add("model.stl", mesh);
        document.set_placement(
            id,
            Placement::translated(glam::Vec3::new(100.0, 100.0, 0.0)),
        );
        let profile = crate::slice::Profile::from_bundle(
            root.join("bundle"),
            "Demo Klipper 220",
            "0.20mm Demo",
            "Demo PLA",
        )
        .expect("profile");
        let result = crate::slice::slice_document(&document, &profile).expect("slice");
        let toolpath = &result.toolpath;
        for role in [
            nextlayer_core::ToolpathRole::TopSolid,
            nextlayer_core::ToolpathRole::Solid,
            nextlayer_core::ToolpathRole::OuterWall,
            nextlayer_core::ToolpathRole::InnerWall,
        ] {
            let mut gaps: Vec<f32> = Vec::new();
            for layer_index in 0..toolpath.layer_count() {
                let beads: Vec<&nextlayer_core::ToolpathMove> = toolpath
                    .moves
                    .iter()
                    .filter(|bead| bead.layer as usize == layer_index && bead.role == role)
                    .collect();
                for bead in &beads {
                    let along = (bead.end - bead.start).normalize_or_zero();
                    if along.length_squared() < 0.5 {
                        continue;
                    }
                    let perp = glam::Vec2::new(-along.y, along.x);
                    let mut nearest = f32::INFINITY;
                    for other in &beads {
                        if std::ptr::eq(*bead, *other) {
                            continue;
                        }
                        let other_along = (other.end - other.start).normalize_or_zero();
                        if other_along.dot(along).abs() < 0.9 {
                            continue;
                        }
                        let offset = other.start - bead.start;
                        let side = (offset.x * perp.x + offset.y * perp.y).abs();
                        let ahead = (offset.x * along.x + offset.y * along.y).abs();
                        if ahead > 0.5 || side < 1e-3 {
                            continue;
                        }
                        nearest = nearest.min(side);
                    }
                    if nearest.is_finite() {
                        gaps.push(nearest - bead.max_width_mm());
                    }
                }
            }
            if gaps.is_empty() {
                continue;
            }
            gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
            println!(
                "{:12} n={:6} gap min {:+.3} median {:+.3} max {:+.3}",
                role.label(),
                gaps.len(),
                gaps.first().copied().unwrap_or(0.0),
                gaps[gaps.len() / 2],
                gaps.last().copied().unwrap_or(0.0)
            );
        }
    }

    /// What roles one layer really holds.
    ///
    /// A preview that shows wall-coloured bars across a filled top surface is either a plan with
    /// walls there or a renderer drawing the layer below through a gap, and the two look the same
    /// in a photograph. This prints the plan's answer for the topmost layer (and the first twelve
    /// beads, with their coordinates) so the question is settled by data.
    ///
    /// Run it with
    /// `NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl \
    ///  cargo test -p nextlayer-hfw roles_on_the_top_layer -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn roles_on_the_top_layer() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let mesh = load_model(diagnostic_model()).expect("model");
        let mut document = nextlayer_core::Document::new();
        let id = document.add("model.stl", mesh);
        document.set_placement(
            id,
            Placement::translated(glam::Vec3::new(100.0, 100.0, 0.0)),
        );
        let profile = crate::slice::Profile::from_bundle(
            root.join("bundle"),
            "Demo Klipper 220",
            "0.20mm Demo",
            "Demo PLA",
        )
        .expect("profile");
        let result = crate::slice::slice_document(&document, &profile).expect("slice");
        let toolpath = &result.toolpath;
        let top = toolpath.layer_count().saturating_sub(1);
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for bead in toolpath
            .moves
            .iter()
            .filter(|bead| bead.layer as usize == top)
        {
            *counts.entry(bead.role.label()).or_default() += 1;
        }
        println!("layer {top} roles: {counts:?}");
        for bead in toolpath
            .moves
            .iter()
            .filter(|bead| bead.layer as usize == top)
            .take(12)
        {
            println!(
                "  {:14} ({:.1},{:.1}) -> ({:.1},{:.1}) width {:.2}",
                bead.role.label(),
                bead.start.x,
                bead.start.y,
                bead.end.x,
                bead.end.y,
                bead.max_width_mm()
            );
        }
    }

    /// The model a diagnostic slices: `NEXTLAYER_DIAG_MODEL`, else the checked-in cube.
    fn diagnostic_model() -> std::path::PathBuf {
        std::env::var_os("NEXTLAYER_DIAG_MODEL")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../fixtures/models/cube_20mm_binary.stl")
            })
    }

    #[test]
    #[ignore]
    fn what_the_plan_looks_like() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let model = diagnostic_model();
        let mesh = load_model(&model).expect("the diagnostic model should load");
        let mut document = nextlayer_core::Document::new();
        let id = document.add("3DBenchy.stl", mesh);
        document.set_placement(
            id,
            Placement::translated(glam::Vec3::new(100.0, 100.0, 0.0)),
        );
        let profile = crate::slice::Profile::from_bundle(
            root.join("bundle"),
            "Demo Klipper 220",
            "0.20mm Demo",
            "Demo PLA",
        )
        .expect("profile");
        let result = crate::slice::slice_document(&document, &profile).expect("slice");
        let toolpath = &result.toolpath;
        println!(
            "layers {} beads {} roles {:?}",
            toolpath.layer_count(),
            toolpath.move_count(),
            toolpath.roles_used()
        );

        // Per-role bead widths: if a bead is narrower than the spacing the layer looks
        // striped.
        let mut widths: BTreeMap<&str, Vec<f32>> = BTreeMap::new();
        for bead in &toolpath.moves {
            widths
                .entry(bead.role.label())
                .or_default()
                .push(bead.max_width_mm());
        }
        for (role, values) in &widths {
            let mut sorted = values.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let median = sorted[sorted.len() / 2];
            println!(
                "{role:18} beads {:6} width min {:.3} median {:.3} max {:.3}",
                values.len(),
                sorted.first().copied().unwrap_or(0.0),
                median,
                sorted.last().copied().unwrap_or(0.0)
            );
        }

        // Does the plan leave seams? For one layer, the perpendicular distance between
        // *adjacent parallel* beads of the same role, minus their widths, is the gap a
        // preview would show as a stripe. Negative means they overlap.
        let layer_index = 120.min(toolpath.layer_count().saturating_sub(1));
        let layer = toolpath.layer(layer_index as u32).expect("layer");
        println!(
            "\nlayer {layer_index}: print_z {:.2} bottom_z {:.2} beads {}",
            layer.print_z, layer.bottom_z, layer.move_count
        );
        let mut by_role: BTreeMap<&str, Vec<&nextlayer_core::ToolpathMove>> = BTreeMap::new();
        for bead in toolpath
            .moves
            .iter()
            .filter(|bead| bead.layer as usize == layer_index)
        {
            by_role.entry(bead.role.label()).or_default().push(bead);
        }
        for (role, beads) in &by_role {
            let mut gaps: Vec<f32> = Vec::new();
            for (index, bead) in beads.iter().enumerate() {
                let along = (bead.end - bead.start).normalize_or_zero();
                if along.length_squared() < 0.5 {
                    continue;
                }
                let perp = glam::Vec2::new(-along.y, along.x);
                let span_a = (bead.end - bead.start).length();
                for (other_index, other) in beads.iter().enumerate() {
                    if other_index == index {
                        continue;
                    }
                    let other_along = (other.end - other.start).normalize_or_zero();
                    if other_along.dot(along).abs() < 0.9 {
                        continue;
                    }
                    // Is the other bead *alongside* this one, not after it?
                    let offset = other.start - bead.start;
                    let side = offset.x * perp.x + offset.y * perp.y;
                    let ahead = offset.x * along.x + offset.y * along.y;
                    if side.abs() < 1e-3 {
                        continue; // collinear: the next bead of the same path
                    }
                    if ahead > span_a * 0.5 || ahead < -span_a * 1.5 {
                        continue; // not side by side
                    }
                    let widths = 0.5 * (bead.max_width_mm() + other.max_width_mm());
                    gaps.push(side.abs() - widths);
                }
            }
            if gaps.is_empty() {
                println!("{role:18} no adjacent parallel bead in this layer");
                continue;
            }
            gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
            println!(
                "{role:18} adjacent gaps: min {:+.3} median {:+.3} max {:+.3} mm (n={})",
                gaps.first().copied().unwrap_or(0.0),
                gaps[gaps.len() / 2],
                gaps.last().copied().unwrap_or(0.0),
                gaps.len()
            );
        }
    }
}
