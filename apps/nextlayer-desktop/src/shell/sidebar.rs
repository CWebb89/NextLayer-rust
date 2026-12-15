// SPDX-License-Identifier: AGPL-3.0-or-later
//! The settings sidebar, the preset block above it, and the preset dialog.

use super::*;

impl Shell {
    /// Qt's `PresetEditorDialog.saveAs()`: the Name field's text names the new preset; a name
    /// other than the one in force writes the whole scope as a new preset and selects it, while
    /// the preset's own name writes its changes in place (D211).
    pub fn preset_dialog_save_as(
        &mut self,
        kind: PresetKind,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.preset_name.text().trim().to_owned();
        if name.is_empty() {
            self.say("give the preset a name first", cx);
            return;
        }
        let (current, own, exists) = {
            let slice = self.slice.read(cx);
            (
                slice.preset_name(kind).to_owned(),
                slice.preset_is_own(kind),
                slice
                    .preset_names_for(kind)
                    .iter()
                    .any(|entry| entry == &name),
            )
        };
        let copy = name != current;
        if !copy && !own {
            self.say(
                "this preset ships with the engine, so a copy needs a name of its own",
                cx,
            );
            return;
        }
        if copy && exists {
            self.say(format!("a preset named {name} already exists"), cx);
            return;
        }
        let result = self.slice.update(cx, |slice, cx| {
            if copy {
                slice.save_preset_as(kind, &name, cx)
            } else {
                slice.save_preset(kind, cx)
            }
        });
        match result {
            Ok(path) => {
                let saved = self.slice.read(cx).preset_name(kind).to_owned();
                self.preset_name = crate::text_field::TextField::starting_from(saved);
                self.say(format!("saved {}", path.display()), cx);
            }
            Err(reason) => self.say(reason, cx),
        }
    }

    /// Qt's `PresetEditorDialog.rename()`: the Name field's text is the new name, and a preset
    /// this application did not write cannot be renamed (D177, D211).
    pub fn preset_dialog_rename(
        &mut self,
        kind: PresetKind,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.slice.read(cx).preset_is_own(kind) {
            return;
        }
        let name = self.preset_name.text().trim().to_owned();
        let current = self.slice.read(cx).preset_name(kind).to_owned();
        if name.is_empty() || name == current {
            self.say("rename needs a new name in the Name field", cx);
            return;
        }
        match self
            .slice
            .update(cx, |slice, cx| slice.rename_preset(kind, &name, cx))
        {
            Ok(path) => {
                self.preset_name = crate::text_field::TextField::starting_from(name);
                self.say(format!("renamed to {}", path.display()), cx);
            }
            Err(reason) => self.say(reason, cx),
        }
    }

    /// The dialog's name field: typing, Backspace, Enter to commit, Escape to stop editing.
    pub(super) fn preset_name_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.preset_name_focused {
            return;
        }
        match crate::text_field::typed(event) {
            crate::text_field::Typed::Character(character) => {
                self.preset_name.push(character, |c| !c.is_control());
            }
            crate::text_field::Typed::Backspace => {
                self.preset_name.backspace();
            }
            crate::text_field::Typed::Accept | crate::text_field::Typed::Cancel => {
                self.preset_name_focused = false;
            }
            crate::text_field::Typed::Other => {}
        }
        cx.notify();
    }

    /// The dialog's Name field, in Qt's anatomy: 200 x 38, `surfaceContainer` fill,
    /// `outlineVariant` edge, accent while focused, placeholder `preset name`.
    fn preset_name_field(
        &self,
        palette: crate::theme::Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let focused = self.preset_name_focused;
        let text = self.preset_name.text().to_owned();
        div()
            .id("preset-dialog-name")
            .w(px(200.0))
            .h(px(Metrics::CONTROL_HEIGHT))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(if focused {
                palette.primary
            } else {
                palette.edge
            }))
            .text_size(px(TypeScale::SMALL))
            .text_color(rgb(if text.trim().is_empty() {
                palette.text_muted
            } else {
                palette.text
            }))
            .cursor_text()
            .track_focus(&self.preset_name_focus)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.preset_name_focused = true;
                window.focus(&this.preset_name_focus, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.preset_name_key(event, cx);
            }))
            .child(if text.trim().is_empty() {
                if focused {
                    "\u{258f}".to_owned()
                } else {
                    "preset name".to_owned()
                }
            } else if focused {
                format!("{text}\u{258f}")
            } else {
                text
            })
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
                        // Qt's preset label: 66 px wide, caption bold, `textSecondary`.
                        div()
                            .flex_none()
                            .w(px(66.0))
                            .text_size(px(TypeScale::CAPTION))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(palette.text_dim))
                            .child(kind.label()),
                    )
                    .child(
                        // Qt's `ComboBox`: `surfaceContainerHigh` fill, `edge` outline (stronger
                        // while its list is open), 16 px label and a caption chevron.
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
                            .px(px(Metrics::SPACING))
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .bg(rgb(palette.surface_high))
                            .border_1()
                            .border_color(rgb(if open {
                                palette.edge_strong
                            } else {
                                palette.edge
                            }))
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_size(px(TypeScale::SMALL))
                                    .text_color(rgb(if available {
                                        palette.text
                                    } else {
                                        palette.error
                                    }))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(if open {
                                        palette.primary
                                    } else {
                                        palette.text_tertiary
                                    }))
                                    .child("▾"),
                            )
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
                            crate::controls::tool_button(
                                "sidebar-machines",
                                "grid_view",
                                Metrics::CONTROL_HEIGHT,
                                18.0,
                                false,
                                false,
                                true,
                                palette,
                            )
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, _window, cx| {
                                    this.open_catalogue(cx);
                                },
                            )),
                        )
                    })
                    .child(
                        // The gear beside a row opens the settings *behind that preset*: the
                        // Qt application's behaviour, and the reason a location is showing at
                        // all.
                        crate::controls::tool_button(
                            gpui::SharedString::from(format!("sidebar-gear-{}", kind.label())),
                            "settings",
                            Metrics::CONTROL_HEIGHT,
                            18.0,
                            false,
                            false,
                            true,
                            palette,
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _window, cx| {
                                this.open_preset_editor(kind, cx);
                            },
                        )),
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
        // Qt's `SelectionCard` is a model-mode control (`visible: root.mode === modelMode`), and
        // while the object drawer is open it lists and selects the same objects; the card only
        // covered the drawer's own footer there (D211).
        if self.preview.read(cx).show() || self.object_list_open {
            return div().into_any_element();
        }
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
        // `-0.0` is what a centred-from-min placement prints in Rust; a person writes `0.0`.
        let clean = |value: f32| if value == 0.0 { 0.0 } else { value };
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
            .py(px(12.0))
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
                            // Qt's SelectionCard names the object at `sizeBody`.
                            .text_size(px(TypeScale::BODY))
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
                format!(
                    "{:.1} × {:.1} × {:.1} mm",
                    clean(size.x),
                    clean(size.y),
                    clean(size.z)
                ),
                palette.text_dim,
            ))
            .child(line(
                format!(
                    "x {:.1}   y {:.1}   z {:.1}",
                    clean(at.x),
                    clean(at.y),
                    clean(at.z)
                ),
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
    /// The dialog's frame: Qt's `PresetEditorDialog`. A header naming the kind, with the change
    /// count and revert on the right; the always-visible Name row; the preset actions; then the
    /// category strip, an inline search and the settings body (D211).
    pub(super) fn preset_dialog(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let Some(page) = self.preset_editor.clone() else {
            return div().into_any_element();
        };
        let slice = self.slice.read(cx);
        let location = page.read(cx).location().to_owned();
        let kind = PresetKind::from_location(&location).unwrap_or(PresetKind::Process);
        let own = slice.preset_is_own(kind);
        let changed = page.read(cx).changed_count(cx);
        let confirming = self.preset_delete_confirm;
        // Qt: `Math.min(1180, window.width - 96)` by `Math.min(880, window.height - 96)`.
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 96.0).clamp(400.0, 1180.0);
        let height = (f32::from(viewport.height) - 96.0).clamp(320.0, 880.0);
        let glyph = |id: &'static str, text: &'static str, enabled: bool| {
            div()
                .id(id)
                .w(px(22.0))
                .h(px(22.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.0))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(if enabled {
                    palette.text_dim
                } else {
                    palette.text_muted
                }))
                .when(enabled, |button| {
                    button
                        .cursor_pointer()
                        .hover(move |style| style.bg(crate::controls::hover_fill(palette)))
                })
                .child(text)
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::hsla(0., 0., 0., 0.45))
            .occlude()
            .child(
                div()
                    .w(px(width))
                    .h(px(height))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(Metrics::RADIUS_MEDIUM))
                    .bg(rgb(palette.surface_container))
                    .border_1()
                    .border_color(rgb(palette.edge_strong))
                    // The header: title, `N changed`, revert, close.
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
                                    .text_size(px(TypeScale::BODY))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(palette.text))
                                    .child(kind.settings_title()),
                            )
                            .child(div().flex_1())
                            .when(changed > 0, |row| {
                                row.child(
                                    div()
                                        .id("preset-dialog-changed")
                                        .text_size(px(TypeScale::CAPTION))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(rgb(palette.primary))
                                        .cursor_pointer()
                                        .child(format!("{changed} changed"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(page) = this.preset_editor.clone() {
                                                page.update(cx, |_, cx| {
                                                    cx.emit(crate::settings_page::ShowChanges);
                                                });
                                            }
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                glyph("preset-dialog-revert", "\u{27f2}", changed > 0).on_click(
                                    cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                        if let Some(page) = this.preset_editor.clone() {
                                            page.update(cx, |page, cx| page.reset_current_tab(cx));
                                        }
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                crate::controls::tool_button(
                                    "preset-dialog-close",
                                    "close",
                                    Metrics::CONTROL_HEIGHT,
                                    18.0,
                                    false,
                                    false,
                                    true,
                                    palette,
                                )
                                .on_click(cx.listener(
                                    |this, _: &ClickEvent, _window, cx| {
                                        this.close_preset_editor(cx);
                                    },
                                )),
                            ),
                    )
                    // The Name row: always visible, and what Save as and Rename read.
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(Metrics::SPACING))
                            .px(px(Metrics::PANEL_PADDING))
                            .py(px(6.0))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text_muted))
                                    .child("Name"),
                            )
                            .child(self.preset_name_field(palette, cx))
                            .when(own, |row| {
                                row.child(
                                    crate::controls::action_button(
                                        "preset-dialog-save",
                                        "Save",
                                        true,
                                        changed > 0,
                                        palette,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, cx| {
                                            if !this.slice.read(cx).preset_is_own(kind) {
                                                return;
                                            }
                                            match this
                                                .slice
                                                .update(cx, |slice, cx| slice.save_preset(kind, cx))
                                            {
                                                Ok(path) => this
                                                    .say(format!("saved {}", path.display()), cx),
                                                Err(reason) => this.say(reason, cx),
                                            }
                                        },
                                    )),
                                )
                            })
                            .child(
                                crate::controls::action_button(
                                    "preset-dialog-save-as",
                                    if own { "Save as" } else { "Save as my preset" },
                                    !own,
                                    own || changed > 0,
                                    palette,
                                )
                                .cursor_pointer()
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, window, cx| {
                                        this.preset_dialog_save_as(kind, window, cx);
                                    },
                                )),
                            ),
                    )
                    // The actions on the preset in force.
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
                                crate::controls::action_button(
                                    "preset-dialog-rename",
                                    "Rename",
                                    false,
                                    own,
                                    palette,
                                )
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
