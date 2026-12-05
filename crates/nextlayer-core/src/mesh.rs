// SPDX-License-Identifier: AGPL-3.0-or-later
//! The mesh the document holds: flat-shaded triangles in millimetres.
//!
//! This type lives here, not in the HFW adapter, because the document owns the
//! geometry. The adapter's job is to produce it (from HFW's indexed, nanometre
//! mesh) and to hand it back to HFW when a slice needs a plate. Keeping it in the
//! document crate means `nextlayer-core` has no dependency but `glam`, and the
//! adapter can depend on the document instead of the other way round.

/// A model ready to draw and to slice: flat-shaded triangles in millimetres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelMesh {
    /// Three vertices per triangle, `[x, y, z]` in millimetres.
    pub positions: Vec<[f32; 3]>,
    /// One normal per vertex, equal for the three vertices of a triangle.
    pub normals: Vec<[f32; 3]>,
    /// Axis-aligned bounds in millimetres.
    pub min_mm: [f32; 3],
    pub max_mm: [f32; 3],
}

impl ModelMesh {
    /// Triangles in the mesh: three vertices each.
    pub fn triangle_count(&self) -> usize {
        self.positions.len() / 3
    }

    /// Height of the model, in millimetres.
    pub fn height_mm(&self) -> f32 {
        self.max_mm[2] - self.min_mm[2]
    }
}
