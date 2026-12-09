// SPDX-License-Identifier: AGPL-3.0-or-later
//! The rail of tools down the left of the viewport.

use super::*;

/// Qt's three transform tools, verbatim from `main.qml:399-404`. A `&'static` table rather than
/// three copies beside the loop, so the rail's list and the card's `Tool` cannot drift apart.
const TRANSFORM_HINTS: [&str; 4] = [
    "Move — drag the model on the bed, or centre it at X/Y",
    "Rotate about X/Y/Z in degrees",
    "Scale uniformly",
    // Qt's own hint for the fourth tool of the group (`main.qml:405`).
    "Lay on face — click a face to put it flat on the bed",
];

impl Shell {
    /// The tools, as a column down the left edge of the viewport.
    ///
    /// The Qt application keeps fourteen tools here and none of them in the strip; this
    /// version draws the ones that work against the engine and the document today, because
    /// a button that does nothing is not a roadmap. Groups are separated the same way, and
    /// every button says what it did in the toast below it.
    pub(super) fn tool_rail(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let has_objects = !self.document.read(cx).objects().is_empty();
        let has_preview = self.preview.read(cx).toolpath().is_some();
        let showing = self.preview.read(cx).show();
        // Qt's own hint for each control, with the shortcut read out of the key table rather than
        // copied from Qt's string (D95). `Fit plate` and the toolpath toggle are Qt's camera-card
        // and Space hints, on the rail's buttons for the same two actions.
        let fit_hint = keymap::hint("Fit plate", Action::Frame);
        let preview_hint = keymap::hint("Show or hide the toolpath", Action::Preview);

        let button = |id: &'static str, name: &'static str, hint: &str, active: bool| {
            icons::rail_button(id, name, hint, active, &palette, &self.tooltip, window, cx)
                .into_any_element()
        };
        let divider = || div().h(px(1.0)).mx(px(9.0)).bg(rgb(palette.edge));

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
            .child(divider())
            .child(
                div()
                    .id("rail-bed")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let moved = this
                            .viewport
                            .update(cx, |viewport, cx| viewport.place_on_bed(cx));
                        this.notice = Some(if moved {
                            "put every object back on the plate".to_string()
                        } else {
                            "every object already sits on the plate".to_string()
                        });
                        cx.notify();
                    }))
                    .child(button(
                        "rail-bed",
                        "vertical_align_bottom",
                        "Drop the object onto the bed",
                        false,
                    )),
            )
            .when(has_objects, |rail| {
                // Qt's rail: `autorenew`, "Auto-orient the selection: lowest, least-supported
                // pose" (`Ctrl+R`). The search is nextlayer-core's `orient` module; a part
                // already in its best pose is left alone, so a press never adds an undo step
                // that appears to do nothing.
                rail.child(
                    div()
                        .id("rail-orient")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            let oriented = this.document.update(cx, |document, cx| {
                                let changed = document.auto_orient_selected();
                                cx.notify();
                                changed
                            });
                            this.notice = Some(if oriented {
                                "auto-oriented the selection".to_string()
                            } else {
                                "nothing to orient".to_string()
                            });
                            cx.notify();
                        }))
                        .child(button(
                            "rail-orient",
                            "autorenew",
                            "Auto-orient the selection: lowest, least-supported pose",
                            false,
                        )),
                )
            })
            .when(has_objects, |rail| {
                // Qt's rail tool is the same idea: lay the plate out so nothing overlaps.
                rail.child(
                    div()
                        .id("rail-arrange")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            let moved = this.document.update(cx, |document, cx| {
                                let moved = document.arrange_all();
                                cx.notify();
                                moved
                            });
                            this.notice = Some(if moved == 0 {
                                "one object: nothing to arrange".to_string()
                            } else {
                                format!("arranged {moved} objects")
                            });
                            cx.notify();
                        }))
                        .child(button(
                            "rail-arrange",
                            "grid_view",
                            "Arrange the plate with the engine's own packer",
                            false,
                        )),
                )
            })
            .child(
                div()
                    .id("rail-copy")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let copied = this
                            .viewport
                            .update(cx, |viewport, cx| viewport.duplicate_selection(cx));
                        this.notice = Some(if copied {
                            "duplicated the selection".to_string()
                        } else {
                            "nothing is selected to duplicate".to_string()
                        });
                        cx.notify();
                    }))
                    .child(button(
                        "rail-copy",
                        "content_copy",
                        "Duplicate the selected object",
                        false,
                    )),
            )
            .child(
                div()
                    .id("rail-delete")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let deleted = this
                            .viewport
                            .update(cx, |viewport, cx| viewport.delete_selection(cx));
                        this.notice = Some(if deleted {
                            "deleted the selection".to_string()
                        } else {
                            "nothing is selected to delete".to_string()
                        });
                        cx.notify();
                    }))
                    .child(button(
                        "rail-delete",
                        "delete",
                        "Delete the selected object",
                        false,
                    )),
            )
            .when(has_objects, |rail| rail.child(divider()))
            .when(has_objects, |rail| {
                rail.child(
                    div()
                        .id("rail-fit")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.viewport.update(cx, |viewport, cx| {
                                viewport.frame_all(cx);
                            });
                            this.notice = Some("framed the plate".to_string());
                            cx.notify();
                        }))
                        .child(button("rail-fit", "center_focus_strong", &fit_hint, false)),
                )
            })
            .when(has_preview, |rail| {
                rail.child(divider()).child(
                    div()
                        .id("rail-preview")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.viewport.update(cx, |viewport, cx| {
                                viewport.toggle_preview(cx);
                            });
                            cx.notify();
                        }))
                        .child(button("rail-preview", "layers", &preview_hint, showing)),
                )
            })
    }
}
