// SPDX-License-Identifier: AGPL-3.0-or-later
//! Popups that can be moved and resized: the owner's rule for every menu and card.
//!
//! Qt anchors its menus under the control that opened them and its cards in the middle of the
//! window, and that is where they start here too. What this adds is what the owner asked for and
//! Qt does not do: once open, a popup can be dragged by its own surface and resized by a grip in
//! its bottom-right corner, so a menu that covers the thing it is about can be moved off it.
//!
//! The state is deliberately tiny - an offset, an optional size, and one drag in flight - because
//! it has to survive being embedded in four popups that are rebuilt every frame.

use gpui::{Pixels, Point, px};

/// Which popup a frame belongs to. One variant per popup the window can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupId {
    FileMenu,
    SplitMenu,
    PlateMenu,
    PageMenu,
    PresetCard,
    ObjectSettings,
    PresetDiff,
}

const COUNT: usize = 7;

impl PopupId {
    fn index(self) -> usize {
        match self {
            PopupId::FileMenu => 0,
            PopupId::SplitMenu => 1,
            PopupId::PlateMenu => 2,
            PopupId::PageMenu => 3,
            PopupId::PresetCard => 4,
            PopupId::ObjectSettings => 5,
            PopupId::PresetDiff => 6,
        }
    }
}

/// Where one popup sits, and how big it is once it has been resized.
#[derive(Clone, Copy, Debug, Default)]
struct Frame {
    /// Added to the position the popup would have had on its own.
    offset: (f32, f32),
    /// `None` until the grip is used: a popup keeps its own size until then.
    size: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    Move,
    Resize,
}

#[derive(Clone, Copy, Debug)]
struct Active {
    id: PopupId,
    kind: Grab,
    pointer: Point<Pixels>,
}

/// The smallest a popup may be dragged down to, and the largest it may grow.
const MIN_SIZE: (f32, f32) = (180.0, 96.0);
const MAX_SIZE: (f32, f32) = (900.0, 820.0);

/// Every popup's frame, and the drag in flight.
#[derive(Clone, Copy, Debug)]
pub struct Floating {
    frames: [Frame; COUNT],
    active: Option<Active>,
}

impl Default for Floating {
    fn default() -> Self {
        Self {
            frames: [Frame::default(); COUNT],
            active: None,
        }
    }
}

impl Floating {
    /// How far the popup has been dragged, in logical pixels.
    pub fn offset(&self, id: PopupId) -> (f32, f32) {
        self.frames[id.index()].offset
    }

    /// The size the popup has been resized to, if it has.
    pub fn size(&self, id: PopupId) -> Option<(f32, f32)> {
        self.frames[id.index()].size
    }

    /// Starts dragging `id` from `pointer`.
    pub fn grab_move(&mut self, id: PopupId, pointer: Point<Pixels>) {
        self.active = Some(Active {
            id,
            kind: Grab::Move,
            pointer,
        });
    }

    /// Starts resizing `id` from `pointer`, at whatever size it has now.
    pub fn grab_resize(&mut self, id: PopupId, pointer: Point<Pixels>, size: (f32, f32)) {
        let frame = &mut self.frames[id.index()];
        frame.size = Some(clamp(size));
        self.active = Some(Active {
            id,
            kind: Grab::Resize,
            pointer,
        });
    }

    /// Follows the pointer. Returns whether anything moved, so a caller can skip a redraw.
    pub fn pointer_moved(&mut self, pointer: Point<Pixels>) -> bool {
        let Some(active) = self.active else {
            return false;
        };
        let (dx, dy) = (
            f32::from(pointer.x - active.pointer.x),
            f32::from(pointer.y - active.pointer.y),
        );
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        let frame = &mut self.frames[active.id.index()];
        match active.kind {
            Grab::Move => {
                frame.offset = (frame.offset.0 + dx, frame.offset.1 + dy);
            }
            Grab::Resize => {
                let (width, height) = frame.size.unwrap_or((0.0, 0.0));
                frame.size = Some(clamp((width + dx, height + dy)));
            }
        }
        self.active = Some(Active { pointer, ..active });
        true
    }

    /// Ends whatever drag is in flight.
    pub fn release(&mut self) -> bool {
        let was = self.active.is_some();
        self.active = None;
        was
    }

    /// Whether a popup is being dragged or resized right now.
    pub fn dragging(&self) -> bool {
        self.active.is_some()
    }

    /// The popup is back where it started, at its own size.
    ///
    /// Used when a popup closes: a menu that has been dragged off the control it hangs from
    /// should open under that control again next time, not where it was last abandoned.
    pub fn reset(&mut self, id: PopupId) {
        self.frames[id.index()] = Frame::default();
    }

    // (Every popup is reset one at a time by the caller, so there is no `reset_all` here:
    // an unused method is a warning, and a warning is a failed gate.)
}

fn clamp((width, height): (f32, f32)) -> (f32, f32) {
    (
        width.clamp(MIN_SIZE.0, MAX_SIZE.0),
        height.clamp(MIN_SIZE.1, MAX_SIZE.1),
    )
}

/// The grip in a popup's bottom-right corner: two diagonal strokes, the way a resizer is drawn.
pub fn resize_grip(palette: crate::theme::Palette) -> gpui::Stateful<gpui::Div> {
    use gpui::prelude::*;
    gpui::div()
        .id("popup-resize-grip")
        .absolute()
        .right(px(2.0))
        .bottom(px(2.0))
        .w(px(14.0))
        .h(px(14.0))
        .cursor_pointer()
        .child(
            gpui::div()
                .absolute()
                .right(px(3.0))
                .bottom(px(3.0))
                .w(px(9.0))
                .h(px(9.0))
                .border_r_1()
                .border_b_1()
                .border_color(gpui::rgb(palette.edge_strong)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Point<Pixels> {
        gpui::point(px(x), px(y))
    }

    #[test]
    fn a_drag_moves_the_popup_by_the_pointer_delta() {
        let mut floating = Floating::default();
        assert_eq!(floating.offset(PopupId::FileMenu), (0.0, 0.0));
        floating.grab_move(PopupId::FileMenu, at(100.0, 100.0));
        assert!(floating.pointer_moved(at(140.0, 70.0)));
        assert_eq!(floating.offset(PopupId::FileMenu), (40.0, -30.0));
        assert!(floating.pointer_moved(at(150.0, 70.0)));
        assert_eq!(floating.offset(PopupId::FileMenu), (50.0, -30.0));
        // One popup's drag leaves the others where they were.
        assert_eq!(floating.offset(PopupId::SplitMenu), (0.0, 0.0));
        assert!(floating.release());
        assert!(
            !floating.pointer_moved(at(400.0, 400.0)),
            "a released drag ignores the pointer"
        );
    }

    #[test]
    fn a_resize_is_clamped_and_keeps_the_popup_on_screen() {
        let mut floating = Floating::default();
        floating.grab_resize(PopupId::PresetCard, at(0.0, 0.0), (300.0, 200.0));
        floating.pointer_moved(at(20.0, 30.0));
        assert_eq!(floating.size(PopupId::PresetCard), Some((320.0, 230.0)));
        // Pulled past the smallest allowed size, it stops at the floor rather than inverting.
        floating.grab_resize(PopupId::PresetCard, at(0.0, 0.0), (320.0, 230.0));
        floating.pointer_moved(at(-1000.0, -1000.0));
        assert_eq!(floating.size(PopupId::PresetCard), Some(MIN_SIZE));
        // And it does not grow without bound.
        floating.grab_resize(PopupId::PresetCard, at(0.0, 0.0), (320.0, 230.0));
        floating.pointer_moved(at(5000.0, 5000.0));
        assert_eq!(floating.size(PopupId::PresetCard), Some(MAX_SIZE));
    }

    #[test]
    fn resetting_a_popup_puts_it_back_where_it_opened() {
        let mut floating = Floating::default();
        floating.grab_move(PopupId::PlateMenu, at(0.0, 0.0));
        floating.pointer_moved(at(60.0, 60.0));
        floating.release();
        assert_eq!(floating.offset(PopupId::PlateMenu), (60.0, 60.0));
        floating.reset(PopupId::PlateMenu);
        assert_eq!(floating.offset(PopupId::PlateMenu), (0.0, 0.0));
        assert_eq!(floating.size(PopupId::PlateMenu), None);
    }
}
