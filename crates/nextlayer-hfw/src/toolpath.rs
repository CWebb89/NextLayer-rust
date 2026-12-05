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
