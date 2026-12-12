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
        // Four buttons, and the hints are Qt's own strings for the same four (main.qml:399-406).
        // The rail carries nothing else: what used to be here was a second copy of controls the
        // strip, the drawer and the camera card already draw, and two trash cans in one viewport
        // is what that looked like (D181).

        let button = |id: &'static str, name: &'static str, hint: &str, active: bool| {
            icons::rail_button(id, name, hint, active, &palette, &self.tooltip, window, cx)
                .into_any_element()
        };

        div()
            .absolute()
            .left(px(12.0))
            .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(4.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_low))
            .border_1()
            .border_color(rgb(palette.edge))
            // Qt's first group: `move`, `rotate`, `scale`, `face` (`main.qml:399-404`, icons and
            // hints copied from it). `face` is not built (D100). One armed tool at a time, and
            // pressing the armed one puts it away, as Qt's `arming = activeTool !== id` does.
            .child({
                let mut group = div().flex().flex_col().gap(px(2.0));
                for (id, icon, hint, tool) in [
                    ("rail-move", "open_with", TRANSFORM_HINTS[0], Tool::Move),
                    (
                        "rail-rotate",
                        "rotate_right",
                        TRANSFORM_HINTS[1],
                        Tool::Rotate,
                    ),
                    (
                        "rail-scale",
                        "open_in_full",
                        TRANSFORM_HINTS[2],
                        Tool::Scale,
                    ),
                    // Qt's icon for the tool is `layers` (`main.qml:405`).
                    ("rail-face", "layers", TRANSFORM_HINTS[3], Tool::Face),
                    // Qt' + chr(39) + 's second group is `cut, measure` (`main.qml:407-410`), and both are
                    // here: the cut takes a Z plane, the ruler two clicks.
                    ("rail-cut", "content_cut", TRANSFORM_HINTS[5], Tool::Cut),
                    // can drive, and Qt's own icon for it is `straighten` (`main.qml:407-410`).
                    (
                        "rail-measure",
                        "straighten",
                        TRANSFORM_HINTS[4],
                        Tool::Measure,
                    ),
                ] {
                    let armed = self.tool == tool;
                    group = group.child(
                        div()
                            .id(id)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.arm_tool(tool, cx);
                            }))
                            .child(button(id, icon, hint, armed)),
                    );
                }
                group
            })
            // Qt' + chr(39) + 's third group is `text, fuzzy`; fuzzy is a door into the settings page
            // rather than a tool with a card, so it is not in the armed-tool table (D199).
            .child(div().w_full().h(px(1.0)).bg(rgb(palette.edge)))
            .child(
                div()
                    .id("rail-text")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.open_text_dialog(cx);
                    }))
                    .child(button(
                        "rail-text",
                        "title",
                        "Text — a line of glyphs as an object",
                        false,
                    )),
            )
            .child(
                div()
                    .id("rail-fuzzy")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.open_fuzzy_skin(cx);
                    }))
                    .child(button(
                        "rail-fuzzy",
                        "grain",
                        "Fuzzy skin — its settings live in the settings page",
                        false,
                    )),
            )
        // Nothing else lives here. Qt's rail is its tool groups and only those,
        // (main.qml:399-427, 432-458): the four transforms this application has built.
        // Everything the rail used to carry as well had a Qt home of its own, and drawing
        // it twice is what put two trash cans beside each other (D181): drop, duplicate
        // and delete are the object drawer's footer row (main.qml:1585), centre is
        // there too, arrange and auto-orient are the strip's action buttons
        // (ViewportToolbar.qml:207-222), fit is the camera card (Viewport.qml:1440-1449)
        // and Preview is a place the header already takes you (D55).
    }
}
