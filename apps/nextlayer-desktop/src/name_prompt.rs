// SPDX-License-Identifier: AGPL-3.0-or-later
//! Qt's `textPrompt`, for the one thing this application needs it for: renaming a plate.
//!
//! A modal card with a title, a text field (caret at the end) and an accept button. Enter
//! accepts, Escape cancels, and an empty field is a cancel rather than a name of "" — the
//! same rules the settings page and the preset card follow, because a prompt with its own
//! forgotten handling is how a field ends up behaving differently in two places.
//!
//! The window owns it: `Shell` keeps one entity, opens it with the plate's current name, and
//! does the rename when it says so. The prompt never touches the document, so a cancelled
//! rename cannot leave a half-applied edit behind.

use gpui::{
    ClickEvent, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, rgb,
};
use nextlayer_core::PlateId;

use crate::text_field::{self, TextField};
use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};

/// What the prompt tells the window.
pub enum NamePromptEvent {
    /// The person pressed the accept button or Enter, with this text.
    Accepted { plate: PlateId, name: String },
    /// Escape, cancel, or an empty field.
    Cancelled,
}

impl gpui::EventEmitter<NamePromptEvent> for NamePrompt {}

pub struct NamePrompt {
    plate: PlateId,
    title: String,
    accept_label: String,
    field: TextField,
    error: Option<String>,
    focus_handle: FocusHandle,
}

impl NamePrompt {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            plate: PlateId::default(),
            title: String::new(),
            accept_label: "OK".to_string(),
            field: TextField::default(),
            error: None,
            focus_handle: cx.focus_handle(),
        }
    }

    /// Points the prompt at a plate and pre-fills what it is called now.
    pub fn open(&mut self, plate: PlateId, title: &str, text: &str, accept: &str) {
        self.plate = plate;
        self.title = title.to_owned();
        self.accept_label = accept.to_owned();
        self.field = TextField::starting_from(text);
        self.error = None;
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
    }

    // What the headless tests drive it with: GPUI's harness cannot click into a field.
    #[cfg(test)]
    pub fn text(&self) -> &str {
        self.field.text()
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn type_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.field.set(text);
        cx.notify();
    }

    #[cfg(test)]
    pub fn accept(&mut self, cx: &mut Context<Self>) {
        self.submit(cx);
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let name = self.field.text().trim().to_owned();
        if name.is_empty() {
            self.error = Some("a plate needs a name".to_string());
            cx.notify();
            return;
        }
        cx.emit(NamePromptEvent::Accepted {
            plate: self.plate,
            name,
        });
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match text_field::typed(event) {
            text_field::Typed::Cancel => {
                cx.emit(NamePromptEvent::Cancelled);
                true
            }
            text_field::Typed::Accept => {
                self.submit(cx);
                true
            }
            text_field::Typed::Backspace => self.field.backspace(),
            text_field::Typed::Character(character) => self.field.push(character, |_| true),
            text_field::Typed::Other => false,
        }
    }

    fn button(
        &self,
        id: &'static str,
        label: String,
        accept: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let on_click = std::rc::Rc::new(on_click);
        div()
            .id(id)
            .h(px(Metrics::CONTROL_HEIGHT))
            .px(px(Metrics::CONTROL_PADDING_X))
            .flex()
            .items_center()
            .rounded(px(Metrics::RADIUS_SMALL))
            .cursor_pointer()
            .text_size(px(TypeScale::CAPTION))
            .bg(rgb(if accept {
                palette.primary
            } else {
                palette.surface_high
            }))
            .text_color(rgb(if accept {
                palette.on_primary
            } else {
                palette.text
            }))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                on_click(this, cx);
                cx.notify();
            }))
    }
}

impl Render for NamePrompt {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let error = self.error.clone();
        div()
            .flex()
            .flex_col()
            .font_family(FONT_FAMILY)
            .w(px(360.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.handle_key(event, cx) {
                    cx.notify();
                }
            }))
            .child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::PANEL_PADDING))
                    .text_size(px(TypeScale::HEADING))
                    .text_color(rgb(palette.text))
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::SPACING * 2.0))
                    .child(
                        div()
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .px(px(10.0))
                            .flex()
                            .items_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .bg(rgb(palette.surface_high))
                            .border_1()
                            .border_color(rgb(palette.primary))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text))
                            .child(format!("{}▏", self.field.text())),
                    ),
            )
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
                    .child(self.button(
                        "name-prompt-cancel",
                        "Cancel".to_string(),
                        false,
                        cx,
                        |_, cx| {
                            cx.emit(NamePromptEvent::Cancelled);
                        },
                    ))
                    .child(self.button(
                        "name-prompt-accept",
                        self.accept_label.clone(),
                        true,
                        cx,
                        |this, cx| this.submit(cx),
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, Entity, TestAppContext};

    fn prompt(cx: &mut TestAppContext) -> Entity<NamePrompt> {
        cx.update(|cx| cx.new(NamePrompt::new))
    }

    #[test]
    fn opening_pre_fills_the_name_it_was_given() {
        let mut app = TestAppContext::single();
        let prompt = prompt(&mut app);
        app.update(|cx| {
            prompt.update(cx, |prompt, _| {
                prompt.open(PlateId::default(), "Rename plate", "Plate 1", "Rename");
                assert_eq!(prompt.text(), "Plate 1");
                assert_eq!(prompt.accept_label, "Rename");
            });
        });
    }

    #[test]
    fn an_empty_name_is_refused_and_the_prompt_stays_open() {
        let mut app = TestAppContext::single();
        let prompt = prompt(&mut app);
        app.update(|cx| {
            prompt.update(cx, |prompt, cx| {
                prompt.open(PlateId::default(), "Rename plate", "   ", "Rename");
                prompt.accept(cx);
                assert_eq!(prompt.error.as_deref(), Some("a plate needs a name"));
            });
        });
    }
}
