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
use nextlayer_core::{MoveKind, Toolpath, ToolpathLayer, ToolpathMove, ToolpathRole};

/// Converts a planned job into preview geometry.
///
/// One bead per segment, a closed path contributing its closing segment too, so the
/// preview shows the loop the printer will actually close.
///
/// `bottom_layers` is how many of the lowest layers are solid skin on the underside: HFW plans
/// them as ordinary solid infill, and a preview that calls them that loses the one role the
/// reference colours differently (D109). Zero means "do not split them".
pub fn toolpath_from_job(job: &Job, bottom_layers: usize) -> Toolpath {
    toolpath_from_job_with_skirt(job, bottom_layers, &[])
}

/// The same toolpath with the first layer's adhesion skirt in it.
///
/// The skirt is printed by the G-code writer from the profile — `skirt_loops`, `skirt_distance`,
/// `min_skirt_length` — and the writer's own paths never reached the plan, so the preview had no
/// `Skirt` row where PrusaSlicer's and Orca's both do. The paths come from
/// `hfw_gcode::skirt_paths`, the function the writer itself calls, so this is not a second
/// generator that could disagree with the file.
pub fn toolpath_from_job_with_skirt(
    job: &Job,
    bottom_layers: usize,
    skirt: &[hfw_gcode::Path],
) -> Toolpath {
    let mut moves = Vec::new();
    let mut layers = Vec::with_capacity(job.layers.len());

    for (index, layer) in job.layers.iter().enumerate() {
        let first_move = moves.len() as u32;
        let z = layer.print_z as f32;
        let underside = index < bottom_layers;
        let skirt_here: &[hfw_gcode::Path] = if index == 0 { skirt } else { &[] };
        for (path_index, path) in layer.paths.iter().enumerate() {
            push_path(
                &mut moves,
                path,
                z,
                index as u32,
                path_index as u32,
                underside,
            );
        }
        // The skirt is printed before anything else on the first layer, so it is drawn first too:
        // its index is past the plan's own paths, and its rank in the file is negative.
        for (offset, path) in skirt_here.iter().enumerate() {
            push_skirt(
                &mut moves,
                path,
                z,
                index as u32,
                (layer.paths.len() + offset) as u32,
            );
        }
        layers.push(ToolpathLayer {
            print_z: z,
            bottom_z: layer.bottom_z as f32,
            first_move,
            move_count: moves.len() as u32 - first_move,
            seconds: 0.0,
        });
    }

    Toolpath { layers, moves }
}

/// Appends one of the writer's own paths — the skirt — with its role.
fn push_skirt(
    moves: &mut Vec<ToolpathMove>,
    path: &hfw_gcode::Path,
    z: f32,
    layer: u32,
    index_in_layer: u32,
) {
    let count = path.pts.len();
    if count < 2 {
        return;
    }
    let width_at = |index: usize| -> f32 {
        path.width
            .get(index)
            .or_else(|| path.width.last())
            .copied()
            .unwrap_or(0.0)
            .max(0.0) as f32
    };
    let segments = if path.closed { count } else { count - 1 };
    for index in 0..segments {
        let next = (index + 1) % count;
        let start = path.pts[index];
        let end = path.pts[next];
        let (width_start_mm, width_end_mm) = (width_at(index), width_at(next));
        if width_start_mm <= 0.0 && width_end_mm <= 0.0 {
            continue;
        }
        moves.push(ToolpathMove {
            start: glam::Vec3::new(start.x as f32, start.y as f32, z),
            end: glam::Vec3::new(end.x as f32, end.y as f32, z),
            width_start_mm,
            width_end_mm,
            role: ToolpathRole::Skirt,
            layer,
            path: index_in_layer,
            kind: MoveKind::Extrude,
            // The Job-based converter has no writer plan, so no printing values: zero means
            // "not known here", and `toolpath_from_moves` is the path that carries them (D174).
            speed_mm_s: 0.0,
            flow_mm3_s: 0.0,
            fan_percent: 0.0,
            temperature_c: 0.0,
        });
    }
}

/// Appends one polyline's segments, respecting per-vertex widths.
fn push_path(
    moves: &mut Vec<ToolpathMove>,
    path: &HfwPath,
    z: f32,
    layer: u32,
    index_in_layer: u32,
    underside: bool,
) {
    if path.pts.len() < 2 {
        return;
    }
    let role = role_of(path, underside);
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
            path: index_in_layer,
            kind: MoveKind::Extrude,
            // The Job-based converter has no writer plan, so no printing values: zero means
            // "not known here", and `toolpath_from_moves` is the path that carries them (D174).
            speed_mm_s: 0.0,
            flow_mm3_s: 0.0,
            fan_percent: 0.0,
            temperature_c: 0.0,
        });
    }
}

/// The preview role for a path, using HFW's own classifier.
///
/// Two of the reference's roles are refinements of HFW's classes rather than classes of their
/// own, and both are read from data the plan already carries (D109):
///
/// * an **overhang wall** is a perimeter with air under it — `Line::overhang` is the share of the
///   path the engine measured as unsupported, so half or more makes it the reference's
///   `Overhang wall`;
/// * a **bottom surface** is solid skin on the lowest layers, which HFW plans as plain solid.
///
/// `Internal bridge` used to be absent for the same reason, and stopped being absent when HFW grew
/// the class (HFW DECISION-21): a skin line printed over sparse infill now arrives as its own kind,
/// so the row lights up on its own. `Wipe tower` is still absent — HFW has no wipe tower, and a row
/// for it would be a legend entry that can never light up.
fn role_of(path: &HfwPath, underside: bool) -> ToolpathRole {
    if matches!(hfw_gcode::feature_of(path.kind), hfw_gcode::Feature::Solid) && underside {
        return ToolpathRole::BottomSurface;
    }
    if matches!(
        hfw_gcode::feature_of(path.kind),
        hfw_gcode::Feature::Outer | hfw_gcode::Feature::Inner
    ) && path.overhang >= 0.5
    {
        return ToolpathRole::Overhang;
    }
    match hfw_gcode::feature_of(path.kind) {
        hfw_gcode::Feature::Skirt => ToolpathRole::Skirt,
        hfw_gcode::Feature::Brim => ToolpathRole::Brim,
        hfw_gcode::Feature::Bridge => ToolpathRole::Bridge,
        hfw_gcode::Feature::InternalBridge => ToolpathRole::InternalBridge,
        hfw_gcode::Feature::Support => ToolpathRole::Support,
        hfw_gcode::Feature::SupportInterface => ToolpathRole::SupportInterface,
        hfw_gcode::Feature::Outer => ToolpathRole::OuterWall,
        hfw_gcode::Feature::Inner => ToolpathRole::InnerWall,
        // HFW calls the medial-axis strand "thin" and writes its G-code label as `Gap infill`:
        // one role, and the reference's name for it is Gap fill (D109).
        hfw_gcode::Feature::Thin => ToolpathRole::GapFill,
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
        let toolpath = toolpath_from_job(
            &job(vec![layer(
                0,
                0.2,
                vec![path(
                    &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)],
                    0.45,
                    false,
                    PathKind::Side(0),
                )],
            )]),
            0,
        );
        assert_eq!(toolpath.move_count(), 2);
        assert_eq!(toolpath.layers.len(), 1);
        assert_eq!(toolpath.moves[0].role, ToolpathRole::OuterWall);
        assert!((toolpath.moves[0].width_start_mm - 0.45).abs() < 1e-5);
        assert!((toolpath.moves[0].start.z - 0.2).abs() < 1e-5);
        assert!((toolpath.moves[1].end.y - 10.0).abs() < 1e-5);
    }

    #[test]
    fn a_closed_path_contributes_its_closing_segment() {
        let toolpath = toolpath_from_job(
            &job(vec![layer(
                0,
                0.2,
                vec![path(
                    &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
                    0.5,
                    true,
                    PathKind::Side(1),
                )],
            )]),
            0,
        );
        assert_eq!(toolpath.move_count(), 4, "a square loop is four beads");
        assert_eq!(toolpath.moves[3].end, toolpath.moves[0].start);
        assert_eq!(toolpath.moves[0].role, ToolpathRole::InnerWall);
    }

    #[test]
    fn widths_are_kept_per_end_because_beads_taper() {
        let mut tapered = path(&[(0.0, 0.0), (10.0, 0.0)], 0.4, false, PathKind::Infill);
        tapered.width = vec![0.3, 0.8];
        let toolpath = toolpath_from_job(&job(vec![layer(0, 0.2, vec![tapered])]), 0);
        assert!((toolpath.moves[0].width_start_mm - 0.3).abs() < 1e-5);
        assert!((toolpath.moves[0].width_end_mm - 0.8).abs() < 1e-5);
    }

    #[test]
    fn the_layer_table_matches_the_planned_layers() {
        let toolpath = toolpath_from_job(
            &job(vec![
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
            ]),
            0,
        );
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
        let toolpath = toolpath_from_job(&job(vec![layer(0, 0.2, vec![invisible])]), 0);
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
        let toolpath = toolpath_from_job(&job(vec![layer(0, 0.2, vec![short])]), 0);
        assert_eq!(toolpath.move_count(), 2);
        assert!((toolpath.moves[1].width_end_mm - 0.4).abs() < 1e-5);
    }
}

// This module was a set of nine `#[ignore]` diagnostics. Two of them are gates now, because what
// they measured is a rule the plan must obey: `roles_on_the_top_layer` (a solid box's top layer is
// top surface inside its own walls, never sparse, never a bridge — the role is the preview's colour)
// and `how_loops_close` (every chain closes to within the join threshold, and no two consecutive
// beads reverse). The rest print a table a human reads and assert nothing; each says so on its own
// attribute, with the environment it needs. That decision is D130 in `docs/DECISIONS.md`, and the
// rule is: a diagnostic becomes a gate when its question has a number with a right answer.
#[cfg(test)]
mod diagnose_benchy {
    use crate::load_model;
    use nextlayer_core::{Placement, ToolpathRole};
    use std::collections::BTreeMap;

    /// How close two bead ends must be to count as one joint, in millimetres: the renderer sweeps one
    /// chain where consecutive ends agree to this, so a diagnostic must use the same number.
    const JOIN_MM: f32 = 0.01;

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
    #[ignore = "diagnostic: prints one side's wall-loop offsets; run by hand with NEXTLAYER_DIAG_MODEL"]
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
    #[ignore = "diagnostic: prints whether the beads on a side tile exactly; run by hand with NEXTLAYER_DIAG_MODEL"]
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

    /// How a layer's loops close: the distance from a chain's last end back to its first start,
    /// and the angle between the two, per role.
    ///
    /// How a layer's loops close: the distance from a chain's last end back to its first start,
    /// and the sharpest turn between two consecutive beads. Gated.
    ///
    /// A perimeter that closes should land back on its own start: a close that overshoots draws a
    /// tab, and with an aligned seam it draws that tab in the same place on every layer, which is
    /// how it reads as a bump on a wall. Two invariants, both asserted on the cube — every chain
    /// closes to within the join threshold the renderer sweeps at (0.01 mm), and no two consecutive
    /// beads reverse by more than 100 degrees, because a reversal is a fold and no bead can follow
    /// one. It ran as a diagnostic until 2026-12-08, and the cube's table (3 chains, all at
    /// 0.000 mm, 0 spikes) is what the assertions now hold.
    ///
    /// The cube is the fixture and not `diagnostic_model()`: an assertion needs the same model every
    /// run. The owner's Benchy is where the folds were found (`docs/STATE.md`), and running this
    /// diagnostic by hand on it is still how a new fold is located.
    #[test]
    fn how_loops_close() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let layer_index: u32 = 46;
        let mesh = load_model(root.join("models/cube_20mm_binary.stl")).expect("the cube loads");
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
        let beads: Vec<&nextlayer_core::ToolpathMove> = result
            .toolpath
            .moves
            .iter()
            .filter(|bead| bead.layer == layer_index)
            .filter(|bead| {
                matches!(
                    bead.role,
                    nextlayer_core::ToolpathRole::OuterWall
                        | nextlayer_core::ToolpathRole::InnerWall
                )
            })
            .collect();
        // Walk the beads in order and start a new chain wherever an end does not continue.
        let mut chains: Vec<(usize, usize)> = Vec::new();
        let mut start = 0;
        for index in 1..=beads.len() {
            let breaks =
                index == beads.len() || beads[index].start.distance(beads[index - 1].end) > 0.01;
            if breaks {
                chains.push((start, index));
                start = index;
            }
        }
        let mut worst: Vec<(f32, f32, usize)> = Vec::new();
        for (from, to) in chains.iter().copied() {
            let first = beads[from];
            let last = beads[to - 1];
            let gap = last.end.distance(first.start);
            let turn = (last.end - last.start)
                .normalize_or_zero()
                .dot((first.end - first.start).normalize_or_zero());
            worst.push((gap, turn, to - from));
        }
        // A spike: consecutive beads that turn by more than 100 degrees. On a smooth curve the
        // turn between two 0.4 mm chords is a couple of degrees, so a reversal is a defect.
        let mut spikes = 0;
        for pair in beads.windows(2) {
            if pair[1].start.distance(pair[0].end) > 0.01 {
                continue;
            }
            let before = (pair[0].end - pair[0].start).normalize_or_zero();
            let after = (pair[1].end - pair[1].start).normalize_or_zero();
            let turn = before.dot(after).clamp(-1.0, 1.0).acos().to_degrees();
            if turn > 100.0 {
                spikes += 1;
                if spikes <= 12 {
                    println!(
                        "  SPIKE {turn:.0} deg at ({:.2},{:.2}) -> ({:.2},{:.2}) then ({:.2},{:.2})",
                        pair[0].start.x,
                        pair[0].start.y,
                        pair[0].end.x,
                        pair[0].end.y,
                        pair[1].end.x,
                        pair[1].end.y
                    );
                }
            }
        }
        println!("  {spikes} spikes over 100 degrees");
        worst.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        println!("layer {layer_index}: {} chains", chains.len());
        for (gap, turn, length) in worst.iter().take(12) {
            println!("  close gap {gap:.3} mm, last-vs-first direction {turn:+.2}, {length} beads");
        }
        assert!(
            !chains.is_empty(),
            "layer {layer_index} planned no wall chain at all"
        );
        for (gap, turn, length) in worst.iter() {
            assert!(
                *gap <= 0.01,
                "a {length}-bead chain closes {gap:.3} mm from its own start, which draws a tab \
                 (last-vs-first direction {turn:+.2})"
            );
        }
        assert_eq!(
            spikes, 0,
            "two consecutive beads reverse by more than 100 degrees, which is a fold and no bead \
             can follow one"
        );
    }

    /// Beads per layer, and per role, to find a layer the plan left empty or short.
    ///
    /// The owner reported "the bottom of the cabin is floating, like it is missing a layer", which
    /// is either a plan with a gap at one height or a drawing that hides one.
    #[test]
    #[ignore = "diagnostic: prints beads per layer and role to find an empty layer; run by hand with NEXTLAYER_DIAG_MODEL"]
    fn beads_per_layer() {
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
        let mut counts = vec![0usize; toolpath.layer_count()];
        for bead in &toolpath.moves {
            if let Some(slot) = counts.get_mut(bead.layer as usize) {
                *slot += 1;
            }
        }
        let median = {
            let mut sorted = counts.clone();
            sorted.sort_unstable();
            sorted[sorted.len() / 2]
        };
        println!("median {median} beads per layer");
        for (index, count) in counts.iter().enumerate() {
            if *count < median / 2 {
                println!("  layer {index} has only {count} beads");
            }
        }
    }

    /// Beads of one layer that are shorter than a bead is wide, with their coordinates: the
    /// owner's report of "little bumps on the outer walls at the front curves" has to be settled as
    /// plan or drawing, and a bump that is a *run of short beads* is in the plan.
    ///
    /// `NEXTLAYER_DIAG_LAYER` picks the layer (46 by default).
    #[test]
    #[ignore = "diagnostic: prints beads shorter than a bead is wide; run by hand with NEXTLAYER_DIAG_MODEL and NEXTLAYER_DIAG_LAYER"]
    fn short_beads_on_one_layer() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let layer_index: u32 = std::env::var("NEXTLAYER_DIAG_LAYER")
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(46);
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
        let mut short = 0;
        let mut total = 0;
        for bead in toolpath
            .moves
            .iter()
            .filter(|bead| bead.layer == layer_index)
        {
            total += 1;
            let length = (bead.end - bead.start).length();
            if length < bead.max_width_mm() * 2.0 {
                short += 1;
                if short <= 24 {
                    println!(
                        "  {:12} len {:.2} ({:.2},{:.2}) -> ({:.2},{:.2}) w {:.2}",
                        bead.role.label(),
                        length,
                        bead.start.x,
                        bead.start.y,
                        bead.end.x,
                        bead.end.y,
                        bead.max_width_mm()
                    );
                }
            }
        }
        println!("layer {layer_index}: {total} beads, {short} shorter than two widths");
        // Thin-wall beads are the other candidate for a spur: print every one of them.
        for bead in toolpath.moves.iter().filter(|bead| {
            bead.layer == layer_index && bead.role == nextlayer_core::ToolpathRole::GapFill
        }) {
            println!(
                "  THIN ({:.2},{:.2}) -> ({:.2},{:.2}) len {:.2} w {:.2}",
                bead.start.x,
                bead.start.y,
                bead.end.x,
                bead.end.y,
                (bead.end - bead.start).length(),
                bead.max_width_mm()
            );
        }
    }

    /// Every wall loop on each of a run of layers, with its count and bounding box.
    ///
    /// A stack with a layer missing shows up as a loop that is there, there, gone, there; a wall
    /// whose layer was planned at the wrong size shows up as a box that jumps.
    ///
    /// `NEXTLAYER_DIAG_LAYERS` is `first:last` (default `30:60`).
    #[test]
    #[ignore = "diagnostic: prints loop counts across a range of layers; run by hand with NEXTLAYER_DIAG_MODEL and NEXTLAYER_DIAG_LAYERS"]
    fn wall_loops_per_layer() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let range = std::env::var("NEXTLAYER_DIAG_LAYERS").unwrap_or_else(|_| "30:60".to_owned());
        let (first, last) = range.split_once(':').expect("first:last");
        let first: u32 = first.parse().expect("first layer");
        let last: u32 = last.parse().expect("last layer");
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
        let moves = &result.toolpath.moves;
        for layer in first..=last {
            let beads: Vec<&nextlayer_core::ToolpathMove> = moves
                .iter()
                .filter(|bead| bead.layer == layer)
                .filter(|bead| {
                    matches!(
                        bead.role,
                        nextlayer_core::ToolpathRole::OuterWall
                            | nextlayer_core::ToolpathRole::InnerWall
                    )
                })
                .collect();
            // One box per path, in path order, so the same loop can be followed layer to layer.
            let mut boxes: Vec<(u32, usize, [f32; 4])> = Vec::new();
            for bead in &beads {
                let point = [bead.start.x, bead.start.y];
                match boxes.last_mut() {
                    Some((path, count, bounds)) if *path == bead.path => {
                        *count += 1;
                        bounds[0] = bounds[0].min(point[0]);
                        bounds[1] = bounds[1].min(point[1]);
                        bounds[2] = bounds[2].max(point[0]);
                        bounds[3] = bounds[3].max(point[1]);
                    }
                    _ => boxes.push((bead.path, 1, [point[0], point[1], point[0], point[1]])),
                }
            }
            let summary: Vec<String> = boxes
                .iter()
                .map(|(path, count, b)| {
                    format!(
                        "p{path}:{count}@{:.0},{:.0}-{:.0},{:.0}",
                        b[0], b[1], b[2], b[3]
                    )
                })
                .collect();
            // What is *inside* the cabin's footprint on this layer, by role: a floor that is
            // missing shows up here as a layer with walls and nothing between them.
            let mut inside: std::collections::BTreeMap<&str, usize> =
                std::collections::BTreeMap::new();
            for bead in moves.iter().filter(|bead| bead.layer == layer) {
                if bead.start.x > 74.0
                    && bead.start.x < 106.0
                    && bead.start.y > 89.0
                    && bead.start.y < 111.0
                {
                    *inside.entry(bead.role.label()).or_default() += 1;
                }
            }
            println!("  inside {layer:3}: {inside:?}");
            println!(
                "layer {layer:3}: {} wall beads, {} loops | {}",
                beads.len(),
                boxes.len(),
                summary.join("  ")
            );
        }
    }

    /// How sharply the wall path turns, bead by bead, on one layer.
    ///
    /// A preview that shows teeth up a wall is drawing what the plan gave it: this measures whether
    /// the plan's polyline is smooth (a couple of degrees a joint on a 2 mm chord) or jagged (tens
    /// of degrees at bead scale, which a swept tube renders as a notch per bead).
    ///
    /// `NEXTLAYER_DIAG_LAYER` picks the layer (54 by default).
    #[test]
    #[ignore = "diagnostic: prints the turn between consecutive beads; run by hand with NEXTLAYER_DIAG_MODEL and NEXTLAYER_DIAG_LAYER"]
    fn how_sharply_the_walls_turn() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let layer_index: u32 = std::env::var("NEXTLAYER_DIAG_LAYER")
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(54);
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
        let beads: Vec<&nextlayer_core::ToolpathMove> = result
            .toolpath
            .moves
            .iter()
            .filter(|bead| bead.layer == layer_index)
            .filter(|bead| bead.role == nextlayer_core::ToolpathRole::OuterWall)
            .collect();
        // Buckets: 0-5 degrees is a smooth curve, 5-20 a chord, over 20 a corner.
        let mut buckets = [0usize; 4];
        let mut worst: Vec<(f32, f32)> = Vec::new();
        for pair in beads.windows(2) {
            let (before, after) = (pair[0], pair[1]);
            if before.end.distance(after.start) > 0.01 {
                continue;
            }
            let heading = |bead: &nextlayer_core::ToolpathMove| {
                let flat =
                    glam::Vec3::new(bead.end.x - bead.start.x, bead.end.y - bead.start.y, 0.0);
                flat.normalize_or_zero()
            };
            let turn = heading(before)
                .dot(heading(after))
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            let length = (after.end - after.start).length();
            match turn {
                t if t < 5.0 => buckets[0] += 1,
                t if t < 20.0 => buckets[1] += 1,
                t if t < 60.0 => buckets[2] += 1,
                _ => buckets[3] += 1,
            }
            if turn >= 20.0 {
                worst.push((turn, length));
            }
        }
        worst.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        println!(
            "layer {layer_index}: {} outer-wall beads; turns under 5 deg {}, 5-20 {}, 20-60 {}, over 60 {}",
            beads.len(),
            buckets[0],
            buckets[1],
            buckets[2],
            buckets[3]
        );
        // The short ones, in order: a duplicated point is a zero-length bead, and a tab is a short
        // bead standing across the wall.
        let shortest = 12;
        let mut shorts: Vec<(f32, &nextlayer_core::ToolpathMove)> = beads
            .iter()
            .map(|bead| ((bead.end - bead.start).length(), *bead))
            .collect();
        shorts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        for (length, bead) in shorts.iter().take(shortest) {
            println!(
                "  short {length:.3} ({:7.3},{:7.3}) -> ({:7.3},{:7.3})",
                bead.start.x, bead.start.y, bead.end.x, bead.end.y
            );
        }
        println!(
            "  sharpest: {:?}",
            worst
                .iter()
                .take(8)
                .map(|(turn, length)| (
                    (turn * 10.0).round() / 10.0,
                    (length * 100.0).round() / 100.0
                ))
                .collect::<Vec<_>>()
        );
    }

    /// Is one layer's geometry all at one height, and how much of it is detached?
    ///
    /// The owner's single-layer captures showed beads that look like they float above the surface
    /// they belong to, and short beads scattered like dots along the perimeters. Both are questions
    /// about the plan, and this answers them: the heights a layer's beads actually use, the beads
    /// that touch nothing of their own role, and the chains a renderer would sweep (with the ends
    /// that would need a lid).
    ///
    /// `NEXTLAYER_DIAG_LAYER` picks the layer (54 by default).
    #[test]
    #[ignore = "diagnostic: prints one layer's heights and chains; run by hand with NEXTLAYER_DIAG_MODEL and NEXTLAYER_DIAG_LAYER"]
    fn one_layer_is_one_height_and_connected() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let layer_index: u32 = std::env::var("NEXTLAYER_DIAG_LAYER")
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(54);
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
        let beads: Vec<&nextlayer_core::ToolpathMove> = result
            .toolpath
            .moves
            .iter()
            .filter(|bead| bead.layer == layer_index)
            .collect();

        let mut heights: BTreeMap<i64, usize> = BTreeMap::new();
        for bead in &beads {
            for z in [bead.start.z, bead.end.z] {
                *heights.entry((z * 1000.0).round() as i64).or_default() += 1;
            }
        }
        println!(
            "layer {layer_index}: {} beads, heights {heights:?}",
            beads.len()
        );

        let mut chunks: Vec<(usize, bool, f32)> = Vec::new();
        let mut start = 0;
        for index in 1..=beads.len() {
            let breaks = index == beads.len()
                || beads[index].role != beads[index - 1].role
                || beads[index].start.distance(beads[index - 1].end) > JOIN_MM;
            if breaks {
                let length: f32 = beads[start..index]
                    .iter()
                    .map(|bead| (bead.end - bead.start).length())
                    .sum();
                let gap = beads[start].start.distance(beads[index - 1].end);
                let closed = index - start > 2 && gap < JOIN_MM;
                if !closed && index - start > 1 {
                    println!(
                        "  open chain {:14} {} beads, gap {gap:.3} mm, ({:.2},{:.2}) -> ({:.2},{:.2})",
                        beads[start].role.label(),
                        index - start,
                        beads[start].start.x,
                        beads[start].start.y,
                        beads[index - 1].end.x,
                        beads[index - 1].end.y
                    );
                }
                chunks.push((index - start, closed, length));
                start = index;
            }
        }
        let open = chunks.iter().filter(|(_, closed, _)| !*closed).count();
        println!(
            "  {} chains, {open} open, {} of them a single bead",
            chunks.len(),
            chunks.iter().filter(|(count, _, _)| *count == 1).count()
        );
    }

    /// What roles one layer really holds.
    ///
    /// A preview that shows wall-coloured bars across a filled top surface is either a plan with
    /// walls there or a renderer drawing the layer below through a gap, and the two look the same
    /// in a photograph. This prints the plan's answer for the topmost layer (and the first twelve
    /// What roles the top layer holds — gated, because the answer is what the preview paints.
    ///
    /// A preview that shows wall-coloured bars across a filled top surface is either a plan with
    /// walls in it or a renderer drawing the layer below through a gap, and in a photograph the two
    /// look identical. So the plan's own answer is an assertion now: the topmost layer of a solid
    /// box is top surface inside its own walls, and it is neither sparse nor a bridge.
    ///
    /// This is the only test that ties a bead's role to what the plan planned, and the role is the
    /// preview's colour (nextlayer_render::role_color), so a plan that mislabels a bead is caught
    /// here rather than in a photograph. It ran as a diagnostic until 2026-12-08 — ignored, printing
    /// the table — and the cube's table it printed is what the assertions below check.
    ///
    /// The cube is the fixture and not diagnostic_model(): an assertion needs the same model every
    /// run, and the owner's Benchy is not in the repository.
    #[test]
    fn roles_on_the_top_layer() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let mesh = load_model(root.join("models/cube_20mm_binary.stl")).expect("the cube loads");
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
        let beads: Vec<ToolpathRole> = toolpath
            .moves
            .iter()
            .filter(|bead| bead.layer as usize == top)
            .map(|bead| bead.role)
            .collect();
        let has = |role: ToolpathRole| beads.contains(&role);
        assert!(
            has(ToolpathRole::OuterWall) && has(ToolpathRole::InnerWall),
            "the top layer of a cube must carry both walls, it carries {counts:?}"
        );
        assert!(
            has(ToolpathRole::TopSolid),
            "the top layer of a cube is not top surface, which is the preview's brightest \
             colour and the part's visible face: {counts:?}"
        );
        assert!(
            !has(ToolpathRole::Sparse),
            "the top layer of a cube holds sparse infill, so the surface the part shows would \
             be drawn in the infill colour and printed with gaps: {counts:?}"
        );
        assert!(
            !has(ToolpathRole::Bridge) && !has(ToolpathRole::InternalBridge),
            "the top layer of a cube calls itself a bridge, which costs it bridge speed and \
             full fan: {counts:?}"
        );
        // Four sides, four outer-wall beads: a loop that breaks or merges moves this number, and
        // the cube's top layer is the one place where the count is a fact about the shape.
        assert_eq!(
            counts.get("Outer wall").copied().unwrap_or(0),
            4,
            "a cube's top layer has one outer-wall bead per side: {counts:?}"
        );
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
    #[ignore = "diagnostic: prints a plan's counts, widths and chains for a human to read; run by hand"]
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

/// The writer's own move plan as preview geometry (D146).
///
/// `written.moves` records every move at the point the file writes it — the beads with their
/// feature, and the travel, wipe, retract, unretract and seam moves — so this cannot disagree with
/// the G-code beside it. The plan **already contains** the skirt, brim, raft and the in-layer
/// strokes, which is why this adds none of them: the old path took skirt paths from
/// `hfw_gcode::skirt_paths` because the writer's own paths never reached the plan, and a caller
/// that added them here would draw the skirt twice.
///
/// `bottom_layers` keeps the one refinement the plan cannot express: HFW plans the lowest layers'
/// skin as plain solid, and the reference colours those `Bottom surface` (D109).
///
/// Path ids are recovered from the plan rather than carried in it: a path ends where the writer
/// stops extruding — a travel, a wipe, a retraction or a seam — which is exactly where one loop
/// stops and the next begins. Two loops that meet at a point are still two paths, because the file
/// travels between them.
pub fn toolpath_from_moves(plan: &hfw_gcode::MovePlan, bottom_layers: usize) -> Toolpath {
    use hfw_gcode::MoveKind as Planned;
    let mut moves = Vec::with_capacity(plan.moves.len());
    let mut path: u32 = 0;
    for (index, planned) in plan.moves.iter().enumerate() {
        let kind = match planned.kind {
            Planned::Extrude => MoveKind::Extrude,
            Planned::Travel => MoveKind::Travel,
            Planned::Wipe => MoveKind::Wipe,
            Planned::Retract => MoveKind::Retract,
            Planned::Unretract => MoveKind::Unretract,
            Planned::Seam => MoveKind::Seam,
        };
        if !kind.is_extrusion() {
            // The bead before a break and the bead after it are different paths.
            path = path.wrapping_add(1);
        }
        let role = match planned.feature {
            Some(feature) => role_of_feature(feature, (planned.layer as usize) < bottom_layers),
            None => ToolpathRole::Custom,
        };
        moves.push(ToolpathMove {
            start: glam::Vec3::new(
                planned.start[0] as f32,
                planned.start[1] as f32,
                planned.start[2] as f32,
            ),
            end: glam::Vec3::new(
                planned.end[0] as f32,
                planned.end[1] as f32,
                planned.end[2] as f32,
            ),
            width_start_mm: planned.width_start.max(0.0) as f32,
            width_end_mm: planned.width_end.max(0.0) as f32,
            // The writer's own printing values, carried rather than recomputed (HR-5, D174).
            speed_mm_s: planned.speed.max(0.0) as f32,
            flow_mm3_s: planned.flow.max(0.0) as f32,
            fan_percent: planned.fan.clamp(0.0, 100.0) as f32,
            temperature_c: planned.temperature.max(0.0) as f32,
            role,
            layer: planned.layer,
            kind,
            path,
        });
        let _ = index;
    }
    let layers = plan
        .layers
        .iter()
        .map(|layer| ToolpathLayer {
            print_z: layer.print_z as f32,
            bottom_z: layer.bottom_z as f32,
            first_move: layer.first_move,
            move_count: layer.move_count,
            seconds: layer.seconds.max(0.0) as f32,
        })
        .collect();
    Toolpath { layers, moves }
}

/// The preview role for one of HFW's features.
fn role_of_feature(feature: hfw_gcode::Feature, underside: bool) -> ToolpathRole {
    if matches!(feature, hfw_gcode::Feature::Solid) && underside {
        return ToolpathRole::BottomSurface;
    }
    match feature {
        hfw_gcode::Feature::Skirt => ToolpathRole::Skirt,
        hfw_gcode::Feature::Brim => ToolpathRole::Brim,
        hfw_gcode::Feature::Bridge => ToolpathRole::Bridge,
        hfw_gcode::Feature::InternalBridge => ToolpathRole::InternalBridge,
        hfw_gcode::Feature::Support => ToolpathRole::Support,
        hfw_gcode::Feature::SupportInterface => ToolpathRole::SupportInterface,
        hfw_gcode::Feature::Outer => ToolpathRole::OuterWall,
        hfw_gcode::Feature::Inner => ToolpathRole::InnerWall,
        hfw_gcode::Feature::Thin => ToolpathRole::GapFill,
        hfw_gcode::Feature::Solid => ToolpathRole::Solid,
        hfw_gcode::Feature::TopSolid => ToolpathRole::TopSolid,
        hfw_gcode::Feature::Sparse => ToolpathRole::Sparse,
        hfw_gcode::Feature::Ironing => ToolpathRole::Ironing,
        hfw_gcode::Feature::Custom => ToolpathRole::Custom,
    }
}
