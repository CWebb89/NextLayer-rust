// SPDX-License-Identifier: AGPL-3.0-or-later
//! Support and seam painting: the brush settings, the bar over the viewport, and
//! the bridge from the armed rail tool to the viewport's brush (D221).

use super::*;
use crate::viewport_view::PaintTarget;

/// The track and knob from Qt's `Metrics.qml` (`gaugeTrack` 5, `gaugeKnob` 19).
const GAUGE_TRACK: f32 = 5.0;
const GAUGE_KNOB: f32 = 19.0;
/// Qt's brush size slider: 0.5 to 20 mm in 0.5 mm steps.
const BRUSH_MIN_MM: f32 = 0.5;
const BRUSH_MAX_MM: f32 = 20.0;
const BRUSH_STEP_MM: f32 = 0.5;

/// What the brush bar and the object panel share.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PaintSettings {
    pub kind: PaintChannel,
    pub mode: PaintMode,
    pub radius_mm: f32,
    pub shape: BrushShape,
    pub overhang_only: bool,
    pub highlight_angle_deg: f32,
}

impl Default for PaintSettings {
    fn default() -> Self {
        Self {
            kind: PaintChannel::Support,
            mode: PaintMode::Enforce,
            radius_mm: 4.0,
            shape: BrushShape::Circle,
            overhang_only: false,
            highlight_angle_deg: 30.0,
        }
    }
}

impl PaintSettings {
    pub(super) fn brush(&self) -> Brush {
        Brush {
            radius_mm: self.radius_mm,
            shape: self.shape,
            overhang_only: self.overhang_only,
            highlight_angle_deg: self.highlight_angle_deg,
        }
    }
}

impl Shell {
    /// Pushes the current brush onto the viewport whenever the armed tool or a
    /// brush control changes, the way Qt's `ObjectSettingsDialog.pushPaint` does.
    pub(super) fn sync_paint(&mut self, cx: &mut Context<Self>) {
        let target = match (self.tool, self.paint_target) {
            (Tool::Support | Tool::Seam, Some(object)) => Some(PaintTarget {
                object,
                channel: self.paint.kind,
                mode: self.paint.mode,
                brush: self.paint.brush(),
            }),
            _ => None,
        };
        self.viewport
            .update(cx, |viewport, cx| viewport.set_paint_tool(target, cx));
    }

    /// The brush bar's Done: put the tool away and clear the painting status line.
    pub(super) fn finish_painting(&mut self, cx: &mut Context<Self>) {
        self.set_tool(Tool::None, cx);
        self.notice = None;
        cx.notify();
    }

    /// The brush bar over the bed while a brush is armed.
    ///
    /// Qt's `brushBar` (`Viewport.qml:1133-1295`): the kind, brush size, what the
    /// brush writes, the overhang restriction for supports, and Done. Colour painting
    /// is not shown yet because HFW's `Paint` carries no tool channel (HR-7/D221).
    pub(super) fn paint_bar(&self, cx: &Context<Self>) -> gpui::AnyElement {
        let palette = Theme::current(cx).palette;
        let kind = self.paint.kind;
        let mode = self.paint.mode;
        let separator = || {
            div()
                .flex_none()
                .w(px(1.0))
                .h(px(Metrics::CONTROL_HEIGHT * 0.6))
                .bg(rgb(palette.edge))
        };
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(12.0))
            .py(px(6.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(crate::controls::alpha(palette.surface_container, 0.94))
            .border_1()
            .border_color(rgb(palette.edge));
        for channel in PaintChannel::ALL {
            row = row.child(
                crate::controls::action_button(
                    match channel {
                        PaintChannel::Support => "paint-kind-support",
                        PaintChannel::Seam => "paint-kind-seam",
                    },
                    channel.label(),
                    kind == channel,
                    true,
                    palette,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.paint.kind = channel;
                    this.paint.mode = PaintMode::Enforce;
                    this.sync_paint(cx);
                    cx.notify();
                })),
            );
        }
        row = row
            .child(separator())
            .child(
                div()
                    .flex_none()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child("Brush size"),
            )
            .child(self.paint_brush_slider(cx, palette))
            .child(
                div()
                    .flex_none()
                    .w(px(56.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_dim))
                    .child(format!("{:.1} mm", self.paint.radius_mm)),
            )
            .child(separator());
        let (enforce_label, block_label) = match kind {
            PaintChannel::Support => ("Enforce", "Block"),
            PaintChannel::Seam => ("Enforce seam", "Block seam"),
        };
        row = row
            .child(
                crate::controls::action_button(
                    "paint-mode-enforce",
                    enforce_label,
                    mode == PaintMode::Enforce,
                    true,
                    palette,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.paint.mode = PaintMode::Enforce;
                    this.sync_paint(cx);
                    cx.notify();
                })),
            )
            .child(
                crate::controls::action_button(
                    "paint-mode-block",
                    block_label,
                    mode == PaintMode::Block,
                    true,
                    palette,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.paint.mode = PaintMode::Block;
                    this.sync_paint(cx);
                    cx.notify();
                })),
            )
            .child(
                crate::controls::action_button(
                    "paint-mode-erase",
                    "Erase",
                    mode == PaintMode::Erase,
                    true,
                    palette,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.paint.mode = PaintMode::Erase;
                    this.sync_paint(cx);
                    cx.notify();
                })),
            );
        if kind == PaintChannel::Support {
            let checked = self.paint.overhang_only;
            row = row.child(
                div()
                    .id("paint-overhang-only")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.paint.overhang_only = !this.paint.overhang_only;
                        this.sync_paint(cx);
                        cx.notify();
                    }))
                    .child(crate::controls::checkbox(
                        "paint-overhang-only-box",
                        checked,
                        palette,
                    ))
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text))
                            .child("Overhangs only"),
                    ),
            );
        }
        row = row.child(div().w(px(4.0))).child(
            crate::controls::action_button("paint-done", "Done", true, true, palette).on_click(
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.finish_painting(cx);
                }),
            ),
        );
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(Metrics::CONTROL_HEIGHT * 2.0 + 12.0))
            .flex()
            .justify_center()
            .child(row)
            .into_any_element()
    }

    /// Qt's `Slider.qml` at the brush bar's 130 px: 5 px track, 19 px accent knob,
    /// press and drag snapped to the 0.5 mm step.
    fn paint_brush_slider(
        &self,
        cx: &Context<Self>,
        palette: crate::theme::Palette,
    ) -> impl IntoElement {
        let width = 130.0_f32;
        let height = GAUGE_KNOB + Metrics::SPACING;
        let progress =
            ((self.paint.radius_mm - BRUSH_MIN_MM) / (BRUSH_MAX_MM - BRUSH_MIN_MM)).clamp(0.0, 1.0);
        let knob_x = GAUGE_KNOB / 2.0 + (width - GAUGE_KNOB) * progress;
        let anchor = self.paint_track.clone();
        div()
            .id("paint-brush-slider")
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    this.paint_dragging = true;
                    this.set_brush_radius_from_x(event.position.x, cx);
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                    if this.paint_dragging && event.pressed_button == Some(MouseButton::Left) {
                        cx.stop_propagation();
                        this.set_brush_radius_from_x(event.position.x, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    if this.paint_dragging {
                        this.paint_dragging = false;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(GAUGE_KNOB / 2.0))
                    .right(px(GAUGE_KNOB / 2.0))
                    .top(px((height - GAUGE_TRACK) / 2.0))
                    .h(px(GAUGE_TRACK))
                    .rounded(px(GAUGE_TRACK / 2.0))
                    .bg(crate::controls::selected_fill(palette)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(GAUGE_KNOB / 2.0))
                    .top(px((height - GAUGE_TRACK) / 2.0))
                    .w(px((width - GAUGE_KNOB) * progress))
                    .h(px(GAUGE_TRACK))
                    .rounded(px(GAUGE_TRACK / 2.0))
                    .bg(rgb(palette.primary)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(knob_x - GAUGE_KNOB / 2.0))
                    .top(px((height - GAUGE_KNOB) / 2.0))
                    .w(px(GAUGE_KNOB))
                    .h(px(GAUGE_KNOB))
                    .rounded_full()
                    .bg(rgb(palette.primary))
                    .border_2()
                    .border_color(rgb(palette.surface_high)),
            )
            .child(
                gpui::canvas(
                    move |bounds, _window, _cx| anchor.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
    }

    fn set_brush_radius_from_x(&mut self, x: gpui::Pixels, cx: &mut Context<Self>) {
        let Some(bounds) = self.paint_track.get() else {
            return;
        };
        let usable = f32::from(bounds.size.width) - GAUGE_KNOB;
        if usable <= 0.0 {
            return;
        }
        let offset = (f32::from(x - bounds.left()) - GAUGE_KNOB / 2.0).clamp(0.0, usable);
        let raw = BRUSH_MIN_MM + (offset / usable) * (BRUSH_MAX_MM - BRUSH_MIN_MM);
        let snapped = (raw / BRUSH_STEP_MM).round() * BRUSH_STEP_MM;
        let next = snapped.clamp(BRUSH_MIN_MM, BRUSH_MAX_MM);
        if next != self.paint.radius_mm {
            self.paint.radius_mm = next;
            self.sync_paint(cx);
            cx.notify();
        }
    }
}
