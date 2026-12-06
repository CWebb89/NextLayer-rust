// SPDX-License-Identifier: AGPL-3.0-or-later
//! The close guard: Qt's "Save this plate before closing?" card.
//!
//! The application could lose work silently until D96: nothing tracked whether the document
//! matched its file, and closing — the window's close button, the compositor, `Ctrl+Q` or a
//! script's `quit` — simply went. Qt asks, and its design is worth copying exactly
//! (`src/main.cpp`'s `CloseGuard` filter and `main.qml`'s card at 2415–2530):
//!
//! - `PlateDocument.modified` decides whether there is a question at all.
//! - A **second** close request while the card is up is an *answer* — discard — because
//!   otherwise a window with unsaved work could only be closed by a pointer on the right pixel.
//! - The card says what is at stake: the object count, the file it would be written to, and
//!   "Nothing is saved until you say so."
//! - Its own keys, handled by the card rather than the shortcut table (Qt does the same: the
//!   guard is not in its `shortcutList`): `S` saves and closes, `D` discards, `Esc` cancels.
//!
//! One deliberate difference is recorded in D96: Qt also opens the save dialog and closes after
//! it, which this does too — but this application has no "save" for a plate that was never
//! saved, so "Save and close" with no file yet is the same save dialog the File menu opens.

use super::*;

impl Shell {
    /// The platform asked to close the window: `true` lets it go (Qt's `CloseGuard::eventFilter`).
    ///
    /// Public because the control channel's `quit` asks the same question: a script that quits a
    /// dirty window should meet the card, not a silent loss.
    pub fn close_requested(&mut self, cx: &mut Context<Self>) -> bool {
        if self.close_allowed {
            return true;
        }
        if self.close_guard_open {
            // A second request while the question is on screen is the answer: discard. Qt does
            // this so that a window with unsaved work can be closed without a pointer.
            self.close_allowed = true;
            self.close_guard_open = false;
            cx.notify();
            return true;
        }
        if !self.document.read(cx).modified() {
            return true;
        }
        self.open_close_guard(cx);
        false
    }

    /// Puts the question on screen and gives it the keyboard.
    pub fn open_close_guard(&mut self, cx: &mut Context<Self>) {
        self.close_guard_open = true;
        self.close_guard_needs_focus = true;
        self.close_when_saved = false;
        cx.notify();
    }

    /// `Escape`, or the card's own Cancel: stay, with the work still unsaved.
    pub fn cancel_close_guard(&mut self, cx: &mut Context<Self>) {
        if !self.close_guard_open {
            return;
        }
        self.close_guard_open = false;
        self.close_guard_needs_focus = false;
        self.close_when_saved = false;
        // The card had the keyboard; it goes back to the viewport, or the next key arrives
        // nowhere. `render` does it, because it is where a `Window` is in hand.
        self.shortcuts_release_focus = true;
        cx.notify();
    }

    /// `D`, or the card's Discard: throw the unsaved changes away and close.
    ///
    /// The window is *removed* rather than quit: gpui quits when its last window closes
    /// (`QuitMode::LastWindowClosed`), and removing the window is what drops the shell — and the
    /// control server inside it, whose socket must not outlive the window (D96).
    pub fn discard_and_close(&mut self, cx: &mut Context<Self>) {
        self.close_guard_open = false;
        self.close_guard_needs_focus = false;
        self.close_allowed = true;
        self.close_now = true;
        cx.notify();
    }

    /// `S`, or the card's Save and close.
    ///
    /// With a file to write to, the plate is saved and the window goes. Without one, the save
    /// dialog opens and [`Shell::close_when_saved`] closes the window on the frame the save
    /// lands — Qt's `saveThenClose` does the same.
    pub fn save_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.slice.read(cx).saved_project().is_some() {
            self.save_project_and_close(cx);
            return;
        }
        self.close_guard_open = false;
        self.close_guard_needs_focus = false;
        self.close_when_saved = true;
        self.slice
            .update(cx, |slice, cx| slice.save_project_dialog(window, cx));
        cx.notify();
    }

    /// The half of "Save and close" that needs no `Window`: write to the project's own file and
    /// close. Returns whether the window is going, so the control channel can answer with what
    /// actually happened rather than with what it hoped would happen (D96).
    pub fn save_project_and_close(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.slice.read(cx).saved_project().map(Path::to_path_buf) else {
            return false;
        };
        match self
            .slice
            .update(cx, |slice, cx| slice.save_project_path(&path, cx))
        {
            Ok(written) => {
                self.notice = Some(format!("saved {}", written.display()));
                self.discard_and_close(cx);
                true
            }
            Err(reason) => {
                // A save that failed must not close the window on work it did not write.
                self.notice = Some(format!("could not save: {reason}"));
                self.close_guard_open = false;
                self.close_when_saved = false;
                self.shortcuts_release_focus = true;
                cx.notify();
                false
            }
        }
    }

    /// Whether the card is up, for the control channel and the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn close_guard_is_open(&self) -> bool {
        self.close_guard_open
    }

    /// The card, or an empty element while it is shut.
    pub(super) fn close_guard(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        if !self.close_guard_open {
            return div().into_any_element();
        }
        let document = self.document.read(cx);
        let count = document.objects().len();
        let path = self.slice.read(cx).saved_project().map(Path::to_path_buf);

        // Qt's body line: what is at stake, and where it would go.
        let mut body = if count == 1 {
            "1 object on the plate".to_string()
        } else {
            format!("{count} objects on the plate")
        };
        if let Some(path) = &path {
            body.push_str(&format!(", last saved to {}", path.display()));
        }
        body.push('.');

        let button = |id: &'static str, label: &'static str, primary: bool| {
            let (fill, ink) = if primary {
                (palette.primary, palette.on_primary)
            } else {
                (palette.surface_high, palette.text)
            };
            let mut element = div()
                .id(id)
                .flex_none()
                .h(px(Metrics::CONTROL_HEIGHT))
                .px(px(Metrics::CONTROL_PADDING_X))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(rgb(fill))
                .text_size(px(TypeScale::SMALL))
                .text_color(rgb(ink))
                .cursor_pointer();
            if !primary {
                element = element.hover(move |style| style.bg(rgb(palette.surface_container)));
            }
            element.child(label)
        };

        div()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .flex()
            .items_center()
            .justify_center()
            // Qt's `dim: true`: the work behind the question is visibly not in play.
            .bg(gpui::rgba(0x00000080))
            // The card takes the keyboard while it is up, so `Esc` cancels the question rather
            // than reaching the viewport, where it would only clear the selection.
            .track_focus(&self.close_guard_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                match key {
                    "escape" => this.cancel_close_guard(cx),
                    "d" => this.discard_and_close(cx),
                    "s" => this.save_and_close(window, cx),
                    _ => {}
                }
            }))
            .child(
                div()
                    .w(px(560.0))
                    .max_w(relative(0.9))
                    .flex()
                    .flex_col()
                    .gap(px(Metrics::SPACING))
                    // Qt: `Metrics.xl` of margin, `surfaceContainerLow`, and a
                    // `Metrics.borderWidth` border in `Colors.outlineVariant`.
                    .p(px(16.0))
                    .rounded(px(Metrics::RADIUS_MEDIUM))
                    .bg(rgb(palette.surface_low))
                    .border_1()
                    .border_color(rgb(palette.edge))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(Metrics::SPACING))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(TypeScale::HEADING))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(palette.text))
                                    .child("Save this plate before closing?"),
                            )
                            .child(
                                div()
                                    .id("close-guard-cancel-x")
                                    .w(px(Metrics::CONTROL_HEIGHT))
                                    .h(px(Metrics::CONTROL_HEIGHT))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(palette.surface_high)))
                                    .child(icons::icon("close", 18.0, palette.text_dim))
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.cancel_close_guard(cx);
                                    })),
                            ),
                    )
                    .child(div().h(px(1.0)).bg(rgb(palette.edge)))
                    .child(
                        div()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text_dim))
                            .child(body),
                    )
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child(
                                "Nothing is saved until you say so. Closing without saving \
                                 loses this plate.",
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                button("close-guard-save", "Save and close  S", true).on_click(
                                    cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.save_and_close(window, cx);
                                    }),
                                ),
                            )
                            .child(button("close-guard-discard", "Discard  D", false).on_click(
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.discard_and_close(cx);
                                }),
                            ))
                            .child(div().flex_1())
                            .child(button("close-guard-cancel", "Cancel  Esc", false).on_click(
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.cancel_close_guard(cx);
                                }),
                            )),
                    ),
            )
            .into_any_element()
    }
}
