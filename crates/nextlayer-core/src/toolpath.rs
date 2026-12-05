//! The planned toolpath, as the renderer wants it: beads with a real width.
//!
//! A slicer's preview is not a line drawing. HFW plans beads whose width changes
//! along a path (a thin wall, a gap fill), so this type keeps a width per end of
//! every move and the role the G-code gives it. A `Toolpath` is plain data — no
//! GPU, no GPUI — produced by `nextlayer-hfw` from an HFW job and consumed by the
//! renderer and the panels.
//!
//! Layer ordering is the print order HFW planned. `layers` carries where each
//! layer's moves start, so a renderer can show "the first N layers" without copying
//! or sorting anything.

use glam::Vec3;

/// What a bead is for. Mirrors the roles HFW's writer labels each move with, so a
/// preview colour and a G-code comment cannot disagree about what is being printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolpathRole {
    Skirt,
    Brim,
    Bridge,
    Support,
    SupportInterface,
    OuterWall,
    InnerWall,
    Thin,
    Solid,
    TopSolid,
    Sparse,
    Ironing,
    Custom,
}

impl ToolpathRole {
    /// Every role, in the order HFW indexes them.
    pub const ALL: [ToolpathRole; 13] = [
        ToolpathRole::Skirt,
        ToolpathRole::Brim,
        ToolpathRole::Bridge,
        ToolpathRole::Support,
        ToolpathRole::SupportInterface,
        ToolpathRole::OuterWall,
        ToolpathRole::InnerWall,
        ToolpathRole::Thin,
        ToolpathRole::Solid,
        ToolpathRole::TopSolid,
        ToolpathRole::Sparse,
        ToolpathRole::Ironing,
        ToolpathRole::Custom,
    ];

    /// Index into [`Self::ALL`], which is also the index the legend uses.
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|role| *role == self)
            .unwrap_or(Self::ALL.len() - 1)
    }

    /// The role at an index, for decoding a stored table.
    pub fn from_index(index: usize) -> Self {
        Self::ALL
            .get(index)
            .copied()
            .unwrap_or(ToolpathRole::Custom)
    }

    /// Label a user reads, matching the G-code's own wording.
    pub fn label(self) -> &'static str {
        match self {
            ToolpathRole::Skirt => "Skirt",
            ToolpathRole::Brim => "Brim",
            ToolpathRole::Bridge => "Bridge",
            ToolpathRole::Support => "Support",
            ToolpathRole::SupportInterface => "Support interface",
            ToolpathRole::OuterWall => "Outer wall",
            ToolpathRole::InnerWall => "Inner wall",
            ToolpathRole::Thin => "Thin wall",
            ToolpathRole::Solid => "Solid infill",
            ToolpathRole::TopSolid => "Top surface",
            ToolpathRole::Sparse => "Sparse infill",
            ToolpathRole::Ironing => "Ironing",
            ToolpathRole::Custom => "Custom",
        }
    }

    /// True for the roles that become visible structure (walls and skins) rather
    /// than scaffolding or decoration.
    pub fn is_structure(self) -> bool {
        matches!(
            self,
            ToolpathRole::OuterWall
                | ToolpathRole::InnerWall
                | ToolpathRole::Thin
                | ToolpathRole::Solid
                | ToolpathRole::TopSolid
        )
    }
}

/// One straight bead, from `start` to `end`, with the width at each end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolpathMove {
    pub start: Vec3,
    pub end: Vec3,
    /// Extrusion width at the start vertex, millimetres.
    pub width_start_mm: f32,
    /// Extrusion width at the end vertex, millimetres.
    pub width_end_mm: f32,
    pub role: ToolpathRole,
    /// Index into [`Toolpath::layers`].
    pub layer: u32,
}

impl ToolpathMove {
    /// The wider of the two ends, for cheap bounds and for a renderer that can only
    /// draw one width.
    pub fn max_width_mm(&self) -> f32 {
        self.width_start_mm.max(self.width_end_mm)
    }

    /// Length of the bead's centre line, in millimetres.
    pub fn length_mm(&self) -> f32 {
        self.start.distance(self.end)
    }
}

/// One printed layer: where its moves start and how high the nozzle was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolpathLayer {
    /// Height of the nozzle for this layer, in millimetres.
    pub print_z: f32,
    /// Index of the layer's first move in [`Toolpath::moves`].
    pub first_move: u32,
    /// How many moves belong to this layer.
    pub move_count: u32,
}

impl ToolpathLayer {
    /// The layer's moves as a slice.
    pub fn range(&self) -> std::ops::Range<usize> {
        let start = self.first_move as usize;
        start..start + self.move_count as usize
    }
}

/// Everything a preview needs: the beads in print order, and the layer table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toolpath {
    pub layers: Vec<ToolpathLayer>,
    pub moves: Vec<ToolpathMove>,
}

impl Toolpath {
    /// How many beads the job prints.
    pub fn move_count(&self) -> usize {
        self.moves.len()
    }

    /// How many layers it prints.
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// True when there is nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.moves.is_empty()
    }

    /// Bounds of every bead's centre line, with its width allowed for.
    ///
    /// Half a bead's width on each side, so the preview frames the plastic rather
    /// than the path down its middle.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for bead in &self.moves {
            for (point, width) in [
                (bead.start, bead.width_start_mm),
                (bead.end, bead.width_end_mm),
            ] {
                let half = width * 0.5;
                min = min.min(point - Vec3::new(half, half, 0.0));
                max = max.max(point + Vec3::new(half, half, 0.0));
            }
        }
        min.is_finite().then_some((min, max))
    }

    /// The moves of the first `layers` layers, in print order.
    ///
    /// A preview that draws every layer of a tall print is a solid block: the layer
    /// range is how a slicer shows what is inside. Clamped, so a caller can pass a
    /// counter without bounds-checking it.
    pub fn moves_in_layers(&self, layers: usize) -> &[ToolpathMove] {
        let layers = layers.min(self.layers.len());
        let end = match layers.checked_sub(1).and_then(|last| self.layers.get(last)) {
            Some(layer) => layer.first_move as usize + layer.move_count as usize,
            None => 0,
        };
        &self.moves[..end.min(self.moves.len())]
    }

    /// Which roles actually appear, for a legend that does not list empty categories.
    pub fn roles_used(&self) -> Vec<ToolpathRole> {
        let mut seen = [false; 13];
        for bead in &self.moves {
            seen[bead.role.index()] = true;
        }
        ToolpathRole::ALL
            .iter()
            .copied()
            .filter(|role| seen[role.index()])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bead(layer: u32, role: ToolpathRole) -> ToolpathMove {
        ToolpathMove {
            start: Vec3::new(0.0, 0.0, layer as f32 * 0.2),
            end: Vec3::new(10.0, 0.0, layer as f32 * 0.2),
            width_start_mm: 0.45,
            width_end_mm: 0.45,
            role,
            layer,
        }
    }

    fn toolpath() -> Toolpath {
        // Three layers of two moves each, in print order.
        let mut moves = Vec::new();
        let mut layers = Vec::new();
        for layer in 0..3 {
            let first_move = moves.len() as u32;
            for _ in 0..2 {
                moves.push(bead(layer, ToolpathRole::OuterWall));
            }
            layers.push(ToolpathLayer {
                print_z: layer as f32 * 0.2 + 0.2,
                first_move,
                move_count: 2,
            });
        }
        Toolpath { layers, moves }
    }

    #[test]
    fn roles_keep_hfws_order_and_have_readable_labels() {
        assert_eq!(ToolpathRole::Skirt.index(), 0);
        assert_eq!(ToolpathRole::OuterWall.index(), 5);
        assert_eq!(ToolpathRole::Sparse.index(), 10);
        for role in ToolpathRole::ALL {
            assert_eq!(ToolpathRole::from_index(role.index()), role);
            assert!(!role.label().is_empty());
        }
        assert!(ToolpathRole::OuterWall.is_structure());
        assert!(!ToolpathRole::Skirt.is_structure());
    }

    #[test]
    fn the_layer_table_points_at_each_layers_moves() {
        let toolpath = toolpath();
        assert_eq!(toolpath.layer_count(), 3);
        assert_eq!(toolpath.move_count(), 6);
        for (index, layer) in toolpath.layers.iter().enumerate() {
            assert_eq!(layer.range().len(), 2);
            for move_index in layer.range() {
                assert_eq!(toolpath.moves[move_index].layer as usize, index);
            }
        }
    }

    #[test]
    fn a_layer_limit_returns_the_first_layers_in_print_order() {
        let toolpath = toolpath();
        assert_eq!(toolpath.moves_in_layers(0).len(), 0);
        assert_eq!(toolpath.moves_in_layers(1).len(), 2);
        assert_eq!(toolpath.moves_in_layers(2).len(), 4);
        assert_eq!(
            toolpath.moves_in_layers(99).len(),
            toolpath.move_count(),
            "a limit past the end clamps instead of panicking"
        );
    }

    #[test]
    fn bounds_include_half_a_bead_of_width() {
        let toolpath = Toolpath {
            layers: vec![ToolpathLayer {
                print_z: 0.2,
                first_move: 0,
                move_count: 1,
            }],
            moves: vec![ToolpathMove {
                start: Vec3::new(10.0, 10.0, 0.2),
                end: Vec3::new(20.0, 10.0, 0.2),
                width_start_mm: 1.0,
                width_end_mm: 2.0,
                role: ToolpathRole::Solid,
                layer: 0,
            }],
        };
        let (min, max) = toolpath.bounds().expect("one bead has bounds");
        assert!((min.x - 9.5).abs() < 1e-4, "min x {}", min.x);
        assert!((max.x - 21.0).abs() < 1e-4, "max x {}", max.x);
        assert!((min.y - 9.0).abs() < 1e-4, "half the wider end");
    }

    #[test]
    fn the_legend_lists_only_roles_that_are_used() {
        let mut toolpath = toolpath();
        toolpath.moves[0].role = ToolpathRole::Sparse;
        assert_eq!(
            toolpath.roles_used(),
            vec![ToolpathRole::OuterWall, ToolpathRole::Sparse]
        );
        assert!(Toolpath::default().roles_used().is_empty());
        assert!(Toolpath::default().bounds().is_none());
    }
}
