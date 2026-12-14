// SPDX-License-Identifier: AGPL-3.0-or-later
//! The settings sidebar, the preset block above it, and the preset dialog.

use super::*;

impl Shell {
    /// The preset dialog's `Save as preset` press.
    ///
    /// Qt's Save as is offered for any preset, a shipped one included (the button is enabled
    /// when `currentIsUser || modified > 0`); only Save, Rename and Delete are gated on
    /// `currentIsUser` (D177). This press carried the same gate as Save, so on the shipped
    /// preset a person starts with it opened no card at all (D204).
    pub fn preset_dialog_save_as(
        &mut self,
        kind: PresetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_preset_card(kind, cx);
        self.preset_card
            .update(cx, |card, cx| card.focus(window, cx));
    }

    /// The preset dialog's `Rename` press: does nothing for a preset this application did not
    /// write, as Qt disables it (`currentIsUser`; D177).
    pub fn preset_dialog_rename(
        &mut self,
        kind: PresetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.slice.read(cx).preset_is_own(kind) {
            return;
        }
        self.open_preset_card(kind, cx);
        self.preset_card.update(cx, |card, cx| {
            card.open_rename(kind, cx);
            card.focus(window, cx);
        });
    }

    /// The docked settings sidebar: the three presets at the top, then HFW's settings surface.
    ///
    /// The Qt application never hides this. A slicer's numbers *are* the interface — the
    /// profile rows say what the plate will print with, and the rows under them are what a
    /// person changes all day — so it is a column, not a page behind a toggle.
    pub(super) fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        div()
            .flex()
            .flex_col()
            .h_full()
            // The width is the person's: Qt's `panelWidth`, dragged from 320 to 680 and
            // remembered (D185). It cannot shrink below the grip's clamp here either.
            .flex_none()
            .w(px(self.panel_width))
            .min_w(px(self.panel_width))
            .max_w(px(self.panel_width))
            .bg(rgb(palette.surface_low))
            // The hairline is on the edge that faces the viewport, whichever side that is.
            .when(self.panel_on_left, |column| column.border_r_1())
            .when(!self.panel_on_left, |column| column.border_l_1())
            .border_color(rgb(palette.edge))
            .when(!self.settings_open, |column| column.hidden())
            .child(self.preset_block(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.settings.clone()),
            )
    }
}

impl Shell {
    /// The three preset rows, with the gear that opens the settings behind each one.
    ///
    /// Drawn by the window rather than by a panel because the sidebar is the window's: the
    /// list that opens under a row is a popup, and popups belong to the window (D48).
    pub(super) fn preset_block(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let slice = self.slice.read(cx);
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(Metrics::PANEL_PADDING))
            .pt(px(Metrics::PANEL_PADDING))
            .pb(px(Metrics::SPACING));
        for kind in [
            PresetKind::Machine,
            PresetKind::Process,
            PresetKind::Filament,
        ] {
            let name = slice.preset_name(kind).to_owned();
            let available = slice.preset_names_for(kind).contains(&name);
            let anchor = slice.row_anchor(kind);
            let report = anchor.clone();
            let open = slice.open_menu().is_some_and(|menu| menu.kind == kind);
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .w(px(70.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(kind.label()),
                    )
                    .child(
                        div()
                            .id(("sidebar-preset", kind as usize))
                            .relative()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .px(px(10.0))
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .bg(rgb(palette.surface_container))
                            .border_1()
                            .border_color(rgb(if open { palette.primary } else { palette.edge }))
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(if available {
                                        palette.text
                                    } else {
                                        palette.error
                                    }))
                                    .child(name),
                            )
                            .child(icons::icon("arrow_drop_down", 20.0, palette.text_muted))
                            .child(
                                gpui::canvas(
                                    move |bounds, _window, _cx| report.set(Some(bounds)),
                                    |_bounds, _prepared, _window, _cx| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let anchor = anchor.clone();
                                this.slice
                                    .update(cx, |slice, cx| slice.open_menu_for(kind, anchor, cx));
                            })),
                    )
                    // Qt's printer row carries a **second** button before the gear: grid_view,
                    // hint "All machines (the catalogue and your own)" (SettingsPanel.qml:356-372),
                    // and it opens the machine catalogue rather than the combo's short list (D143).
                    // The other two rows have one button each, which is what Qt draws.
                    .when(kind == PresetKind::Machine, |row| {
                        row.child(
                            div()
                                .id("sidebar-machines")
                                .w(px(Metrics::CONTROL_HEIGHT))
                                .h(px(Metrics::CONTROL_HEIGHT))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(Metrics::RADIUS_SMALL))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(palette.surface_container)))
                                .child(icons::icon("grid_view", 18.0, palette.text_dim))
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.open_catalogue(cx);
                                })),
                        )
                    })
                    .child(
                        // The gear beside a row opens the settings *behind that preset*: the
                        // Qt application's behaviour, and the reason a location is showing at
                        // all.
                        div()
                            .id(("sidebar-gear", kind as usize))
                            .w(px(Metrics::CONTROL_HEIGHT))
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.surface_container)))
                            .child(icons::icon("settings", 18.0, palette.text_dim))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.open_preset_editor(kind, cx);
                            })),
                    ),
            );
        }
        block.child(
            div()
                .pt(px(2.0))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child(slice.profile_label()),
        )
    }
}

impl Shell {
    /// The object card in the viewport's bottom-left corner: what is on the plate, how big it
    /// is, and where it sits. The Qt application has the same card.
    /// Qt's `SelectionCard`: what is selected, in the viewport's own corner — the name, its
    /// measured size and where it stands.
    ///
    /// 300 px, `surfaceContainer` at 94%, radius medium (`components/SelectionCard.qml`). The
    /// *list* is the drawer now (D98), which is what Qt has: this card answers "what am I looking
    /// at", the drawer answers "what is on the plate", and one control doing both was a substitute
    /// for the drawer rather than the drawer.
    pub(super) fn object_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let (object, selected_count) = {
            let document = self.document.read(cx);
            let selected = document.selected().map(|object| {
                let size =
                    glam::Vec3::from(object.mesh.max_mm) - glam::Vec3::from(object.mesh.min_mm);
                let at = object.placement.translation_mm;
                (object.name.clone(), size, at)
            });
            (selected, document.selections().len())
        };
        let Some((name, size, at)) = object else {
            // Qt: `visible: root.object !== null`. An empty card in the corner is furniture
            // over the plate that says nothing.
            return div().into_any_element();
        };
        let line = |text: String, color: u32| {
            div()
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(color))
                .text_ellipsis()
                .whitespace_nowrap()
                .child(text)
        };
        let mut card = div()
            .id("selection-card")
            .absolute()
            .left(px(12.0))
            .bottom(px(12.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .w(px(300.0))
            .px(px(16.0))
            .py(px(Metrics::SPACING))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(icons::icon("deployed_code", 18.0, palette.primary))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(name),
                    )
                    .when(selected_count > 1, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .px(px(Metrics::SPACING))
                                .h(px(24.0))
                                .flex()
                                .items_center()
                                .rounded(px(12.0))
                                .bg(rgb(crate::theme::Palette::hover_tint(&palette, 0.18)))
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.primary))
                                .child(format!("{selected_count} selected")),
                        )
                    }),
            )
            .child(line(
                format!("{:.1} × {:.1} × {:.1} mm", size.x, size.y, size.z),
                palette.text_dim,
            ))
            .child(line(
                format!("x {:.1}   y {:.1}   z {:.1}", at.x, at.y, at.z),
                palette.text_muted,
            ));
        // Kept: a press on the card clears the selection, which the tests and the control
        // channel rely on and a pointer has no reason to lose.
        card = card.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            this.document.update(cx, |document, cx| {
                document.select(None);
                cx.notify();
            });
            cx.notify();
        }));
        card.into_any_element()
    }
}

impl Shell {
    /// The dialog's frame: a header naming the scope and the preset, the editors, and the two
    /// actions that matter — save these numbers as a preset, or close.
    pub(super) fn preset_dialog(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let Some(page) = self.preset_editor.clone() else {
            return div().into_any_element();
        };
        let slice = self.slice.read(cx);
        let location = page.read(cx).location().to_owned();
        let kind = PresetKind::from_location(&location).unwrap_or(PresetKind::Process);
        let name = slice.preset_name(kind).to_owned();
        // Save, Rename and Delete are for a preset this application wrote, exactly as the
        // reference gates them on currentIsUser, and the delete asks twice because the file
        // leaves the disk.
        let own = slice.preset_is_own(kind);
        let confirming = self.preset_delete_confirm;
        div()
            .absolute()
            .left(px(0.0))
            .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
            .bottom(px(0.0))
            .right(px(0.0))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(900.0))
                    .h(px(680.0))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(Metrics::RADIUS_MEDIUM))
                    .bg(rgb(palette.surface_container))
                    .border_1()
                    .border_color(rgb(palette.edge_strong))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(Metrics::SPACING))
                            .px(px(Metrics::PANEL_PADDING))
                            .h(px(Metrics::HEADER_HEIGHT))
                            .border_b_1()
                            .border_color(rgb(palette.edge))
                            .child(
                                div()
                                    .text_size(px(TypeScale::SMALL))
                                    .text_color(rgb(palette.text))
                                    .child(format!("{} preset", kind.label())),
                            )
                            .child(
                                div()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.primary))
                                    .min_w(px(0.0))
                                    .truncate()
                                    .child(name),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("preset-dialog-save-as")
                                    .h(px(Metrics::CONTROL_HEIGHT))
                                    .px(px(Metrics::CONTROL_PADDING_X))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .bg(rgb(palette.primary))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.on_primary))
                                    .cursor_pointer()
                                    .child("Save as preset")
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, window, cx| {
                                            this.preset_dialog_save_as(kind, window, cx);
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("preset-dialog-save")
                                    .h(px(Metrics::CONTROL_HEIGHT))
                                    .px(px(Metrics::CONTROL_PADDING_X))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .bg(rgb(palette.surface_high))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(if own {
                                        palette.text
                                    } else {
                                        palette.text_dim
                                    }))
                                    .cursor_pointer()
                                    .child("Save")
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, cx| {
                                            // Qt disables these three for a preset that ships
                                            // with the store (PresetEditorDialog.qml: enabled is
                                            // currentIsUser), and a press whose only outcome is a
                                            // refusal is worse than one that does nothing.
                                            if !this.slice.read(cx).preset_is_own(kind) {
                                                return;
                                            }
                                            let _ = this.slice.update(cx, |slice, cx| {
                                                slice.save_preset(kind, cx)
                                            });
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("preset-dialog-close")
                                    .h(px(Metrics::CONTROL_HEIGHT))
                                    .px(px(Metrics::CONTROL_PADDING_X))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .bg(rgb(palette.surface_high))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text))
                                    .cursor_pointer()
                                    .child("Close")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.close_preset_editor(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(12.0))
                            .py(px(6.0))
                            .child(
                                div()
                                    .id("preset-dialog-rename")
                                    .h(px(Metrics::CONTROL_HEIGHT))
                                    .px(px(Metrics::CONTROL_PADDING_X))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .bg(rgb(palette.surface_high))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(if own {
                                        palette.text
                                    } else {
                                        palette.text_dim
                                    }))
                                    .cursor_pointer()
                                    .child("Rename")
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, window, cx| {
                                            this.preset_dialog_rename(kind, window, cx);
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("preset-dialog-delete")
                                    .h(px(Metrics::CONTROL_HEIGHT))
                                    .px(px(Metrics::CONTROL_PADDING_X))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .bg(rgb(if confirming {
                                        palette.error
                                    } else {
                                        palette.surface_high
                                    }))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(if confirming {
                                        palette.on_primary
                                    } else if own {
                                        palette.text
                                    } else {
                                        palette.text_dim
                                    }))
                                    .cursor_pointer()
                                    .child(if confirming {
                                        "Confirm delete"
                                    } else {
                                        "Delete"
                                    })
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, cx| {
                                            if !this.slice.read(cx).preset_is_own(kind) {
                                                return;
                                            }
                                            if !this.preset_delete_confirm {
                                                this.preset_delete_confirm = true;
                                                cx.notify();
                                                return;
                                            }
                                            this.preset_delete_confirm = false;
                                            let _ = this.slice.update(cx, |slice, cx| {
                                                slice.delete_preset(kind, cx)
                                            });
                                        },
                                    )),
                            )
                            .child(self.preset_file_actions(kind, own, cx)),
                    )
                    .child(self.preset_file_report(cx))
                    .child(self.add_printer_row(window, cx))
                    .child(div().flex_1().min_h(px(0.0)).child(page)),
            )
            .into_any_element()
    }
}
