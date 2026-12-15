// SPDX-License-Identifier: AGPL-3.0-or-later
//! The object drawer: Qt's `ObjectListPanel`, and the only list of what is on the plate.
//!
//! Qt's Model screen has two object surfaces, not one: `components/SelectionCard.qml` (300 px,
//! bottom-left of the viewport, "what am I looking at") and this drawer — 386 px
//! (`Metrics.drawerWidth`), sliding out beside the settings panel, holding every object with its
//! visibility, its size and its position, and the four actions that act on the selection. This
//! application had the card's job done by a small floating list, which is a substitute for the
//! drawer rather than the drawer; D98 replaces it.
//!
//! Toggled from the strip's `list` button and `Ctrl+L`, as Qt does it (`main.qml:213` and 282 —
//! the component's own comment says "the rail's third entry", which its code contradicts).
//!
//! Not drawn, on purpose and recorded in D98: the volume rows (this application has no volume
//! concept), the to-the-left `T1` tool badge (a single-extruder printer never shows it), the
//! collapse-to-chip (`unfold_less` and `FloatingChip`), and the row context menu.

use super::*;
use crate::text_field::TextField;

impl Shell {
    /// Opens or shuts the drawer, and says which.
    pub fn toggle_object_list(&mut self, cx: &mut Context<Self>) {
        self.object_list_open = !self.object_list_open;
        self.renaming = None;
        cx.notify();
    }

    /// Opens or shuts it explicitly, for the control channel.
    pub fn set_object_list(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.object_list_open == open {
            return;
        }
        self.object_list_open = open;
        self.renaming = None;
        cx.notify();
    }

    /// Whether the drawer is up, for the control channel and the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn object_list_is_open(&self) -> bool {
        self.object_list_open
    }

    /// Qt's `ToolButton` as this drawer uses it: a square glyph with a hover fill, a hint and an
    /// action. The hints go through the same component the rail's do (D95).
    #[allow(clippy::too_many_arguments)]
    fn drawer_button(
        &self,
        id: &'static str,
        icon: &'static str,
        hint: &str,
        enabled: bool,
        palette: &crate::theme::Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let button = crate::controls::tool_button(
            id,
            icon,
            Metrics::CONTROL_HEIGHT,
            18.0,
            false,
            false,
            enabled,
            *palette,
        );
        crate::tooltip::attach(
            button,
            &crate::tooltip::Hint {
                id,
                text: hint,
                size: (Metrics::CONTROL_HEIGHT, Metrics::CONTROL_HEIGHT),
                place: crate::tooltip::Place::above().room_left(386.0),
            },
            palette,
            &self.tooltip,
            window,
            cx,
        )
    }

    /// The drawer, or an empty element while it is shut.
    pub(super) fn object_drawer(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        if !self.object_list_open {
            return div().into_any_element();
        }
        let document = self.document.read(cx);
        let locked = document
            .plates()
            .iter()
            .find(|plate| plate.id() == document.plate_id())
            .is_some_and(|plate| plate.locked());
        let rows: Vec<(ObjectId, String, bool, bool, String)> = document
            .objects()
            .iter()
            .map(|object| {
                let size =
                    glam::Vec3::from(object.mesh.max_mm) - glam::Vec3::from(object.mesh.min_mm);
                let at = object.placement.translation_mm;
                (
                    object.id,
                    object.name.clone(),
                    object.visible,
                    document.is_selected(object.id),
                    format!(
                        "{:.1} × {:.1} × {:.1} mm   at {:.1}, {:.1}",
                        size.x, size.y, size.z, at.x, at.y
                    ),
                )
            })
            .collect();
        let count = rows.len();
        let selected = rows.iter().filter(|(_, _, _, picked, _)| *picked).count();
        let has_selection = selected > 0;
        let selection_line = if selected > 1 {
            format!("{selected} objects selected")
        } else if selected == 1 {
            rows.iter()
                .find(|(_, _, _, picked, _)| *picked)
                .map(|(_, name, _, _, _)| name.clone())
                .unwrap_or_else(|| "no object selected".to_string())
        } else {
            "no object selected".to_string()
        };

        // Qt's geometry: the drawer hangs beside the panel — the rail's right edge when the
        // panel is on the left, which it is here — under the strip and above the footer.
        let mut drawer = div()
            .id("object-drawer")
            .absolute()
            // Beside the rail, not over it: the same edge every rail-side card uses (D199).
            .left(px(super::CARD_BESIDE_RAIL))
            .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
            .bottom(px(Metrics::FOOTER_HEIGHT + Metrics::SPACING))
            .w(px(386.0))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge));

        // The title row: "Objects", how many, then close. Qt also has a collapse-to-chip button
        // beside it; that chip and its remembered position are recorded as not built (D98).
        drawer = drawer.child(
            div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .px(px(Metrics::SPACING))
                .pt(px(Metrics::SPACING))
                .pb(px(6.0))
                .child(
                    div()
                        .text_size(px(TypeScale::SMALL))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(palette.text))
                        .child("Objects"),
                )
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .child(format!("{count}")),
                )
                .child(div().flex_1())
                // Qt reaches the object settings dialog from the row's context menu
                // (`objSettings`) and `Ctrl+Shift+P`. This application has no row menu yet (D98
                // records that), so the drawer carries a `tune` button until it does — an extra
                // door to a control Qt has, never a different control. It lives in the title row
                // rather than the footer because the selection card is painted over the footer
                // whenever something is selected, which is exactly when this button is wanted.
                // Recorded in D99.
                .child({
                    let button = self.drawer_button(
                        "objects-settings",
                        "tune",
                        "What this object prints differently (Ctrl+Shift+P)",
                        has_selection && !locked,
                        &palette,
                        window,
                        cx,
                    );
                    button.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.open_object_settings(cx);
                    }))
                })
                .child({
                    let button = self.drawer_button(
                        "objects-close",
                        "close",
                        "Hide the object list (Ctrl+L)",
                        true,
                        &palette,
                        window,
                        cx,
                    );
                    button.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.set_object_list(false, cx);
                    }))
                }),
        );
        drawer = drawer.child(div().flex_none().h(px(1.0)).bg(rgb(palette.edge)));

        // The rows.
        let mut list = div()
            .id("object-list")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .py(px(4.0))
            .overflow_y_scroll()
            .track_scroll(&self.object_list_scroll);
        if rows.is_empty() {
            list = list.child(
                div()
                    .px(px(Metrics::SPACING))
                    .py(px(6.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child("No objects on the plate"),
            );
        }
        for (id, name, visible, picked, line) in rows {
            let renaming = self
                .renaming
                .as_ref()
                .is_some_and(|(other, _)| *other == id);
            // Qt's `ObjectListPanel` row: a `selectedFill` wash and a 3 px accent bar down
            // the leading edge when picked, `hoverFill` under the pointer otherwise.
            let hover = crate::controls::hover_fill(palette);
            let mut row = div()
                .id(("object-row", id.get() as usize))
                .relative()
                .flex_none()
                .h(px(56.0))
                .pl(px(6.0))
                .pr(px(Metrics::SPACING))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .rounded(px(Metrics::RADIUS_SMALL))
                .when(picked, |row| {
                    row.bg(crate::controls::selected_fill(palette))
                })
                .when(!picked, |row| row.hover(move |style| style.bg(hover)))
                .when(picked, |row| {
                    row.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(3.0))
                            .rounded(px(1.5))
                            .bg(rgb(palette.primary)),
                    )
                });
            // The visibility toggle is the functional half of the drawer: a hidden object is
            // not drawn, not picked and not printed (D98).
            row = row.child(
                div()
                    .id(("object-eye", id.get() as usize))
                    .flex_none()
                    .w(px(Metrics::CONTROL_HEIGHT))
                    .h(px(Metrics::CONTROL_HEIGHT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .hover(move |style| style.bg(crate::controls::hover_fill(palette)))
                    .child(icons::icon(
                        if visible {
                            "visibility"
                        } else {
                            "visibility_off"
                        },
                        18.0,
                        if visible {
                            palette.text_dim
                        } else {
                            palette.text_muted
                        },
                    ))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.set_object_visible(id, !visible, cx);
                    })),
            );
            row = row.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(if renaming {
                        self.rename_field(&name, window, cx).into_any_element()
                    } else {
                        div()
                            // Qt: the name is `Type.sizeSmall`, the muted line under it
                            // `Type.sizeCaption`.
                            .text_size(px(TypeScale::SMALL))
                            .font_weight(if picked {
                                gpui::FontWeight::BOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(rgb(if picked {
                                palette.primary
                            } else if visible {
                                palette.text
                            } else {
                                palette.text_muted
                            }))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(name.clone())
                            .into_any_element()
                    })
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(line),
                    ),
            );
            // Qt: plain click replaces the selection, Ctrl or Shift adds to it. Qt extends a
            // *range* on Shift (`selectRange`); this application has no range selection yet, so
            // Shift behaves like Ctrl and `docs/FEATURES.md` says so.
            row = row.on_click(cx.listener(move |this, event: &ClickEvent, _window, cx| {
                if event.click_count() == 2 {
                    // Double-click renames, as Qt's inline `TextInput` does.
                    this.begin_rename(id, &name, cx);
                    return;
                }
                let multi = event.modifiers().secondary() || event.modifiers().shift;
                this.select_object(id, multi, cx);
            }));
            list = list.child(row);
        }
        drawer = drawer.child(div().relative().flex_1().min_h(px(0.0)).child(list).child(
            crate::controls::scrollbar("object-list-scroll", &self.object_list_scroll, palette),
        ));
        drawer = drawer.child(div().flex_none().h(px(1.0)).bg(rgb(palette.edge)));

        // The footer: what is selected, then Qt's four actions on it.
        drawer = drawer.child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .px(px(Metrics::SPACING))
                .py(px(Metrics::SPACING))
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(selection_line),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(4.0))
                        .child({
                            let button = self.drawer_button(
                                "objects-centre",
                                "filter_center_focus",
                                "Centre the selection on the bed",
                                has_selection && !locked,
                                &palette,
                                window,
                                cx,
                            );
                            button.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.centre_selection(cx);
                            }))
                        })
                        .child({
                            let button = self.drawer_button(
                                "objects-drop",
                                "vertical_align_bottom",
                                "Drop the selection onto the bed",
                                has_selection && !locked,
                                &palette,
                                window,
                                cx,
                            );
                            button.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.drop_selection(cx);
                            }))
                        })
                        .child({
                            let button = self.drawer_button(
                                "objects-duplicate",
                                "content_copy",
                                "Duplicate the selection",
                                has_selection && !locked,
                                &palette,
                                window,
                                cx,
                            );
                            button.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.duplicate_selection(cx);
                            }))
                        })
                        .child({
                            let button = self.drawer_button(
                                "objects-delete",
                                "delete",
                                "Delete the selection",
                                has_selection && !locked,
                                &palette,
                                window,
                                cx,
                            );
                            button.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.delete_selection(cx);
                            }))
                        }),
                ),
        );
        drawer.into_any_element()
    }

    /// Selects one row: a plain click replaces the selection, Ctrl or Shift adds to it, as
    /// Qt's `selectObject(id)` and `selectObject(id, true)` do.
    pub(super) fn select_object(&mut self, id: ObjectId, multi: bool, cx: &mut Context<Self>) {
        self.document.update(cx, |document, cx| {
            if multi {
                document.toggle_selected(id);
            } else {
                document.select(Some(id));
            }
            cx.notify();
        });
        cx.notify();
    }

    /// Hides or shows one object (D98). The document carries it; the viewport, the picker and
    /// the slicer all ask `visible_objects`, and HFW's own job skips a disabled object.
    pub(super) fn set_object_visible(
        &mut self,
        id: ObjectId,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        self.document.update(cx, |document, cx| {
            if document.set_visible(id, visible) {
                cx.notify();
            }
        });
        cx.notify();
    }

    /// Qt's `centreSelection`: the selection's middle goes to the bed's middle, Z untouched.
    pub(super) fn centre_selection(&mut self, cx: &mut Context<Self>) {
        let moved = self.document.update(cx, |document, cx| {
            let moved = document.centre_selection();
            if moved {
                cx.notify();
            }
            moved
        });
        self.say(
            if moved {
                "centred the selection".to_string()
            } else {
                "nothing to centre".to_string()
            },
            cx,
        );
        cx.notify();
    }

    /// Qt's `dropSelection`. This application's drop is the one it has: `place_on_bed` clamps
    /// what is off the plate back onto it, for every object, exactly as the rail's button does.
    pub(super) fn drop_selection(&mut self, cx: &mut Context<Self>) {
        let moved = self
            .viewport
            .update(cx, |viewport, cx| viewport.place_on_bed(cx));
        self.say(
            if moved {
                "put the objects back on the plate".to_string()
            } else {
                "every object already sits on the plate".to_string()
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn duplicate_selection(&mut self, cx: &mut Context<Self>) {
        let copied = self
            .viewport
            .update(cx, |viewport, cx| viewport.duplicate_selection(cx));
        self.say(
            if copied {
                "duplicated the selection".to_string()
            } else {
                "nothing is selected to duplicate".to_string()
            },
            cx,
        );
        cx.notify();
    }

    pub(super) fn delete_selection(&mut self, cx: &mut Context<Self>) {
        let deleted = self
            .viewport
            .update(cx, |viewport, cx| viewport.delete_selection(cx));
        self.say(
            if deleted {
                "deleted the selection".to_string()
            } else {
                "nothing is selected to delete".to_string()
            },
            cx,
        );
        cx.notify();
    }

    /// Starts renaming one row: the text field, Qt's inline `TextInput`.
    fn begin_rename(&mut self, id: ObjectId, name: &str, cx: &mut Context<Self>) {
        self.renaming = Some((id, TextField::starting_from(name)));
        cx.notify();
    }

    /// The row's editable name while it is being renamed. `Enter` commits, `Escape` gives up,
    /// as Qt's `Keys.onReturnPressed` / `onEscapePressed` do.
    fn rename_field(&self, name: &str, _window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let text = self
            .renaming
            .as_ref()
            .map(|(_, field)| field.text().to_owned())
            .unwrap_or_else(|| name.to_owned());
        div()
            .id("object-rename")
            .flex()
            .flex_row()
            .items_center()
            .h(px(Metrics::CONTROL_HEIGHT - 8.0))
            .px(px(4.0))
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(palette.surface_low))
            .border_1()
            .border_color(rgb(palette.primary))
            .text_size(px(TypeScale::CAPTION))
            .text_color(rgb(palette.text))
            .child(format!("{text}▏"))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _window, cx| {
                let Some((renaming, _)) = this.renaming.clone() else {
                    return;
                };
                match crate::text_field::typed(event) {
                    crate::text_field::Typed::Accept => {
                        let name = this
                            .renaming
                            .as_ref()
                            .map(|(_, field)| field.text().to_owned())
                            .unwrap_or_default();
                        this.renaming = None;
                        this.document.update(cx, |document, cx| {
                            if document.rename_object(renaming, &name) {
                                cx.notify();
                            }
                        });
                        cx.notify();
                    }
                    crate::text_field::Typed::Cancel => {
                        this.renaming = None;
                        cx.notify();
                    }
                    crate::text_field::Typed::Backspace => {
                        if let Some((_, field)) = this.renaming.as_mut() {
                            field.backspace();
                        }
                        cx.notify();
                    }
                    crate::text_field::Typed::Character(character) => {
                        if let Some((_, field)) = this.renaming.as_mut() {
                            // A name is not a number: every printable character is allowed.
                            field.push(character, |_| true);
                        }
                        cx.notify();
                    }
                    crate::text_field::Typed::Other => {}
                }
            }))
    }
}
