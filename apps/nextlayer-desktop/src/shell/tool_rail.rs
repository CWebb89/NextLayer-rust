// SPDX-License-Identifier: AGPL-3.0-or-later
//! The rail of tools down the left of the viewport.

use super::*;

/// Qt's three transform tools, verbatim from `main.qml:399-404`. A `&'static` table rather than
/// three copies beside the loop, so the rail's list and the card's `Tool` cannot drift apart.
const TRANSFORM_HINTS: [&str; 6] = [
    "Move — drag the model on the bed, or centre it at X/Y",
    "Rotate about X/Y/Z in degrees",
    "Scale uniformly",
    // Qt's own hint for the fourth tool of the group (`main.qml:405`).
    "Lay on face — click a face to put it flat on the bed",
    "Measure — click two points, on the model or on the bed",
    // Qt's own hint for the tool (`main.qml:407`).
    "Cut the object at a Z plane",
];

impl Shell {
    /// Qt's `fuzzy` rail tool: not a card of its own, a door into the setting.
    ///
    /// Qt opens the settings panel on `Process › Walls & Perimeters` and says so in the status
    /// line (`main.qml:1017-1022`). The row is HFW's (`fuzzy_skin`, with its thickness and its
    /// point distance beside it), so this finds the row, opens the page it lives on, and says
    /// which page that is - rather than drawing a second copy of a setting the panel already
    /// has (D199).
    pub(super) fn open_fuzzy_skin(&mut self, cx: &mut Context<Self>) {
        let Some(row) = nextlayer_hfw::settings::row("fuzzy_skin") else {
            self.say(
                "fuzzy skin is not in this engine's settings".to_string(),
                cx,
            );
            return;
        };
        let (location, category) = (row.location.clone(), row.category.clone());
        self.settings_open = true;
        self.settings
            .update(cx, |page, cx| page.show_location(&location, cx));
        let said = format!("fuzzy skin lives in {location} › {category}");
        self.say(said, cx);
        cx.notify();
    }
}

impl Shell {
    /// The tools, as a column down the left edge of the viewport.
    ///
    /// The Qt application keeps fourteen tools here and none of them in the strip; this
    /// version draws the ones that work against the engine and the document today, because
    /// a button that does nothing is not a roadmap. Groups are separated the same way, and
    /// every button says what it did in the toast below it.
    pub(super) fn tool_rail(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let button = |id: &'static str, name: &'static str, hint: &str, active: bool| {
            icons::rail_button(id, name, hint, active, &palette, &self.tooltip, window, cx)
        };
        let rule = || {
            div()
                .flex_none()
                .w(px(Metrics::ROW_HEIGHT - Metrics::SPACING))
                .h(px(1.0))
                .bg(rgb(palette.edge))
        };
        div()
            .absolute()
            .left(px(12.0))
            .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(0.0))
            .p(px(6.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            // Qt's `ToolRail`: `surfaceContainer` at 92 %, radius medium, an `edge` outline.
            .bg(crate::controls::alpha(palette.surface_container, 0.92))
            .border_1()
            .border_color(rgb(palette.edge))
            // Qt's first group: `move, rotate, scale, face` (`main.qml:399-404`, icons and
            // hints copied from it). One armed tool at a time, and pressing the armed one puts
            // it away, as Qt's `arming = activeTool !== id` does.
            .child(
                button(
                    "rail-move",
                    "open_with",
                    TRANSFORM_HINTS[0],
                    self.tool == Tool::Move,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.arm_tool(Tool::Move, cx);
                })),
            )
            .child(
                button(
                    "rail-rotate",
                    "rotate_right",
                    TRANSFORM_HINTS[1],
                    self.tool == Tool::Rotate,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.arm_tool(Tool::Rotate, cx);
                })),
            )
            .child(
                button(
                    "rail-scale",
                    "open_in_full",
                    TRANSFORM_HINTS[2],
                    self.tool == Tool::Scale,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.arm_tool(Tool::Scale, cx);
                })),
            )
            .child(
                button(
                    "rail-face",
                    "layers",
                    TRANSFORM_HINTS[3],
                    self.tool == Tool::Face,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.arm_tool(Tool::Face, cx);
                })),
            )
            .child(rule())
            // Qt's second group is `cut, measure` (`main.qml:407-410`).
            .child(
                button(
                    "rail-cut",
                    "content_cut",
                    TRANSFORM_HINTS[5],
                    self.tool == Tool::Cut,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.arm_tool(Tool::Cut, cx);
                })),
            )
            .child(
                button(
                    "rail-measure",
                    "straighten",
                    TRANSFORM_HINTS[4],
                    self.tool == Tool::Measure,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.arm_tool(Tool::Measure, cx);
                })),
            )
            .child(rule())
            // Qt's third group is `text, fuzzy`; fuzzy is a door into the settings page
            // rather than a tool with a card, so it is not in the armed-tool table (D199).
            .child(
                button(
                    "rail-text",
                    "text_fields",
                    "Text — a line of glyphs as an object",
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.open_text_dialog(cx);
                })),
            )
            .child(
                button(
                    "rail-fuzzy",
                    "grain",
                    "Fuzzy skin — its settings live in the settings page",
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.open_fuzzy_skin(cx);
                })),
            )
            .child(rule())
            // Qt's fourth group is `support, seam, colour` (`main.qml:413-419`). Colour
            // painting waits on HFW's per-triangle tool channel (HR-7, D221), so only the two
            // channels the engine carries are drawn.
            .child(
                button(
                    "rail-support",
                    "brush",
                    "Support painting — brush facets as an enforcer or a blocker",
                    self.tool == Tool::Support,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.arm_tool(Tool::Support, cx);
                })),
            )
            .child(
                button(
                    "rail-seam",
                    "gesture",
                    "Seam painting — brush where the seam should run",
                    self.tool == Tool::Seam,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.arm_tool(Tool::Seam, cx);
                })),
            )
            .child(rule())
            // Qt's fifth group is `layers, calibrate`. Variable layer height opens the object
            // panel on its layer-height page, which is what Qt's `runTool("layers")` does (D99,
            // D221); calibration is the separate ordered item and has no button yet.
            .child(
                button(
                    "rail-layers",
                    "height",
                    "Variable layer height — a layer height band on this object",
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    if this.document.read(cx).selection().is_none() {
                        this.say("select an object first".to_string(), cx);
                    } else {
                        this.open_object_layer_heights(cx);
                    }
                    cx.notify();
                })),
            )
    }
}
