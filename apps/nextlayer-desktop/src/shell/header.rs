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
        // Qt's `Header.qml`: lockup, divider, `≡ File`, divider, document, then `Save preset`
        // and the Home | Model | Preview | Device switch at the right. The dividers are 32 px of
        // `outlineVariant` with 12 px either side, which is what splits the header into groups.
        let rule = || {
            div()
                .flex_none()
                .w(px(1.0))
                .h(px(Metrics::CONTROL_HEIGHT - 6.0))
                .bg(crate::controls::separator(palette))
        };
        let save_preset =
            crate::controls::action_button("save-preset", "Save preset", false, true, palette)
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.save_preset_here(window, cx);
                }));
        div()
            .h(px(Metrics::HEADER_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .px(px(Metrics::PANEL_PADDING))
            .bg(rgb(palette.surface))
            .border_b_1()
            .border_color(crate::controls::separator(palette))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_w(px(0.0))
                    // Qt's lockup is mark, wordmark, version, spaced 8 px
                    // (`Header.qml:49-101`), and the mark is the owner's artwork tinted with the
                    // palette's accent so it follows the theme (D183).
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(Metrics::SPACING))
                            .child(
                                gpui::img(crate::brand::mark(&palette))
                                    .object_fit(gpui::ObjectFit::Contain)
                                    .w(px(crate::brand::MARK_BOX))
                                    .h(px(crate::brand::MARK_BOX)),
                            )
                            // Qt's wordmark, character for character: `Type.sizeHeading`, bold,
                            // 0.2 px of letter spacing, in `textPrimary` - the accent is on the
                            // mark and the version chip, not on the name (D186).
                            .child(
                                div()
                                    .text_size(px(TypeScale::HEADING))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .letter_spacing(px(0.2))
                                    .text_color(rgb(palette.text))
                                    .child("NextLayer"),
                            )
                            // The version chip: accent at 14 % and an accent outline at 55 %,
                            // the build's own version, as Qt prints `root.version`.
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .bg(crate::controls::alpha(palette.primary, 0.14))
                                    .border_1()
                                    .border_color(crate::controls::alpha(palette.primary, 0.55))
                                    .text_size(px(TypeScale::CAPTION))
                                    .line_height(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.primary))
                                    .child(env!("CARGO_PKG_VERSION").to_string()),
                            ),
                    )
                    .child(div().flex_none().w(px(12.0)))
                    .child(rule())
                    .child(div().flex_none().w(px(12.0)))
                    .child(self.file_button(palette, cx))
                    .child(div().flex_none().w(px(12.0)))
                    .child(rule())
                    .child(div().flex_none().w(px(12.0)))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text_dim))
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
                    .child(save_preset)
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
    ///
    /// Qt's header draws this one itself rather than through `Button.qml`: a
    /// `surfaceContainer` fill, an `outlineVariant` border, an 18 px `≡` in `textSecondary`
    /// and the word `File` in `sizeBody` - not the bold tracked caption of an action button
    /// (`Header.qml:92-139`).
    pub(super) fn file_button(
        &self,
        palette: crate::theme::Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let report = self.file_anchor.clone();
        let hovered_fill = crate::controls::hover_fill(palette);
        gpui::div()
            .id("file-menu")
            .relative()
            .flex_none()
            .h(px(Metrics::CONTROL_HEIGHT))
            .px(px(Metrics::SPACING))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .cursor_pointer()
            .hover(move |style| {
                style
                    .bg(hovered_fill)
                    .border_color(rgb(palette.edge_strong))
            })
            .child(icons::icon("menu", 18.0, palette.text_dim))
            .child(
                div()
                    .text_size(px(TypeScale::BODY))
                    .text_color(rgb(palette.text))
                    .child("File"),
            )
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
    /// `Home | Model | Preview | Device`: which screen the window shows (D144).
    ///
    /// Qt's header puts the four in one `surfaceContainer` capsule with an `outlineVariant`
    /// border and a 2 px inset; each entry is the same `Button` with `primary` set by the active
    /// mode, so the active one is the accent wash and accent border - not a solid accent chip
    /// (`Header.qml:180-227`).
    pub(super) fn mode_switch(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let has_preview = self.preview.read(cx).toolpath().is_some();
        let showing = self.preview.read(cx).show();
        let home = self.home_open;
        let device = self.device_open;
        let chip = |id: &'static str, label: &'static str, active: bool, enabled: bool| {
            crate::controls::action_button_shaped(
                id,
                label.to_owned(),
                None,
                active,
                enabled,
                palette,
                Metrics::CONTROL_HEIGHT - 4.0,
            )
        };

        gpui::div()
            .id("mode-switch")
            .flex_none()
            .h(px(Metrics::CONTROL_HEIGHT))
            .p(px(2.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            // Home is always available: it is where a plate is chosen, not a mode of the plate.
            .child(
                chip("mode-home", "Home", home, true)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.open_home(cx);
                    })),
            )
            .child(
                chip("mode-model", "Model", !home && !device && !showing, true)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.close_home(cx);
                        this.close_device(cx);
                        // A switch **sets** the mode; it does not toggle (D137).
                        if mode_wants_switch(this.preview.read(cx).show(), false) {
                            this.viewport
                                .update(cx, |viewport, cx| viewport.toggle_preview(cx));
                        }
                        cx.notify();
                    })),
            )
            .child(
                chip(
                    "mode-preview",
                    "Preview",
                    !home && !device && has_preview && showing,
                    has_preview,
                )
                .when(has_preview, |button| {
                    button.cursor_pointer().on_click(cx.listener(
                        |this, _: &ClickEvent, _window, cx| {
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
                        },
                    ))
                }),
            )
            // Device is always available, as Qt's chip is: with no printer configured it opens
            // on the sentence that says so, not on a dead control.
            .child(
                chip("mode-device", "Device", device, true)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.open_device(cx);
                    })),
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
