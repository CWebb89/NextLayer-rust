// SPDX-License-Identifier: AGPL-3.0-or-later
//! Qt's `TextObjectDialog.qml`, drawn by the shell.
//!
//! Qt's shape, kept: a card 480 px wide, a title with a close glyph, one text field, Height and
//! Thickness side by side, how many fonts this machine has, a filter, the font list, then cancel
//! and add. What is not kept is the ResizeGrip: every card in this window is already draggable
//! and resizable (D196).
//!
//! The card is positioned by its own coordinates rather than by a flex container' + Q + 's centring,
//! because a card centred that way was measured and then not painted (D200).

use super::*;
use crate::text_dialog::Field;
use crate::text_field;

/// How tall the font list is: ten rows of Qt' + Q + 's 32 px row, the size the dialog' + Q + 's own
/// `ListView` is given once the fixed rows are subtracted from 620.
const FONT_LIST_HEIGHT: f32 = 216.0;
/// Qt's `height: Math.min(620, parent.height - xl * 2)`, against a window that is always
/// taller than the dialog.
const CARD_HEIGHT: f32 = 620.0;
/// The card' + Q + 's width, Qt' + Q + 's `width: 480`.
const CARD_WIDTH: f32 = 480.0;

impl Shell {
    /// The dim over the window and the card on it.
    pub(super) fn text_dialog_modal(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Qt: 480 wide and `min(620, parent.height - xl * 2)` tall, centred. Placed by its own
        // coordinates, the way the object settings dialog is: a card centred by a flex container
        // here was measured and then not painted at all (D200).
        let viewport = window.viewport_size();
        let left = ((f32::from(viewport.width) - CARD_WIDTH) / 2.0).max(Metrics::SPACING * 2.0);
        let top = ((f32::from(viewport.height) - CARD_HEIGHT) / 2.0).max(Metrics::SPACING * 2.0);
        div()
            .id("text-dialog-modal")
            .absolute()
            .inset_0()
            .when(self.text_dialog_open, |layer| {
                layer
                    .child(
                        div()
                            .id("text-dialog-dim")
                            .absolute()
                            .inset_0()
                            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                            .occlude()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_this, _: &MouseDownEvent, _window, _cx| {}),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(left))
                            .top(px(top))
                            .w(px(CARD_WIDTH))
                            .h(px(CARD_HEIGHT))
                            .child(self.text_dialog_card(cx)),
                    )
            })
    }

    fn text_dialog_caption(&self, text: impl Into<String>, cx: &Context<Self>) -> impl IntoElement {
        div()
            .text_size(px(TypeScale::CAPTION))
            .text_color(rgb(Theme::current(cx).palette.text_dim))
            .child(text.into())
    }

    /// One editable field: caption above, the value in a box, a caret at the end while it holds
    /// the focus. Pressing the box puts the caret in it.
    fn text_dialog_field(&self, field: Field, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let focused = self.text_dialog.focus_field == field;
        let value = self.text_dialog.value(field).to_owned();
        // Qt's `TextObjectDialog`: Height and Thickness are `NumberField`s with `decimals: 1`,
        // so `10` prints `10.0`; the filter carries a placeholder until something is typed
        // (D211).
        let (shown, placeholder) = if focused {
            (format!("{value}\u{258f}"), false)
        } else if matches!(field, Field::Height | Field::Thickness) {
            match value.trim().parse::<f32>() {
                Ok(number) if number.is_finite() => (format!("{number:.1}"), false),
                _ => (value, false),
            }
        } else if field == Field::Filter && value.trim().is_empty() {
            ("filter by family".to_owned(), true)
        } else {
            (value, false)
        };
        let id = match field {
            Field::Text => "text-dialog-text",
            Field::Height => "text-dialog-height",
            Field::Thickness => "text-dialog-thickness",
            Field::Filter => "text-dialog-filter",
        };
        div()
            .id(id)
            .h(px(Metrics::CONTROL_HEIGHT))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(if focused {
                palette.primary
            } else {
                palette.edge
            }))
            .text_size(px(TypeScale::CAPTION))
            .text_color(rgb(if placeholder {
                palette.text_muted
            } else {
                palette.text
            }))
            .child(shown)
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.text_dialog.set_field(field);
                cx.notify();
            }))
    }

    pub(super) fn text_dialog_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let shown = self.text_dialog.shown();
        let selected = self.text_dialog.selected();
        let count = shown.len();
        let error = self.text_dialog.error.clone();
        div()
            .flex()
            .flex_col()
            .font_family(FONT_FAMILY)
            .w_full()
            .h_full()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge_strong))
            // The card owns the keyboard while it is up: Escape cancels, Enter adds, Tab walks
            // the four fields (Qt's `focus: true` on the popup).
            .track_focus(&self.text_dialog_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.text_dialog_key(event) {
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::PANEL_PADDING))
                    .child(
                        div()
                            .text_size(px(TypeScale::HEADING))
                            .text_color(rgb(palette.text))
                            .child("Text"),
                    )
                    .child(
                        crate::controls::tool_button(
                            "text-dialog-close",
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
                                this.close_text_dialog(cx);
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(Metrics::SPACING))
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::PANEL_PADDING))
                    .child(self.text_dialog_caption("Text", cx))
                    .child(self.text_dialog_field(Field::Text, cx))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(Metrics::SPACING))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(Metrics::SPACING))
                                    .flex_1()
                                    .child(self.text_dialog_caption("Height", cx))
                                    .child(self.text_dialog_field(Field::Height, cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(Metrics::SPACING))
                                    .flex_1()
                                    .child(self.text_dialog_caption("Thickness", cx))
                                    .child(self.text_dialog_field(Field::Thickness, cx)),
                            ),
                    )
                    .child(self.text_dialog_caption(format!("{count} fonts"), cx))
                    .child(self.text_dialog_field(Field::Filter, cx)),
            )
            .child({
                let mut list = div()
                    .id("text-dialog-fonts")
                    .size_full()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.font_scroll);
                for index in shown {
                    let font = &self.text_dialog.fonts[index];
                    let picked = Some(index) == selected;
                    let hover = crate::controls::hover_fill(palette);
                    list = list.child(
                        div()
                            .id(gpui::SharedString::from(format!("font-{index}")))
                            .relative()
                            .flex_none()
                            .h(px(32.0))
                            .px(px(Metrics::SPACING))
                            .flex()
                            .items_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .cursor_pointer()
                            .text_size(px(TypeScale::CAPTION))
                            .when(picked, |row| {
                                row.bg(crate::controls::selected_fill(palette))
                            })
                            .when(!picked, |row| row.hover(move |style| style.bg(hover)))
                            .text_color(rgb(if picked {
                                palette.primary
                            } else {
                                palette.text
                            }))
                            .when(picked, |row| {
                                row.child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .top(px(4.0))
                                        .bottom(px(4.0))
                                        .w(px(3.0))
                                        .rounded(px(1.5))
                                        .bg(rgb(palette.primary)),
                                )
                            })
                            .child(font.family.clone())
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.text_dialog.chosen = index;
                                cx.notify();
                            })),
                    );
                }
                div()
                    .relative()
                    .flex_none()
                    .h(px(FONT_LIST_HEIGHT))
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::SPACING))
                    .child(list)
                    .child(crate::controls::scrollbar(
                        "text-dialog-fonts-scroll",
                        &self.font_scroll,
                        palette,
                    ))
            })
            .when_some(error, |card, reason| {
                card.child(
                    div()
                        .px(px(Metrics::PANEL_PADDING))
                        .pt(px(Metrics::SPACING))
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.error))
                        .child(reason),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(Metrics::SPACING))
                    .p(px(Metrics::PANEL_PADDING))
                    .child(
                        crate::controls::action_button(
                            "text-dialog-cancel",
                            "cancel",
                            false,
                            true,
                            palette,
                        )
                        .cursor_pointer()
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.close_text_dialog(cx);
                            },
                        )),
                    )
                    .child(
                        crate::controls::action_button(
                            "text-dialog-add",
                            "add",
                            true,
                            !self.text_dialog.text.is_empty() && count > 0,
                            palette,
                        )
                        .cursor_pointer()
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.add_text_from_dialog(cx);
                            },
                        )),
                    ),
            )
    }
}

impl Shell {
    /// Folds a keystroke into the dialog. Returns whether it was used.
    pub(super) fn text_dialog_key(&mut self, event: &KeyDownEvent) -> bool {
        match text_field::typed(event) {
            text_field::Typed::Cancel => {
                self.text_dialog_open = false;
                true
            }
            text_field::Typed::Accept => {
                self.text_dialog_request();
                true
            }
            text_field::Typed::Backspace => self.text_dialog.active_mut().backspace(),
            text_field::Typed::Character(character) => {
                let allow = match self.text_dialog.focus_field {
                    Field::Height | Field::Thickness => text_field::numeric,
                    _ => |character: char| !character.is_control(),
                };
                self.text_dialog.active_mut().push(character, allow)
            }
            text_field::Typed::Other => match event.keystroke.key.as_str() {
                "tab" => {
                    self.text_dialog.next_field();
                    true
                }
                _ => false,
            },
        }
    }

    /// What the dialog' + Q + 's numbers ask for right now, refused in the dialog itself.
    fn text_dialog_request(&mut self) -> Option<(String, f32, f32, String)> {
        match self.text_dialog.request() {
            Ok(request) => Some(request),
            Err(reason) => {
                self.text_dialog.error = Some(reason);
                None
            }
        }
    }

    /// Assembles the line with the engine and puts it on the plate.
    pub(super) fn add_text_from_dialog(&mut self, cx: &mut Context<Self>) {
        let Some((text, height_mm, thickness_mm, family)) = self.text_dialog_request() else {
            cx.notify();
            return;
        };
        match nextlayer_hfw::text::text_object(&text, height_mm, thickness_mm, &family) {
            Ok((mesh, width, font)) => {
                if self.add_text_object(text.clone(), mesh, cx).is_some() {
                    self.text_dialog_open = false;
                    self.say(
                        format!("added text {text} ({width:.1} mm wide, {})", font.family),
                        cx,
                    );
                } else {
                    self.say("the plate is locked".to_string(), cx);
                }
            }
            Err(error) => {
                let reason = format!("{error}");
                self.say(reason.clone(), cx);
                self.text_dialog.error = Some(reason);
            }
        }
        cx.notify();
    }

    pub(super) fn close_text_dialog(&mut self, cx: &mut Context<Self>) {
        self.text_dialog_open = false;
        cx.notify();
    }
}
