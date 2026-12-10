// SPDX-License-Identifier: AGPL-3.0-or-later
//! The title bar: the name, `File`, `Save preset`, and the Model/Preview switch.

use super::*;

impl Shell {
    /// The rename prompt, over a dimmed window: Qt's `textPrompt` is modal and so is this.
    pub(super) fn name_prompt_modal(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        div()
            .id("name-prompt-modal")
            .absolute()
            .inset_0()
            .when(self.name_prompt_open, |modal| {
                modal
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                    .child(self.name_prompt.clone())
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim)),
                    )
            })
    }
}

impl Shell {
    pub(super) fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let palette = theme.palette;
        let chip = |id: &'static str, label: String, accent: bool| {
            div()
                .id(id)
                .px(px(Metrics::CONTROL_PADDING_X))
                .h(px(Metrics::CONTROL_HEIGHT))
                .flex()
                .items_center()
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(rgb(if accent {
                    palette.primary
                } else {
                    palette.surface_container
                }))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(if accent {
                    palette.on_primary
                } else {
                    palette.text
                }))
                .cursor_pointer()
                .child(label)
        };
        div()
            .h(px(Metrics::HEADER_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .px(px(Metrics::PANEL_PADDING))
            .bg(rgb(palette.surface))
            .border_b_1()
            .border_color(rgb(palette.edge))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Metrics::SPACING * 2.0))
                    // Qt's lockup is mark, wordmark, version, and one unit of spacing between
                    // them (\`Header.qml:49-85\`). The mark is the owner's artwork, tinted with the
                    // palette's accent so it follows the theme — and matugen with it (D183).
                    .child(
                        gpui::img(crate::brand::mark(&palette))
                            .object_fit(gpui::ObjectFit::Contain)
                            .w(px(crate::brand::MARK_BOX))
                            .h(px(crate::brand::MARK_BOX)),
                    )
                    // Qt's wordmark, character for character: `Type.sizeHeading`, bold, and
                    // 0.2 px of letter spacing (`Header.qml:67-74`). The weight is the
                    // difference a person sees first when the two windows are put beside each
                    // other — the family is the same on both sides (D186).
                    .child(
                        div()
                            .text_size(px(TypeScale::HEADING))
                            .font_weight(gpui::FontWeight::BOLD)
                            .letter_spacing(px(0.2))
                            .text_color(rgb(palette.primary))
                            .child("NextLayer"),
                    )
                    // The version chip: Qt tints it with the accent at 14 % and outlines it at
                    // 55 %, text in the accent (`Header.qml:79-101`).
                    .child(
                        div()
                            .px(px(6.0))
                            .h(px(22.0))
                            .flex()
                            .items_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .bg(rgb(crate::theme::Palette::hover_tint(&palette, 0.14)))
                            .border_1()
                            .border_color(rgb(palette.primary))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.primary))
                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(self.file_button(palette, cx))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text))
                            .child(self.document_name(cx)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .id("save-preset")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.save_preset_here(window, cx);
                            }))
                            .child(chip("save-preset", "Save preset".to_string(), false)),
                    )
                    .child(self.mode_switch(cx)),
            )
    }
}

impl Shell {
    /// The name of the file on the plate, as the Qt header shows it.
    pub(super) fn document_name(&self, cx: &Context<Self>) -> String {
        let document = self.document.read(cx);
        match document.objects().first() {
            Some(object) if document.objects().len() == 1 => object.name.clone(),
            Some(_) => format!("{} objects", document.objects().len()),
            None => "Untitled".to_owned(),
        }
    }
}

impl Shell {
    /// `≡ File`, which opens the menu of things that act on the document.
    pub(super) fn file_button(
        &self,
        palette: crate::theme::Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let report = self.file_anchor.clone();
        div()
            .id("file-menu")
            .h(px(Metrics::CONTROL_HEIGHT))
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(px(Metrics::RADIUS_SMALL))
            .border_1()
            .border_color(rgb(if self.file_menu {
                palette.primary
            } else {
                palette.edge_strong
            }))
            .text_size(px(TypeScale::CAPTION))
            .text_color(rgb(palette.text))
            .cursor_pointer()
            .child(icons::icon("menu", 18.0, palette.text_dim))
            .child("File")
            .child(
                gpui::canvas(
                    move |bounds, _window, _cx| report.set(Some(bounds)),
                    |_bounds, _prepared, _window, _cx| {},
                )
                .absolute()
                .size_full(),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.file_menu = !this.file_menu;
                cx.notify();
            }))
    }
}

/// Whether pressing a mode button has anything to do: it does when the window is not already
/// showing what the button is for. Pressing the active one is a no-op, as Qt's is.
fn mode_wants_switch(showing_preview: bool, target: bool) -> bool {
    showing_preview != target
}

impl Shell {
    /// `Home | Model | Preview`: which screen the window shows (D144).
    ///
    /// Qt's header carries four chips — `Home`, `Model`, `Preview`, `Device` (`Header.qml`, and the
    /// reference frame itself). This draws the three whose screens exist. `Device` is Qt's embedded
    /// browser pointed at the printer's own front end (`DeviceView.qml`, Chromium): there is no web
    /// engine in this application and no printer host to point one at, so the chip is not drawn
    /// rather than drawn dead — the tool rail's rule, applied to the header.
    pub(super) fn mode_switch(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let has_preview = self.preview.read(cx).toolpath().is_some();
        let showing = self.preview.read(cx).show();
        let home = self.home_open;
        let device = self.device_open;
        let chip = |id: &'static str, label: &'static str, active: bool, enabled: bool| {
            div()
                .id(id)
                .h(px(Metrics::CONTROL_HEIGHT))
                .px(px(Metrics::CONTROL_PADDING_X))
                .flex()
                .items_center()
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(rgb(palette.surface_container))
                .border_1()
                .border_color(rgb(if active {
                    palette.primary
                } else {
                    palette.edge_strong
                }))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(if !enabled {
                    palette.text_muted
                } else if active {
                    palette.text
                } else {
                    palette.text_dim
                }))
                .when(enabled, |button| button.cursor_pointer())
                .child(label)
        };
        div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(Metrics::SPACING))
            // Home is always available: it is where a plate is chosen, not a mode of the plate.
            .child(
                div()
                    .id("mode-home")
                    .flex_none()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.open_home(cx);
                    }))
                    .child(chip("mode-home", "Home", home, true)),
            )
            .child(
                div()
                    .id("mode-model")
                    .flex_none()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.close_home(cx);
                        // A switch **sets** the mode; it does not toggle (D137).
                        if mode_wants_switch(this.preview.read(cx).show(), false) {
                            this.viewport
                                .update(cx, |viewport, cx| viewport.toggle_preview(cx));
                        }
                        cx.notify();
                    }))
                    .child(chip(
                        "mode-model",
                        "Model",
                        !home && !device && !showing,
                        true,
                    )),
            )
            .child(
                div()
                    .id("mode-preview")
                    .flex_none()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        if this.preview.read(cx).toolpath().is_none() {
                            return;
                        }
                        this.close_home(cx);
                        this.close_device(cx);
                        if mode_wants_switch(this.preview.read(cx).show(), true) {
                            this.viewport
                                .update(cx, |viewport, cx| viewport.toggle_preview(cx));
                        }
                        cx.notify();
                    }))
                    .child(chip(
                        "mode-preview",
                        "Preview",
                        !home && !device && has_preview && showing,
                        has_preview,
                    )),
            )
            // Device is always available, as Qt's chip is: with no printer configured it opens
            // on the sentence that says so, not on a dead control.
            .child(
                div()
                    .id("mode-device")
                    .flex_none()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.open_device(cx);
                    }))
                    .child(chip("mode-device", "Device", device, true)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::mode_wants_switch;

    #[test]
    fn a_mode_button_sets_its_mode_and_never_toggles() {
        // D137. The switch used to ask "is the toolpath showing?" and act only when it was, which
        // made Preview a dead control from the Model screen -- the one route into the preview was
        // the Model button, from the preview. Every combination is pinned here.
        assert!(
            mode_wants_switch(false, true),
            "pressing Preview while the model shows must reveal the toolpath"
        );
        assert!(
            mode_wants_switch(true, false),
            "pressing Model while the toolpath shows must hide it"
        );
        assert!(
            !mode_wants_switch(true, true),
            "pressing Preview when it is already showing does nothing"
        );
        assert!(
            !mode_wants_switch(false, false),
            "pressing Model when it is already showing does nothing"
        );
    }
}
