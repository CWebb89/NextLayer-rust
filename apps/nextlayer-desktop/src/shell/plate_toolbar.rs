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

#[allow(clippy::too_many_arguments)]
fn toolbar_button<T: 'static>(
    id: &'static str,
    name: &'static str,
    enabled: bool,
    active: bool,
    danger: bool,
    hint: &'static str,
    palette: crate::theme::Palette,
    tip: &crate::tooltip::Tooltip,
    window: &Window,
    cx: &Context<T>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let button = crate::controls::tool_button(
        id,
        name,
        Metrics::ROW_HEIGHT,
        18.0,
        active,
        danger,
        enabled,
        palette,
    )
    .when(enabled, |button| button.on_click(on_click));
    crate::tooltip::attach(
        button,
        &crate::tooltip::Hint {
            id,
            text: hint,
            size: (Metrics::ROW_HEIGHT, Metrics::ROW_HEIGHT),
            place: crate::tooltip::Place::above(),
        },
        &palette,
        tip,
        window,
        cx,
    )
    .into_any_element()
}

impl Shell {
    /// The strip across the viewport's top: Qt's `ViewportToolbar`, in Qt's own order (D142).
    ///
    /// Qt's row is the plate cluster (selector, add, clone, lock, delete, menu), a divider, then
    /// the ten object actions — open, undo, redo, objects, delete, duplicate, centre, drop,
    /// arrange, orient — then `Slice plate ▾` and `Export G-code ▾` at the right
    /// (`ViewportToolbar.qml`, and `main.qml:206-229` for the action list). This strip had five
    /// of those and drew duplicate before delete, so the two bars did not line up: the counts and
    /// the order below are measured off the reference frame.
    ///
    /// Qt's `add_box` ("Add a shape or modifier volume") is not drawn: this application has no
    /// primitive shapes and no modifier volumes, and a button that cannot do its job is worse
    /// than a button that is not there.
    pub(super) fn plate_toolbar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        use crate::viewport_view::PlateAction;
        let palette = Theme::current(cx).palette;
        let slice = self.slice.read(cx);
        let running = slice.is_running();
        let can_save = slice.result().is_some();
        let (has_objects, plate, plates, locked, can_undo, can_redo, plate_name, has_selection) = {
            let document = self.document.read(cx);
            (
                !document.objects().is_empty(),
                document.plate_id(),
                document.plates().len(),
                document.plate_locked(document.plate_id()),
                document.undo_depth() > 0,
                document.redo_depth() > 0,
                document.plate_name().to_owned(),
                document.selection().is_some(),
            )
        };
        let can_slice = has_objects && !running;

        // Qt hangs a `hint` on every button of this strip (`ToolButton`), and the strip is
        // icon-only: a glyph with no hint is a glyph a person has to guess at (D95).
        let divider = || {
            div()
                .flex_none()
                .w(px(1.0))
                .h(px(20.0))
                .bg(crate::controls::separator(palette))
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
            .gap(px(2.0))
            .px(px(6.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            // Qt: `surfaceContainer` at 94 % with a 1 px `edge` outline.
            .bg(crate::controls::alpha(palette.surface_container, 0.94))
            .border_1()
            .border_color(rgb(palette.edge))
            // The plate selector: the name in the accent colour and bold on a `selectedFill`
            // wash, the lock glyph in front of it while the plate is read-only, as Qt's
            // `plateSelector` draws it.
            .child({
                let report = self.plate_anchor_menu.clone();
                div()
                    .id("plate-selector")
                    .flex_none()
                    .relative()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(8.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(crate::controls::selected_fill(palette))
                    .hover(move |style| style.bg(crate::controls::hover_fill(palette)))
                    .text_size(px(TypeScale::CAPTION))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(palette.primary))
                    .cursor_pointer()
                    .when(locked, |selector| {
                        selector.child(icons::icon("lock", 14.0, palette.primary))
                    })
                    .child(format!("{plate_name}  ▾"))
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
            .child(toolbar_button(
                "plate-add",
                "add",
                true,
                false,
                false,
                "Add a build plate",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.add_plate(cx);
                }),
            ))
            .child(toolbar_button(
                "plate-clone",
                "content_copy",
                true,
                false,
                false,
                "Clone this plate with everything on it",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let active = this.document.read(cx).plate_id();
                    let copied = this.document.update(cx, |document, cx| {
                        let copied = document.duplicate_plate(active);
                        if copied.is_some() {
                            cx.notify();
                        }
                        copied
                    });
                    if let Some(id) = copied {
                        this.select_plate(id, cx);
                    }
                    cx.notify();
                }),
            ))
            .child(toolbar_button(
                "plate-lock",
                if locked { "lock" } else { "lock_open" },
                true,
                locked,
                false,
                if locked {
                    "Unlock this plate"
                } else {
                    "Lock this plate so nothing can be changed on it"
                },
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let changed = this.document.update(cx, |document, cx| {
                        let changed = document.set_plate_locked(plate, !locked);
                        if changed {
                            cx.notify();
                        }
                        changed
                    });
                    if changed {
                        this.say(
                            if locked {
                                "plate unlocked".to_string()
                            } else {
                                "plate locked: it is read-only now".to_string()
                            },
                            cx,
                        );
                    }
                    cx.notify();
                }),
            ))
            .child(toolbar_button(
                "plate-delete-plate",
                "delete",
                plates > 1,
                false,
                false,
                "Delete this plate",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.plate_action(plate, PlateAction::Delete, cx);
                }),
            ))
            .child(toolbar_button(
                "plate-menu",
                "more_vert",
                true,
                self.split_menu == Some(SplitMenu::Plate),
                false,
                "Plate settings: rename, duplicate, lock, clear",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.split_menu = Some(SplitMenu::Plate);
                    cx.notify();
                }),
            ))
            .child(divider())
            // The object actions, in Qt's order (`main.qml:206-229`).
            .child(toolbar_button(
                "bar-open",
                "folder_open",
                true,
                false,
                false,
                "Add a model to this plate (Ctrl+O)",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.open_file_dialog(window, cx);
                }),
            ))
            .child(toolbar_button(
                "bar-undo",
                "undo",
                can_undo,
                false,
                false,
                "Undo the last change (Ctrl+Z)",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.document.update(cx, |document, cx| {
                        if document.undo() {
                            cx.notify();
                        }
                    });
                    cx.notify();
                }),
            ))
            .child(toolbar_button(
                "bar-redo",
                "redo",
                can_redo,
                false,
                false,
                "Redo the last undone change (Ctrl+Shift+Z)",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.document.update(cx, |document, cx| {
                        if document.redo() {
                            cx.notify();
                        }
                    });
                    cx.notify();
                }),
            ))
            .child(toolbar_button(
                "plate-objects",
                "list",
                has_objects,
                self.object_list_open,
                false,
                "Show the objects on this plate (Ctrl+L)",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.toggle_object_list(cx);
                }),
            ))
            .child(toolbar_button(
                "bar-delete",
                "delete",
                has_objects,
                false,
                true,
                "Delete the selected object",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.viewport.update(cx, |viewport, cx| {
                        viewport.delete_selection(cx);
                    });
                }),
            ))
            .child(toolbar_button(
                "bar-duplicate",
                "content_copy",
                has_objects,
                false,
                false,
                "Duplicate the selected object",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.viewport.update(cx, |viewport, cx| {
                        viewport.duplicate_selection(cx);
                    });
                }),
            ))
            .child(toolbar_button(
                "bar-centre",
                "filter_center_focus",
                has_objects,
                false,
                false,
                "Centre the object on the bed",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.document.update(cx, |document, cx| {
                        if document.centre_selection() {
                            cx.notify();
                        }
                    });
                    cx.notify();
                }),
            ))
            .child(toolbar_button(
                "bar-drop",
                "vertical_align_bottom",
                has_selection,
                false,
                false,
                "Drop the object onto the bed",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let dropped = this.document.update(cx, |document, cx| {
                        let Some(id) = document.selection() else {
                            return false;
                        };
                        let dropped = document.place_on_bed(id);
                        if dropped {
                            cx.notify();
                        }
                        dropped
                    });
                    this.say(
                        if dropped {
                            "dropped onto the bed".to_string()
                        } else {
                            "nothing selected to drop".to_string()
                        },
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .child(toolbar_button(
                "bar-arrange",
                "grid_view",
                has_objects,
                false,
                false,
                "Arrange the plate with the engine's own packer",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let moved = this.document.update(cx, |document, cx| {
                        let moved = document.arrange_all();
                        if moved > 0 {
                            cx.notify();
                        }
                        moved
                    });
                    this.say(
                        if moved > 0 {
                            format!("arranged {moved} objects")
                        } else {
                            "nothing to arrange".to_string()
                        },
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .child(toolbar_button(
                "bar-orient",
                "autorenew",
                has_objects,
                false,
                false,
                "Auto-orient the selection: lowest, least-supported pose",
                palette,
                &self.tooltip,
                window,
                cx,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let oriented = this.document.update(cx, |document, cx| {
                        let oriented = document.auto_orient_selected();
                        if oriented {
                            cx.notify();
                        }
                        oriented
                    });
                    this.say(
                        if oriented {
                            "auto-oriented the selection".to_string()
                        } else {
                            "nothing to orient: select an object first".to_string()
                        },
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .child(div().flex_1())
            // `Slice plate ▾`: the action on the left, the chevron on the right, one pill with
            // the accent wash, accent border and accent ink - Qt's `SplitButton primary: true`.
            .child(crate::controls::split_button(
                "plate-slice-pill",
                if running { "Slicing…" } else { "Slice plate" },
                true,
                can_slice,
                palette,
                self.slice_anchor_menu.clone(),
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.slice.update(cx, |slice, cx| slice.start(cx));
                }),
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.split_menu = chevron_pressed(this.split_menu, SplitMenu::Slice);
                    cx.notify();
                }),
            ))
            // `Export G-code ▾`: the same split pill, plain: transparent with an `edge` outline.
            .child(crate::controls::split_button(
                "plate-export-pill",
                "Export G-code",
                false,
                can_save,
                palette,
                self.export_anchor_menu.clone(),
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.slice
                        .update(cx, |slice, cx| slice.save_gcode_dialog(window, cx));
                }),
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.split_menu = chevron_pressed(this.split_menu, SplitMenu::Export);
                    cx.notify();
                }),
            ))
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
                    self.say("deleted the plate".to_string(), cx);
                } else {
                    self.say(
                        "cannot delete: the plate is locked or it is the last one".to_string(),
                        cx,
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
                self.say(
                    if oriented {
                        "auto-oriented the plate".to_string()
                    } else {
                        "nothing to orient: select an object first".to_string()
                    },
                    cx,
                );
            }
            PlateAction::Arrange => {
                let moved = self.document.update(cx, |document, cx| {
                    let moved = document.arrange_all();
                    if moved > 0 {
                        cx.notify();
                    }
                    moved
                });
                self.say(
                    if moved > 0 {
                        format!("arranged {moved} objects")
                    } else {
                        "nothing to arrange".to_string()
                    },
                    cx,
                );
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
                    self.say(
                        if locked {
                            "plate unlocked".to_string()
                        } else {
                            "plate locked: it is read-only now".to_string()
                        },
                        cx,
                    );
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
        self.say(
            format!(
                "added plate {}",
                self.document.read(cx).active_plate_index() + 1
            ),
            cx,
        );
        cx.notify();
        id
    }
}
