// SPDX-License-Identifier: AGPL-3.0-or-later
//! The popups that belong to the window: `File`, the split menus, the preset list.

use super::*;
use crate::floating::PopupId;

/// What a popup starts at when its grip is first pulled: a popup' + chr(39) + 's own natural size is not
/// known to the grip, so the drag begins from a menu-sized box and grows from there.
const MIN_POPUP_SIZE: (f32, f32) = (260.0, 160.0);
/// Node ids for the popup surfaces and their grips: distinct per popup, as GPUI requires.
const POPUP_IDS: [usize; 2] = [0x9000, 0x9100];

/// The menus over the viewport, and the list under the plate selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SplitMenu {
    /// `Slice plate ▾`: this plate, or every plate.
    Slice,
    /// `Export G-code ▾`: write the file, or send it to the printer.
    Export,
    /// The selector's list: every plate, the active one marked. Qt's `plateList`, which is
    /// what keeps fourteen plates down to one control on the bar.
    PlateList,
    /// `Plate options…`, opened from the bottom of that list the way Qt opens it: the things
    /// done to a plate rather than to what is on it.
    Plate,
}

/// A chevron press: open its menu, or shut it if it is already the one open.
///
/// One button cannot leave two menus open, and pressing the chevron that opened a menu is
/// how it is expected to close again.
pub(super) fn chevron_pressed(current: Option<SplitMenu>, wanted: SplitMenu) -> Option<SplitMenu> {
    if current == Some(wanted) {
        None
    } else {
        Some(wanted)
    }
}

/// What a split menu offers: id, label, the hint beside it, and whether it can be pressed.
///
/// Qt's `sliceMenu` is `Slice plate` plus `Slice all plates` (disabled below two plates);
/// its `exportMenu` is `Export G-code…` plus `Send to printer…`. The second entry of each is
/// kept as a disabled row that names its reason, so the menu says what is missing instead of
/// quietly offering less.
/// The rows without a printer to hand: the shape the tests pin.
#[cfg(test)]
pub(super) fn split_entries(
    menu: SplitMenu,
    plates: usize,
    has_objects: bool,
    running: bool,
    can_save: bool,
    locked: bool,
) -> Vec<(&'static str, &'static str, &'static str, bool)> {
    split_entries_with_host(
        menu,
        plates,
        has_objects,
        running,
        can_save,
        locked,
        SendTo {
            host: "",
            can_send: false,
        },
    )
}

/// Where the plate can be sent, if anywhere: the export menu's two send rows need both halves.
pub(super) struct SendTo<'a> {
    pub host: &'a str,
    pub can_send: bool,
}

/// The same rows, with the printer in reach: Qt's export menu's two entries, of which the send
/// ones are only pressable when there is a host and something to send.
pub(super) fn split_entries_with_host(
    menu: SplitMenu,
    plates: usize,
    has_objects: bool,
    running: bool,
    can_save: bool,
    locked: bool,
    send: SendTo<'_>,
) -> Vec<(&'static str, &'static str, &'static str, bool)> {
    let SendTo { host, can_send } = send;
    // Words, not the address: the address is on the Device screen, and a menu row that changes
    // width with a hostname is harder to read than one that says what the press will do.
    let host_hint = if host.is_empty() {
        "no printer host yet"
    } else if can_send {
        "the stored printer"
    } else {
        "slice the plate first"
    };
    match menu {
        SplitMenu::Slice => vec![
            (
                "slice-plate",
                "Slice plate",
                "the active plate",
                has_objects && !running,
            ),
            (
                "slice-all",
                "Slice all plates",
                if plates > 1 {
                    // Two words: "every plate, in order" came out elided as "every plate, i…".
                    "every plate"
                } else {
                    "only one plate"
                },
                plates > 1 && has_objects && !running,
            ),
        ],
        SplitMenu::Plate => {
            // Qt's `plateMenuEntries`, in Qt's order (D81): rename, duplicate, lock, clear,
            // rule, delete. `Delete plate` is refused at one plate, as Qt refuses it. The
            // three rows the old menu carried (drop to bed, arrange, add) follow a rule of
            // their own: they are plate actions too, but Qt keeps them on the rail and this
            // menu is where this application has always offered them.
            let rows = vec![
                ("plate-rename", "Rename plate…", "", true),
                ("plate-duplicate", "Duplicate plate", "keeps objects", true),
                (
                    "plate-lock",
                    if locked { "Unlock plate" } else { "Lock plate" },
                    "read-only",
                    true,
                ),
                (
                    "plate-clear",
                    "Clear the plate",
                    "keep it",
                    has_objects && !locked,
                ),
                ("sep", "", "", false),
                (
                    "plate-delete",
                    "Delete plate",
                    if plates > 1 { "" } else { "only one plate" },
                    plates > 1 && !locked,
                ),
                ("sep", "", "", false),
                (
                    "plate-drop",
                    "Drop to bed",
                    "the plate",
                    has_objects && !locked,
                ),
                (
                    "plate-arrange",
                    "Arrange",
                    "no overlap",
                    has_objects && !locked,
                ),
                ("plate-add", "Add plate…", "same bed", true),
            ];
            rows
        }
        // The list is built from the document, not from these rows: it is one row per plate.
        SplitMenu::PlateList => Vec::new(),
        SplitMenu::Export => vec![
            (
                "export-file",
                "Export G-code…",
                "choose where to write it",
                can_save,
            ),
            ("export-send", "Send to printer…", host_hint, can_send),
            // Qt's PrintHostDialog offers Send and Send-and-print as two buttons. There is no
            // dialog here — the address is already stored — so they are two menu rows.
            ("export-send-print", "Send and print", host_hint, can_send),
        ],
    }
}

impl Shell {
    /// The `File` menu: the actions that act on the document rather than on the plate.
    pub(super) fn file_popup(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let mut popup = div();
        if !self.file_menu {
            return popup;
        }
        let Some(anchor) = self.file_anchor.get() else {
            return popup;
        };
        let theme_label = format!("Theme: {}", Theme::current(cx).scheme.label());
        // Each row shows its key on the right, as Qt's `fileMenu` does, and the key comes from
        // the one table the handler reads — so the menu cannot offer a shortcut that does
        // nothing (D88).
        let keys = |action: Action| {
            keymap::keys_for(action)
                .map(keymap::display)
                .unwrap_or_default()
        };
        let items: Vec<(&'static str, String, String)> = vec![
            ("file-open", "Open…".to_owned(), keys(Action::Open)),
            ("file-new-plate", "New plate".to_owned(), String::new()),
            ("file-home", "Home".to_owned(), String::new()),
            (
                "file-save-project",
                "Save project…".to_owned(),
                keys(Action::SaveProject),
            ),
            (
                "file-save-gcode",
                "Export G-code…".to_owned(),
                keys(Action::SaveGcode),
            ),
            ("file-send", "Send to printer…".to_owned(), String::new()),
            ("file-catalogue", "Printer setup…".to_owned(), String::new()),
            ("file-preferences", "Preferences…".to_owned(), String::new()),
            (
                "file-shortcuts",
                keymap::TITLE.to_owned(),
                keys(Action::Shortcuts),
            ),
            ("file-theme", theme_label, String::new()),
            ("file-about", "About NextLayer".to_owned(), String::new()),
            ("file-quit", "Quit".to_owned(), keys(Action::Quit)),
        ];
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(240.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(4.0));
        for (id, label, keys) in items {
            list = list.child(
                div()
                    .id(id)
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(Metrics::CONTROL_PADDING_X))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text))
                    .hover(|style| style.bg(rgb(palette.surface_container)))
                    .cursor_pointer()
                    .child(div().flex_1().child(label))
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child(keys),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.file_menu = false;
                        match id {
                            "file-open" => this.open_file_dialog(window, cx),
                            "file-new-plate" => {
                                this.add_plate(cx);
                            }
                            "file-home" => this.open_home(cx),
                            "file-send" => this.send_to_printer(false, cx),
                            "file-catalogue" => {
                                this.open_catalogue(cx);
                            }
                            "file-preferences" => {
                                this.preferences_open = true;
                                this.about_open = false;
                            }
                            "file-about" => {
                                this.about_open = true;
                                this.preferences_open = false;
                            }
                            "file-save-project" => {
                                this.slice.update(cx, |slice, cx| {
                                    slice.save_project_dialog(window, cx);
                                });
                            }
                            "file-save-gcode" => {
                                this.slice.update(cx, |slice, cx| {
                                    slice.save_gcode_dialog(window, cx);
                                });
                            }
                            "file-shortcuts" => this.toggle_shortcuts(cx),
                            "file-theme" => this.cycle_theme(cx),
                            "file-quit" => cx.quit(),
                            _ => {}
                        }
                        cx.notify();
                    })),
            );
        }
        popup = popup.child(gpui::deferred(
            gpui::anchored()
                .position(gpui::point(
                    anchor.left() + px(self.floating.offset(PopupId::FileMenu).0),
                    anchor.bottom() + px(4.0) + px(self.floating.offset(PopupId::FileMenu).1),
                ))
                .snap_to_window()
                .child(self.floating_popup(list, PopupId::FileMenu, palette, cx)),
        ));
        popup
    }
}

impl Shell {
    /// Gives a popup its drag and its resize grip, and remembers where it was left.
    ///
    /// The owner's rule: any popup can be moved and resized. Pressing anywhere on it starts a
    /// drag - a press that then moves is a drag, and a press that does not is a click, so the rows
    /// keep working (D196). The corner grip resizes from whatever size the popup has.
    pub(super) fn floating_popup(
        &self,
        list: gpui::Div,
        id: PopupId,
        palette: crate::theme::Palette,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut popup = list
            .id(POPUP_IDS[0] + id as usize)
            .relative()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _window, cx| {
                    this.floating.grab_move(id, event.position);
                    cx.notify();
                }),
            );
        if let Some((width, height)) = self.floating.size(id) {
            popup = popup.w(px(width)).h(px(height));
        }
        popup.child(
            crate::floating::resize_grip(palette)
                .id(POPUP_IDS[1] + id as usize)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _window, cx| {
                        let size = this.floating.size(id).unwrap_or(MIN_POPUP_SIZE);
                        this.floating.grab_resize(id, event.position, size);
                        cx.notify();
                    }),
                ),
        )
    }

    /// The cell a menu's chevron reports its bounds into.
    pub(super) fn menu_anchor(
        &self,
        menu: SplitMenu,
    ) -> std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>> {
        match menu {
            SplitMenu::Slice => self.slice_anchor_menu.clone(),
            SplitMenu::Export => self.export_anchor_menu.clone(),
            // The list and the options menu both open under the selector: Qt anchors the
            // options menu at the point the list was opened from, for the same reason.
            SplitMenu::PlateList | SplitMenu::Plate => self.plate_anchor_menu.clone(),
        }
    }
}

impl Shell {
    /// The menu under a split button's chevron.
    ///
    /// Entries are Qt's, with the ones this application cannot yet honour disabled rather
    /// than absent: `Slice all plates` needs a second plate, and `Send to printer…` needs a
    /// host this application has not got. A disabled row that names its reason is honest; a
    /// missing row is a silent gap, and a working-looking row that does nothing is a lie.
    pub(super) fn split_popup(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let mut popup = div();
        let Some(menu) = self.split_menu else {
            return popup;
        };
        let Some(anchor) = self.menu_anchor(menu).get() else {
            return popup;
        };
        let config = crate::printer::Config::load();
        let (entries, rows) = {
            let document = self.document.read(cx);
            (
                split_entries_with_host(
                    menu,
                    document.plates().len(),
                    !document.objects().is_empty(),
                    self.slice.read(cx).is_running(),
                    self.slice.read(cx).result().is_some(),
                    document.plate_locked(document.plate_id()),
                    SendTo {
                        host: &config.host,
                        // Both halves are needed: a host to send to, and a file to send.
                        can_send: config.configured() && self.slice.read(cx).result().is_some(),
                    },
                ),
                if menu == SplitMenu::PlateList {
                    plate_list_rows(document)
                } else {
                    Vec::new()
                },
            )
        };
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(300.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(4.0));
        // One row shape for both menus: label left, hint right, dimmed when it cannot be
        // pressed. Building it twice would let the plate list drift from the other menus
        // one padding at a time.
        let menu_row = move |id: String,
                             label: String,
                             hint: String,
                             enabled: bool,
                             separator: bool|
              -> gpui::Stateful<gpui::Div> {
            let mut row = div()
                .id(id)
                .h(px(Metrics::ROW_HEIGHT))
                .px(px(Metrics::CONTROL_PADDING_X))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(if enabled {
                    palette.text
                } else {
                    palette.text_muted
                }));
            if separator {
                row = row.mt(px(4.0)).border_t_1().border_color(rgb(palette.edge));
            }
            if enabled {
                // The same hover in both menus: a row that lights up only in one of them
                // reads as two different widgets.
                row = row
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.surface_container)));
            }
            row.child(div().flex_none().child(label)).child(
                // One line, elided: a hint that wraps turns a row of three words into a
                // paragraph and pushes the row below it out of the menu.
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_align(gpui::TextAlign::Right)
                    .text_size(px(TypeScale::SMALL - 3.0))
                    .text_color(rgb(palette.text_muted))
                    .child(hint),
            )
        };
        for row in rows {
            let id = match row.plate {
                Some(plate) => format!("plate-go-{}", plate.get()),
                None => "plate-options".to_owned(),
            };
            // A tick on the active plate, and the same width of space on the others so the
            // names stay in one column.
            let label = if row.active {
                format!("✓ {}", row.label)
            } else {
                format!("   {}", row.label)
            };
            let element = menu_row(id, label, row.hint.to_owned(), true, row.separator);
            list = list.child(match row.plate {
                Some(plate) => {
                    element.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.split_menu = None;
                        this.select_plate(plate, cx);
                        cx.notify();
                    }))
                }
                None => element.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.split_menu = Some(SplitMenu::Plate);
                    cx.notify();
                })),
            });
        }
        for (id, label, hint, enabled) in entries {
            list = list.child(
                menu_row(
                    id.to_owned(),
                    label.to_owned(),
                    hint.to_owned(),
                    enabled,
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if !enabled {
                        return;
                    }
                    this.split_menu = None;
                    match id {
                        "slice-plate" => {
                            this.slice.update(cx, |slice, cx| slice.start(cx));
                        }
                        "slice-all" => {
                            this.slice.update(cx, |slice, cx| slice.start_all(cx));
                        }
                        "plate-drop" => {
                            this.viewport
                                .update(cx, |viewport, cx| viewport.place_on_bed(cx));
                        }
                        "plate-arrange" => {
                            this.document.update(cx, |document, cx| {
                                document.arrange_all();
                                cx.notify();
                            });
                        }
                        "plate-add" => {
                            this.add_plate(cx);
                        }
                        "plate-rename" => {
                            this.open_rename_prompt(cx);
                        }
                        "plate-duplicate" => {
                            let active = this.document.read(cx).plate_id();
                            let copied = this.document.update(cx, |document, cx| {
                                let copied = document.duplicate_plate(active);
                                if copied.is_some() {
                                    cx.notify();
                                }
                                copied
                            });
                            match copied {
                                Some(id) => {
                                    this.select_plate(id, cx);
                                    this.say("duplicated the plate".to_string(), cx);
                                }
                                None => this.say("could not duplicate the plate".to_string(), cx),
                            }
                        }
                        "plate-lock" => {
                            let (plate, locked) = {
                                let document = this.document.read(cx);
                                (
                                    document.plate_id(),
                                    document.plate_locked(document.plate_id()),
                                )
                            };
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
                        }
                        "plate-clear" => {
                            let active = this.document.read(cx).plate_id();
                            let cleared = this.document.update(cx, |document, cx| {
                                let cleared = document.clear_plate(active);
                                if cleared > 0 {
                                    cx.notify();
                                }
                                cleared
                            });
                            if cleared > 0 {
                                this.preview.update(cx, |preview, cx| {
                                    preview.clear();
                                    cx.notify();
                                });
                                this.say(
                                    format!(
                                        "cleared the plate: {cleared} object{}",
                                        if cleared == 1 { "" } else { "s" }
                                    ),
                                    cx,
                                );
                            } else {
                                this.notice =
                                    Some("nothing to clear, or the plate is locked".to_string());
                            }
                        }
                        "plate-delete" => {
                            let active = this.document.read(cx).plate_id();
                            let removed = this.document.update(cx, |document, cx| {
                                let removed = document.remove_plate(active);
                                if removed {
                                    cx.notify();
                                }
                                removed
                            });
                            if removed {
                                let now = this.document.read(cx).plate_id();
                                this.select_plate(now, cx);
                                this.say("deleted the plate".to_string(), cx);
                            } else {
                                this.say(
                                    "cannot delete: the plate is locked or it is the last one"
                                        .to_string(),
                                    cx,
                                );
                            }
                        }
                        "export-file" => {
                            this.slice.update(cx, |slice, cx| {
                                slice.save_gcode_dialog(window, cx);
                            });
                        }
                        "export-send" => this.send_to_printer(false, cx),
                        "export-send-print" => this.send_to_printer(true, cx),
                        _ => {}
                    }
                    cx.notify();
                })),
            );
        }
        popup = popup.child(gpui::deferred(
            gpui::anchored()
                .position(gpui::point(
                    anchor.left() + px(self.floating.offset(PopupId::SplitMenu).0),
                    anchor.bottom() + px(4.0) + px(self.floating.offset(PopupId::SplitMenu).1),
                ))
                .snap_to_window()
                .child(self.floating_popup(list, PopupId::SplitMenu, palette, cx)),
        ));
        popup
    }
}

impl Shell {
    /// One half of a split button: the action, or the chevron that opens its menu.
    ///
    /// Qt's `SplitButton` is one pill with a divider and two hit areas. The chevron reports
    /// its own bounds so the menu lands under it rather than in a corner of the window.
    pub(super) fn split_half(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        menu: Option<SplitMenu>,
        colour: u32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let anchor = menu.map(|menu| self.menu_anchor(menu));
        let open = self.split_menu == menu && menu.is_some();
        div()
            .id(id)
            .flex_none()
            .h(px(Metrics::ROW_HEIGHT))
            .px(px(if menu.is_some() { 8.0 } else { 12.0 }))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(Metrics::RADIUS_SMALL))
            .text_size(px(TypeScale::CAPTION))
            .text_color(rgb(colour))
            .when(open, |half| half.bg(rgb(palette.surface_container)))
            .when(enabled, |half| {
                half.cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.surface_container)))
            })
            .child(label)
            .when_some(menu, |half, menu| {
                let report = anchor.clone();
                half.child(
                    gpui::canvas(
                        move |bounds, _window, _cx| {
                            if let Some(cell) = report.as_ref() {
                                cell.set(Some(bounds));
                            }
                        },
                        |_bounds, _prepared, _window, _cx| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.file_menu = false;
                    this.split_menu = chevron_pressed(this.split_menu, menu);
                    cx.notify();
                }))
            })
    }
}

impl Shell {
    /// The preset list a click opened, drawn at window level under the row it belongs to.
    ///
    /// `deferred` + `anchored` is GPUI's popover machinery: the list escapes its panel's
    /// bounds and lands under the row, and `snap_to_window` keeps it inside the window when
    /// the row is near the bottom.
    pub(super) fn preset_popup(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let open = self.slice.read(cx).open_menu();
        let mut popup = div();
        let Some(menu) = open else {
            return popup;
        };
        let Some(anchor) = menu.anchor else {
            return popup;
        };
        let kind = menu.kind;
        let current = menu.current.clone();
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(300.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(4.0));
        for name in menu.names {
            let selected = name == current;
            let target = name.clone();
            list = list.child(
                div()
                    .id(format!("preset-option-{}-{target}", kind as usize))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(10.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(if selected {
                        palette.primary
                    } else {
                        palette.text
                    }))
                    .bg(rgb(if selected {
                        palette.surface_container
                    } else {
                        palette.surface_high
                    }))
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(name.clone()),
                    )
                    .child(if selected {
                        icons::icon("check", 16.0, palette.primary).into_any_element()
                    } else {
                        div().into_any_element()
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.slice
                            .update(cx, |slice, cx| slice.choose_preset(kind, &target, cx));
                        cx.notify();
                    })),
            );
        }
        popup = popup.child(gpui::deferred(
            gpui::anchored()
                .position(gpui::point(
                    anchor.left() + px(self.floating.offset(PopupId::PlateMenu).0),
                    anchor.bottom() + px(4.0) + px(self.floating.offset(PopupId::PlateMenu).1),
                ))
                .snap_to_window()
                .child(self.floating_popup(list, PopupId::PlateMenu, palette, cx)),
        ));
        popup
    }
}

impl Shell {
    /// Which of the printer's own front ends the Device tab shows (D171).
    ///
    /// The list replaces the button that opened a Chromium window: a second window was never what
    /// this panel was for, and a printer can serve more than one front end. Choosing one navigates
    /// the page that is already there, keeps the choice in the config, and leaves the window alone.
    pub(super) fn page_popup(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let mut popup = div();
        if !self.page_menu {
            return popup;
        }
        let Some(anchor) = self.page_anchor.get() else {
            return popup;
        };
        let config = crate::printer::Config::load();
        let chosen = config.page_path.trim().trim_matches('/').to_owned();
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(260.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(4.0));
        for front in crate::printer::front_ends(&config) {
            // One row shape for both kinds: label left, where it goes on the right. A page is
            // enabled when there is a printer; a program when the program is on this machine,
            // because a row that cannot do anything says so instead of looking live (D173).
            let (label, id, hint, enabled) = match &front {
                crate::printer::FrontEnd::Page { label, path } => {
                    let active = chosen == path.trim_matches('/');
                    let hint = if config.configured() {
                        format!("{}{path}", config.host.trim())
                    } else {
                        "no printer configured".to_owned()
                    };
                    let label = if active {
                        format!("\u{2713} {label}")
                    } else {
                        format!("   {label}")
                    };
                    (
                        label,
                        format!("page-front-{}", path.trim_matches('/')),
                        hint,
                        config.configured(),
                    )
                }
                crate::printer::FrontEnd::App {
                    label,
                    command,
                    installed,
                } => {
                    let hint = if *installed {
                        format!("opens the app ({command})")
                    } else {
                        format!("not installed: {command}")
                    };
                    (
                        format!("   {label}"),
                        format!("page-front-app-{label}"),
                        hint,
                        *installed,
                    )
                }
            };
            let front = front.clone();
            list = list.child(
                div()
                    .id(id)
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(Metrics::CONTROL_PADDING_X))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(if enabled {
                        palette.text
                    } else {
                        palette.text_muted
                    }))
                    .when(enabled, |row| {
                        row.cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.surface_container)))
                    })
                    .child(div().flex_none().child(label))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_align(gpui::TextAlign::Right)
                            .text_size(px(TypeScale::SMALL - 3.0))
                            .text_color(rgb(palette.text_muted))
                            .child(hint),
                    )
                    .when(enabled, |row| {
                        row.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.page_menu = false;
                            match &front {
                                crate::printer::FrontEnd::Page { path, .. } => {
                                    this.show_front_end(path, cx)
                                }
                                crate::printer::FrontEnd::App { command, .. } => {
                                    this.launch_program(command, cx)
                                }
                            }
                        }))
                    }),
            );
        }
        popup = popup.child(gpui::deferred(
            gpui::anchored()
                .position(gpui::point(
                    anchor.left() + px(self.floating.offset(PopupId::PageMenu).0),
                    anchor.bottom() + px(4.0) + px(self.floating.offset(PopupId::PageMenu).1),
                ))
                .snap_to_window()
                .child(self.floating_popup(list, PopupId::PageMenu, palette, cx)),
        ));
        popup
    }

    /// Start a program the list names — Layer today — in its own window.
    ///
    /// Layer is a Quickshell/QML desktop application, not a page, so this is what "show Layer" can
    /// honestly mean here: the same printer, the same Moonraker, its own window (D173). The process
    /// is detached and its output dropped, because a program that writes to a terminal nobody is
    /// watching would block on a full pipe.
    ///
    /// A launcher that is already running exits at once — Layer's `launch.sh` passes `quickshell -n`,
    /// which means "no duplicate" — so the child is watched for a moment: a child that has already
    /// gone is reported as running, not as opened.
    pub(super) fn launch_program(&mut self, command: &str, cx: &mut Context<Self>) {
        if !crate::printer::command_on_path(command) {
            self.say(format!("{command} is not installed"), cx);
            cx.notify();
            return;
        }
        let spawned = std::process::Command::new(command)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => {
                let command = command.to_owned();
                self.say(format!("opening {command}"), cx);
                cx.spawn(async move |shell: gpui::WeakEntity<Self>, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(700))
                        .await;
                    let exited = child.try_wait().ok().flatten();
                    let Some(status) = exited else {
                        // Still running: it opened, and there is nothing more to say.
                        return;
                    };
                    let message = if status.success() {
                        format!("{command} is already running")
                    } else {
                        format!("{command} exited: {status}")
                    };
                    let _ = shell.update(cx, |shell, cx| {
                        shell.say(message, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(error) => {
                self.say(format!("{command} could not start: {error}"), cx);
            }
        }
        cx.notify();
    }
    /// Show one of the printer's front ends in the Device tab, and remember the choice.
    ///
    /// The page is navigated, not reopened: reopening would throw away the engine's session and
    /// flash the panel. A page that does not exist yet (no printer configured) is opened by
    /// [`Shell::start_page`] instead, which is what the Device tab's own open does.
    pub(super) fn show_front_end(&mut self, path: &str, cx: &mut Context<Self>) {
        let mut config = crate::printer::Config::load();
        if !config.configured() {
            self.say(
                "no printer is configured — type its address first".to_owned(),
                cx,
            );
            cx.notify();
            return;
        }
        config.page_path = path.to_owned();
        let url = config.page_url();
        let _ = config.save();
        let label = crate::printer::front_ends(&config)
            .into_iter()
            .find_map(|front| match front {
                crate::printer::FrontEnd::Page {
                    label,
                    path: candidate,
                } if candidate == path => Some(label),
                _ => None,
            })
            .unwrap_or("the printer's page");
        match self.page.as_mut() {
            Some(page) => page.navigate(url.as_str()),
            None => self.start_page(cx),
        }
        self.say(format!("{label}: {url}"), cx);
        cx.notify();
    }
}
