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

use nextlayer_core::{Toolpath, ToolpathRole};

pub struct ToolpathState {
    toolpath: Option<Arc<Toolpath>>,
    /// True when the viewport draws the preview instead of the models.
    show: bool,
    /// How many layers, counting from the bed, are drawn.
    visible_layers: usize,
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
            visible_layers: 0,
        }
    }

    /// Adopts a fresh preview: shown, with every layer visible.
    pub fn set(&mut self, toolpath: Toolpath) {
        self.visible_layers = toolpath.layer_count();
        self.toolpath = Some(Arc::new(toolpath));
        self.show = true;
    }

    /// Drops the preview (a new slice is running, or the plate was cleared).
    pub fn clear(&mut self) {
        self.toolpath = None;
        self.visible_layers = 0;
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

    /// How many layers are drawn, clamped to what exists.
    pub fn visible_layers(&self) -> usize {
        self.visible_layers
    }

    /// One more layer, if there is one.
    pub fn more_layers(&mut self) {
        let total = self
            .toolpath
            .as_ref()
            .map_or(0, |toolpath| toolpath.layer_count());
        if self.visible_layers < total {
            self.visible_layers += 1;
        }
    }

    /// One fewer layer, never below zero.
    pub fn fewer_layers(&mut self) {
        self.visible_layers = self.visible_layers.saturating_sub(1);
    }

    /// Height of the top visible layer, for the status bar.
    pub fn top_layer_z(&self) -> Option<f32> {
        let toolpath = self.toolpath.as_ref()?;
        let index = self.visible_layers.checked_sub(1)?;
        toolpath.layers.get(index).map(|layer| layer.print_z)
    }

    /// A line for the status bar, or `None` when there is no preview.
    pub fn summary(&self) -> Option<String> {
        let toolpath = self.toolpath.as_ref()?;
        let beads = match toolpath.move_count() {
            count if count >= 10_000 => format!("{:.0}k beads", count as f32 / 1000.0),
            count => format!("{count} beads"),
        };
        Some(format!(
            "Toolpath: {} of {} layers · {beads} · {} roles · {} · top {z:.2} mm",
            self.visible_layers,
            toolpath.layer_count(),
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use nextlayer_core::{ToolpathLayer, ToolpathMove};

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
            });
            table.push(ToolpathLayer {
                print_z: z,
                bottom_z: index as f32 * 0.2,
                first_move,
                move_count: 1,
            });
        }
        Toolpath {
            layers: table,
            moves,
        }
    }

    #[test]
    fn a_new_preview_is_shown_with_every_layer_visible() {
        let mut state = ToolpathState::new();
        assert!(state.toolpath().is_none());
        assert!(!state.show(), "nothing to show without a preview");
        state.set(toolpath(5));
        assert!(state.show());
        assert_eq!(state.visible_layers(), 5);
        assert_eq!(
            state.summary().unwrap(),
            "Toolpath: 5 of 5 layers · 5 beads · 1 roles · shown · top 1.00 mm"
        );
    }

    #[test]
    fn the_layer_range_steps_and_clamps() {
        let mut state = ToolpathState::new();
        state.set(toolpath(3));

        state.fewer_layers();
        state.fewer_layers();
        assert_eq!(state.visible_layers(), 1);
        state.fewer_layers();
        assert_eq!(state.visible_layers(), 0, "it never goes negative");
        assert_eq!(state.top_layer_z(), None);

        for _ in 0..10 {
            state.more_layers();
        }
        assert_eq!(state.visible_layers(), 3, "it never goes past the end");
        assert!((state.top_layer_z().unwrap() - 0.6).abs() < 1e-5);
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
        state.fewer_layers();
        state.clear();
        assert!(state.toolpath().is_none());
        assert_eq!(state.visible_layers(), 0);
        assert!(state.summary().is_none());
        assert!(state.roles().is_empty());
    }

    #[test]
    fn the_legend_lists_the_roles_that_are_actually_printed() {
        let mut state = ToolpathState::new();
        state.set(toolpath(2));
        assert_eq!(state.roles(), vec![ToolpathRole::OuterWall]);
    }
}
