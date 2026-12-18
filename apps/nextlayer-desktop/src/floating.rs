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
    PresetDialog,
    Preferences,
}

const COUNT: usize = 9;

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
            PopupId::PresetDialog => 7,
            PopupId::Preferences => 8,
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
    /// A popup-specific ceiling found when the drag began (the preset dialog clamps to the
    /// window it sits in, less Qt's ResizeGrip margin).
    max: Option<(f32, f32)>,
    /// True once the pointer has actually moved while held. A press that never moves must stay
    /// a click on the row under it, not start a drag that puts a full-window shield over the
    /// menu and swallows the mouse-up (D227).
    moved: bool,
}

/// The smallest a popup may be dragged down to, and the largest it may grow.
const MIN_SIZE: (f32, f32) = (180.0, 96.0);
const MAX_SIZE: (f32, f32) = (900.0, 820.0);

/// Qt's `ResizeGrip` bounds for the preset dialog: `minWidth: 420`, `minHeight: 260`. The
/// overlay clamp is applied when the dialog is laid out, against the window it sits in.
const DIALOG_MIN_SIZE: (f32, f32) = (420.0, 260.0);
const DIALOG_MAX_SIZE: (f32, f32) = (4096.0, 4096.0);

fn limits(id: PopupId) -> ((f32, f32), (f32, f32)) {
    match id {
        PopupId::PresetDialog | PopupId::Preferences => (DIALOG_MIN_SIZE, DIALOG_MAX_SIZE),
        _ => (MIN_SIZE, MAX_SIZE),
    }
}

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
            max: None,
            moved: false,
        });
    }

    /// Starts resizing `id` from `pointer`, at whatever size it has now.
    pub fn grab_resize(&mut self, id: PopupId, pointer: Point<Pixels>, size: (f32, f32)) {
        let frame = &mut self.frames[id.index()];
        frame.size = Some(clamp_for(id, size));
        self.active = Some(Active {
            id,
            kind: Grab::Resize,
            pointer,
            max: None,
            moved: true,
        });
    }

    /// Starts resizing a popup whose maximum size is the window it sits in, less a margin.
    pub fn grab_resize_within(
        &mut self,
        id: PopupId,
        pointer: Point<Pixels>,
        size: (f32, f32),
        max: (f32, f32),
    ) {
        let frame = &mut self.frames[id.index()];
        let (min, hard) = limits(id);
        let ceiling = (hard.0.min(max.0), hard.1.min(max.1));
        frame.size = Some((
            size.0.clamp(min.0, ceiling.0.max(min.0)),
            size.1.clamp(min.1, ceiling.1.max(min.1)),
        ));
        self.active = Some(Active {
            id,
            kind: Grab::Resize,
            pointer,
            max: Some(max),
            moved: true,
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
                let (min, hard) = limits(active.id);
                let max = active
                    .max
                    .map(|window| (hard.0.min(window.0), hard.1.min(window.1)))
                    .unwrap_or(hard);
                frame.size = Some((
                    (width + dx).clamp(min.0, max.0.max(min.0)),
                    (height + dy).clamp(min.1, max.1.max(min.1)),
                ));
            }
        }
        self.active = Some(Active {
            pointer,
            moved: true,
            ..active
        });
        true
    }

    /// Ends whatever drag is in flight.
    pub fn release(&mut self) -> bool {
        let was = self.active.is_some();
        self.active = None;
        was
    }

    /// Whether a popup is actually being dragged or resized right now. A press that has not
    /// moved yet is pending: it may still become a click on a row.
    pub fn dragging(&self) -> bool {
        matches!(
            self.active,
            Some(Active {
                kind: Grab::Move,
                moved: true,
                ..
            }) | Some(Active {
                kind: Grab::Resize,
                ..
            })
        )
    }

    /// Whether this particular popup is being resized right now.
    pub fn resizing(&self, id: PopupId) -> bool {
        matches!(
            self.active,
            Some(Active {
                id: active,
                kind: Grab::Resize,
                ..
            }) if active == id
        )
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

fn clamp_for(id: PopupId, (width, height): (f32, f32)) -> (f32, f32) {
    let (min, max) = limits(id);
    (width.clamp(min.0, max.0), height.clamp(min.1, max.1))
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
    fn the_preset_dialog_resizes_to_its_own_bounds() {
        let mut floating = Floating::default();
        floating.grab_resize(PopupId::PresetDialog, at(0.0, 0.0), (1180.0, 880.0));
        assert!(floating.resizing(PopupId::PresetDialog));
        assert!(floating.pointer_moved(at(40.0, -30.0)));
        assert_eq!(floating.size(PopupId::PresetDialog), Some((1220.0, 850.0)));
        // Qt's ResizeGrip floors the dialog at minWidth 420 / minHeight 260, not at the
        // small popup floor the cards use.
        floating.grab_resize(PopupId::PresetDialog, at(0.0, 0.0), (1220.0, 850.0));
        floating.pointer_moved(at(-5000.0, -5000.0));
        assert_eq!(floating.size(PopupId::PresetDialog), Some(DIALOG_MIN_SIZE));
        // Against the window it sits in, the drag stops at the window less the 8 px grip
        // margin instead of running off the overlay.
        floating.grab_resize_within(
            PopupId::PresetDialog,
            at(0.0, 0.0),
            (1180.0, 880.0),
            (1000.0, 700.0),
        );
        floating.pointer_moved(at(5000.0, 5000.0));
        assert_eq!(floating.size(PopupId::PresetDialog), Some((1000.0, 700.0)));
        floating.release();
        assert!(!floating.resizing(PopupId::PresetDialog));
        // A card still floors at its own MIN_SIZE.
        floating.grab_resize(PopupId::PresetCard, at(0.0, 0.0), (300.0, 200.0));
        floating.pointer_moved(at(-1000.0, -1000.0));
        assert_eq!(floating.size(PopupId::PresetCard), Some(MIN_SIZE));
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
