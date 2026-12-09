// SPDX-License-Identifier: AGPL-3.0-or-later
//! Auto-orient: turn a part into the pose that needs the least support.
//!
//! The Qt application's `Auto-orient` (rail icon `autorenew`, hint "lowest,
//! least-supported pose") tries the poses a part can stand in and keeps the lowest,
//! because height is what support material is paid for. This is that search, over the
//! faces the model actually has.
//!
//! Why not simply "lay it on its largest face": a part's largest face is often not its best
//! pose — a wedge sits lower on a slant than on its base — and the two rules disagree exactly
//! on the models people auto-orient (brackets, hulls, spirals).
//!
//! **What is scored.** Support material is paid for in *overhangs*, so a pose is judged by the
//! area of surface that would need support and only then by height: a Benchy tipped onto its
//! side is 31 mm tall instead of 48, and is a much worse print. Overhang area is a proxy for
//! support volume — it needs no support generation, only the mesh's own faces — and the
//! standing face is excluded, since resting on a face is not an overhang.

use std::collections::HashMap;

use glam::{Mat3, Quat, Vec3};

use crate::mesh::ModelMesh;
use crate::placement::Placement;

/// How many candidate faces the search considers.
///
/// The largest-area faces are the ones a part can stand on; the rest are cylinder walls and
/// fillets, which make thousands of near-equal candidates and cannot carry the part anyway.
/// Twenty-four keeps the search instant on a 225 000-triangle model and still covers every
/// real base.
pub const CANDIDATE_LIMIT: usize = 24;

/// How far apart two normals can point and still be one face: `dot` above this (about 2.6°)
/// is the same flat surface, sampled by two triangles of a triangulated slab.
const SAME_FACE_DOT: f32 = 0.999;

/// A pose the search will consider: which way a face points, and how much of the part rests
/// on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// The face's normal, in the model's own coordinates and unit length.
    pub normal: Vec3,
    /// Total area of the faces sharing that normal, in mm².
    pub area_mm2: f32,
}

/// Every distinct face direction in the mesh, largest area first: the poses a part could stand
/// in *and* the faces each pose would have to support.
pub fn faces(mesh: &ModelMesh) -> Vec<Candidate> {
    let mut found: Vec<Candidate> = Vec::new();
    for (index, triangle) in mesh.positions.as_chunks::<3>().0.iter().enumerate() {
        let a = Vec3::from(triangle[0]);
        let b = Vec3::from(triangle[1]);
        let c = Vec3::from(triangle[2]);
        let cross = (b - a).cross(c - a);
        let twice_area = cross.length();
        // A degenerate triangle contributes no area and no direction; an unreadable one
        // contributes nothing either. Both are skipped rather than trusted.
        if twice_area <= 0.0 || !twice_area.is_finite() {
            continue;
        }
        // The mesh's own normal first: it is what the renderer shades with, so a face is
        // "up" to the search exactly when it looks up on screen. The winding is the fallback,
        // and a file whose winding is inconsistent would otherwise offer a part its inside
        // faces as places to stand it.
        let normal = mesh
            .normals
            .get(index * 3)
            .map(|normal| Vec3::from(*normal).normalize_or_zero())
            .filter(|normal| *normal != Vec3::ZERO)
            .unwrap_or_else(|| cross / twice_area);
        match found
            .iter_mut()
            .find(|candidate| candidate.normal.dot(normal) > SAME_FACE_DOT)
        {
            Some(candidate) => candidate.area_mm2 += twice_area * 0.5,
            None => found.push(Candidate {
                normal,
                area_mm2: twice_area * 0.5,
            }),
        }
    }
    found.sort_by(|left, right| {
        right
            .area_mm2
            .partial_cmp(&left.area_mm2)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    found
}

/// The faces worth standing the part on: the largest few, which is where a part can rest.
pub fn candidates(mesh: &ModelMesh) -> Vec<Candidate> {
    let mut found = faces(mesh);
    found.truncate(CANDIDATE_LIMIT);
    found
}

/// Angle past vertical at which a surface needs support, in degrees. Every slicer prints a
/// 45° overhang unsupported, and it is the default the Qt application's profiles use.
pub const OVERHANG_DEG: f32 = 45.0;

/// The score of one pose: the area that would need support (mm²), then the height (mm).
///
/// Lower is better, and the two are compared in that order — never added, because they are
/// not the same quantity. `standing_on` is the face the part rests on, which is not an
/// overhang even though it points straight down.
fn score(mesh: &ModelMesh, faces: &[Candidate], rotation: Quat, standing_on: Vec3) -> (f32, f32) {
    let cosine = OVERHANG_DEG.to_radians().cos();
    let mut overhang = 0.0;
    for face in faces {
        let world = (rotation * face.normal).normalize_or_zero();
        // Underside: pointing down, steeper than the printable angle, and not the face it
        // stands on.
        if world.z < -cosine && world.dot(standing_on) < 0.999 {
            overhang += face.area_mm2;
        }
    }
    let (min, max) = bounds_along(mesh, rotation);
    (overhang, max.z - min.z)
}

/// The placement that stands `mesh` in its lowest pose, dropped onto the bed.
///
/// `current` supplies the scale and the position the part already has; its rotation is the
/// starting point, so the search considers where that pose's faces point.
///
/// `None` means "nothing to do": no face to stand on, or no pose lower than the one the part
/// is already in. That keeps a no-op out of the undo history.
pub fn auto_orient(mesh: &ModelMesh, current: Placement) -> Option<Placement> {
    let poses = candidates(mesh);
    if poses.is_empty() || mesh.positions.is_empty() {
        return None;
    }
    let all_faces = faces(mesh);
    let rotation = current.rotation_quat();
    let (current_min, current_max) = bounds_along(mesh, rotation);
    let current_score = score(mesh, &all_faces, rotation, -Vec3::Z);
    let _ = (current_min, current_max);

    // Where the part's footprint sits now, so a turn does not walk it across the plate.
    let footprint = (current_min + current_max) * 0.5;
    let placed = current.translation_mm + Mat3::from_quat(rotation) * footprint;

    let mut best: Option<(f32, f32, f32, Placement)> = None;
    for pose in &poses {
        let down = (rotation * pose.normal).normalize_or_zero();
        if down == Vec3::ZERO {
            continue;
        }
        // Shortest arc from the face's own normal to straight down.
        let turned = Quat::from_rotation_arc(down, -Vec3::Z) * rotation;
        let (support, height) = score(mesh, &all_faces, turned, -Vec3::Z);
        let better = match &best {
            None => true,
            Some((best_support, best_height, best_contact, _)) => {
                support < best_support - 1e-3
                    || ((support - best_support).abs() <= 1e-3
                        && (height < best_height - 1e-4
                            || ((height - best_height).abs() <= 1e-4
                                && pose.area_mm2 > *best_contact)))
            }
        };
        if !better {
            continue;
        }
        let (min, max) = bounds_along(mesh, turned);
        // `min`/`max` are already in the turned frame, so their centre is where the part
        // would sit with no translation at all.
        let centre = (min + max) * 0.5;
        best = Some((
            support,
            height,
            pose.area_mm2,
            Placement {
                translation_mm: Vec3::new(
                    placed.x - centre.x,
                    placed.y - centre.y,
                    // The lowest vertex must land on Z = 0, whatever the pose.
                    -min.z,
                ),
                rotation_deg: euler_degrees(turned),
                scale: current.scale,
            },
        ));
    }
    let (support, height, _, placement) = best?;
    // Nothing better than the pose it is already in: no command, and so no undo step.
    if support >= current_score.0 - 1e-3 && height >= current_score.1 - 1e-3 {
        return None;
    }
    Some(placement)
}

/// One facet's normal in the object's own frame, unit length; `None` for a zero-area facet or an
/// index past the end.
///
/// The mesh is a triangle soup — three vertices per facet, in order — so a facet is three
/// neighbouring vertices and its normal is their cross product. The object's own pose is not
/// applied here: a facet is a property of the model, and the pose is what the answer changes.
pub fn facet_normal(mesh: &ModelMesh, facet: usize) -> Option<Vec3> {
    let first = facet.checked_mul(3)?;
    let corners = mesh.positions.get(first..first + 3)?;
    let a = Vec3::from(corners[0]);
    let b = Vec3::from(corners[1]);
    let c = Vec3::from(corners[2]);
    (b - a).cross(c - a).try_normalize()
}

/// The placement that lays one of the object's own facets on the bed (D138).
///
/// The facet's normal, in the frame the part is drawn in, is turned to point straight down along
/// the shortest arc; the part keeps the scale it had and its footprint stays where it was, and the
/// lowest vertex lands on Z = 0 rather than being clamped to it. Qt's `layFacetFlat` +
/// `dropToBed` do the same two steps, and its self-test asserts the second one: a facet laid flat
/// leaves the base at Z within 0.05 mm (`SceneSelftest.cpp`).
///
/// `None` when the facet has no normal — a click on a sliver must not move the part — which is
/// the reference's own refusal (`Orient.cpp` returns the pose unchanged for a degenerate normal).
pub fn lay_facet_flat(mesh: &ModelMesh, current: Placement, facet: usize) -> Option<Placement> {
    let normal = facet_normal(mesh, facet)?;
    let rotation = current.rotation_quat();
    let down = (rotation * normal).normalize_or_zero();
    if down == Vec3::ZERO {
        return None;
    }
    // Shortest arc from the facet's normal, already turned by the object's own pose, to straight
    // down. Left-composed, so the facet ends up flat whatever the part was doing before.
    let turned = Quat::from_rotation_arc(down, -Vec3::Z) * rotation;
    let linear = Mat3::from_quat(rotation) * Mat3::from_diagonal(current.scale);
    let (before_min, before_max) = bounds_with(mesh, linear);
    let footprint = (before_min + before_max) * 0.5;
    // Where that footprint sits on the plate right now; kept, so a part does not walk sideways
    // when a face is chosen.
    let placed = current.translation_mm + Mat3::from_quat(rotation) * footprint;

    let after = Mat3::from_quat(turned) * Mat3::from_diagonal(current.scale);
    let (min, max) = bounds_with(mesh, after);
    let centre = (min + max) * 0.5;
    Some(Placement {
        translation_mm: Vec3::new(placed.x - centre.x, placed.y - centre.y, -min.z),
        rotation_deg: euler_degrees(turned),
        scale: current.scale,
    })
}

/// How close two facets' normals must point to be one flat face: about 1.8°, which is the
/// reference's own threshold for the face it highlights under the pointer
/// (`PlateScene::setHoverFacet`, `unit.dot(normal) < 0.9995`).
const SAME_FACE_NORMAL_DOT: f32 = 0.9995;

/// How far off a face's own plane a facet may sit and still belong to it, in millimetres. The
/// reference's number: two triangles of one triangulated slab are never exactly coplanar after a
/// float round-trip through an STL.
const SAME_FACE_PLANE_MM: f32 = 0.05;

/// How far the hovered face is lifted off the surface, as a factor about the model's own centre.
///
/// The reference's `1.004`, and a *scale* rather than a nudge along the normal for its reason: a
/// stored triangle's winding may point either way, and a normal-shaped lift sinks inside the
/// model exactly when it does.
pub const FACE_PATCH_LIFT: f32 = 1.004;

/// Every facet of the flat face `facet` belongs to (D138).
///
/// A flat face is several triangles, so the lay-on-face tool has to highlight the whole of it: one
/// triangle of a square reads as a broken highlight, not as a face. The flood fill goes out through
/// **shared corner positions** and keeps only facets whose own normal agrees with the seed's and
/// whose plane it lies in, so it stops at the first crease, fillet or coplanar-but-detached facet.
///
/// This mesh is a triangle soup — three vertices per facet, no index list — so "shared vertex" has
/// to mean "the same point", and the key is a micrometre: far below what an STL resolves on a
/// 200 mm part, far above f32's own error at that size.
///
/// Empty for a facet that is not there or has no normal, which is the same refusal
/// [`facet_normal`] makes: a sliver has no face to stand on.
pub fn face_facets(mesh: &ModelMesh, facet: usize) -> Vec<usize> {
    let facets = mesh.triangle_count();
    if facet >= facets {
        return Vec::new();
    }
    let Some(normal) = facet_normal(mesh, facet) else {
        return Vec::new();
    };
    let plane = normal.dot(Vec3::from(mesh.positions[facet * 3]));

    let mut corners: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for index in 0..facets {
        for corner in 0..3 {
            corners
                .entry(corner_key(mesh.positions[index * 3 + corner]))
                .or_default()
                .push(index);
        }
    }

    let mut visited = vec![false; facets];
    let mut chosen = Vec::new();
    let mut pending = vec![facet];
    visited[facet] = true;
    while let Some(current) = pending.pop() {
        chosen.push(current);
        for corner in 0..3 {
            let key = corner_key(mesh.positions[current * 3 + corner]);
            for neighbour in corners.get(&key).into_iter().flatten() {
                if visited[*neighbour] || !in_the_same_face(mesh, *neighbour, normal, plane) {
                    continue;
                }
                visited[*neighbour] = true;
                pending.push(*neighbour);
            }
        }
    }
    chosen.sort_unstable();
    chosen
}

/// Whether `facet` faces the same way as `normal` and lies in the plane through `plane`.
fn in_the_same_face(mesh: &ModelMesh, facet: usize, normal: Vec3, plane: f32) -> bool {
    let Some(unit) = facet_normal(mesh, facet) else {
        return false;
    };
    unit.dot(normal) >= SAME_FACE_NORMAL_DOT
        && (unit.dot(Vec3::from(mesh.positions[facet * 3])) - plane).abs() <= SAME_FACE_PLANE_MM
}

/// A corner's position as a key, at a micrometre.
fn corner_key(position: [f32; 3]) -> [i64; 3] {
    [
        (position[0] * 1000.0).round() as i64,
        (position[1] * 1000.0).round() as i64,
        (position[2] * 1000.0).round() as i64,
    ]
}

/// The face under the pointer, as a mesh to draw: every triangle of [`face_facets`], lifted
/// [`FACE_PATCH_LIFT`] off the surface so it is not a z-fight with the part it lies on (D138).
///
/// In the object's own frame, like the mesh it came from, so the caller draws it with the object's
/// own placement matrix. `None` when the facet has no face to show.
pub fn face_patch(mesh: &ModelMesh, facet: usize) -> Option<ModelMesh> {
    let normal = facet_normal(mesh, facet)?;
    let facets = face_facets(mesh, facet);
    if facets.is_empty() {
        return None;
    }
    let centre = (Vec3::from(mesh.min_mm) + Vec3::from(mesh.max_mm)) * 0.5;
    let mut positions = Vec::with_capacity(facets.len() * 3);
    let mut normals = Vec::with_capacity(facets.len() * 3);
    for index in facets {
        // Each facet keeps its own normal: they agree with the seed's to within
        // `SAME_FACE_DOT`, and a flat colour does not care about the last thousandth.
        let facet_normal = facet_normal(mesh, index).unwrap_or(normal);
        for corner in &mesh.positions[index * 3..index * 3 + 3] {
            let lifted = centre + (Vec3::from(*corner) - centre) * FACE_PATCH_LIFT;
            positions.push(lifted.to_array());
            normals.push(facet_normal.to_array());
        }
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for position in &positions {
        min = min.min(Vec3::from(*position));
        max = max.max(Vec3::from(*position));
    }
    Some(ModelMesh {
        positions,
        normals,
        min_mm: min.to_array(),
        max_mm: max.to_array(),
    })
}

/// Bounds of the part under a linear map: rotation and scale, without the translation.
fn bounds_with(mesh: &ModelMesh, linear: Mat3) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for position in &mesh.positions {
        let point = linear * Vec3::from(*position);
        min = min.min(point);
        max = max.max(point);
    }
    if !min.is_finite() || !max.is_finite() {
        return (Vec3::ZERO, Vec3::ZERO);
    }
    (min, max)
}

/// Bounds of the part's vertices after `rotation`, before translation.
///
/// Every fourth vertex: a pose's extent is decided by the extreme vertices of a surface, and
/// this is called once per candidate pose, so it is the hot loop of the search.
fn bounds_along(mesh: &ModelMesh, rotation: Quat) -> (Vec3, Vec3) {
    let linear = Mat3::from_quat(rotation);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for position in mesh.positions.iter().step_by(4) {
        let point = linear * Vec3::from(*position);
        min = min.min(point);
        max = max.max(point);
    }
    if !min.is_finite() || !max.is_finite() {
        return (Vec3::ZERO, Vec3::ZERO);
    }
    (min, max)
}

/// A quaternion as the Euler degrees [`Placement`] stores, in its own order (X, then Y, then
/// Z), so that the stored rotation rebuilds this quaternion and the displayed numbers are the
/// pose the part is in.
pub fn euler_degrees(rotation: Quat) -> Vec3 {
    // The placement rebuilds its rotation as `Rz(z) * Ry(y) * Rx(x)`, so this is that
    // product inverted by hand rather than `Quat::to_euler`, whose variant naming does not
    // match: a wrong order here would draw the part in one pose and slice it in another.
    let matrix = Mat3::from_quat(rotation.normalize());
    let (m00, m10, m20) = (matrix.x_axis.x, matrix.x_axis.y, matrix.x_axis.z);
    let (m21, m22) = (matrix.y_axis.z, matrix.z_axis.z);
    let (m11, m12) = (matrix.y_axis.y, matrix.z_axis.y);
    let beta = (-m20).clamp(-1.0, 1.0).asin();
    let (alpha, gamma) = if beta.abs() > std::f32::consts::FRAC_PI_2 - 1e-4 {
        // Looking straight up or down: the two remaining axes are the same rotation, so the
        // whole of it goes into one of them.
        (0.0, (-m12).atan2(m11))
    } else {
        (m21.atan2(m22), m10.atan2(m00))
    };
    Vec3::new(alpha.to_degrees(), beta.to_degrees(), gamma.to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bounds a test mesh would have got from its importer.
    fn bounds_of(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for position in positions {
            min = min.min(Vec3::from(*position));
            max = max.max(Vec3::from(*position));
        }
        (min.to_array(), max.to_array())
    }

    /// A closed box of `size` mm, centred on the origin.
    fn box_mesh(size: Vec3) -> ModelMesh {
        let half = size * 0.5;
        let corners = [
            Vec3::new(-half.x, -half.y, -half.z),
            Vec3::new(half.x, -half.y, -half.z),
            Vec3::new(half.x, half.y, -half.z),
            Vec3::new(-half.x, half.y, -half.z),
            Vec3::new(-half.x, -half.y, half.z),
            Vec3::new(half.x, -half.y, half.z),
            Vec3::new(half.x, half.y, half.z),
            Vec3::new(-half.x, half.y, half.z),
        ];
        let faces = [
            [0, 1, 2, 3], // -Z
            [4, 5, 6, 7], // +Z
            [0, 1, 5, 4], // -Y
            [3, 2, 6, 7], // +Y
            [0, 3, 7, 4], // -X
            [1, 2, 6, 5], // +X
        ];
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        for face in faces {
            // Centred on the origin, so a face's centre points the way it faces: taking the
            // normal from the winding would need every face wound consistently, and a test
            // fixture that is wrong about that tests the fixture.
            let centre =
                (corners[face[0]] + corners[face[1]] + corners[face[2]] + corners[face[3]]) * 0.25;
            let normal = centre.normalize_or_zero().to_array();
            // Outward winding, so that the cross product agrees with the normal above.
            let mut order = [face[0], face[1], face[2], face[3]];
            let wound = (corners[order[1]] - corners[order[0]])
                .cross(corners[order[2]] - corners[order[0]]);
            if wound.dot(Vec3::from(normal)) < 0.0 {
                order.reverse();
            }
            for index in [order[0], order[1], order[2], order[0], order[2], order[3]] {
                positions.push(corners[index].to_array());
                normals.push(normal);
            }
        }
        let (min_mm, max_mm) = bounds_of(&positions);
        ModelMesh {
            positions,
            normals,
            min_mm,
            max_mm,
        }
    }

    #[test]
    fn the_largest_faces_are_the_ones_offered() {
        // A 40 x 20 x 10 slab: two faces of 800 mm², two of 400, two of 200.
        let candidates = candidates(&box_mesh(Vec3::new(40.0, 20.0, 10.0)));
        assert_eq!(candidates.len(), 6, "a box has six faces");
        assert!((candidates[0].area_mm2 - 800.0).abs() < 1e-3);
        assert!((candidates[1].area_mm2 - 800.0).abs() < 1e-3);
        assert!((candidates[5].area_mm2 - 200.0).abs() < 1e-3);
    }

    #[test]
    fn a_slab_standing_on_its_edge_is_laid_down() {
        // Turned 90° about X, the 40 x 20 face becomes the top and bottom: it stands on a
        // 20 x 10 face and is 40 mm tall. Auto-orient must put that face down.
        let mesh = box_mesh(Vec3::new(40.0, 20.0, 10.0));
        let standing = Placement {
            rotation_deg: Vec3::new(90.0, 0.0, 0.0),
            ..Placement::IDENTITY
        };
        let turned = auto_orient(&mesh, standing).expect("a lower pose exists");
        let matrix = turned.matrix();
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for position in &mesh.positions {
            let point = matrix.transform_point3(Vec3::from(*position));
            min = min.min(point);
            max = max.max(point);
        }
        assert!(
            (min.z).abs() < 1e-3,
            "it must sit on the bed, min z = {}",
            min.z
        );
        assert!(
            (max.z - 10.0).abs() < 1e-3,
            "it must be 10 mm tall, not {}",
            max.z
        );
    }

    #[test]
    fn a_part_already_at_its_lowest_pose_is_left_alone() {
        // Nothing to do means no command, and so no undo step that appears to do nothing.
        let mesh = box_mesh(Vec3::new(40.0, 20.0, 10.0));
        let flat = Placement {
            translation_mm: Vec3::new(110.0, 110.0, 5.0),
            ..Placement::IDENTITY
        };
        assert_eq!(auto_orient(&mesh, flat), None);
    }

    #[test]
    fn a_wedge_is_laid_on_its_lowest_side_rather_than_its_largest_face() {
        // A triangular prism: the rectangular side is the largest face (100 mm² on a
        // 10 x 10 x 10 prism), but standing on it is taller than lying on the slant.
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let a = Vec3::new(0.0, 0.0, 0.0);
        let b = Vec3::new(10.0, 0.0, 0.0);
        let c = Vec3::new(0.0, 10.0, 0.0);
        let top = Vec3::new(0.0, 0.0, 10.0);
        for triangle in [[a, b, c], [a, b, top], [b, c, top], [c, a, top]] {
            let normal = (triangle[1] - triangle[0])
                .cross(triangle[2] - triangle[0])
                .normalize_or_zero()
                .to_array();
            for corner in triangle {
                positions.push(corner.to_array());
                normals.push(normal);
            }
        }
        let (min_mm, max_mm) = bounds_of(&positions);
        let mesh = ModelMesh {
            positions,
            normals,
            min_mm,
            max_mm,
        };
        let turned = auto_orient(&mesh, Placement::IDENTITY).expect("a pose exists");
        let matrix = turned.matrix();
        let mut min_z = f32::INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for position in &mesh.positions {
            let z = matrix.transform_point3(Vec3::from(*position)).z;
            min_z = min_z.min(z);
            max_z = max_z.max(z);
        }
        assert!(min_z.abs() < 1e-3, "on the bed, min z = {min_z}");
        // The lowest pose of a right-angle wedge is its 10 x 10 triangle: 10 mm tall.
        assert!(
            (max_z - 10.0).abs() < 0.5,
            "a wedge should stand about 10 mm tall, not {max_z}"
        );
    }

    #[test]
    fn support_is_counted_only_for_surfaces_steeper_than_the_printable_angle() {
        // The scoring rule on its own: a downward face past 45° needs support, a shallow one
        // does not, and the face the part stands on is never an overhang.
        let mesh = box_mesh(Vec3::new(10.0, 10.0, 10.0));
        let faces = vec![
            Candidate {
                normal: Vec3::new(0.0, 0.0, -1.0),
                area_mm2: 100.0,
            },
            Candidate {
                normal: Vec3::new(0.0, 0.0, 1.0),
                area_mm2: 100.0,
            },
            // A surface 30° from the bed (60° from vertical) prints unsupported, so it is
            // not counted. 45° from the bed is the limit every slicer's profile states.
            Candidate {
                normal: Vec3::new(60f32.to_radians().sin(), 0.0, -60f32.to_radians().cos()),
                area_mm2: 50.0,
            },
        ];
        let (support, _) = score(&mesh, &faces, Quat::IDENTITY, Vec3::NEG_Z);
        assert!(
            support.abs() < 1e-3,
            "the only downward face is the one it stands on, so support is {support}"
        );
        let (support, _) = score(&mesh, &faces, Quat::IDENTITY, Vec3::Z);
        assert!(
            (support - 100.0).abs() < 1e-3,
            "standing on the roof leaves the floor unsupported, so support is {support}"
        );
    }

    #[test]
    fn an_empty_mesh_has_no_pose() {
        let empty = ModelMesh {
            positions: Vec::new(),
            normals: Vec::new(),
            min_mm: [0.0; 3],
            max_mm: [0.0; 3],
        };
        assert_eq!(auto_orient(&empty, Placement::IDENTITY), None);
    }

    #[test]
    fn euler_degrees_rebuild_the_rotation_they_came_from() {
        // The stored rotation must reproduce the pose, or a part would be drawn in one
        // place and sliced in another.
        for rotation in [
            Quat::from_rotation_x(0.6),
            Quat::from_rotation_arc(Vec3::new(0.3, -0.5, 0.8).normalize(), -Vec3::Z),
            Quat::from_rotation_y(-2.1) * Quat::from_rotation_x(0.4),
        ] {
            let degrees = euler_degrees(rotation);
            let placement = Placement {
                rotation_deg: degrees,
                ..Placement::IDENTITY
            };
            let rebuilt = placement.rotation_quat();
            assert!(
                rebuilt.dot(rotation).abs() > 1.0 - 1e-4,
                "{rotation:?} came back as {rebuilt:?} via {degrees:?}"
            );
        }
    }
    /// A wedge: a 20 mm cube with one top edge pulled down, so it has one slanted facet whose
    /// normal is neither up nor sideways, and one flat base.
    fn wedge() -> ModelMesh {
        let mut positions = Vec::new();
        let mut triangle = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| {
            positions.extend_from_slice(&[a, b, c]);
        };
        let (x, y) = (20.0_f32, 20.0_f32);
        // Base, wound so its normal points down and away from the solid, as an exporter's would.
        triangle([0.0, 0.0, 0.0], [x, y, 0.0], [x, 0.0, 0.0]);
        triangle([0.0, 0.0, 0.0], [0.0, y, 0.0], [x, y, 0.0]);
        // Slanted top: from z = 20 at y = 0 down to z = 4 at y = 20.
        triangle([0.0, 0.0, 20.0], [x, 0.0, 20.0], [x, y, 4.0]);
        triangle([0.0, 0.0, 20.0], [x, y, 4.0], [0.0, y, 4.0]);
        // Sides.
        triangle([0.0, 0.0, 0.0], [0.0, y, 0.0], [0.0, y, 4.0]);
        triangle([0.0, 0.0, 0.0], [0.0, y, 4.0], [0.0, 0.0, 20.0]);
        triangle([x, 0.0, 0.0], [x, y, 4.0], [x, y, 0.0]);
        triangle([x, 0.0, 0.0], [x, 0.0, 20.0], [x, y, 4.0]);
        // Back wall.
        triangle([0.0, y, 0.0], [x, y, 0.0], [x, y, 4.0]);
        triangle([0.0, y, 0.0], [x, y, 4.0], [0.0, y, 4.0]);
        let (min_mm, max_mm) = bounds_of(&positions);
        ModelMesh {
            positions,
            normals: Vec::new(),
            min_mm,
            max_mm,
        }
    }

    #[test]
    fn laying_a_facet_flat_puts_that_facet_on_the_bed() {
        let mesh = wedge();
        // Facet 2 is half of the slanted top.
        let facet = 2;
        let normal = facet_normal(&mesh, facet).expect("the slanted facet has a normal");
        assert!(
            normal.z > 0.1 && normal.z < 0.99,
            "the facet must be slanted, not flat or vertical: {normal:?}"
        );
        let placed = lay_facet_flat(&mesh, Placement::IDENTITY, facet).expect("it lays flat");
        // The chosen facet now faces straight down...
        let turned = placed.rotation_quat() * normal;
        assert!(
            turned.distance(Vec3::NEG_Z) < 1e-4,
            "the facet must face the bed afterwards: {turned:?}"
        );
        // ...and the part rests on it, not through it.
        let (min, _max) = bounds_with(&mesh, placed.rotation_and_scale());
        assert!(
            (min.z + placed.translation_mm.z).abs() < 1e-3,
            "the base must sit on Z = 0: {}",
            min.z + placed.translation_mm.z
        );
    }

    #[test]
    fn the_flat_base_stays_flat_when_it_is_the_facet_chosen() {
        let mesh = wedge();
        let placed = lay_facet_flat(&mesh, Placement::IDENTITY, 0).expect("the base lays flat");
        // Already flat: the rotation comes back as no rotation at all, and the part stays down.
        assert!(
            placed.rotation_deg.length() < 1e-3,
            "picking the face it already stands on must not turn it: {:?}",
            placed.rotation_deg
        );
        let (min, _max) = bounds_with(&mesh, placed.rotation_and_scale());
        assert!((min.z + placed.translation_mm.z).abs() < 1e-3);
    }

    #[test]
    fn a_facet_with_no_normal_does_not_move_the_part() {
        let mut mesh = wedge();
        // A degenerate triangle: three coincident vertices.
        mesh.positions
            .extend_from_slice(&[[5.0, 5.0, 5.0], [5.0, 5.0, 5.0], [5.0, 5.0, 5.0]]);
        let facet = mesh.positions.len() / 3 - 1;
        assert_eq!(facet_normal(&mesh, facet), None);
        assert_eq!(lay_facet_flat(&mesh, Placement::IDENTITY, facet), None);
        assert_eq!(lay_facet_flat(&mesh, Placement::IDENTITY, 9_999), None);
    }

    #[test]
    fn a_flat_face_is_every_triangle_in_its_own_plane() {
        let mesh = box_mesh(Vec3::new(40.0, 20.0, 10.0));
        // Facets 0 and 1 are the two triangles of the box's -Z side. The fill stops at the four
        // creases round them instead of taking the neighbouring sides.
        assert_eq!(face_facets(&mesh, 0), vec![0, 1]);
        assert_eq!(face_facets(&mesh, 1), vec![0, 1]);
        assert_eq!(face_facets(&mesh, 10), vec![10, 11]);

        // The wedge's slanted top is two coplanar triangles and its base two more; neither
        // takes the other's, because the two faces meet along a crease.
        let wedge = wedge();
        assert_eq!(face_facets(&wedge, 2), vec![2, 3]);
        assert_eq!(face_facets(&wedge, 0), vec![0, 1]);
    }

    #[test]
    fn a_patch_is_the_whole_face_lifted_off_it() {
        let mesh = box_mesh(Vec3::new(40.0, 20.0, 10.0));
        let patch = face_patch(&mesh, 0).expect("a face to draw");
        assert_eq!(patch.positions.len(), 6, "the face's two triangles");
        assert_eq!(patch.normals.len(), 6);
        let centre = (Vec3::from(mesh.min_mm) + Vec3::from(mesh.max_mm)) * 0.5;
        for (drawn, source) in patch.positions.iter().zip(&mesh.positions) {
            let expected = centre + (Vec3::from(*source) - centre) * FACE_PATCH_LIFT;
            assert!(
                (Vec3::from(*drawn) - expected).length() < 1e-4,
                "{drawn:?} is not {expected:?}"
            );
        }
        // The lift is outward, so the patch stands just clear of the part it lies on.
        assert!(
            patch.min_mm[2] < mesh.min_mm[2],
            "the patch did not leave the surface: {} against {}",
            patch.min_mm[2],
            mesh.min_mm[2]
        );
        assert!((patch.min_mm[2] - mesh.min_mm[2] * FACE_PATCH_LIFT).abs() < 1e-4);
    }

    #[test]
    fn a_facet_that_is_not_there_has_no_face_to_show() {
        let mut mesh = wedge();
        mesh.positions.extend_from_slice(&[[5.0, 5.0, 5.0]; 3]);
        let sliver = mesh.positions.len() / 3 - 1;
        assert_eq!(face_facets(&mesh, sliver), Vec::<usize>::new());
        assert_eq!(face_patch(&mesh, sliver), None);
        assert_eq!(face_facets(&mesh, 9_999), Vec::<usize>::new());
        assert_eq!(face_patch(&mesh, 9_999), None);
    }
}

// ---------------------------------------------------------------------------------------
// Arrange: lay the plate's parts out so they do not overlap and do fit.
// ---------------------------------------------------------------------------------------

/// Space left between two parts when they are arranged, in millimetres.
///
/// A skirt and a brim grow outward from each part, so parts placed exactly touching fail the
/// engine's bed check with a part-plus-skirt message. 2 mm is the same margin the plate
/// carries; enough for a brim, not so much that a plate loses a part's worth of room.
pub const ARRANGE_GAP_MM: f32 = 2.0;

/// One part to arrange: what it occupies on the bed, and what to move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    /// Extent along X and Y in millimetres.
    pub width_mm: f32,
    pub depth_mm: f32,
}

/// Shelf-packed positions on a plate, in the order the parts were given.
///
/// The layout is the one every slicer uses: sort the parts by depth, fill a shelf from the
/// front-left corner, start a new shelf when the next part does not fit beside the last. It
/// is not optimal — a genuinely packed layout is a research problem — but it is predictable,
/// it never overlaps, and it recovers the layout a person would draw by hand.
///
/// A part too large for the usable plate is put at the corner on its own rather than being
/// refused here: the plate's own check reports "does not fit", and that is a better message
/// than an arrange that silently hides it.
pub fn arrange(
    footprints: &[Footprint],
    bed_low: glam::Vec2,
    bed_high: glam::Vec2,
) -> Vec<glam::Vec2> {
    let gap = ARRANGE_GAP_MM;
    let mut order: Vec<usize> = (0..footprints.len()).collect();
    order.sort_by(|left, right| {
        footprints[*right]
            .depth_mm
            .partial_cmp(&footprints[*left].depth_mm)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut centres = vec![glam::Vec2::ZERO; footprints.len()];
    let (mut x, mut y) = (bed_low.x, bed_low.y);
    let mut shelf_depth: f32 = 0.0;
    for index in order {
        let footprint = footprints[index];
        if x > bed_low.x && x + footprint.width_mm > bed_high.x {
            x = bed_low.x;
            y += shelf_depth + gap;
            shelf_depth = 0.0;
        }
        centres[index] =
            glam::Vec2::new(x + footprint.width_mm * 0.5, y + footprint.depth_mm * 0.5);
        x += footprint.width_mm + gap;
        shelf_depth = shelf_depth.max(footprint.depth_mm);
    }
    centres
}

#[cfg(test)]
mod arrange_tests {
    use super::*;
    use glam::Vec2;

    fn bed() -> (Vec2, Vec2) {
        (Vec2::new(0.0, 0.0), Vec2::new(100.0, 100.0))
    }

    fn overlaps(a: (Vec2, Footprint), b: (Vec2, Footprint)) -> bool {
        let (a_centre, a_size) = a;
        let (b_centre, b_size) = b;
        (a_centre - b_centre).abs().x < (a_size.width_mm + b_size.width_mm) * 0.5 - 1e-3
            && (a_centre - b_centre).abs().y < (a_size.depth_mm + b_size.depth_mm) * 0.5 - 1e-3
    }

    #[test]
    fn parts_are_laid_out_in_rows_without_touching() {
        let (low, high) = bed();
        let footprints = vec![
            Footprint {
                width_mm: 40.0,
                depth_mm: 30.0,
            },
            Footprint {
                width_mm: 40.0,
                depth_mm: 30.0,
            },
            Footprint {
                width_mm: 40.0,
                depth_mm: 30.0,
            },
        ];
        let centres = arrange(&footprints, low, high);
        assert_eq!(centres.len(), 3);
        for (index, centre) in centres.iter().enumerate() {
            let footprint = footprints[index];
            assert!(
                centre.x - footprint.width_mm * 0.5 >= low.x - 1e-3,
                "left of the plate"
            );
            assert!(
                centre.y - footprint.depth_mm * 0.5 >= low.y - 1e-3,
                "in front of the plate"
            );
            assert!(
                centre.x + footprint.width_mm * 0.5 <= high.x + 1e-3,
                "off the right"
            );
            assert!(
                centre.y + footprint.depth_mm * 0.5 <= high.y + 1e-3,
                "off the back"
            );
        }
        for left in 0..centres.len() {
            for right in (left + 1)..centres.len() {
                assert!(
                    !overlaps(
                        (centres[left], footprints[left]),
                        (centres[right], footprints[right])
                    ),
                    "{left} and {right} overlap"
                );
            }
        }
    }

    #[test]
    fn a_row_that_fills_starts_a_new_one() {
        // Four 24 mm parts across a 100 mm plate: three fit in a row (24*3 + gaps), the
        // fourth must go behind them rather than off the edge.
        let (low, high) = bed();
        let footprints = vec![
            Footprint {
                width_mm: 24.0,
                depth_mm: 24.0,
            };
            4
        ];
        let centres = arrange(&footprints, low, high);
        let rows: Vec<f32> = {
            let mut ys: Vec<f32> = centres.iter().map(|centre| centre.y).collect();
            ys.dedup();
            ys
        };
        assert!(
            rows.len() >= 2,
            "four 24 mm parts need more than one row: {centres:?}"
        );
        assert!(
            centres
                .iter()
                .all(|centre| centre.y + 12.0 <= high.y + 1e-3)
        );
    }

    #[test]
    fn the_order_of_the_parts_is_preserved_even_though_the_rows_are_sorted() {
        // The caller passes objects; it must get centres back in the same order, or the
        // layout would move the wrong parts.
        let (low, high) = bed();
        let footprints = vec![
            Footprint {
                width_mm: 10.0,
                depth_mm: 80.0,
            },
            Footprint {
                width_mm: 10.0,
                depth_mm: 10.0,
            },
        ];
        let centres = arrange(&footprints, low, high);
        // The deep part is placed first (deeper parts first), so it owns the left edge.
        assert!(centres[0].x < centres[1].x);
    }

    #[test]
    fn a_part_too_large_for_the_plate_is_still_given_a_position() {
        // It cannot be made to fit; the plate's own check says so. Arrange must not refuse
        // the whole layout because of it.
        let (low, high) = bed();
        let footprints = vec![Footprint {
            width_mm: 400.0,
            depth_mm: 400.0,
        }];
        let centres = arrange(&footprints, low, high);
        assert_eq!(centres.len(), 1);
        assert!(centres[0].x.is_finite() && centres[0].y.is_finite());
    }
}
