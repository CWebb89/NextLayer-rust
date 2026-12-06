// SPDX-License-Identifier: AGPL-3.0-or-later
//! The strip over the viewport: the plate selector and the buttons on it.

use super::*;

/// One row of the plate list.
///
/// Qt's `plateListEntries` is one row per plate (its name, `active` while it is the one you
/// are on, `locked` once locks exist) and then `Plate options…` under a rule. No object counts:
/// the list is for choosing a plate, and Qt does not turn it into a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlateListRow {
    /// The plate this row switches to; `None` for the options row.
    pub(super) plate: Option<PlateId>,
    pub(super) label: String,
    pub(super) hint: &'static str,
    /// The plate the window is working on, drawn with a tick.
    pub(super) active: bool,
    /// A rule above this row: Qt puts one before `Plate options…`.
    pub(super) separator: bool,
}

/// The rows the plate selector opens, built from the document so the list cannot disagree
/// with what the window is working on.
pub(super) fn plate_list_rows(document: &Document) -> Vec<PlateListRow> {
    let active = document.plate_id();
    let mut rows: Vec<PlateListRow> = document
        .plates()
        .iter()
        .map(|plate| PlateListRow {
            plate: Some(plate.id()),
            label: plate.name().to_owned(),
            // `locked` before `active`: a read-only plate is the fact that changes what a
            // click does, and the hint is one elided line (D81).
            hint: if plate.locked() {
                "locked"
            } else if plate.id() == active {
                "active"
            } else {
                ""
            },
            active: plate.id() == active,
            separator: false,
        })
        .collect();
    rows.push(PlateListRow {
        plate: None,
        label: "Plate options…".to_owned(),
        hint: "",
        active: false,
        separator: true,
    });
    rows
}

impl Shell {
    /// The strip across the viewport's top: the plate's name on the left, the slice and export
    /// actions on the right.
    ///
    /// The Qt application's `ViewportToolbar` is one row in a rounded panel —
    /// `Metrics.rowHeight + Metrics.md * 2` tall (56 px), `surfaceContainer` at 94 % alpha — with
    /// the plate selector at the left in the accent colour, a divider, the object actions, and
    /// `Slice plate` / `Export G-code` split pills at the right. This is that strip with the
    /// actions this application has: one plate, so the selector names it; add/clone/delete are
    /// the document's object actions, which is what those icons do in a one-plate session.
    pub(super) fn plate_toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let slice = self.slice.read(cx);
        let running = slice.is_running();
        let can_slice = !self.document.read(cx).objects().is_empty() && !running;
        let can_save = slice.result().is_some();
        let has_objects = !self.document.read(cx).objects().is_empty();

        let icon_button = |id: &'static str, name: &'static str, enabled: bool| {
            div()
                .id(id)
                .flex_none()
                .w(px(Metrics::ROW_HEIGHT))
                .h(px(Metrics::ROW_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(Metrics::RADIUS_SMALL))
                .when(enabled, |button| {
                    button
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(palette.surface_high)))
                })
                .child(icons::icon(
                    name,
                    18.0,
                    if enabled {
                        palette.text_dim
                    } else {
                        palette.text_muted
                    },
                ))
        };

        div()
            .absolute()
            .left(px(Metrics::SPACING))
            .right(px(Metrics::SPACING))
            .top(px(Metrics::SPACING))
            .h(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 2.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(Metrics::SPACING))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            // Plate name, in the accent colour and bold, as the Qt selector draws it.
            .child({
                let report = self.plate_anchor_menu.clone();
                let plate_name = self.document.read(cx).plate_name().to_owned();
                div()
                    .id("plate-selector")
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(10.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(if self.split_menu == Some(SplitMenu::Plate) {
                        palette.surface_container
                    } else {
                        palette.surface_high
                    }))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.primary))
                    .cursor_pointer()
                    .child(format!("{}  ▾", plate_name))
                    .child(
                        gpui::canvas(
                            move |bounds, _window, _cx| report.set(Some(bounds)),
                            |_bounds, _prepared, _window, _cx| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.file_menu = false;
                        this.split_menu = chevron_pressed(this.split_menu, SplitMenu::Plate);
                        cx.notify();
                    }))
            })
            .child(
                div()
                    .flex_none()
                    .w(px(1.0))
                    .h(px(24.0))
                    .bg(rgb(palette.edge)),
            )
            .child(
                div()
                    .id("plate-add")
                    // Qt's plus in the plate cluster is "Add a build plate", not "open a
                    // file": opening a model is File ▸ Open, and it stays there.
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.add_plate(cx);
                    }))
                    .child(icon_button("plate-add", "add", true)),
            )
            // Qt's strip carries the object list's own toggle: `icon: "list"`,
            // `hint: "Show the objects on this plate (Ctrl+L)"`, `enabled: hasModel`, and it
            // comes first among the object actions (`main.qml:213`, and the reference frame
            // `/tmp/qt-model.png` from the spec's `--smoke --shot`). D98.
            .child(
                div()
                    .id("plate-objects")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.toggle_object_list(cx);
                    }))
                    .child(icon_button("plate-objects", "list", has_objects)),
            )
            .child(
                div()
                    .id("plate-duplicate")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.viewport.update(cx, |viewport, cx| {
                            viewport.duplicate_selection(cx);
                        });
                    }))
                    .child(icon_button("plate-duplicate", "content_copy", has_objects)),
            )
            .child(
                div()
                    .id("plate-delete")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.viewport.update(cx, |viewport, cx| {
                            viewport.delete_selection(cx);
                        });
                    }))
                    .child(icon_button("plate-delete", "delete", has_objects)),
            )
            .child(div().flex_1())
            // `Slice plate ▾`: the action on the left, the chevron on the right, one pill.
            // The chevron used to be part of the button and opened nothing, which is the
            // worst kind of control: it draws an affordance and then does not have one.
            .child(
                div()
                    .flex_none()
                    .h(px(Metrics::ROW_HEIGHT))
                    .flex()
                    .flex_row()
                    .items_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(palette.primary))
                    .opacity(if can_slice { 1.0 } else { 0.5 })
                    .child(
                        div()
                            .id("plate-slice-main")
                            .when(can_slice, |area| {
                                area.cursor_pointer().on_click(cx.listener(
                                    |this, _: &ClickEvent, _window, cx| {
                                        this.slice.update(cx, |slice, cx| slice.start(cx));
                                    },
                                ))
                            })
                            .text_color(rgb(palette.on_primary))
                            .child(self.split_half(
                                "plate-slice",
                                if running { "Slicing…" } else { "Slice plate" },
                                can_slice,
                                None,
                                palette.on_primary,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(18.0))
                            .bg(rgb(palette.on_primary))
                            .opacity(0.35),
                    )
                    .child(
                        div()
                            .id("plate-slice-menu")
                            .text_color(rgb(palette.on_primary))
                            .child(self.split_half(
                                "plate-slice-chevron",
                                "▾",
                                can_slice,
                                Some(SplitMenu::Slice),
                                palette.on_primary,
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(Metrics::ROW_HEIGHT))
                    .flex()
                    .flex_row()
                    .items_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(palette.surface_high))
                    .border_1()
                    .border_color(rgb(palette.edge))
                    .child(
                        div()
                            .id("plate-export-main")
                            .when(can_save, |area| {
                                area.cursor_pointer().on_click(cx.listener(
                                    |this, _: &ClickEvent, window, cx| {
                                        this.slice.update(cx, |slice, cx| {
                                            slice.save_gcode_dialog(window, cx)
                                        });
                                    },
                                ))
                            })
                            .child(self.split_half(
                                "plate-export",
                                "Export G-code",
                                can_save,
                                None,
                                if can_save {
                                    palette.text
                                } else {
                                    palette.text_muted
                                },
                                cx,
                            )),
                    )
                    .child(div().w(px(1.0)).h(px(18.0)).bg(rgb(palette.edge)))
                    .child(self.split_half(
                        "plate-export-chevron",
                        "▾",
                        can_save,
                        Some(SplitMenu::Export),
                        if can_save {
                            palette.text
                        } else {
                            palette.text_muted
                        },
                        cx,
                    )),
            )
    }
}

impl Shell {
    /// Runs one of the buttons lying on a plate (D83).
    ///
    /// Qt's own actions are scoped to the plate they are drawn on; this switches to that plate
    /// first, because everything a plate action means in this application — what the transform
    /// panel edits, what the preview shows, what the selector reads — is about the active
    /// plate. The switch is visible, which is the point: the person sees which plate answered.
    pub fn plate_action(&mut self, plate: PlateId, action: PlateAction, cx: &mut Context<Self>) {
        use crate::viewport_view::PlateAction;
        let known = self.document.read(cx).plate(plate).is_some();
        if !known {
            return;
        }
        if !matches!(
            action,
            PlateAction::Lock | PlateAction::Delete | PlateAction::Add | PlateAction::Menu
        ) {
            self.select_plate(plate, cx);
        }
        match action {
            PlateAction::Delete => {
                let removed = self.document.update(cx, |document, cx| {
                    let removed = document.remove_plate(plate);
                    if removed {
                        cx.notify();
                    }
                    removed
                });
                if removed {
                    let now = self.document.read(cx).plate_id();
                    self.select_plate(now, cx);
                    self.notice = Some("deleted the plate".to_string());
                } else {
                    self.notice = Some(
                        "cannot delete: the plate is locked or it is the last one".to_string(),
                    );
                }
            }
            PlateAction::Orient => {
                let oriented = self.document.update(cx, |document, cx| {
                    let selected = document.selection();
                    let oriented = match selected {
                        Some(id) => document.auto_orient(id),
                        None => document.auto_orient_selected(),
                    };
                    if oriented {
                        cx.notify();
                    }
                    oriented
                });
                self.notice = Some(if oriented {
                    "auto-oriented the plate".to_string()
                } else {
                    "nothing to orient: select an object first".to_string()
                });
            }
            PlateAction::Arrange => {
                let moved = self.document.update(cx, |document, cx| {
                    let moved = document.arrange_all();
                    if moved > 0 {
                        cx.notify();
                    }
                    moved
                });
                self.notice = Some(if moved > 0 {
                    format!("arranged {moved} objects")
                } else {
                    "nothing to arrange".to_string()
                });
            }
            PlateAction::Lock => {
                let locked = self.document.read(cx).plate_locked(plate);
                let changed = self.document.update(cx, |document, cx| {
                    let changed = document.set_plate_locked(plate, !locked);
                    if changed {
                        cx.notify();
                    }
                    changed
                });
                if changed {
                    self.notice = Some(if locked {
                        "plate unlocked".to_string()
                    } else {
                        "plate locked: it is read-only now".to_string()
                    });
                }
            }
            PlateAction::Menu => {
                self.select_plate(plate, cx);
                self.split_menu = Some(SplitMenu::Plate);
                let anchor = self.plate_anchor_menu.clone();
                cx.notify();
                let _ = anchor;
            }
            PlateAction::Add => {
                self.add_plate(cx);
            }
        }
        cx.notify();
    }
}

impl Shell {
    /// Opens the rename prompt on the active plate, pre-filled with its name.
    pub fn open_rename_prompt(&mut self, cx: &mut Context<Self>) {
        let (plate, name) = {
            let document = self.document.read(cx);
            (document.plate_id(), document.plate_name().to_owned())
        };
        self.name_prompt.update(cx, |prompt, _| {
            prompt.open(plate, "Rename plate", &name, "Rename");
        });
        self.name_prompt_open = true;
        self.name_prompt_needs_focus = true;
        cx.notify();
    }
}

impl Shell {
    /// Switches the plate the window is working on, and clears the preview.
    ///
    /// The toolpath on screen describes one plate's objects. Leaving it drawn while another
    /// plate is active is a picture of the wrong plate, and the slice panel's result goes
    /// stale on its own because the document's revision moves.
    pub fn select_plate(&mut self, id: PlateId, cx: &mut Context<Self>) -> bool {
        let switched = self.document.update(cx, |document, cx| {
            let switched = document.set_active_plate(id);
            if switched {
                cx.notify();
            }
            switched
        });
        if switched {
            // A batch that sliced this plate has a toolpath for it: show that instead of
            // clearing the viewport, which is what an unsliced plate gets (D79).
            let adopted = self.slice.update(cx, |slice, cx| slice.adopt_plate(id, cx));
            if !adopted {
                self.preview.update(cx, |preview, cx| {
                    preview.clear();
                    cx.notify();
                });
            }
            cx.notify();
        }
        switched
    }
}

impl Shell {
    /// Adds an empty plate and switches to it, as Qt's `addPlate()` does.
    pub fn add_plate(&mut self, cx: &mut Context<Self>) -> PlateId {
        let id = self.document.update(cx, |document, cx| {
            let id = document.add_plate();
            cx.notify();
            id
        });
        self.select_plate(id, cx);
        self.notice = Some(format!(
            "added plate {}",
            self.document.read(cx).active_plate_index() + 1
        ));
        cx.notify();
        id
    }
}
