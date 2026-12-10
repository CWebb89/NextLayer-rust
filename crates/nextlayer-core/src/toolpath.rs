// SPDX-License-Identifier: AGPL-3.0-or-later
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
    /// A bridge whose far side is supported: Orca's `Internal Bridge`, Qt's
    /// `Internal bridge infill`.
    InternalBridge,
    Support,
    SupportInterface,
    OuterWall,
    InnerWall,
    /// A wall with air under it: Qt's `Overhang wall`, Orca's `Overhang perimeter`.
    Overhang,
    /// The medial-axis strand a gap too narrow for a bead is filled with: Qt's `Gap fill`,
    /// Orca's `Gap infill`. HFW's writer labels it `Gap infill` and always has.
    GapFill,
    /// Solid skin inside the part.
    Solid,
    /// Solid skin on the underside: the first layers, where the part meets the plate or an
    /// overhang's underside.
    BottomSurface,
    TopSolid,
    Sparse,
    Ironing,
    Custom,
}

impl ToolpathRole {
    /// Every role, in the order the reference lists them (Qt's `FeatureColors.hpp`, which is
    /// also the order of its legend and of Orca's), with the two it has no row for kept where
    /// they fall.
    pub const ALL: [ToolpathRole; 16] = [
        ToolpathRole::Skirt,
        ToolpathRole::Brim,
        ToolpathRole::Bridge,
        ToolpathRole::InternalBridge,
        ToolpathRole::Support,
        ToolpathRole::SupportInterface,
        ToolpathRole::OuterWall,
        ToolpathRole::InnerWall,
        ToolpathRole::Overhang,
        ToolpathRole::GapFill,
        ToolpathRole::Solid,
        ToolpathRole::BottomSurface,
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
            ToolpathRole::InternalBridge => "Internal bridge",
            ToolpathRole::Support => "Support",
            ToolpathRole::SupportInterface => "Support interface",
            ToolpathRole::OuterWall => "Outer wall",
            ToolpathRole::InnerWall => "Inner wall",
            ToolpathRole::Overhang => "Overhang wall",
            ToolpathRole::GapFill => "Gap fill",
            ToolpathRole::Solid => "Internal solid infill",
            ToolpathRole::BottomSurface => "Bottom surface",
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
                | ToolpathRole::Overhang
                | ToolpathRole::GapFill
                | ToolpathRole::Solid
                | ToolpathRole::BottomSurface
                | ToolpathRole::TopSolid
        )
    }
}

/// What one move does. Everything except [`MoveKind::Extrude`] deposits no plastic (D146).
///
/// The writer decides every one of these — what travels, what retracts, where the seam sits — so
/// the preview reads them from the file's own move plan instead of inferring them from the beads.
/// A non-extruding move carries no bead: its widths are zero and its [`ToolpathMove::role`] is
/// [`ToolpathRole::Custom`], which nothing counts as a line type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MoveKind {
    /// A bead, in the path's own feature.
    #[default]
    Extrude,
    /// A non-extruding move between two points.
    Travel,
    /// The nozzle dragged back along the bead it just laid.
    Wipe,
    /// Filament pulled back, or a firmware retraction.
    Retract,
    /// Filament pushed back before the next bead.
    Unretract,
    /// The point where a closed perimeter loop starts.
    Seam,
}

impl MoveKind {
    /// Every kind, in the reference's legend order: the beads, then the options under them.
    pub const ALL: [MoveKind; 6] = [
        MoveKind::Extrude,
        MoveKind::Travel,
        MoveKind::Wipe,
        MoveKind::Retract,
        MoveKind::Unretract,
        MoveKind::Seam,
    ];

    /// The name a legend row uses — Qt's own words (`GcodeView.cpp`, `OPTION_TYPE_ENTRIES`).
    pub fn label(self) -> &'static str {
        match self {
            MoveKind::Extrude => "Extrude",
            MoveKind::Travel => "Travel",
            MoveKind::Wipe => "Wipe",
            MoveKind::Retract => "Retract",
            MoveKind::Unretract => "Unretract",
            MoveKind::Seam => "Seam",
        }
    }

    /// True when this move deposits plastic.
    pub fn is_extrusion(self) -> bool {
        self == MoveKind::Extrude
    }

    /// The control channel's spelling of it.
    pub fn id(self) -> &'static str {
        match self {
            MoveKind::Extrude => "extrude",
            MoveKind::Travel => "travel",
            MoveKind::Wipe => "wipe",
            MoveKind::Retract => "retract",
            MoveKind::Unretract => "unretract",
            MoveKind::Seam => "seam",
        }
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
    /// What the move does: a bead, or one of the writer's own non-extruding moves (D146).
    pub kind: MoveKind,
    /// Speed the move is printed or travelled at, millimetres per second.
    ///
    /// The writer's own number, not a recomputation: the plan records what the file will say, so a
    /// colour in the legend and an `F` word in the file cannot disagree (HR-5, D174).
    pub speed_mm_s: f32,
    /// Volumetric flow of an extruding move, cubic millimetres per second; zero for the rest.
    pub flow_mm3_s: f32,
    /// Fan duty while the move runs, 0-100.
    pub fan_percent: f32,
    /// Nozzle target while the move runs, degrees Celsius.
    pub temperature_c: f32,
    /// Which of its layer's paths this bead belongs to.
    ///
    /// A layer is a list of paths — wall loops, fill lines, strands — and a path is what a
    /// renderer may sweep as **one** tube and close as one loop. Geometry alone cannot say:
    /// two different loops can meet at a point, and a preview that joined them there would put
    /// a mitre across the join, which on a wall is a tab standing out of the surface (D110).
    pub path: u32,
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
    /// Where this layer's plastic starts, in millimetres. A bead spans
    /// `bottom_z..print_z`, which is what gives the preview its thickness.
    pub bottom_z: f32,
    /// Index of the layer's first move in [`Toolpath::moves`].
    pub first_move: u32,
    /// How many moves belong to this layer.
    pub move_count: u32,
    /// The writer's estimate of how long this layer takes, in seconds.
    ///
    /// Qt colours by layer time; the number is HFW's, so "Layer time" and the file's own total
    /// cannot disagree (HR-5, D174).
    pub seconds: f32,
}

impl ToolpathLayer {
    /// The layer's moves as a slice.
    pub fn range(&self) -> std::ops::Range<usize> {
        let start = self.first_move as usize;
        start..start + self.move_count as usize
    }

    /// Height of this layer's plastic, in millimetres.
    pub fn height_mm(&self) -> f32 {
        (self.print_z - self.bottom_z).max(0.0)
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

    /// The moves visible when `layers` layers are shown, in print order.
    ///
    /// A preview that draws every layer of a tall print is a solid block: the layer
    /// range is how a slicer shows what is inside. Clamped, so a caller can pass a
    /// counter without bounds-checking it.
    ///
    /// Selection is **by height**, not by position in the table: a plate is sliced
    /// object by object, so two cubes print 100 layers each and the table holds 200
    /// entries that climb to 20 mm twice. Showing "the first 50 entries" would show one
    /// cube and hide the other; showing "everything up to this height" shows both, the
    /// way a layer slider does.
    pub fn visible_moves(&self, layers: usize) -> impl Iterator<Item = &ToolpathMove> + '_ {
        let layers = layers.min(self.layers.len());
        let top = match layers.checked_sub(1).and_then(|last| self.layers.get(last)) {
            Some(layer) => layer.print_z,
            None => -1.0,
        };
        self.moves
            .iter()
            .filter(move |bead| self.layer_z(bead.layer) <= top + 1e-4)
    }

    /// The print height of a layer, or 0 for an index the table does not hold.
    pub fn layer_z(&self, layer: u32) -> f32 {
        self.layers
            .get(layer as usize)
            .map(|layer| layer.print_z)
            .unwrap_or(0.0)
    }

    /// The layer a bead belongs to, for its `bottom_z`/`print_z` span.
    pub fn layer(&self, layer: u32) -> Option<&ToolpathLayer> {
        self.layers.get(layer as usize)
    }

    /// Which roles actually appear, for a legend that does not list empty categories.
    pub fn roles_used(&self) -> Vec<ToolpathRole> {
        let mut seen = [false; ToolpathRole::ALL.len()];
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

/// What the preview colours its beads by: Qt's legend header (D141).
///
/// Qt's list has thirteen entries (`GcodeView.cpp`, `VIEW_TYPE_ENTRIES`). These seven are the ones
/// this application can answer from what the plan carries: the line type, the layer's height, the
/// bead's own width, and — since HR-5 closed and D174 carried the writer's numbers into the preview
/// — the speed, the fan duty, the nozzle temperature and the volumetric flow. Qt's remaining six are
/// `Actual speed` and `Actual flow` (post-limit numbers the plan does not compute; HR-6),
/// `Layer time` and `Layer time (log)` (the per-layer seconds are there, the two colour scales are
/// not), and `Tool`/`Filament` (always 0 in a single-extruder engine).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LegendValue {
    /// One colour per extrusion role, the reference's own palette.
    #[default]
    Feature,
    /// The layer's own height, in millimetres.
    Height,
    /// The bead's width, in millimetres.
    LineWidth,
    /// The speed the move is printed or travelled at, in millimetres per second (HR-5).
    Speed,
    /// The fan duty while the move runs, 0-100 (HR-5).
    FanSpeed,
    /// The nozzle target while the move runs, in degrees Celsius (HR-5).
    Temperature,
    /// The volumetric flow of an extruding move, cubic millimetres per second (HR-5).
    Flow,
    /// The layer's own printing time, in seconds (D174's `ToolpathLayer::seconds`).
    LayerTime,
    /// The same number on a logarithmic scale, which is what makes a 200 s bottom layer and a
    /// 12 s top layer both readable on one eleven-colour ramp (libvgcode's
    /// `ColorRangeType::Logarithmic`).
    LayerTimeLog,
}

impl LegendValue {
    /// Every entry this engine can offer, in Qt's own order: `Feature type`, `Height`,
    /// `Line width` are the first, second and third of its thirteen.
    pub const ALL: [LegendValue; 9] = [
        LegendValue::Feature,
        LegendValue::Height,
        LegendValue::LineWidth,
        LegendValue::Speed,
        LegendValue::FanSpeed,
        LegendValue::Temperature,
        LegendValue::Flow,
        LegendValue::LayerTime,
        LegendValue::LayerTimeLog,
    ];

    /// What the legend's header prints, Qt's own words.
    pub fn label(self) -> &'static str {
        match self {
            LegendValue::Feature => "Feature type",
            LegendValue::Height => "Height",
            LegendValue::LineWidth => "Line width",
            LegendValue::Speed => "Speed",
            LegendValue::FanSpeed => "Fan speed",
            LegendValue::Temperature => "Temperature",
            LegendValue::Flow => "Flow",
            LegendValue::LayerTime => "Layer time",
            LegendValue::LayerTimeLog => "Layer time (log)",
        }
    }

    /// The unit a band's value is printed with (`GcodeView.cpp`'s `rangeLegend` switch).
    pub fn unit(self) -> &'static str {
        match self {
            LegendValue::Feature => "",
            LegendValue::Height | LegendValue::LineWidth => "mm",
            LegendValue::Speed => "mm/s",
            LegendValue::FanSpeed => "%",
            LegendValue::Temperature => "°C",
            LegendValue::Flow => "mm³/s",
            LegendValue::LayerTime | LegendValue::LayerTimeLog => "s",
        }
    }

    /// How many decimals a band value is printed with.
    ///
    /// Two, for every view, because that is what the reference prints: `GcodeView::Impl::
    /// rangeLegend` builds each row with `arg(value, 0, 'f', 2)`, so Qt shows `100.00 %` and
    /// `210.00 °C` and this must too (D176 corrects D175, which trimmed them).
    pub fn decimals(self) -> usize {
        2
    }

    /// True for the one view whose scale is logarithmic.
    pub fn is_log(self) -> bool {
        self == LegendValue::LayerTimeLog
    }
    /// The control channel's spelling, and the inverse of [`Self::label`].
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "feature" => Some(LegendValue::Feature),
            "height" => Some(LegendValue::Height),
            "width" | "line-width" => Some(LegendValue::LineWidth),
            "speed" => Some(LegendValue::Speed),
            "fan" | "fan-speed" => Some(LegendValue::FanSpeed),
            "temperature" | "temp" => Some(LegendValue::Temperature),
            "flow" => Some(LegendValue::Flow),
            "time" | "layer-time" => Some(LegendValue::LayerTime),
            "time-log" | "layer-time-log" => Some(LegendValue::LayerTimeLog),
            _ => None,
        }
    }

    /// The channel's spelling of this entry.
    pub fn id(self) -> &'static str {
        match self {
            LegendValue::Feature => "feature",
            LegendValue::Height => "height",
            LegendValue::LineWidth => "width",
            LegendValue::Speed => "speed",
            LegendValue::FanSpeed => "fan",
            LegendValue::Temperature => "temperature",
            LegendValue::Flow => "flow",
            LegendValue::LayerTime => "time",
            LegendValue::LayerTimeLog => "time-log",
        }
    }

    /// True when the legend lists colour bands instead of line types.
    pub fn is_range(self) -> bool {
        self != LegendValue::Feature
    }
}

impl Toolpath {
    /// The value one bead is coloured by, or `None` for a view that colours by role.
    ///
    /// The plan's own numbers: a layer's `height_mm` and a bead's wider end. Nothing is
    /// recomputed from the toolpath's geometry, because a colour that disagrees with the slice is
    /// worse than no colour.
    pub fn legend_value(&self, kind: LegendValue, bead: &ToolpathMove) -> Option<f32> {
        match kind {
            LegendValue::Feature => None,
            LegendValue::Height => self.layer(bead.layer).map(ToolpathLayer::height_mm),
            LegendValue::LineWidth => Some(bead.max_width_mm()),
            // The writer's own numbers, carried into the preview by D174: an `F` word, an `M106`
            // duty, an `M104` target and the flow the file's `E` words produce.
            LegendValue::Speed => Some(bead.speed_mm_s),
            LegendValue::FanSpeed => Some(bead.fan_percent),
            LegendValue::Temperature => Some(bead.temperature_c),
            LegendValue::Flow => Some(bead.flow_mm3_s),
            // A layer' + chr(39) + 's time is the layer' + chr(39) + 's number, not the bead' + chr(39) + 's: every move in one layer
            // shares it, which is why the whole ring of a slow bottom layer is one colour.
            LegendValue::LayerTime | LegendValue::LayerTimeLog => {
                self.layer(bead.layer).map(|layer| layer.seconds)
            }
        }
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
            speed_mm_s: 60.0,
            flow_mm3_s: 5.4,
            fan_percent: 100.0,
            temperature_c: 210.0,
            role,
            layer,
            path: 0,
            kind: MoveKind::Extrude,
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
                bottom_z: layer as f32 * 0.2,
                first_move,
                move_count: 2,
                seconds: 12.0,
            });
        }
        Toolpath { layers, moves }
    }

    #[test]
    fn every_range_view_reads_its_own_number_from_the_bead() {
        // The four HR-5 views are the writer's numbers carried into the preview (D174): a colour
        // that read the wrong field would be a legend labelling one thing and colouring another.
        let mut bead = bead(0, ToolpathRole::OuterWall);
        bead.speed_mm_s = 42.5;
        bead.flow_mm3_s = 7.25;
        bead.fan_percent = 60.0;
        bead.temperature_c = 215.0;
        let toolpath = toolpath();
        assert_eq!(toolpath.legend_value(LegendValue::Speed, &bead), Some(42.5));
        assert_eq!(toolpath.legend_value(LegendValue::Flow, &bead), Some(7.25));
        assert_eq!(
            toolpath.legend_value(LegendValue::FanSpeed, &bead),
            Some(60.0)
        );
        assert_eq!(
            toolpath.legend_value(LegendValue::Temperature, &bead),
            Some(215.0)
        );
        assert_eq!(toolpath.legend_value(LegendValue::Feature, &bead), None);
        // The picker is Qt's order, restricted to what this engine can answer.
        let ids: Vec<&str> = LegendValue::ALL.iter().map(|view| view.id()).collect();
        assert_eq!(
            ids,
            [
                "feature",
                "height",
                "width",
                "speed",
                "fan",
                "temperature",
                "flow",
                "time",
                "time-log"
            ]
        );
        for view in LegendValue::ALL {
            assert_eq!(
                LegendValue::from_id(view.id()),
                Some(view),
                "{} round-trips",
                view.id()
            );
            assert!(!view.label().is_empty());
        }
        // A control channel may spell a view out; the legend prints it short.
        assert_eq!(
            LegendValue::from_id("line-width"),
            Some(LegendValue::LineWidth)
        );
        assert_eq!(
            LegendValue::from_id("fan-speed"),
            Some(LegendValue::FanSpeed)
        );
        assert_eq!(
            LegendValue::from_id("speed").map(|v| v.label()),
            Some("Speed")
        );
        assert_eq!(LegendValue::from_id("nonsense"), None);
        // Two decimals for every view, which is what the reference prints (D176).
        assert_eq!(LegendValue::FanSpeed.decimals(), 2);
        assert_eq!(LegendValue::Speed.decimals(), 2);
        assert_eq!(LegendValue::LayerTime.decimals(), 2);
        assert_eq!(LegendValue::Temperature.unit(), "°C");
    }

    #[test]
    fn roles_keep_hfws_order_and_have_readable_labels() {
        assert_eq!(ToolpathRole::Skirt.index(), 0);
        // The order is the reference's legend order, which is what makes a legend that lists
        // roles in `ALL` order read like its own (D109).
        assert_eq!(ToolpathRole::OuterWall.index(), 6);
        assert_eq!(ToolpathRole::Overhang.index(), 8);
        assert_eq!(ToolpathRole::BottomSurface.index(), 11);
        assert_eq!(ToolpathRole::Sparse.index(), 13);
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
        assert_eq!(toolpath.visible_moves(0).count(), 0);
        assert_eq!(toolpath.visible_moves(1).count(), 2);
        assert_eq!(toolpath.visible_moves(2).count(), 4);
        assert_eq!(
            toolpath.visible_moves(99).count(),
            toolpath.move_count(),
            "a limit past the end clamps instead of panicking"
        );
    }

    #[test]
    fn two_stacks_sharing_heights_are_shown_together() {
        // A plate is sliced object by object: cube A's 3 layers then cube B's 3 layers,
        // the same heights again. A layer limit is a height, so half the table shows
        // what is printed up to that height on *both* objects.
        let one_stack = toolpath();
        let mut two_stacks = one_stack.clone();
        for layer in 0..3u32 {
            let first_move = two_stacks.moves.len() as u32;
            for _ in 0..2 {
                let mut bead = bead(layer, ToolpathRole::OuterWall);
                bead.start.x += 50.0;
                bead.end.x += 50.0;
                two_stacks.moves.push(bead);
            }
            two_stacks.layers.push(ToolpathLayer {
                print_z: layer as f32 * 0.2 + 0.2,
                bottom_z: layer as f32 * 0.2,
                first_move,
                move_count: 2,
                seconds: 12.0,
            });
        }
        assert_eq!(two_stacks.layer_count(), 6);
        assert_eq!(
            two_stacks.visible_moves(1).count(),
            4,
            "one layer of height means one layer of each object"
        );
        assert_eq!(two_stacks.visible_moves(3).count(), 12);
    }

    #[test]
    fn a_layer_knows_its_own_thickness() {
        let toolpath = toolpath();
        assert!((toolpath.layers[0].height_mm() - 0.2).abs() < 1e-5);
        assert!((toolpath.layers[2].print_z - 0.6).abs() < 1e-5);
        assert_eq!(toolpath.layer(1).map(|layer| layer.bottom_z), Some(0.2));
        assert!(toolpath.layer(99).is_none());
    }

    #[test]
    fn bounds_include_half_a_bead_of_width() {
        let toolpath = Toolpath {
            layers: vec![ToolpathLayer {
                print_z: 0.2,
                bottom_z: 0.0,
                first_move: 0,
                move_count: 1,
                seconds: 3.0,
            }],
            moves: vec![ToolpathMove {
                start: Vec3::new(10.0, 10.0, 0.2),
                end: Vec3::new(20.0, 10.0, 0.2),
                width_start_mm: 1.0,
                width_end_mm: 2.0,
                speed_mm_s: 30.0,
                flow_mm3_s: 6.0,
                fan_percent: 100.0,
                temperature_c: 210.0,
                role: ToolpathRole::Solid,
                layer: 0,
                path: 0,
                kind: MoveKind::Extrude,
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
