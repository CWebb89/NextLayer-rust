// SPDX-License-Identifier: AGPL-3.0-or-later
//! The build plate: how big it is, and where its origin sits.
//!
//! The frame is the printer's own, not the viewport's: the bed spans
//! `0..width` × `0..depth` with its origin at the **front-left corner**, which is
//! the frame every printer profile uses (HFW's `bed_shape` starts at `0x0`, and so
//! does the G-code). An object at `(0, 0, 0)` sits in that corner, not in the middle.
//!
//! Keeping one frame means a coordinate means the same thing in the document, on
//! screen, in HFW and in the written file. A centred viewport frame with an offset
//! into the printer frame would be a second truth, which is the thing this project
//! is built to avoid.

use glam::{Vec2, Vec3};

/// A rectangular build plate, in millimetres, origin at the front-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bed {
    /// Extent along X (left to right on the machine).
    pub width_mm: f32,
    /// Extent along Y (front to back).
    pub depth_mm: f32,
    /// Width of the strip around the plate that printing cannot use, in millimetres.
    ///
    /// HFW's writer refuses a plate whose skirt would leave the outline and wants a
    /// 2 mm safety margin; our own drags hit the same wall later. Putting that inset
    /// on the plate means "on the plate" means the same thing to the viewport, the
    /// placement maths and the engine, instead of the user discovering it as a failed
    /// slice.
    pub margin_mm: f32,
}

impl Default for Bed {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Bed {
    /// The plate this machine's printer profile describes (220 x 220 mm).
    pub const DEFAULT: Self = Self {
        width_mm: 220.0,
        depth_mm: 220.0,
        margin_mm: 0.0,
    };

    /// A plate of the given size.
    pub fn new(width_mm: f32, depth_mm: f32) -> Self {
        // A profile can carry nonsense; a zero or negative plate would make every
        // later framing calculation divide by it.
        Self {
            width_mm: if width_mm.is_finite() && width_mm > 0.0 {
                width_mm
            } else {
                Self::DEFAULT.width_mm
            },
            depth_mm: if depth_mm.is_finite() && depth_mm > 0.0 {
                depth_mm
            } else {
                Self::DEFAULT.depth_mm
            },
            margin_mm: 0.0,
        }
    }

    /// A plate with an unusable strip around it, for the skirt and the writer's margin.
    pub fn with_margin(mut self, margin_mm: f32) -> Self {
        // A margin wider than half the plate would leave no usable area at all.
        let limit = 0.5 * self.width_mm.min(self.depth_mm);
        self.margin_mm = if margin_mm.is_finite() {
            margin_mm.clamp(0.0, limit.max(0.0))
        } else {
            0.0
        };
        self
    }

    /// The rectangle printing may actually use: `(min, max)` in X/Y.
    pub fn usable(&self) -> (Vec2, Vec2) {
        let margin = self.margin_mm;
        (
            Vec2::new(margin, margin),
            Vec2::new(self.width_mm - margin, self.depth_mm - margin),
        )
    }

    /// The middle of the plate in X/Y.
    pub fn centre(&self) -> Vec2 {
        Vec2::new(self.width_mm * 0.5, self.depth_mm * 0.5)
    }

    /// The middle of the plate at height `z_mm`, which is where the camera looks.
    pub fn centre_at(&self, z_mm: f32) -> Vec3 {
        Vec3::new(self.width_mm * 0.5, self.depth_mm * 0.5, z_mm)
    }

    /// The four corners, anticlockwise seen from above.
    pub fn corners(&self) -> [Vec2; 4] {
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(self.width_mm, 0.0),
            Vec2::new(self.width_mm, self.depth_mm),
            Vec2::new(0.0, self.depth_mm),
        ]
    }

    /// Whether an X/Y position is on the part of the plate printing may use.
    pub fn contains(&self, x_mm: f32, y_mm: f32) -> bool {
        let (min, max) = self.usable();
        (min.x..=max.x).contains(&x_mm) && (min.y..=max.y).contains(&y_mm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_bed_is_the_one_this_machine_prints_on() {
        let bed = Bed::DEFAULT;
        assert_eq!(bed.width_mm, 220.0);
        assert_eq!(bed.depth_mm, 220.0);
        assert_eq!(bed.centre(), Vec2::new(110.0, 110.0));
        assert_eq!(bed.centre_at(25.0), Vec3::new(110.0, 110.0, 25.0));
    }

    #[test]
    fn the_origin_is_the_front_left_corner() {
        let bed = Bed::DEFAULT;
        let corners = bed.corners();
        assert_eq!(corners[0], Vec2::ZERO);
        assert_eq!(corners[2], Vec2::new(220.0, 220.0));
        assert!(bed.contains(0.0, 0.0), "the corner belongs to the plate");
        assert!(bed.contains(220.0, 220.0));
        assert!(!bed.contains(-1.0, 10.0), "left of the plate");
        assert!(!bed.contains(10.0, 221.0), "behind the plate");
    }

    #[test]
    fn a_margin_shrinks_the_usable_area_but_not_the_drawn_plate() {
        let plain = Bed::new(220.0, 220.0);
        assert_eq!(plain.usable(), (Vec2::ZERO, Vec2::new(220.0, 220.0)));
        assert!(plain.contains(1.0, 1.0));

        let inset = Bed::new(220.0, 220.0).with_margin(8.0);
        assert_eq!(
            inset.usable(),
            (Vec2::new(8.0, 8.0), Vec2::new(212.0, 212.0))
        );
        assert!(!inset.contains(2.0, 2.0), "the skirt strip is not usable");
        assert!(inset.contains(100.0, 100.0));
        assert_eq!(inset.width_mm, 220.0, "the drawn plate keeps its size");

        // A silly margin cannot eat the whole plate, and a negative one is no margin.
        assert_eq!(
            Bed::new(220.0, 220.0).with_margin(10_000.0).usable().1,
            Vec2::new(110.0, 110.0)
        );
        assert_eq!(Bed::new(220.0, 220.0).with_margin(-4.0).margin_mm, 0.0);
        assert_eq!(Bed::new(220.0, 220.0).with_margin(f32::NAN).margin_mm, 0.0);
    }

    #[test]
    fn a_profile_with_a_nonsense_size_falls_back_to_the_default() {
        for (width, depth) in [(0.0, 220.0), (-5.0, 220.0), (f32::NAN, 220.0)] {
            let bed = Bed::new(width, depth);
            assert_eq!(bed.width_mm, Bed::DEFAULT.width_mm, "width {width}");
            assert_eq!(bed.depth_mm, 220.0);
        }
        assert_eq!(Bed::new(350.0, 350.0).width_mm, 350.0);
    }
}
