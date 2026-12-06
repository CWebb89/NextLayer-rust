// SPDX-License-Identifier: AGPL-3.0-or-later
//! The settings sidebar, the preset block above it, and the preset dialog.

use super::*;

impl Shell {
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
            .w(px(Metrics::SETTINGS_WIDTH))
            .min_w(px(Metrics::SETTINGS_WIDTH))
            .bg(rgb(palette.surface_low))
            .border_r_1()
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
    pub(super) fn object_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let objects: Vec<(ObjectId, String, bool)> = {
            let document = self.document.read(cx);
            document
                .objects()
                .iter()
                .map(|object| {
                    let size =
                        glam::Vec3::from(object.mesh.max_mm) - glam::Vec3::from(object.mesh.min_mm);
                    (
                        object.id,
                        format!(
                            "{}  ·  {:.0} × {:.0} × {:.0} mm",
                            object.name, size.x, size.y, size.z
                        ),
                        document.is_selected(object.id),
                    )
                })
                .collect()
        };
        let placement = self
            .document
            .read(cx)
            .selected()
            .map(|object| object.placement.translation_mm);

        let mut card = div()
            .absolute()
            .left(px(12.0))
            .bottom(px(12.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            // The corner buttons live on the same edge; on a narrow window a fixed 340 px card
            // grew into them, which the screenshot showed. A relative cap keeps them apart.
            .w(relative(0.42))
            .min_w(px(220.0))
            .max_w(px(340.0))
            .px(px(Metrics::PANEL_PADDING))
            .py(px(Metrics::SPACING))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_low))
            .border_1()
            .border_color(rgb(palette.edge));
        if objects.is_empty() {
            return card.child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child("No objects on the plate"),
            );
        }
        // Qt's `ObjectListPanel` says "3 objects selected" while more than one is; with one, or
        // none, the row itself is the whole story (D87).
        let selected = objects.iter().filter(|(_, _, picked)| *picked).count();
        if selected > 1 {
            card = card.child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.primary))
                    .child(format!("{selected} objects selected")),
            );
        }
        for (id, label, selected) in objects {
            card = card.child(
                div()
                    .id(("object-card", id.get() as usize))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .cursor_pointer()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(if selected {
                        palette.primary
                    } else {
                        palette.text_dim
                    }))
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label)
                    .on_click(cx.listener(move |this, event: &ClickEvent, _window, cx| {
                        // Ctrl or Shift on a row adds it to the selection, as it does in the
                        // viewport and in Qt's list.
                        let additive = event.modifiers().shift || event.modifiers().control;
                        this.document.update(cx, |document, cx| {
                            if additive {
                                document.toggle_selected(id);
                            } else {
                                document.select(Some(id));
                            }
                            cx.notify();
                        });
                        cx.notify();
                    })),
            );
        }
        if let Some(at) = placement {
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(12.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(format!("X {:.1}", at.x))
                    .child(format!("Y {:.1}", at.y))
                    .child(format!("Z {:.1}", at.z)),
            );
        }
        card
    }
}

impl Shell {
    /// The dialog's frame: a header naming the scope and the preset, the editors, and the two
    /// actions that matter — save these numbers as a preset, or close.
    pub(super) fn preset_dialog(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let Some(page) = self.preset_editor.clone() else {
            return div().into_any_element();
        };
        let slice = self.slice.read(cx);
        let location = page.read(cx).location().to_owned();
        let kind = PresetKind::from_location(&location).unwrap_or(PresetKind::Process);
        let name = slice.preset_name(kind).to_owned();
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
                                            this.open_preset_card(kind, cx);
                                            this.preset_card
                                                .update(cx, |card, cx| card.focus(window, cx));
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
                    .child(div().flex_1().min_h(px(0.0)).child(page)),
            )
            .into_any_element()
    }
}
