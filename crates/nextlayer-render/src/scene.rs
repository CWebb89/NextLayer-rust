//! Geometry for the first viewport: a build plate, a grid, world axes and a test
//! cube.
//!
//! Everything is generated here rather than shipped as an asset so the numbers are
//! visible and testable. Sizes are millimetres, Z is up, and the bed sits on Z = 0.

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3};

/// Grid spacing in millimetres. Every fifth line is drawn brighter.
pub const GRID_MM: f32 = 10.0;

/// Edge of the test cube, before it is replaced by an imported mesh (Stage 4).
pub const TEST_CUBE_MM: f32 = 30.0;

/// Length of the world axes. Must exceed the test cube, otherwise the cube hides
/// them and the viewport looks like it has no axes at all.
pub const AXIS_LENGTH_MM: f32 = 60.0;

/// How far above the bed the axes are drawn, in millimetres.
///
/// The plate's origin corner is where the bed outline's two edges meet, and the
/// axes run along exactly those lines. At the same depth the outline wins the depth
/// test and the axes disappear — a bug you only see in pixels, because the geometry
/// is right. 0.05 mm is invisible at bed scale and enough to win.
pub const AXIS_LIFT_MM: f32 = 0.05;

const BED_COLOR: [f32; 3] = [0.42, 0.45, 0.50];
const GRID_COLOR: [f32; 3] = [0.20, 0.22, 0.26];
const GRID_MAJOR_COLOR: [f32; 3] = [0.30, 0.33, 0.38];
const AXIS_X_COLOR: [f32; 3] = [0.85, 0.25, 0.25];
const AXIS_Y_COLOR: [f32; 3] = [0.30, 0.75, 0.35];
const AXIS_Z_COLOR: [f32; 3] = [0.30, 0.50, 0.95];
const CUBE_COLOR: [f32; 3] = [0.90, 0.62, 0.26];

/// A vertex of a lit mesh.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

/// A vertex of an unlit line.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 3],
}

/// The stage geometry for a plate: bed outline, grid and axes.
///
/// Coordinates are the printer's: the plate spans `0..width` x `0..depth` with its
/// origin at the front-left corner, which is where the axes start and where a model
/// at `(0, 0, 0)` stands.
///
/// The static geometry one frame draws.
///
/// `overlay` is drawn after everything else with the depth test off, so the
/// translate gizmo stays visible even when it sits inside the model.
#[derive(Debug, Default)]
pub struct Scene {
    pub mesh: Vec<MeshVertex>,
    pub lines: Vec<LineVertex>,
    pub overlay: Vec<LineVertex>,
}

impl Scene {
    /// The bed, grid and axes on their own: the stage a loaded model sits on.
    pub fn stage(width_mm: f32, depth_mm: f32) -> Self {
        let mut scene = Self::default();
        scene.push_bed(width_mm, depth_mm);
        scene.push_grid(width_mm, depth_mm, GRID_MM);
        scene.push_axes(AXIS_LENGTH_MM);
        scene
    }

    /// Bed outline, grid, world axes and the test cube (shown until a model loads).
    ///
    /// The cube stands in the middle of the plate.
    pub fn reference(width_mm: f32, depth_mm: f32) -> Self {
        let mut scene = Self::stage(width_mm, depth_mm);
        scene.mesh.extend(cube(
            [width_mm * 0.5, depth_mm * 0.5, TEST_CUBE_MM * 0.5],
            TEST_CUBE_MM,
            CUBE_COLOR,
        ));
        scene
    }

    /// Replaces the mesh with one placed model, flat-shaded.
    ///
    /// `positions` and `normals` hold three entries per triangle in the model's own
    /// space, as `nextlayer-hfw` produces them. `transform` is the object's single
    /// placement matrix, the same one picking and (Stage 5) HFW use — the renderer
    /// never invents a transform of its own, and the camera never enters it.
    ///
    /// The bed, grid and axes are untouched.
    pub fn set_model(
        &mut self,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        transform: &Mat4,
        color: [f32; 3],
    ) {
        self.mesh.clear();
        self.push_mesh(positions, normals, transform, color);
    }

    /// Appends a placed model to the mesh, for plates with several objects.
    pub fn push_mesh(
        &mut self,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        transform: &Mat4,
        color: [f32; 3],
    ) {
        // Normals need the inverse-transpose of the linear part: with a plain
        // multiply, a non-uniformly scaled model is lit as if it were a different
        // shape.
        let linear = Mat3::from_mat4(*transform);
        let normal_matrix = if linear.determinant().abs() < 1e-9 {
            Mat3::IDENTITY
        } else {
            linear.inverse().transpose()
        };

        self.mesh.reserve(positions.len());
        for (position, normal) in positions.iter().zip(normals) {
            self.mesh.push(MeshVertex {
                position: transform.transform_point3(Vec3::from(*position)).to_array(),
                normal: (normal_matrix * Vec3::from(*normal))
                    .normalize_or_zero()
                    .to_array(),
                color,
            });
        }
    }

    /// Appends one always-on-top line, for the gizmo.
    pub fn push_overlay_line(&mut self, start: [f32; 3], end: [f32; 3], color: [f32; 3]) {
        self.overlay.push(LineVertex {
            position: start,
            color,
        });
        self.overlay.push(LineVertex {
            position: end,
            color,
        });
    }

    /// Bounds of everything in the scene, for framing (`F`).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        let mesh = self.mesh.iter().map(|v| v.position);
        let lines = self.lines.iter().map(|v| v.position);
        for position in mesh.chain(lines) {
            let position = Vec3::from(position);
            min = min.min(position);
            max = max.max(position);
        }
        if !min.is_finite() || !max.is_finite() {
            return Self::stage_bounds(220.0, 220.0);
        }
        (min, max)
    }

    /// Bounds that frame the empty stage: the whole plate plus room for the axes.
    ///
    /// Object bounds take over as soon as something is on the plate.
    pub fn stage_bounds(width_mm: f32, depth_mm: f32) -> (Vec3, Vec3) {
        (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(width_mm, depth_mm, AXIS_LENGTH_MM.max(TEST_CUBE_MM)),
        )
    }

    /// The four bed edges, drawn on Z = 0, from the origin at the front-left corner.
    pub fn push_bed(&mut self, width_mm: f32, depth_mm: f32) {
        let corners = [
            [0.0, 0.0, 0.0],
            [width_mm, 0.0, 0.0],
            [width_mm, depth_mm, 0.0],
            [0.0, depth_mm, 0.0],
        ];
        for index in 0..4 {
            self.push_line(corners[index], corners[(index + 1) % 4], BED_COLOR);
        }
    }

    /// A grid over the plate, skipping the two lines through the origin corners
    /// because the axes are drawn there.
    pub fn push_grid(&mut self, width_mm: f32, depth_mm: f32, step_mm: f32) {
        if !step_mm.is_finite() || step_mm <= 0.0 {
            return;
        }
        let columns = (width_mm / step_mm).floor() as i32;
        let rows = (depth_mm / step_mm).floor() as i32;
        for index in 1..=columns {
            let offset = index as f32 * step_mm;
            let color = if index % 5 == 0 {
                GRID_MAJOR_COLOR
            } else {
                GRID_COLOR
            };
            self.push_line([offset, 0.0, 0.0], [offset, depth_mm, 0.0], color);
        }
        for index in 1..=rows {
            let offset = index as f32 * step_mm;
            let color = if index % 5 == 0 {
                GRID_MAJOR_COLOR
            } else {
                GRID_COLOR
            };
            self.push_line([0.0, offset, 0.0], [width_mm, offset, 0.0], color);
        }
    }

    /// X, Y and Z axes from the plate's origin corner, lifted clear of the bed.
    pub fn push_axes(&mut self, length_mm: f32) {
        let z = AXIS_LIFT_MM;
        self.push_line([0.0, 0.0, z], [length_mm, 0.0, z], AXIS_X_COLOR);
        self.push_line([0.0, 0.0, z], [0.0, length_mm, z], AXIS_Y_COLOR);
        self.push_line([0.0, 0.0, z], [0.0, 0.0, length_mm], AXIS_Z_COLOR);
    }

    fn push_line(&mut self, start: [f32; 3], end: [f32; 3], color: [f32; 3]) {
        self.lines.push(LineVertex {
            position: start,
            color,
        });
        self.lines.push(LineVertex {
            position: end,
            color,
        });
    }
}

/// An axis-aligned cube, each face with its own outward normal.
pub fn cube(center: [f32; 3], size: f32, color: [f32; 3]) -> Vec<MeshVertex> {
    let mut vertices = Vec::with_capacity(36);
    let half = size * 0.5;
    let [cx, cy, cz] = center;

    // (normal, u axis, v axis) per face; u x v points along the normal, which keeps
    // the two triangles of each face consistently wound.
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ];

    for (normal, u_axis, v_axis) in faces {
        let corner = |su: f32, sv: f32| {
            [
                cx + normal[0] * half + (u_axis[0] * su + v_axis[0] * sv) * half,
                cy + normal[1] * half + (u_axis[1] * su + v_axis[1] * sv) * half,
                cz + normal[2] * half + (u_axis[2] * su + v_axis[2] * sv) * half,
            ]
        };
        let (p00, p10, p11, p01) = (
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        );
        for position in [p00, p10, p11, p00, p11, p01] {
            vertices.push(MeshVertex {
                position,
                normal,
                color,
            });
        }
    }

    vertices
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn reference_scene_has_geometry_to_draw() {
        let scene = Scene::reference(220.0, 220.0);
        assert_eq!(scene.mesh.len(), 36, "cube is 6 faces x 2 triangles");
        assert!(!scene.lines.is_empty());
        assert_eq!(scene.lines.len() % 2, 0, "lines come in pairs");
    }

    #[test]
    fn cube_normals_point_outward_and_are_unit_length() {
        let size = 20.0;
        let center = [0.0, 0.0, 10.0];
        let vertices = cube(center, size, [1.0, 1.0, 1.0]);
        assert_eq!(vertices.len(), 36);
        for vertex in &vertices {
            let normal = Vec3::from(vertex.normal);
            assert!((normal.length() - 1.0).abs() < 1e-5);
            let offset = Vec3::from(vertex.position) - Vec3::from(center);
            assert!(
                normal.dot(offset) > 0.0,
                "normal points inward at {:?}",
                vertex.position
            );
        }
    }

    #[test]
    fn cube_sits_exactly_on_the_bed() {
        let vertices = cube([0.0, 0.0, TEST_CUBE_MM * 0.5], TEST_CUBE_MM, [1.0; 3]);
        let lowest = vertices
            .iter()
            .map(|v| v.position[2])
            .fold(f32::INFINITY, f32::min);
        let highest = vertices
            .iter()
            .map(|v| v.position[2])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(lowest.abs() < 1e-5, "cube floats or sinks: {lowest}");
        assert!((highest - TEST_CUBE_MM).abs() < 1e-5);
    }

    #[test]
    fn the_grid_stays_on_the_plate_and_skips_the_axes() {
        let mut scene = Scene::default();
        scene.push_grid(200.0, 200.0, 10.0);
        for vertex in &scene.lines {
            let [x, y, z] = vertex.position;
            assert_eq!(z, 0.0);
            assert!(
                (0.0..=200.0 + 1e-4).contains(&x),
                "grid left the plate at {x}"
            );
            assert!(
                (0.0..=200.0 + 1e-4).contains(&y),
                "grid left the plate at {y}"
            );
        }
        // The axes run along x = 0 and y = 0, so no grid *line* may lie on them
        // (its endpoints may touch them, which is how the grid covers the plate).
        for line in scene.lines.chunks(2) {
            let (a, b) = (line[0].position, line[1].position);
            let along_y = a[0].abs() < 1e-4 && b[0].abs() < 1e-4;
            let along_x = a[1].abs() < 1e-4 && b[1].abs() < 1e-4;
            assert!(!along_x && !along_y, "grid line on an axis: {a:?}..{b:?}");
        }
        // 200 mm plate, 10 mm step: 20 lines per direction, two directions, two
        // vertices per line.
        assert_eq!(scene.lines.len(), 2 * 20 * 2);
    }

    #[test]
    fn a_zero_step_grid_draws_nothing_instead_of_looping_forever() {
        let mut scene = Scene::default();
        scene.push_grid(200.0, 200.0, 0.0);
        scene.push_grid(200.0, 200.0, -5.0);
        assert!(scene.lines.is_empty());
    }

    #[test]
    fn a_model_replaces_the_mesh_and_keeps_the_stage() {
        let mut scene = Scene::stage(220.0, 220.0);
        let line_count = scene.lines.len();
        assert!(scene.mesh.is_empty());

        let positions = vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        let normals = vec![[0.0, 0.0, 1.0]; 3];
        scene.set_model(&positions, &normals, &Mat4::IDENTITY, [0.5, 0.5, 0.5]);

        assert_eq!(scene.mesh.len(), 3);
        assert_eq!(scene.lines.len(), line_count, "the bed must not disappear");
        assert_eq!(scene.mesh[0].position, [0.0, 0.0, 0.0]);
        assert_eq!(scene.mesh[0].color, [0.5, 0.5, 0.5]);
    }

    #[test]
    fn a_mesh_is_drawn_through_its_placement_matrix() {
        let mut scene = Scene::default();
        let positions = vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        let normals = vec![[0.0, 0.0, 1.0]; 3];
        let transform = Mat4::from_translation(Vec3::new(100.0, -20.0, 5.0));

        scene.set_model(&positions, &normals, &transform, [1.0; 3]);

        assert_eq!(scene.mesh[0].position, [100.0, -20.0, 5.0]);
        assert_eq!(scene.mesh[1].position, [110.0, -20.0, 5.0]);
    }

    #[test]
    fn normals_survive_a_non_uniform_scale() {
        let mut scene = Scene::default();
        // A 45-degree surface on a model stretched 3x along X: the transformed normal
        // must stay unit length and perpendicular to the transformed surface.
        let positions = vec![[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        let diagonal = std::f32::consts::FRAC_1_SQRT_2;
        let normals = vec![[-diagonal, diagonal, 0.0]; 3];
        let transform = Mat4::from_scale(Vec3::new(3.0, 1.0, 1.0));
        scene.set_model(&positions, &normals, &transform, [1.0; 3]);

        let normal = Vec3::from(scene.mesh[0].normal);
        assert!(
            (normal.length() - 1.0).abs() < 1e-4,
            "normal not unit: {normal:?}"
        );
        // Edge p0 -> p1 is (1, 1, 0) in model space; after the 3x X stretch it is
        // (3, 1, 0). The normal started perpendicular to (1, 1, 0) and must still be
        // perpendicular to (3, 1, 0).
        let surface = Vec3::from(scene.mesh[1].position) - Vec3::from(scene.mesh[0].position);
        assert!(
            normal.dot(surface.normalize()).abs() < 1e-4,
            "normal {normal:?} is not perpendicular to the scaled surface {surface:?}"
        );
    }

    #[test]
    fn several_objects_share_one_scene() {
        let mut scene = Scene::stage(220.0, 220.0);
        let positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let normals = vec![[0.0, 0.0, 1.0]; 3];
        scene.push_mesh(&positions, &normals, &Mat4::IDENTITY, [1.0, 0.0, 0.0]);
        scene.push_mesh(
            &positions,
            &normals,
            &Mat4::from_translation(Vec3::new(50.0, 0.0, 0.0)),
            [0.0, 1.0, 0.0],
        );
        assert_eq!(scene.mesh.len(), 6);
        assert_eq!(scene.mesh[3].position, [50.0, 0.0, 0.0]);
        assert_eq!(scene.mesh[3].color, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn overlay_lines_are_kept_out_of_the_model_lines() {
        let mut scene = Scene::stage(220.0, 220.0);
        let stage_lines = scene.lines.len();
        scene.push_overlay_line([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [1.0; 3]);
        assert_eq!(scene.lines.len(), stage_lines);
        assert_eq!(scene.overlay.len(), 2);
    }

    #[test]
    fn scene_bounds_cover_the_model_not_just_the_bed() {
        let mut scene = Scene::stage(220.0, 220.0);
        let positions = vec![[-40.0, -40.0, 0.0], [40.0, 40.0, 0.0], [0.0, 0.0, 300.0]];
        let normals = vec![[0.0, 0.0, 1.0]; 3];
        scene.set_model(&positions, &normals, &Mat4::IDENTITY, [0.5; 3]);

        let (min, max) = scene.bounds();
        assert!((min.z - 0.0).abs() < 1e-4);
        assert!(
            (max.z - 300.0).abs() < 1e-4,
            "tall model clipped: {}",
            max.z
        );
    }

    #[test]
    fn stage_bounds_contain_every_vertex() {
        let (min, max) = Scene::stage_bounds(220.0, 220.0);
        let scene = Scene::reference(220.0, 220.0);
        for position in scene
            .lines
            .iter()
            .map(|v| v.position)
            .chain(scene.mesh.iter().map(|v| v.position))
        {
            let position = Vec3::from(position);
            assert!(
                position.cmpge(min).all() && position.cmple(max).all(),
                "vertex {position:?} outside bounds {min:?}..{max:?}"
            );
        }
    }

    #[test]
    fn axes_stick_out_beyond_the_test_cube() {
        const { assert!(AXIS_LENGTH_MM > TEST_CUBE_MM * 0.5) };
        let scene = Scene::reference(220.0, 220.0);
        for axis in 0..3 {
            let mut end = [0.0_f32; 3];
            end[axis] = AXIS_LENGTH_MM;
            end[2] = if axis == 2 {
                AXIS_LENGTH_MM
            } else {
                AXIS_LIFT_MM
            };
            assert!(
                scene.lines.iter().any(|v| v.position == end),
                "axis {axis} does not reach {end:?}"
            );
        }
    }

    #[test]
    fn the_axes_sit_just_above_the_bed_so_its_edges_cannot_hide_them() {
        // The bed outline runs along x = 0 and y = 0, which is exactly where the X
        // and Y axes are. Same depth means the outline wins and the axes vanish, so
        // the axes are lifted a hair. This test is the reason that constant exists.
        let mut scene = Scene::default();
        scene.push_bed(220.0, 220.0);
        let bed_vertices = scene.lines.len();
        let bed_z = scene.lines[0].position[2];
        scene.push_axes(AXIS_LENGTH_MM);
        for vertex in &scene.lines[bed_vertices..] {
            assert!(
                vertex.position[2] > bed_z,
                "an axis vertex is level with the bed: {:?}",
                vertex.position
            );
        }
    }

    #[test]
    fn bed_outline_is_four_closed_edges_from_the_front_left_corner() {
        let mut scene = Scene::default();
        scene.push_bed(220.0, 220.0);
        assert_eq!(scene.lines.len(), 8, "4 edges x 2 vertices");
        for vertex in &scene.lines {
            assert_eq!(vertex.position[2], 0.0);
            let [x, y, _] = vertex.position;
            assert!((0.0..=220.0).contains(&x), "x left the plate: {x}");
            assert!((0.0..=220.0).contains(&y), "y left the plate: {y}");
        }
        assert!(
            scene.lines.iter().any(|v| v.position == [0.0, 0.0, 0.0]),
            "the plate must start at the origin"
        );
        assert!(
            scene
                .lines
                .iter()
                .any(|v| v.position == [220.0, 220.0, 0.0]),
            "the plate must reach its far corner"
        );
    }

    #[test]
    fn the_placeholder_cube_stands_in_the_middle_of_the_plate() {
        let scene = Scene::reference(220.0, 220.0);
        let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for vertex in &scene.mesh {
            min = min.min(Vec3::from(vertex.position));
            max = max.max(Vec3::from(vertex.position));
        }
        assert!((min.x - 95.0).abs() < 1e-4, "cube left edge at {}", min.x);
        assert!((max.x - 125.0).abs() < 1e-4);
        assert!((min.y - 95.0).abs() < 1e-4);
    }

    #[test]
    fn vertex_structs_match_the_gpu_layout() {
        assert_eq!(std::mem::size_of::<MeshVertex>(), 36);
        assert_eq!(std::mem::size_of::<LineVertex>(), 24);
    }
}
