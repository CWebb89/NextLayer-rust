// SPDX-License-Identifier: AGPL-3.0-or-later
//! Qt's `components/Tooltip.qml`: one hint, raised beside the control it belongs to, after a
//! 450 ms delay, and never in the way of a click.
//!
//! **Not a popup window.** Qt's own comment on the component says why: a popup that sits over a
//! control swallows the press meant for it, so hovering a row and then clicking the field under
//! the hint did nothing until the hint was dismissed. Qt therefore draws its hint in the window's
//! overlay as an `Item` that takes no input. GPUI's built-in `Div::tooltip` opens a managed popup
//! view, so this mirrors Qt instead: a plain painted `div` beside its target. A `div` with no
//! listeners registers no hitbox, so a press passes through the hint to the control beneath.
//!
//! The state is only *which control's hint is up, and whether the delay has run out* — there are
//! no coordinates in it. Each hint is drawn as an absolutely positioned child of its own control
//! (see [`attach`]), so where it goes falls out of the control's own layout: Qt does the same
//! arithmetic against the target's bounds, and this way there is no second copy of the layout to
//! drift.
//!
//! D95 is the record: what it mirrors, and the three places it deliberately differs.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Context, Div, InteractiveElement, ParentElement, Styled, TextRun, WeakEntity, Window, div,
    font, px, rgb,
};

use crate::theme::{FONT_FAMILY, Metrics, Palette, TypeScale};

/// Qt's `delay: 450` on the component, in milliseconds.
pub const DELAY: Duration = Duration::from_millis(450);

/// `Metrics.md` — the space either side of the text.
const PADDING_X: f32 = Metrics::SPACING;
/// `Metrics.sm` — the space above and below it, and the gap between the hint and its control.
const PADDING_Y: f32 = 6.0;
const GAP: f32 = 6.0;
/// Qt's `maxWidth: 320`: past this the text wraps rather than the box growing.
const MAX_WIDTH: f32 = 320.0;
/// `Metrics.borderWidth`, which the box's own width has to pay for: the border is drawn inside it,
/// so the text only gets `width - 2 * PADDING_X - 2 * BORDER`. Without this the box came out two
/// pixels too narrow and "Top view (2)" broke after "Top view".
const BORDER: f32 = 1.0;
/// A pixel of slack in the measured width, so a rounding difference between the text system's
/// advance and the layout's does not fold a hint that fits on one line onto two.
const SLACK: f32 = 1.0;

/// One hint's state: the control the pointer is on, and whether the delay has elapsed.
///
/// Shared (`Rc`) so the timer spawned by [`Tooltip::enter`] can reveal the hint without taking a
/// borrow of the entity that owns the state.
#[derive(Clone, Default)]
pub struct Tooltip {
    state: Rc<RefCell<Hovered>>,
}

#[derive(Default)]
struct Hovered {
    /// The control the pointer is on, as the control's own element id.
    id: Option<String>,
    /// Whether the delay has elapsed: the hint is on screen.
    shown: bool,
}

impl Tooltip {
    pub fn new() -> Self {
        Self::default()
    }

    /// The pointer arrived on `id`: start Qt's `showTimer`.
    ///
    /// The hint is drawn when the timer fires (see [`Tooltip::reveal`]), not now — and if the
    /// pointer has moved to another control by then, it is not drawn at all.
    pub fn enter<T: 'static>(&self, id: &str, cx: &mut Context<T>) {
        if !self.begin(id) {
            return;
        }
        cx.notify();
        let tip = self.clone();
        let id = id.to_owned();
        cx.spawn(async move |this: WeakEntity<T>, cx| {
            cx.background_executor().timer(DELAY).await;
            if !tip.reveal(&id) {
                return;
            }
            let _ = this.update(cx, |_this, cx| cx.notify());
        })
        .detach();
    }

    /// The pointer left `id`. Only clears if that is the hint that is up: moving from one button
    /// to the next fires the new control's *enter* and the old one's *leave* in whichever order
    /// GPUI reports them, and an unconditional clear would then wipe the hint that had just been
    /// raised. Qt has one `Tooltip` per control and binds `shown` to `containsMouse`, so it cannot
    /// lose this race; one state for the whole window can, and this is the guard.
    pub fn left(&self, id: &str) -> bool {
        if self.state.borrow().id.as_deref() != Some(id) {
            return false;
        }
        self.leave()
    }

    /// The pointer left the control, or every control: no hint outlives the pointer resting on
    /// its target. Returns whether anything changed, so the caller can skip a redraw.
    pub fn leave(&self) -> bool {
        let mut state = self.state.borrow_mut();
        if state.id.is_none() && !state.shown {
            return false;
        }
        state.id = None;
        state.shown = false;
        true
    }

    /// Whether `id`'s hint should be drawn this frame.
    pub fn showing(&self, id: &str) -> bool {
        let state = self.state.borrow();
        state.shown && state.id.as_deref() == Some(id)
    }

    /// The control whose hint is up, for the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn hovered(&self) -> Option<String> {
        self.state.borrow().id.clone()
    }

    /// The pointer arrived: record it and cancel whatever was up. `false` when it was already
    /// this control, so a repeated hover event does not restart the timer.
    fn begin(&self, id: &str) -> bool {
        let mut state = self.state.borrow_mut();
        if state.id.as_deref() == Some(id) {
            return false;
        }
        state.id = Some(id.to_owned());
        state.shown = false;
        true
    }

    /// The delay elapsed: show the hint, unless the pointer has moved on.
    fn reveal(&self, id: &str) -> bool {
        let mut state = self.state.borrow_mut();
        if state.id.as_deref() != Some(id) || state.shown {
            return false;
        }
        state.shown = true;
        true
    }
}

/// Which way a hint hangs from its control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// Above the control, centred on it — Qt's own placement, for a control in the middle of the
    /// window. Flips below when there is no room above (`Qt`'s `above >= Metrics.xs` test).
    #[default]
    Above,
    /// Below it, centred: what a hint at the top of the window becomes.
    Below,
    /// To its right, level with its top: the tool rail is against the window's left edge, and a
    /// hint centred there would hang off it.
    Right,
}

/// Where a hint hangs, and how much room there is to hang it in.
///
/// Qt clamps its hint inside the window and flips it below when it does not fit above; this is the
/// same, with the room given as layout knows it. `None` means *not known here* rather than zero —
/// the camera card is `Metrics::SPACING` from the window's right edge, but how far its left edge is
/// from the window's left is not known where the card is built, so that side is not clamped.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub side: Side,
    /// From the control's left edge to the edge of the container it hangs in.
    pub room_left: Option<f32>,
    /// From its right edge to the other edge.
    pub room_right: Option<f32>,
    /// From its top edge to the top of the container.
    pub room_above: Option<f32>,
}

impl Place {
    /// Centred above the control, with whatever room the caller knows about.
    pub fn above() -> Self {
        Self::default()
    }

    /// To the right of it, level with its top.
    pub fn right() -> Self {
        Self {
            side: Side::Right,
            ..Self::default()
        }
    }

    pub fn room_left(mut self, room: f32) -> Self {
        self.room_left = Some(room);
        self
    }

    pub fn room_right(mut self, room: f32) -> Self {
        self.room_right = Some(room);
        self
    }

    pub fn room_above(mut self, room: f32) -> Self {
        self.room_above = Some(room);
        self
    }
}

/// Qt's `Metrics.xs`: the margin it keeps between a hint and the window's edge.
const EDGE: f32 = 4.0;

/// One control's hint: what it says, the box it hangs from, and the room it has to hang in.
///
/// Passed as one value because every caller has the same four facts and `attach` would otherwise
/// take nine arguments.
#[derive(Clone, Copy, Debug)]
pub struct Hint<'a> {
    /// The control's own element id, which the state is keyed by.
    pub id: &'a str,
    pub text: &'a str,
    /// The control's own size in pixels: the hint is centred on it.
    pub size: (f32, f32),
    pub place: Place,
}

/// The hint's box, placed against its control and ready to be a child of it.
///
/// `window` measures the text, so the box hugs it — Qt sizes its box the same way, from the
/// label's `implicitWidth` plus `Metrics.md` either side, clamped to `maxWidth` and wrapped past
/// it.
pub fn boxed(window: &Window, hint: &Hint, palette: &Palette) -> Div {
    let Hint {
        text, size, place, ..
    } = *hint;
    let (width, height) = box_size(window, text);
    // Qt: `above >= Metrics.xs ? above : min(bounds.height - height - Metrics.xs, below)`.
    let side = match place.side {
        Side::Above
            if place
                .room_above
                .is_some_and(|room| room < height + GAP + EDGE) =>
        {
            Side::Below
        }
        side => side,
    };
    let boxed = div()
        .absolute()
        // No id, no listener, no `occlude`: the press goes through to the control under it.
        .w(px(width))
        .px(px(PADDING_X))
        .py(px(PADDING_Y))
        .rounded(px(Metrics::RADIUS_SMALL))
        // `Colors.surfaceContainerHighest` and `Colors.edgeStrong`, which the palette carries as
        // the surface's high step and the strong edge.
        .bg(rgb(palette.surface_high))
        .border_1()
        .border_color(rgb(palette.edge_strong))
        .font_family(FONT_FAMILY)
        .text_size(px(TypeScale::CAPTION))
        .text_color(rgb(palette.text))
        .child(text.to_owned());
    // Qt: `x = max(xs, min(bounds.width - width - xs, target x + (target width - width) / 2))`.
    let centred = (size.0 - width) * 0.5;
    let low = place.room_left.map(|room| EDGE - room);
    let high = place.room_right.map(|room| size.0 + room - EDGE - width);
    let left = match (low, high) {
        (Some(low), Some(high)) if low <= high => centred.clamp(low, high),
        (Some(low), _) => centred.max(low),
        (_, Some(high)) => centred.min(high),
        _ => centred,
    };
    match side {
        Side::Above => boxed.bottom(px(size.1 + GAP)).left(px(left)),
        Side::Below => boxed.top(px(size.1 + GAP)).left(px(left)),
        Side::Right => boxed.left(px(size.0 + GAP)).top(px(0.0)),
    }
}

/// Wires a hint onto a control: entering starts the delay, leaving cancels it, and the hint is
/// drawn beside the control while it is up.
///
/// One helper for all three places Qt hangs a `hint` — the tool rail's buttons, the camera card,
/// and the plate's own furniture — so the delay, the look and the placement are written once. The
/// control must already carry an `.id()`; the hint is positioned against it, so it needs no
/// positioning of its own and none of the control's own placement (`absolute`, `flex_none`) is
/// touched.
pub fn attach<T: 'static, E>(
    mut control: E,
    hint: &Hint,
    palette: &Palette,
    tip: &Tooltip,
    window: &Window,
    cx: &Context<T>,
) -> E
where
    E: InteractiveElement + ParentElement + Styled + 'static,
{
    let entered = hint.id.to_owned();
    let state = tip.clone();
    // The imperative hover listener: it needs no element id of its own, and the control already
    // carries the one the state is keyed by.
    control
        .interactivity()
        .on_hover(cx.listener(move |_this, hovered: &bool, _window, cx| {
            if *hovered {
                state.enter(&entered, cx);
            } else if state.left(&entered) {
                cx.notify();
            }
        }));
    // Measured only while the hint is actually up: once per hover, not once per frame.
    if !tip.showing(hint.id) {
        return control;
    }
    control.child(boxed(window, hint, palette))
}

/// The box's size: the text's own advance plus `Metrics.md` either side, clamped to Qt's
/// `maxWidth`, and as tall as the lines it wraps to plus `Metrics.sm` above and below.
///
/// The height is an estimate once the text wraps — the text system measures one line — but it is
/// only used to decide whether there is room *above* the control, so a wrapped hint that flips a
/// few pixels early is the worst of it.
fn box_size(window: &Window, text: &str) -> (f32, f32) {
    let run = TextRun {
        len: text.len(),
        font: font(FONT_FAMILY),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
        letter_spacing: None,
    };
    let line = window
        .text_system()
        .layout_line(text, px(TypeScale::CAPTION), &[run]);
    let text_width = f32::from(line.width);
    let width = (text_width + PADDING_X * 2.0 + BORDER * 2.0 + SLACK).min(MAX_WIDTH);
    let room = (width - PADDING_X * 2.0 - BORDER * 2.0).max(1.0);
    let lines = (text_width / room).ceil().max(1.0);
    let line_height = f32::from(line.ascent) + f32::from(line.descent);
    (width, line_height * lines + PADDING_Y * 2.0 + BORDER * 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hint_waits_for_its_delay_and_only_for_the_control_it_is_on() {
        // Qt's `showTimer`: 450 ms, and `shown` changing restarts it, so a hint cannot appear
        // for a control the pointer has already left. This is the whole of the behaviour, and
        // it needs no window to check.
        let tip = Tooltip::default();
        assert!(tip.begin("view-top"));
        assert!(!tip.showing("view-top"), "the hint is up before its delay");
        assert!(tip.reveal("view-top"));
        assert!(tip.showing("view-top"));

        // The pointer moves to another control before the timer fires: the first hint is
        // cancelled, not merely replaced once the second one is due.
        assert!(tip.begin("view-reset"));
        assert!(!tip.showing("view-top"));
        assert!(!tip.showing("view-reset"));
        assert!(
            !tip.reveal("view-top"),
            "a stale timer must not raise a hint"
        );
        assert!(tip.reveal("view-reset"));

        // Leaving hides it, and the next timer to fire has nothing to raise.
        assert!(tip.leave());
        assert!(!tip.showing("view-reset"));
        assert!(!tip.reveal("view-reset"));
        assert!(!tip.leave(), "leaving twice is not a change");
    }

    #[test]
    fn one_hint_is_up_at_a_time() {
        let tip = Tooltip::default();
        tip.begin("view-top");
        tip.reveal("view-top");
        tip.begin("rail-delete");
        assert_eq!(tip.hovered().as_deref(), Some("rail-delete"));
        assert!(!tip.showing("view-top"), "two hints would overlap");
        // A repeated hover event for the control already under the pointer does not restart the
        // timer: `begin` reports no change.
        assert!(!tip.begin("rail-delete"));
    }

    #[test]
    fn the_box_hugs_its_text_and_stops_at_qt_s_maximum() {
        assert_eq!(
            MAX_WIDTH, 320.0,
            "Qt's `readonly property real maxWidth: 320`"
        );
        assert_eq!(DELAY, Duration::from_millis(450), "Qt's `delay: 450`");
        assert_eq!(PADDING_X, 8.0, "`Metrics.md`");
        assert_eq!(PADDING_Y, 6.0, "`Metrics.sm`");
        assert_eq!(GAP, 6.0, "Qt places the hint `Metrics.sm` above its target");
    }
}
