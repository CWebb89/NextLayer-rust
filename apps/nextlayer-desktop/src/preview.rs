// SPDX-License-Identifier: AGPL-3.0-or-later
//! The toolpath preview: what the Slice panel produced, and how much of it is shown.
//!
//! This is its own entity because two views need it: the slice panel writes a
//! preview when a slice finishes, and the viewport reads one to draw beads instead of
//! the model. Neither owns the other, and the document stays what it is — the plate,
//! not a slice of it.
//!
//! Nothing here touches the GPU or HFW: it holds a `nextlayer_core::Toolpath` and the
//! layer range the user is looking at.

use std::sync::Arc;

use nextlayer_core::{LegendValue, MoveKind, Toolpath, ToolpathRole};
use nextlayer_render::scene::BandScale;

/// What the layer slider's chip says: which layers of the preview are drawn (D76).
///
/// Qt cycles `RANGE → ALL → 1 LAYER`; the chip names the current one and the two handles are
/// the range either way, so the mode is a shorthand for where the handles are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerMode {
    /// The part between the handles.
    Range,
    /// Everything.
    All,
    /// The one layer the handles sit on.
    One,
}

impl LayerMode {
    /// What the chip prints.
    pub fn label(self) -> &'static str {
        match self {
            LayerMode::Range => "RANGE",
            LayerMode::All => "ALL",
            LayerMode::One => "1 LAYER",
        }
    }
}

pub struct ToolpathState {
    toolpath: Option<Arc<Toolpath>>,
    /// True when the viewport draws the preview instead of the models.
    show: bool,
    /// The lowest layer still drawn, 0-based, and which layer the model is cut at. Qt's two
    /// handles: `firstLayer` and `currentLayer`.
    first_layer: usize,
    last_layer: usize,
    /// Where the handles are, in the shorthand the chip prints.
    layer_mode: LayerMode,
    /// The moves of the cut layer still drawn, 0-based offsets inside that layer (D77).
    ///
    /// Qt's `MovesSlider`: the layer slider walks the print one layer at a time, and this walks
    /// the layer one extrusion at a time.
    first_move: usize,
    last_move: usize,
    /// One flag per [`ToolpathRole`], in `ToolpathRole::ALL` order: the legend's
    /// per-line-type show/hide. Hiding a role rebuilds the beads without it, as Qt's
    /// legend does — the model is inside them, so hiding infill is how a person looks at
    /// what the walls did.
    visible_roles: [bool; ToolpathRole::ALL.len()],
    /// One flag per [`MoveKind`]: which of the writer's own moves are drawn (D147).
    ///
    /// Qt's legend has this as its **Options** group — travel, wipe, retract, unretract, seam —
    /// and its default is on for all of them. This application starts them **off**, because its
    /// preview has never drawn a travel move and filling one with fifteen thousand lines is a
    /// bigger change than the row it adds; the toggle is one press away and the default is one
    /// line here. Recorded in D147 rather than left as a silent difference.
    visible_kinds: [bool; MoveKind::ALL.len()],
    /// What the beads are coloured by: Qt's legend header (D141).
    ///
    /// `Feature` lists one row per line type; `Height` and `Line width` list colour bands
    /// and paint each bead by its own value. Every other entry of Qt's thirteen needs printing
    /// values the plan does not carry (HR-5), so it is not offered rather than faked.
    view: LegendValue,
}

/// What one line type contributed to the preview: what the legend's row shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoleStats {
    pub role: ToolpathRole,
    /// Total bead length in millimetres.
    pub length_mm: f64,
    /// Deposited volume in cubic millimetres, from the beads' own widths and heights.
    pub volume_mm3: f64,
    /// How many beads.
    pub moves: usize,
    /// The time this line type takes, in seconds: the beads' own length over the speed the
    /// plan gave each one, summed. Copied from the plan rather than recomputed from a feed
    /// rate guess, so the legend and the F word in the file cannot disagree (D179, D182).
    pub seconds: f64,
    pub visible: bool,
}

impl Default for ToolpathState {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolpathState {
    pub fn new() -> Self {
        Self {
            toolpath: None,
            show: true,
            first_layer: 0,
            last_layer: 0,
            layer_mode: LayerMode::Range,
            first_move: 0,
            last_move: 0,
            visible_roles: [true; ToolpathRole::ALL.len()],
            visible_kinds: [false; MoveKind::ALL.len()],
            view: LegendValue::Feature,
        }
    }

    /// Adopts a fresh preview: shown, every layer and every line type visible, the handles
    /// at the two ends — the state Qt leaves after a slice.
    pub fn set(&mut self, toolpath: Toolpath) {
        self.first_layer = 0;
        self.last_layer = toolpath.layer_count().saturating_sub(1);
        // Qt starts the chip on `RANGE` (Toolpath.hpp `m_layerMode = 0`): the two handles cover
        // the whole print, and the chip names the mode rather than the range's extent (D211).
        self.layer_mode = LayerMode::Range;
        self.toolpath = Some(Arc::new(toolpath));
        self.reset_move_range();
        self.show = true;
        self.visible_roles = [true; ToolpathRole::ALL.len()];
        self.visible_kinds = [false; MoveKind::ALL.len()];
    }

    /// Drops the preview (a new slice is running, or the plate was cleared).
    pub fn clear(&mut self) {
        self.toolpath = None;
        self.first_layer = 0;
        self.last_layer = 0;
        self.layer_mode = LayerMode::Range;
        self.first_move = 0;
        self.last_move = 0;
    }

    /// How many moves the cut layer has, or 0 without a preview.
    pub fn cut_layer_moves(&self) -> usize {
        self.toolpath
            .as_ref()
            .and_then(|toolpath| toolpath.layer(self.last_layer as u32))
            .map_or(0, |layer| layer.move_count as usize)
    }

    /// Puts the move range back over the whole cut layer.
    fn reset_move_range(&mut self) {
        self.first_move = 0;
        self.last_move = self.cut_layer_moves().saturating_sub(1);
    }

    /// The moves of the cut layer that are drawn, 0-based inside the layer.
    pub fn move_range(&self) -> (usize, usize) {
        (self.first_move, self.last_move)
    }

    /// Moves the range's first move, clamped to the last one.
    pub fn set_first_move(&mut self, index: usize) {
        let last = self.last_move.min(self.cut_layer_moves().saturating_sub(1));
        self.last_move = last;
        self.first_move = index.min(last);
    }

    /// Moves the range's last move, clamped to the layer's own moves.
    pub fn set_last_move(&mut self, index: usize) {
        let top = self.cut_layer_moves().saturating_sub(1);
        self.last_move = index.min(top).max(self.first_move);
    }

    /// Which moves of the cut layer the renderer should draw, or `None` when it is all of
    /// them.
    pub fn cut_move_range(&self) -> Option<(usize, usize)> {
        let count = self.cut_layer_moves();
        if count <= 1 || (self.first_move == 0 && self.last_move + 1 >= count) {
            None
        } else {
            Some((self.first_move, self.last_move))
        }
    }

    /// The preview, if there is one.
    pub fn toolpath(&self) -> Option<&Arc<Toolpath>> {
        self.toolpath.as_ref()
    }

    /// True when the viewport should draw beads instead of models.
    pub fn show(&self) -> bool {
        self.show && self.toolpath.is_some()
    }

    /// Turns the preview on or off, as the toolbar chip and `T` do.
    pub fn toggle_show(&mut self) {
        self.show = !self.show;
    }

    /// How many layers the toolpath has, or `0` without one.
    fn total_layers(&self) -> usize {
        self.toolpath
            .as_ref()
            .map_or(0, |toolpath| toolpath.layer_count())
    }

    /// The lowest layer still drawn, 0-based.
    pub fn first_layer(&self) -> usize {
        self.first_layer
    }

    /// The layer the model is cut at, 0-based.
    pub fn last_layer(&self) -> usize {
        self.last_layer
    }

    /// What the legend's header shows, and what the beads are coloured by.
    pub fn legend_view(&self) -> LegendValue {
        self.view
    }

    /// Picks a colour view for the legend and the preview (D141).
    ///
    /// Only the entries this application can answer are accepted: `LegendValue` has three, so a
    /// caller cannot ask for a band of a number the plan never reported.
    pub fn set_legend_view(&mut self, view: LegendValue) {
        self.view = view;
    }

    /// The range a range view paints, or `None` for the per-role palette.
    ///
    /// The extremes are the plan's own values — a layer's height, a bead's wider end — so the
    /// colour of a bead and the row the legend prints for it cannot disagree. `None` when the
    /// view is `Feature`, when there is no toolpath, or when it has no beads to measure.
    pub fn bands(&self) -> Option<BandScale> {
        if !self.view.is_range() {
            return None;
        }
        let toolpath = self.toolpath.as_ref()?;
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for bead in &toolpath.moves {
            let Some(value) = toolpath.legend_value(self.view, bead) else {
                continue;
            };
            min = min.min(value);
            max = max.max(value);
        }
        min.is_finite().then_some(BandScale {
            min,
            max,
            kind: self.view,
        })
    }

    /// The rows a range legend prints: the value of each band and the colour it is painted.
    ///
    /// Empty in `Feature` mode, which lists line types instead ([`Self::role_stats`]).
    pub fn legend_rows(&self) -> Vec<(String, [f32; 3])> {
        let Some(bands) = self.bands() else {
            return Vec::new();
        };
        let Some(toolpath) = self.toolpath.as_ref() else {
            return Vec::new();
        };
        let unit = self.view.unit();
        bands
            .legend_rows(toolpath)
            .into_iter()
            .map(|(value, colour)| (format!("{:.*} {unit}", self.view.decimals(), value), colour))
            .collect()
    }

    /// What the slider's chip prints.
    pub fn layer_mode(&self) -> LayerMode {
        self.layer_mode
    }

    /// Moves the lower handle, clamped between the bed and the upper one.
    ///
    /// Moving a handle is what makes the mode `RANGE`: the shorthand describes where the
    /// handles are, so it cannot keep saying `ALL` once they have left the ends.
    pub fn set_first_layer(&mut self, layer: usize) {
        let last = self.last_layer.min(self.total_layers().saturating_sub(1));
        self.first_layer = layer.min(last);
        self.layer_mode = LayerMode::Range;
    }

    /// Moves the upper handle — the one the model is cut at — clamped to the lower handle
    /// and to the last layer there is.
    pub fn set_last_layer(&mut self, layer: usize) {
        let top = self.total_layers().saturating_sub(1);
        let next = layer.min(top).max(self.first_layer);
        if next != self.last_layer {
            // Another layer has its own moves; keeping the old indices would restrict the
            // new layer by luck.
            self.last_layer = next;
            self.reset_move_range();
        }
        self.layer_mode = LayerMode::Range;
    }

    /// One layer up or down on the upper handle, as `[` and `]` do.
    pub fn step_last_layer(&mut self, direction: i32) {
        let next = if direction < 0 {
            self.last_layer.saturating_sub(1)
        } else {
            self.last_layer + 1
        };
        self.set_last_layer(next);
    }

    /// Cycles the chip: `RANGE → ALL → 1 LAYER → RANGE`, as Qt's chip does.
    pub fn cycle_layer_mode(&mut self) {
        let top = self.total_layers().saturating_sub(1);
        self.layer_mode = match self.layer_mode {
            LayerMode::Range => LayerMode::All,
            LayerMode::All => LayerMode::One,
            LayerMode::One => LayerMode::Range,
        };
        match self.layer_mode {
            LayerMode::All => {
                self.first_layer = 0;
                self.last_layer = top;
            }
            LayerMode::One => {
                self.last_layer = self.first_layer.min(top);
            }
            LayerMode::Range => {}
        }
    }

    /// Height of the layer the model is cut at, for the footer and the slider's label.
    pub fn top_layer_z(&self) -> Option<f32> {
        let toolpath = self.toolpath.as_ref()?;
        toolpath
            .layers
            .get(self.last_layer)
            .map(|layer| layer.print_z)
    }

    /// A line for the status bar, or `None` when there is no preview.
    ///
    /// The layer count is a range once the lower handle has left the bed: "20-40 of 161"
    /// says what the picture is, where "161 of 161" would say what it is not.
    pub fn summary(&self) -> Option<String> {
        let toolpath = self.toolpath.as_ref()?;
        let beads = match toolpath.move_count() {
            count if count >= 10_000 => format!("{:.0}k beads", count as f32 / 1000.0),
            count => format!("{count} beads"),
        };
        let total = toolpath.layer_count();
        let layers = if self.first_layer == 0 && self.last_layer + 1 >= total {
            format!("{total} of {total} layers")
        } else {
            format!(
                "{}-{} of {total} layers",
                self.first_layer + 1,
                self.last_layer + 1
            )
        };
        Some(format!(
            "Toolpath: {layers} · {beads} · {} roles · {} · top {z:.2} mm",
            self.roles().len(),
            if self.show { "shown" } else { "hidden" },
            z = self.top_layer_z().unwrap_or(0.0),
        ))
    }

    /// Roles in the preview, for a legend that only lists what is there.
    pub fn roles(&self) -> Vec<ToolpathRole> {
        self.toolpath
            .as_ref()
            .map(|toolpath| toolpath.roles_used())
            .unwrap_or_default()
    }

    /// Which line types the viewport draws, indexed by [`ToolpathRole::index`].
    pub fn visible_roles(&self) -> &[bool; ToolpathRole::ALL.len()] {
        &self.visible_roles
    }

    /// Which of the writer's own move kinds are drawn, indexed by [`MoveKind::ALL`].
    pub fn visible_kinds(&self) -> &[bool; MoveKind::ALL.len()] {
        &self.visible_kinds
    }

    /// Whether one kind of non-extruding move is drawn. A bead is always drawn: it is the print.
    pub fn kind_visible(&self, kind: MoveKind) -> bool {
        kind.is_extrusion() || self.visible_kinds[kind_index(kind)]
    }

    /// Turns one option row on or off. Beads cannot be turned off here; the line types are.
    pub fn set_kind_visible(&mut self, kind: MoveKind, visible: bool) {
        if kind.is_extrusion() {
            return;
        }
        self.visible_kinds[kind_index(kind)] = visible;
    }

    /// The Options group's rows: the non-extruding kinds, their counts, and whether they draw.
    ///
    /// Qt's order (`GcodeView.cpp`, `OPTION_TYPE_ENTRIES`): Travel, Wipe, Retract, Unretract,
    /// Seam. A row is offered even at zero, the way Qt's is: a count that is zero is information.
    pub fn option_rows(&self) -> Vec<(MoveKind, usize, bool)> {
        self.kind_counts()
            .into_iter()
            .filter(|(kind, _)| !kind.is_extrusion())
            .map(|(kind, count)| (kind, count, self.visible_kinds[kind_index(kind)]))
            .collect()
    }

    /// Whether one line type is drawn.
    pub fn role_visible(&self, role: ToolpathRole) -> bool {
        self.visible_roles[role.index()]
    }

    /// Hides or shows one line type. The viewport notices through the entity and rebuilds
    /// its beads, so this is the whole of the legend's press.
    pub fn set_role_visible(&mut self, role: ToolpathRole, visible: bool) {
        self.visible_roles[role.index()] = visible;
    }

    /// What each line type contributes, in `ToolpathRole::ALL` order, for a legend that
    /// Every role the reference's legend lists, in its order, with what this slice laid down.
    ///
    /// A role the print did not use keeps its row at zero rather than vanishing: Qt's legend is a
    /// fixed table of line types (its own `kRoleNames`, one row per `GCodeExtrusionRole`), and a
    /// row that appears only when it is used makes a plan look as though it has fewer features
    /// than the same model in PrusaSlicer or Orca. The card greys the empty ones.
    ///
    /// Volume is the beads' own geometry — length × mean width × the layer's height — not
    /// the G-code's `E` values, so the legend and the preview cannot disagree about what is
    /// on screen. Mass is the caller's business: it needs the material's density, which is a
    /// preset value and not a property of the toolpath.
    /// How many moves of each kind the plan holds, in [`MoveKind::ALL`] order.
    ///
    /// This is what the legend's Options group needs — a count per kind beside its toggle — and
    /// what proves the writer's own moves reached the preview at all (D146).
    pub fn kind_counts(&self) -> Vec<(MoveKind, usize)> {
        let Some(toolpath) = self.toolpath.as_ref() else {
            return MoveKind::ALL.iter().map(|kind| (*kind, 0)).collect();
        };
        let mut counts: Vec<(MoveKind, usize)> =
            MoveKind::ALL.iter().map(|kind| (*kind, 0)).collect();
        for bead in &toolpath.moves {
            if let Some(entry) = counts.iter_mut().find(|(kind, _)| *kind == bead.kind) {
                entry.1 += 1;
            }
        }
        counts
    }

    pub fn role_stats(&self) -> Vec<RoleStats> {
        let Some(toolpath) = self.toolpath.as_ref() else {
            return Vec::new();
        };
        let mut stats: Vec<RoleStats> = ToolpathRole::ALL
            .iter()
            .map(|role| RoleStats {
                role: *role,
                length_mm: 0.0,
                volume_mm3: 0.0,
                moves: 0,
                seconds: 0.0,
                visible: self.visible_roles[role.index()],
            })
            .collect();
        for bead in &toolpath.moves {
            // A line type is a bead. The writer's travel, wipe, retract, unretract and seam moves
            // are counted by kind instead (D146).
            if !bead.kind.is_extrusion() {
                continue;
            }
            let Some(entry) = stats.iter_mut().find(|entry| entry.role == bead.role) else {
                continue;
            };
            let length = f64::from(bead.length_mm());
            let width = f64::from(bead.width_start_mm.max(bead.width_end_mm));
            let height = toolpath
                .layer(bead.layer)
                .map(|layer| f64::from(layer.height_mm()))
                .unwrap_or(0.2);
            entry.length_mm += length;
            entry.volume_mm3 += length * width * height;
            entry.moves += 1;
            // The bead's own speed, when the plan carries one. A plan without speeds (the
            // engine's Job converter) leaves the time at zero rather than inventing a feed
            // rate: a zero column is honest, a plausible wrong one is not.
            let speed = f64::from(bead.speed_mm_s);
            if speed > 0.0 {
                entry.seconds += length / speed;
            }
        }
        stats
    }
}

/// Where a kind sits in `MoveKind::ALL`, which is the order the legends use.
pub fn kind_index(kind: MoveKind) -> usize {
    MoveKind::ALL
        .iter()
        .position(|existing| *existing == kind)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use nextlayer_core::{MoveKind, ToolpathLayer, ToolpathMove};

    fn toolpath(layers: usize) -> Toolpath {
        let mut moves = Vec::new();
        let mut table = Vec::new();
        for index in 0..layers {
            let first_move = moves.len() as u32;
            let z = index as f32 * 0.2 + 0.2;
            moves.push(ToolpathMove {
                start: Vec3::new(10.0, 10.0, z),
                end: Vec3::new(20.0, 10.0, z),
                width_start_mm: 0.45,
                width_end_mm: 0.45,
                role: ToolpathRole::OuterWall,
                layer: index as u32,
                path: 0,
                kind: MoveKind::Extrude,

                speed_mm_s: 0.0,
                flow_mm3_s: 0.0,
                fan_percent: 0.0,
                temperature_c: 0.0,
            });
            table.push(ToolpathLayer {
                print_z: z,
                bottom_z: index as f32 * 0.2,
                first_move,
                move_count: 1,

                seconds: 0.0,
            });
        }
        Toolpath {
            layers: table,
            moves,
        }
    }

    #[test]
    fn a_line_types_time_is_the_plans_own_speeds_and_sums_to_the_toolpaths_time() {
        // The legend's Time column (Qt's, 66 px wide) is only worth printing if the number
        // comes from the same place the file's F words do: each bead's length over the speed
        // the plan gave it. Ten 10 mm beads at 50 mm/s is 2 s, not a guess (D182).
        let mut moves = Vec::new();
        let mut table = Vec::new();
        for index in 0..3u32 {
            let z = index as f32 * 0.2 + 0.2;
            let first_move = moves.len() as u32;
            for _ in 0..4 {
                moves.push(ToolpathMove {
                    start: Vec3::new(0.0, 0.0, z),
                    end: Vec3::new(10.0, 0.0, z),
                    width_start_mm: 0.45,
                    width_end_mm: 0.45,
                    role: ToolpathRole::OuterWall,
                    layer: index,
                    path: 0,
                    kind: MoveKind::Extrude,
                    // 10 mm at 50 mm/s is 0.2 s, four times a layer.
                    speed_mm_s: 50.0,
                    flow_mm3_s: 1.0,
                    fan_percent: 0.0,
                    temperature_c: 0.0,
                });
            }
            table.push(ToolpathLayer {
                print_z: z,
                bottom_z: index as f32 * 0.2,
                first_move,
                move_count: 4,
                seconds: 0.8,
            });
        }
        let toolpath = Toolpath {
            layers: table,
            moves,
        };
        let mut preview = ToolpathState::default();
        preview.set(toolpath);
        let stats = preview.role_stats();
        let wall = stats
            .iter()
            .find(|entry| entry.role == ToolpathRole::OuterWall)
            .expect("the outer wall has a row");
        assert!(
            (wall.seconds - 2.4).abs() < 1e-4,
            "12 beads of 0.2 s is 2.4 s, not {} s",
            wall.seconds
        );
        // And the row times are the toolpath's own layer times: the same file, two views.
        let total: f64 = stats.iter().map(|entry| entry.seconds).sum();
        assert!(
            (total - 2.4).abs() < 1e-4,
            "every line type together is the whole print: {total}"
        );
    }
    #[test]
    fn every_range_view_prints_its_own_unit_and_precision() {
        // The legend row text is what a person reads: a speed with one decimal and mm/s, a fan
        // duty as a whole percent, a temperature to the degree, a flow with cents (D174).
        use nextlayer_core::{LegendValue, Toolpath, ToolpathLayer, ToolpathMove, ToolpathRole};
        let mut preview = ToolpathState::default();
        let bead = |speed: f32, fan: f32, temperature: f32, flow: f32| ToolpathMove {
            start: glam::Vec3::new(0.0, 0.0, 0.2),
            end: glam::Vec3::new(1.0, 0.0, 0.2),
            width_start_mm: 0.4,
            width_end_mm: 0.4,
            speed_mm_s: speed,
            flow_mm3_s: flow,
            fan_percent: fan,
            temperature_c: temperature,
            role: ToolpathRole::OuterWall,
            layer: 0,
            kind: nextlayer_core::MoveKind::Extrude,
            path: 0,
        };
        let toolpath = Toolpath {
            layers: vec![ToolpathLayer {
                print_z: 0.2,
                bottom_z: 0.0,
                first_move: 0,
                move_count: 2,
                seconds: 4.0,
            }],
            moves: vec![bead(30.0, 0.0, 210.0, 3.5), bead(120.0, 100.0, 215.0, 7.25)],
        };
        preview.set(toolpath);
        let rows = |preview: &mut ToolpathState, view: LegendValue| {
            preview.set_legend_view(view);
            preview
                .legend_rows()
                .into_iter()
                .map(|(text, _)| text)
                .collect::<Vec<String>>()
        };
        assert_eq!(
            rows(&mut preview, LegendValue::Speed),
            ["30.00 mm/s", "120.00 mm/s"]
        );
        assert_eq!(
            rows(&mut preview, LegendValue::FanSpeed),
            ["0.00 %", "100.00 %"]
        );
        assert_eq!(
            rows(&mut preview, LegendValue::Temperature),
            ["210.00 °C", "215.00 °C"]
        );
        assert_eq!(
            rows(&mut preview, LegendValue::Flow),
            ["3.50 mm³/s", "7.25 mm³/s"]
        );
        // Layer time is the layer's number, so one layer is one row in seconds.
        assert_eq!(rows(&mut preview, LegendValue::LayerTime), ["4.00 s"]);
        // And its log twin the same single row, since there is one value to place.
        assert_eq!(rows(&mut preview, LegendValue::LayerTimeLog), ["4.00 s"]);
        // The per-role view lists line types instead, and has no band rows.
        assert!(rows(&mut preview, LegendValue::Feature).is_empty());
    }
    #[test]
    fn a_new_preview_is_shown_with_every_layer_visible() {
        let mut state = ToolpathState::new();
        assert!(state.toolpath().is_none());
        assert!(!state.show(), "nothing to show without a preview");
        state.set(toolpath(5));
        assert!(state.show());
        assert_eq!((state.first_layer(), state.last_layer()), (0, 4));
        assert_eq!(state.layer_mode(), LayerMode::Range);
        assert_eq!(
            state.summary().unwrap(),
            "Toolpath: 5 of 5 layers · 5 beads · 1 roles · shown · top 1.00 mm"
        );
    }

    #[test]
    fn the_layer_range_steps_and_clamps() {
        let mut state = ToolpathState::new();
        state.set(toolpath(3));

        state.step_last_layer(-1);
        assert_eq!(state.last_layer(), 1);
        state.step_last_layer(-1);
        assert_eq!(state.last_layer(), 0, "down to the bed");
        state.step_last_layer(-1);
        assert_eq!(state.last_layer(), 0, "it never goes below the first layer");
        assert_eq!(state.top_layer_z(), Some(0.2));
        assert_eq!(state.layer_mode(), LayerMode::Range, "a handle moved");

        for _ in 0..10 {
            state.step_last_layer(1);
        }
        assert_eq!(state.last_layer(), 2, "it never goes past the last layer");
        assert!((state.top_layer_z().unwrap() - 0.6).abs() < 1e-5);
    }

    #[test]
    fn the_lower_handle_cannot_pass_the_upper_one() {
        let mut state = ToolpathState::new();
        state.set(toolpath(10));
        state.set_last_layer(4);
        state.set_first_layer(3);
        assert_eq!((state.first_layer(), state.last_layer()), (3, 4));
        state.set_first_layer(9);
        assert_eq!(
            (state.first_layer(), state.last_layer()),
            (4, 4),
            "the lower handle stops at the upper one"
        );
        state.set_last_layer(0);
        assert_eq!(
            state.last_layer(),
            4,
            "the upper handle stops at the lower one"
        );
        state.set_last_layer(99);
        assert_eq!(state.last_layer(), 9, "and at the last layer there is");
        assert_eq!(
            state.summary().unwrap(),
            "Toolpath: 5-10 of 10 layers · 10 beads · 1 roles · shown · top 2.00 mm"
        );
    }

    #[test]
    fn the_move_range_bounds_the_cut_layer() {
        // A layer of two moves: the label's `Move 1-2 / 2`, and no restriction at all while it
        // covers the whole layer.
        let mut state = ToolpathState::new();
        let mut toolpath = toolpath(2);
        toolpath.moves.push(ToolpathMove {
            start: Vec3::new(10.0, 12.0, 0.4),
            end: Vec3::new(20.0, 12.0, 0.4),
            width_start_mm: 0.45,
            width_end_mm: 0.45,
            role: ToolpathRole::OuterWall,
            layer: 1,
            path: 0,
            kind: MoveKind::Extrude,

            speed_mm_s: 0.0,
            flow_mm3_s: 0.0,
            fan_percent: 0.0,
            temperature_c: 0.0,
        });
        if let Some(layer) = toolpath.layers.get_mut(1) {
            layer.move_count = 2;
        }
        state.set(toolpath);
        state.set_last_layer(1);
        assert_eq!(state.cut_layer_moves(), 2);
        assert_eq!(state.move_range(), (0, 1));
        assert_eq!(
            state.cut_move_range(),
            None,
            "the whole layer is not a range"
        );

        state.set_first_move(1);
        assert_eq!(state.move_range(), (1, 1));
        assert_eq!(state.cut_move_range(), Some((1, 1)));

        state.set_last_move(9);
        assert_eq!(
            state.move_range(),
            (1, 1),
            "clamped to the layer's own moves"
        );

        // Another layer has its own moves: the range goes back to covering it.
        state.set_last_layer(0);
        assert_eq!(state.cut_layer_moves(), 1);
        assert_eq!(state.move_range(), (0, 0));
        assert_eq!(state.cut_move_range(), None);
    }

    #[test]
    fn the_mode_chip_cycles_the_way_qt_s_chip_does() {
        let mut state = ToolpathState::new();
        state.set(toolpath(8));
        assert_eq!(state.layer_mode().label(), "RANGE");

        state.cycle_layer_mode();
        assert_eq!(state.layer_mode(), LayerMode::All);
        assert_eq!(state.layer_mode().label(), "ALL");
        assert_eq!((state.first_layer(), state.last_layer()), (0, 7));

        state.cycle_layer_mode();
        assert_eq!(state.layer_mode(), LayerMode::One);
        assert_eq!(state.layer_mode().label(), "1 LAYER");

        state.cycle_layer_mode();
        assert_eq!(state.layer_mode(), LayerMode::Range);
        assert_eq!(state.layer_mode().label(), "RANGE");
        assert_eq!((state.first_layer(), state.last_layer()), (0, 0));
    }

    #[test]
    fn hiding_the_preview_keeps_it_for_later() {
        let mut state = ToolpathState::new();
        state.set(toolpath(2));
        state.toggle_show();
        assert!(!state.show(), "the model is back");
        assert!(state.toolpath().is_some(), "the preview is not thrown away");
        assert!(
            state.summary().unwrap().contains("hidden"),
            "{}",
            state.summary().unwrap()
        );
        state.toggle_show();
        assert!(state.show());
    }

    #[test]
    fn clearing_drops_the_preview_and_the_range() {
        let mut state = ToolpathState::new();
        state.set(toolpath(4));
        state.set_last_layer(1);
        state.clear();
        assert!(state.toolpath().is_none());
        assert_eq!((state.first_layer(), state.last_layer()), (0, 0));
        assert!(state.summary().is_none());
        assert!(state.roles().is_empty());
    }

    #[test]
    fn the_legend_lists_what_each_line_type_lays_down() {
        // Two bead lengths of two hundredths of a millimetre of width: the volume is the
        // beads' own geometry, so the legend's row and the picture on screen are one thing.
        let mut state = ToolpathState::new();
        let mut toolpath = toolpath(1);
        toolpath.moves.push(ToolpathMove {
            start: Vec3::new(10.0, 20.0, 0.2),
            end: Vec3::new(10.0, 30.0, 0.2),
            width_start_mm: 0.45,
            width_end_mm: 0.45,
            role: ToolpathRole::Sparse,
            layer: 0,
            path: 0,
            kind: MoveKind::Extrude,

            speed_mm_s: 0.0,
            flow_mm3_s: 0.0,
            fan_percent: 0.0,
            temperature_c: 0.0,
        });
        state.set(toolpath);

        let stats = state.role_stats();
        assert_eq!(
            stats.iter().map(|entry| entry.role).collect::<Vec<_>>(),
            ToolpathRole::ALL.to_vec(),
            "every role the reference lists keeps its row, in the reference's order"
        );
        // The rows with no bead in them are the ones this print did not use, at zero.
        assert_eq!(stats.iter().filter(|entry| entry.moves > 0).count(), 2);
        let wall = stats[ToolpathRole::OuterWall.index()];
        assert!((wall.length_mm - 10.0).abs() < 1e-4, "{wall:?}");
        assert!(
            (wall.volume_mm3 - 10.0 * 0.45 * 0.2).abs() < 1e-3,
            "{wall:?}"
        );
        assert_eq!(wall.moves, 1);
        assert!(wall.visible);
    }

    #[test]
    fn hiding_a_line_type_keeps_its_numbers_and_marks_the_row() {
        let mut state = ToolpathState::new();
        state.set(toolpath(2));
        assert!(state.role_visible(ToolpathRole::OuterWall));
        state.set_role_visible(ToolpathRole::OuterWall, false);
        assert!(!state.role_visible(ToolpathRole::OuterWall));
        assert!(!state.visible_roles()[ToolpathRole::OuterWall.index()]);
        let stats = state.role_stats();
        let row = stats[ToolpathRole::OuterWall.index()];
        assert_eq!(row.moves, 2, "the numbers do not change when hidden");
        assert!(!row.visible, "the row is drawn dimmed");

        // A fresh preview shows everything again: a new slice is a new picture.
        state.set(toolpath(2));
        assert!(state.role_visible(ToolpathRole::OuterWall));
    }

    #[test]
    fn the_legend_lists_the_roles_that_are_actually_printed() {
        let mut state = ToolpathState::new();
        state.set(toolpath(2));
        assert_eq!(state.roles(), vec![ToolpathRole::OuterWall]);
    }

    #[test]
    fn the_legend_colours_by_role_by_default_and_by_band_on_request() {
        // Qt's header picks what the beads are coloured by (D141). Switching to a band view must
        // take the range from the plan's own numbers and give the legend one row per band it
        // actually has.
        let mut state = ToolpathState::new();
        state.set(toolpath(5));
        assert_eq!(state.legend_view(), LegendValue::Feature);
        assert_eq!(state.bands(), None, "a feature view has no range");
        assert!(state.legend_rows().is_empty());

        // Every layer is 0.2 mm tall, so a Height view has one value and one row.
        state.set_legend_view(LegendValue::Height);
        let bands = state.bands().expect("a range to colour");
        assert!((bands.min - 0.2).abs() < 1e-5 && (bands.max - 0.2).abs() < 1e-5);
        let rows = state.legend_rows();
        assert_eq!(rows.len(), 1, "one height, one row; {rows:?}");
        assert_eq!(rows[0].0, "0.20 mm");

        // The beads are all 0.45 mm wide, so Line width is a single row as well.
        state.set_legend_view(LegendValue::LineWidth);
        let rows = state.legend_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "0.45 mm");
        // A flat range is drawn at the ramp's foot rather than divided by zero.
        assert_eq!(rows[0].1, nextlayer_render::scene::band_color(0.0));

        // Two widths are two rows, and the wider bead takes the ramp's head.
        let mut wide = toolpath(2);
        wide.moves[1].width_start_mm = 0.9;
        wide.moves[1].width_end_mm = 0.9;
        let mut state = ToolpathState::new();
        state.set(wide);
        state.set_legend_view(LegendValue::LineWidth);
        let rows = state.legend_rows();
        assert_eq!(rows.len(), 2, "two widths, two rows: {rows:?}");
        assert_eq!(rows[1].0, "0.90 mm");
        assert_eq!(rows[1].1, nextlayer_render::scene::band_color(1.0));
        assert_eq!(
            state.bands().map(|bands| bands.kind),
            Some(LegendValue::LineWidth)
        );
    }

    #[test]
    fn the_options_group_has_a_row_per_kind_and_beads_cannot_be_turned_off() {
        // Qt's Options group: Travel, Wipe, Retract, Unretract, Seam, each with a toggle
        // (GcodeView.cpp, OPTION_TYPE_ENTRIES). The plan's own moves feed it (D146, D147).
        let mut state = ToolpathState::new();
        state.set(toolpath(3));
        let rows = state.option_rows();
        assert_eq!(
            rows.iter().map(|(kind, _, _)| *kind).collect::<Vec<_>>(),
            vec![
                MoveKind::Travel,
                MoveKind::Wipe,
                MoveKind::Retract,
                MoveKind::Unretract,
                MoveKind::Seam
            ],
            "Qt's order, and no bead row"
        );
        assert!(
            rows.iter()
                .all(|(_, count, visible)| *count == 0 && !*visible)
        );

        // A bead is the print: it has no switch.
        state.set_kind_visible(MoveKind::Extrude, false);
        assert!(state.kind_visible(MoveKind::Extrude));

        state.set_kind_visible(MoveKind::Travel, true);
        assert!(state.kind_visible(MoveKind::Travel));
        assert!(
            state
                .option_rows()
                .iter()
                .any(|(kind, _, visible)| *kind == MoveKind::Travel && *visible),
            "the travel row did not show its own state"
        );

        // A fresh slice puts them back to off, which is this application's default (D147).
        state.set(toolpath(3));
        assert!(!state.kind_visible(MoveKind::Travel));
    }
}
