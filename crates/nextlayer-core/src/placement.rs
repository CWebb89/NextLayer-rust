// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where an object sits on the plate.
//!
//! One `Placement` per object, holding exactly what a slicer's "move / rotate /
//! scale" does: a translation, a rotation and a scale. Everything else in the
//! application derives from it:
//!
//! - the renderer multiplies the mesh by [`Placement::matrix`],
//! - picking builds a ray and hits the same matrix,
//! - the numeric fields read and write the three components,
//! - Stage 5 will hand the same numbers to HFW's `Plate::set_placement`.
//!
//! Angles are **degrees** because that is what the panel shows; the matrix uses
//! radians internally.

use glam::{Mat3, Mat4, Quat, Vec3};

/// One of the three world axes, as the panels and gizmo name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    X,
    Y,
    Z,
}

/// All three axes, in panel order.
pub const ALL_AXES: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

impl Axis {
    /// 0, 1 or 2 — the component index in a `Vec3`.
    pub fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }

    /// The unit vector pointing along this axis.
    pub fn unit(self) -> Vec3 {
        match self {
            Axis::X => Vec3::X,
            Axis::Y => Vec3::Y,
            Axis::Z => Vec3::Z,
        }
    }

    /// One-letter label used by the panel and the gizmo.
    pub fn label(self) -> &'static str {
        match self {
            Axis::X => "X",
            Axis::Y => "Y",
            Axis::Z => "Z",
        }
    }

    /// Reads this axis out of a vector.
    pub fn of(self, value: Vec3) -> f32 {
        match self {
            Axis::X => value.x,
            Axis::Y => value.y,
            Axis::Z => value.z,
        }
    }

    /// Returns `value` with this axis replaced by `component`.
    pub fn set(self, mut value: Vec3, component: f32) -> Vec3 {
        match self {
            Axis::X => value.x = component,
            Axis::Y => value.y = component,
            Axis::Z => value.z = component,
        }
        value
    }
}

/// Position + rotation + scale of one object, in millimetres and degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Offset from the object's own origin, in millimetres.
    pub translation_mm: Vec3,
    /// Rotation about world X, then world Y, then world Z, in degrees.
    pub rotation_deg: Vec3,
    /// Per-axis scale. 1.0 is the model's own size.
    pub scale: Vec3,
}

impl Default for Placement {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Placement {
    /// Untransformed: the model exactly where its file put it.
    pub const IDENTITY: Self = Self {
        translation_mm: Vec3::ZERO,
        rotation_deg: Vec3::ZERO,
        scale: Vec3::ONE,
    };

    /// A placement with only a position.
    pub fn translated(translation_mm: Vec3) -> Self {
        Self {
            translation_mm,
            ..Self::IDENTITY
        }
    }

    /// Scale applied first, then rotation about X, Y, Z (in that order), then the
    /// translation. So a scaled model rotates about the world axes, not about its
    /// own stretched ones — the behaviour every slicer's rotate handles show.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_translation(self.translation_mm) * Mat4::from_mat3(self.rotation_and_scale())
    }

    /// The 3x3 part of [`Self::matrix`]: rotation times scale.
    pub fn rotation_and_scale(&self) -> Mat3 {
        Mat3::from_quat(self.rotation_quat()) * Mat3::from_diagonal(self.scale)
    }

    /// Rotation as a quaternion (scale excluded).
    pub fn rotation_quat(&self) -> Quat {
        let x = Quat::from_rotation_x(self.rotation_deg.x.to_radians());
        let y = Quat::from_rotation_y(self.rotation_deg.y.to_radians());
        let z = Quat::from_rotation_z(self.rotation_deg.z.to_radians());
        // Right to left: X first, then Y, then Z.
        z * y * x
    }

    /// Transforms a normal, so non-uniform scale does not skew the lighting.
    ///
    /// Normals transform with the inverse-transpose of the linear part; using the
    /// plain matrix would tilt them on a stretched object and the shading would be
    /// wrong even though the shape is right.
    pub fn normal_matrix(&self) -> Mat3 {
        let linear = self.rotation_and_scale();
        if linear.determinant().abs() < 1e-9 {
            return Mat3::IDENTITY;
        }
        linear.inverse().transpose()
    }

    /// Maps a model-space point to world space.
    pub fn transform_point(&self, point: Vec3) -> Vec3 {
        self.matrix().transform_point3(point)
    }

    /// True when every number is finite and no scale component is zero.
    ///
    /// A zero scale collapses the model into a plane, which cannot be sliced; a
    /// NaN poisons every later transform. Both are refused instead of stored.
    pub fn is_valid(&self) -> bool {
        let finite = self.translation_mm.is_finite()
            && self.rotation_deg.is_finite()
            && self.scale.is_finite();
        let scaled = self.scale.min_element().abs() > 1e-4 && self.scale.max_element().abs() < 1e4;
        finite && scaled
    }

    /// The same placement moved along one axis.
    pub fn nudged(self, axis: Axis, delta_mm: f32) -> Self {
        let mut next = self;
        let current = axis.of(next.translation_mm);
        next.translation_mm = match axis {
            Axis::X => Vec3::new(
                current + delta_mm,
                next.translation_mm.y,
                next.translation_mm.z,
            ),
            Axis::Y => Vec3::new(
                next.translation_mm.x,
                current + delta_mm,
                next.translation_mm.z,
            ),
            Axis::Z => Vec3::new(
                next.translation_mm.x,
                next.translation_mm.y,
                current + delta_mm,
            ),
        };
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn close(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 1e-4
    }

    #[test]
    fn identity_placement_does_not_move_anything() {
        let placement = Placement::IDENTITY;
        assert!(placement.matrix().abs_diff_eq(Mat4::IDENTITY, 1e-6));
        let point = Vec3::new(3.0, -4.0, 5.0);
        assert!(close(placement.transform_point(point), point));
    }

    #[test]
    fn translation_moves_the_model_in_millimetres() {
        let placement = Placement::translated(Vec3::new(10.0, -5.0, 2.5));
        assert!(close(
            placement.transform_point(Vec3::ZERO),
            Vec3::new(10.0, -5.0, 2.5)
        ));
    }

    #[test]
    fn rotation_is_applied_about_x_then_y_then_z() {
        // Rotating (1, 0, 0) by +90 deg about Z gives (0, 1, 0).
        let about_z = Placement {
            rotation_deg: Vec3::new(0.0, 0.0, 90.0),
            ..Placement::IDENTITY
        };
        assert!(close(about_z.transform_point(Vec3::X), Vec3::Y));

        // X first, then Y: (0, 0, 1) -> rotate X +90 -> (0, -1, 0).
        // (0, 0, 1) -> rotate Y +90 -> (1, 0, 0).
        let both = Placement {
            rotation_deg: Vec3::new(90.0, 90.0, 0.0),
            ..Placement::IDENTITY
        };
        // Y applied after X, so the vector X pushed (0,0,1) to must then go through Y.
        let after_x = Mat4::from_rotation_x(FRAC_PI_2).transform_point3(Vec3::Z);
        let expected = Mat4::from_rotation_y(FRAC_PI_2).transform_point3(after_x);
        assert!(
            close(both.transform_point(Vec3::Z), expected),
            "expected {expected:?}, got {:?}",
            both.transform_point(Vec3::Z)
        );
    }

    #[test]
    fn scale_happens_before_rotation() {
        // Stretch 2x along X, then rotate 90 deg about Z: the long side ends up on Y.
        let placement = Placement {
            rotation_deg: Vec3::new(0.0, 0.0, 90.0),
            scale: Vec3::new(2.0, 1.0, 1.0),
            ..Placement::IDENTITY
        };
        assert!(close(
            placement.transform_point(Vec3::X),
            Vec3::new(0.0, 2.0, 0.0)
        ));
    }

    #[test]
    fn normals_stay_perpendicular_under_non_uniform_scale() {
        // A 45-degree surface normal on a 3x-stretched X axis must stay perpendicular
        // to the surface direction that was also transformed.
        let placement = Placement {
            scale: Vec3::new(3.0, 1.0, 1.0),
            ..Placement::IDENTITY
        };
        let surface_a = Vec3::new(1.0, 1.0, 0.0);
        let surface_b = Vec3::new(-1.0, 1.0, 0.0);
        let normal = surface_a.cross(surface_b).normalize();
        let transformed_normal = (placement.normal_matrix() * normal).normalize();
        let transformed_surface = placement
            .matrix()
            .transform_vector3(surface_a - surface_b)
            .normalize();
        assert!(
            transformed_normal.dot(transformed_surface).abs() < 1e-4,
            "normal {transformed_normal:?} is not perpendicular to {transformed_surface:?}"
        );
    }

    #[test]
    fn invalid_placements_are_refused() {
        assert!(Placement::IDENTITY.is_valid());
        assert!(
            !Placement {
                scale: Vec3::new(1.0, 0.0, 1.0),
                ..Placement::IDENTITY
            }
            .is_valid()
        );
        assert!(
            !Placement {
                translation_mm: Vec3::new(f32::NAN, 0.0, 0.0),
                ..Placement::IDENTITY
            }
            .is_valid()
        );
    }

    #[test]
    fn a_nudge_moves_exactly_one_axis() {
        let placement = Placement::translated(Vec3::new(1.0, 2.0, 3.0));
        let moved = placement.nudged(Axis::Y, 4.0);
        assert!(close(moved.translation_mm, Vec3::new(1.0, 6.0, 3.0)));
        assert!(close(moved.rotation_deg, placement.rotation_deg));
        assert!(close(moved.scale, placement.scale));
    }

    #[test]
    fn axis_helpers_read_and_write_their_component() {
        let value = Vec3::new(1.0, 2.0, 3.0);
        for axis in ALL_AXES {
            assert_eq!(axis.of(value), value[axis.index()]);
            assert_eq!(axis.unit()[axis.index()], 1.0);
            let mut expected = value;
            expected[axis.index()] = 7.0;
            assert_eq!(axis.set(value, 7.0), expected);
        }
    }
}
