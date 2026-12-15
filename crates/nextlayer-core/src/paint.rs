// SPDX-License-Identifier: AGPL-3.0-or-later
//! Per-triangle paint: support enforcers/blockers and seam enforcers/blockers.
//!
//! HFW's plate stores two paint channels, one byte per mesh triangle. The document
//! keeps the same two channels on each object's settings so undo, the project file
//! and the slice all read one copy. The brush's geometry lives here rather than in
//! the viewport: it is testable without a window and the viewport only turns a
//! pointer hit into a dab.

use glam::Vec3;

use crate::mesh::ModelMesh;
use crate::placement::Placement;

/// No paint on this triangle.
pub const PAINT_NONE: u8 = 0;
/// The facet enforces the channel (a support enforcer, a seam enforcer).
pub const PAINT_ENFORCER: u8 = 1;
/// The facet blocks the channel (a support blocker, a seam blocker).
pub const PAINT_BLOCKER: u8 = 2;

/// The two paint channels this engine carries (HFW's `Paint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaintChannel {
    Support,
    Seam,
}

impl PaintChannel {
    pub const ALL: [PaintChannel; 2] = [PaintChannel::Support, PaintChannel::Seam];

    /// The id Qt's QML uses for the channel.
    pub fn id(self) -> &'static str {
        match self {
            PaintChannel::Support => "supports",
            PaintChannel::Seam => "seam",
        }
    }

    pub fn from_id(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "support" | "supports" => Some(PaintChannel::Support),
            "seam" | "seams" => Some(PaintChannel::Seam),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PaintChannel::Support => "Support",
            PaintChannel::Seam => "Seam",
        }
    }
}

/// What one brush dab writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintMode {
    Enforce,
    Block,
    Erase,
}

impl PaintMode {
    pub fn state(self) -> u8 {
        match self {
            PaintMode::Enforce => PAINT_ENFORCER,
            PaintMode::Block => PAINT_BLOCKER,
            PaintMode::Erase => PAINT_NONE,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            PaintMode::Enforce => "enforce",
            PaintMode::Block => "block",
            PaintMode::Erase => "erase",
        }
    }

    pub fn from_id(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "enforce" => Some(PaintMode::Enforce),
            "block" => Some(PaintMode::Block),
            "erase" => Some(PaintMode::Erase),
            _ => None,
        }
    }
}

/// Qt's two brush shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushShape {
    /// A circle projected from the eye, so only facets facing the camera are painted.
    Circle,
    /// A sphere around the hit point, through the part.
    Sphere,
}

/// A brush dab, in world millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub radius_mm: f32,
    pub shape: BrushShape,
    /// Supports only: paint only facets whose normal points down within
    /// `highlight_angle_deg` of straight down.
    pub overhang_only: bool,
    pub highlight_angle_deg: f32,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            radius_mm: 4.0,
            shape: BrushShape::Circle,
            overhang_only: false,
            highlight_angle_deg: 30.0,
        }
    }
}

/// The paint channels of one object, indexed by its mesh's triangle order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paint {
    pub support: Vec<u8>,
    pub seam: Vec<u8>,
}

impl Paint {
    pub fn is_empty(&self) -> bool {
        self.support.is_empty() && self.seam.is_empty()
    }

    pub fn channel(&self, channel: PaintChannel) -> &[u8] {
        match channel {
            PaintChannel::Support => &self.support,
            PaintChannel::Seam => &self.seam,
        }
    }

    pub fn channel_mut(&mut self, channel: PaintChannel) -> &mut Vec<u8> {
        match channel {
            PaintChannel::Support => &mut self.support,
            PaintChannel::Seam => &mut self.seam,
        }
    }

    /// How many triangles carry a state in one channel, or a specific state when given.
    pub fn painted(&self, channel: PaintChannel) -> usize {
        self.channel(channel)
            .iter()
            .filter(|state| **state != PAINT_NONE)
            .count()
    }

    pub fn clear(&mut self, channel: PaintChannel) -> bool {
        let states = self.channel_mut(channel);
        let had = !states.is_empty();
        states.clear();
        had
    }

    pub fn is_valid_for(&self, triangles: usize) -> bool {
        PaintChannel::ALL.into_iter().all(|channel| {
            let states = self.channel(channel);
            states.is_empty() || states.len() == triangles
        })
    }
}

/// Selects the mesh triangles one brush dab covers.
///
/// Qt's selector splits facets and paints a sphere or a camera-projected circle; HFW's
/// paint channels are per original triangle, so the selection is over those triangles'
/// centres (and always includes the facet under the pointer). That makes a dab on a
/// coarsely triangulated face paint the whole facet — a limit of HFW's channel shape,
/// recorded in D221 — while on a normal model mesh it follows the brush.
pub fn select_triangles(
    mesh: &ModelMesh,
    placement: &Placement,
    hit_world: Vec3,
    eye_world: Vec3,
    channel: PaintChannel,
    brush: Brush,
    facet_hint: Option<usize>,
) -> Vec<usize> {
    let radius = brush.radius_mm.max(0.0);
    if !radius.is_finite() || radius <= 0.0 {
        return Vec::new();
    }
    let transform = placement.matrix();
    let normal_matrix = placement.normal_matrix();
    let ray_direction = (hit_world - eye_world).normalize_or_zero();
    let restrict_overhang = channel == PaintChannel::Support && brush.overhang_only;
    let down_cosine = brush
        .highlight_angle_deg
        .clamp(0.0, 90.0)
        .to_radians()
        .cos();

    let mut selected = Vec::new();
    for triangle in 0..mesh.triangle_count() {
        let base = triangle * 3;
        if base + 2 >= mesh.positions.len() {
            break;
        }
        let a = Vec3::from(mesh.positions[base]);
        let b = Vec3::from(mesh.positions[base + 1]);
        let c = Vec3::from(mesh.positions[base + 2]);
        let centre_local = (a + b + c) / 3.0;
        let centre = transform.transform_point3(centre_local);
        let normal_local = mesh
            .normals
            .get(base)
            .map(|normal| Vec3::from(*normal))
            .unwrap_or(Vec3::Z);
        let normal = (normal_matrix * normal_local).normalize_or_zero();

        if restrict_overhang && normal.dot(Vec3::NEG_Z) < down_cosine - 1.0e-6 {
            continue;
        }

        let covered = if facet_hint == Some(triangle) {
            true
        } else if radius <= 0.0 {
            false
        } else {
            match brush.shape {
                BrushShape::Sphere => centre.distance(hit_world) <= radius,
                BrushShape::Circle => {
                    let to_eye = (eye_world - centre).normalize_or_zero();
                    normal.dot(to_eye) > 0.0
                        && distance_to_line(centre, eye_world, ray_direction) <= radius
                }
            }
        };
        if covered {
            selected.push(triangle);
        }
    }
    selected
}

fn distance_to_line(point: Vec3, origin: Vec3, direction: Vec3) -> f32 {
    if direction.length_squared() < 1.0e-12 {
        return point.distance(origin);
    }
    let offset = point - origin;
    let along = offset.dot(direction);
    (offset - direction * along).length()
}

/// Writes one dab into `paint` and returns how many triangles changed state.
///
/// A channel that had no state is allocated at full triangle count only when the dab
/// actually paints something, and an erase that clears the last state shrinks it back
/// to empty, matching HFW's "a short channel means no state anywhere".
pub fn dab(
    paint: &mut Paint,
    channel: PaintChannel,
    mode: PaintMode,
    triangles: usize,
    selected: &[usize],
) -> usize {
    if selected.is_empty() {
        return 0;
    }
    let want = mode.state();
    let states = paint.channel_mut(channel);
    if states.len() != triangles {
        if want == PAINT_NONE {
            return 0;
        }
        *states = vec![PAINT_NONE; triangles];
    }
    let mut changed = 0;
    for &triangle in selected {
        let Some(slot) = states.get_mut(triangle) else {
            continue;
        };
        if *slot != want {
            *slot = want;
            changed += 1;
        }
    }
    if changed > 0 && states.iter().all(|state| *state == PAINT_NONE) {
        states.clear();
    }
    changed
}

/// One triangle-soup patch of the triangles whose state matches `keep`, in the mesh's
/// own coordinates. The viewport draws these unlit over the object.
pub fn patch(mesh: &ModelMesh, states: &[u8], keep: impl Fn(u8) -> bool) -> Option<ModelMesh> {
    if states.len() != mesh.triangle_count() {
        return None;
    }
    let mut patch = ModelMesh {
        positions: Vec::new(),
        normals: Vec::new(),
        min_mm: [f32::INFINITY; 3],
        max_mm: [f32::NEG_INFINITY; 3],
    };
    for (triangle, state) in states.iter().enumerate() {
        if !keep(*state) {
            continue;
        }
        for corner in 0..3 {
            let index = triangle * 3 + corner;
            let position = mesh.positions[index];
            let normal = mesh.normals.get(index).copied().unwrap_or([0.0, 0.0, 1.0]);
            patch.positions.push(position);
            patch.normals.push(normal);
            for axis in 0..3 {
                patch.min_mm[axis] = patch.min_mm[axis].min(position[axis]);
                patch.max_mm[axis] = patch.max_mm[axis].max(position[axis]);
            }
        }
    }
    if patch.positions.is_empty() {
        None
    } else {
        Some(patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    /// Two triangles: an upward face at z = 10 and a downward face at z = 0.
    fn slab() -> ModelMesh {
        ModelMesh {
            positions: vec![
                [0.0, 0.0, 10.0],
                [20.0, 0.0, 10.0],
                [20.0, 20.0, 10.0],
                [0.0, 0.0, 10.0],
                [20.0, 20.0, 10.0],
                [0.0, 20.0, 10.0],
                [0.0, 0.0, 0.0],
                [20.0, 20.0, 0.0],
                [20.0, 0.0, 0.0],
            ],
            normals: vec![
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
                [0.0, 0.0, -1.0],
                [0.0, 0.0, -1.0],
            ],
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [20.0, 20.0, 10.0],
        }
    }

    #[test]
    fn a_dab_paints_the_facet_under_the_pointer_and_erase_clears_it() {
        let mesh = slab();
        let hit = Vec3::new(10.0, 10.0, 10.0);
        let eye = Vec3::new(10.0, 10.0, 50.0);
        let brush = Brush {
            radius_mm: 4.0,
            shape: BrushShape::Circle,
            ..Brush::default()
        };
        let selected = select_triangles(
            &mesh,
            &Placement::IDENTITY,
            hit,
            eye,
            PaintChannel::Support,
            brush,
            Some(0),
        );
        assert_eq!(selected, vec![0], "the clicked upward facet is painted");

        let mut paint = Paint::default();
        assert_eq!(
            dab(
                &mut paint,
                PaintChannel::Support,
                PaintMode::Enforce,
                3,
                &selected
            ),
            1
        );
        assert_eq!(paint.support, vec![PAINT_ENFORCER, 0, 0]);
        assert_eq!(paint.painted(PaintChannel::Support), 1);
        assert_eq!(
            dab(
                &mut paint,
                PaintChannel::Support,
                PaintMode::Enforce,
                3,
                &selected
            ),
            0,
            "a second dab in the same place changes nothing"
        );
        assert_eq!(
            dab(
                &mut paint,
                PaintChannel::Support,
                PaintMode::Erase,
                3,
                &selected
            ),
            1
        );
        assert!(
            paint.support.is_empty(),
            "erasing the last state releases the channel"
        );
    }

    #[test]
    fn the_circle_brush_skips_back_faces_and_the_overhang_filter_limits_supports() {
        let mesh = slab();
        let hit = Vec3::new(10.0, 10.0, 10.0);
        let eye = Vec3::new(10.0, 10.0, 50.0);
        let brush = Brush {
            radius_mm: 30.0,
            shape: BrushShape::Circle,
            ..Brush::default()
        };
        let selected = select_triangles(
            &mesh,
            &Placement::IDENTITY,
            hit,
            eye,
            PaintChannel::Support,
            brush,
            None,
        );
        assert!(
            selected.iter().all(|triangle| *triangle < 2),
            "the downward faces are not drawn by a circle from above: {selected:?}"
        );

        // The same sphere brush sees the downward face, and the overhang filter keeps it.
        let sphere = Brush {
            radius_mm: 30.0,
            shape: BrushShape::Sphere,
            overhang_only: true,
            highlight_angle_deg: 30.0,
        };
        let selected = select_triangles(
            &mesh,
            &Placement::IDENTITY,
            hit,
            eye,
            PaintChannel::Support,
            sphere,
            Some(2),
        );
        assert!(
            selected.contains(&2),
            "the downward facet passes the overhang filter"
        );
        assert!(
            !selected.contains(&0),
            "the upward facet is excluded by overhangs only"
        );
    }

    #[test]
    fn a_paint_dab_is_one_undo_step_and_clears_with_the_channel() {
        let mut document = Document::new();
        let id = document.add_placed("slab.stl", slab(), Placement::IDENTITY);
        let brush = Brush {
            radius_mm: 30.0,
            shape: BrushShape::Sphere,
            ..Brush::default()
        };
        let changed = document.dab_object_paint(
            id,
            PaintChannel::Support,
            PaintMode::Block,
            brush,
            Vec3::new(10.0, 10.0, 10.0),
            Vec3::new(10.0, 10.0, 50.0),
            Some(2),
        );
        assert!(changed >= 1, "the dab changed {changed} triangles");
        assert_eq!(
            document
                .object_settings(id)
                .and_then(|settings| settings.paint.support.get(2))
                .copied(),
            Some(PAINT_BLOCKER)
        );
        assert!(document.undo_depth() > 0);
        document.undo();
        assert!(
            document
                .object_settings(id)
                .is_some_and(|settings| settings.paint.is_empty()),
            "undo did not take the paint back"
        );
        document.redo();
        assert!(document.clear_object_paint(id, PaintChannel::Support));
        assert!(
            document
                .object_settings(id)
                .is_some_and(|settings| settings.paint.is_empty())
        );
    }
}
