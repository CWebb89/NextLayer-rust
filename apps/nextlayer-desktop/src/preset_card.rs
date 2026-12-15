// SPDX-License-Identifier: AGPL-3.0-or-later
//! The "save these settings as a preset" card.
//!
//! The settings page edits the numbers the selected machine, process and material spell out,
//! and those changes live for the session. This card is the one step that turns them into
//! something that survives a restart: a preset file of this application's own, named by the
//! person, based on the preset they were editing.
//!
//! It is a card over the viewport rather than a page, like the Qt application's
//! `PresetEditorDialog` and like the move card: it is a decision about one thing, and it
//! should not take the workspace away while it is made. What it shows is *what will be
//! written* — the settings that are actually set, with the person's changes folded in — not a
//! second copy of the settings page. There is nothing to edit here; the page already did that.

use gpui::{
    ClickEvent, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
    px, rgb,
};

use crate::slice_panel::{PresetKind, SlicePanel};
use crate::text_field::{self, TextField};
use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};

/// How tall the list of settings to be written may get before it scrolls.
const LIST_MAX_HEIGHT: f32 = 320.0;

/// What the card tells the window.
#[derive(Clone, Debug, PartialEq)]
pub enum PresetCardEvent {
    /// A preset was written; the window reports where and closes the card.
    Saved(std::path::PathBuf),
    /// Nothing was written: Escape, Cancel, or the close button.
    Closed,
}

impl gpui::EventEmitter<PresetCardEvent> for PresetCard {}

/// What a card's confirming press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardMode {
    /// Write the scope's settings as a new preset under the typed name.
    SaveAs,
    /// Rename the preset in force to the typed name.
    Rename,
}

pub struct PresetCard {
    slice: Entity<SlicePanel>,
    /// Held so the card redraws when the settings under it change.
    _slice_subscription: gpui::Subscription,
    /// Which of the three scopes this card saves.
    kind: PresetKind,
    /// What the card commits: a new preset, or a new name for the one in force.
    ///
    /// The reference has both (PresetEditorDialog.qml: "Save as" and "Rename") and they
    /// are the same three fields - scope, name, commit - so they are one card with two
    /// verbs rather than two cards that would have to be kept looking alike.
    mode: CardMode,
    /// The name being typed, starting as "<preset> (mine)".
    field: TextField,
    focus_handle: FocusHandle,
    /// The written-settings list's scroll, for the themed scrollbar (D211).
    scroll: gpui::ScrollHandle,
    /// Why the last save did not happen, until the next attempt.
    error: Option<String>,
}

impl PresetCard {
    pub fn new(cx: &mut Context<Self>, slice: Entity<SlicePanel>) -> Self {
        let subscription = cx.observe(&slice, |_, _, cx| cx.notify());
        Self {
            slice,
            _slice_subscription: subscription,
            kind: PresetKind::Process,
            mode: CardMode::SaveAs,
            field: TextField::default(),
            focus_handle: cx.focus_handle(),
            scroll: gpui::ScrollHandle::new(),
            error: None,
        }
    }

    /// Points the card at one scope and pre-fills a name that will not collide by accident.
    pub fn open(&mut self, kind: PresetKind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.mode = CardMode::SaveAs;
        self.error = None;
        let current = self.slice.read(cx).preset_name(kind).to_owned();
        self.field = TextField::starting_from(format!("{current} (mine)"));
        cx.notify();
    }

    /// Points the card at renaming the preset in force, prefilled with its own name.
    ///
    /// The dialog's Rename now reads its Name field (D211), so this door is kept only for the
    /// card's own rename verb.
    #[allow(dead_code)]
    pub fn open_rename(&mut self, kind: PresetKind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.mode = CardMode::Rename;
        self.error = None;
        let current = self.slice.read(cx).preset_name(kind).to_owned();
        self.field = TextField::starting_from(current);
        cx.notify();
    }
    // The four accessors below are what the headless tests drive the card with: GPUI's test
    // harness cannot click into a field, so the name is set and read directly.
    #[cfg(test)]
    pub fn kind(&self) -> PresetKind {
        self.kind
    }

    #[cfg(test)]
    pub fn name(&self) -> &str {
        self.field.text()
    }

    #[cfg(test)]
    pub fn set_name(&mut self, text: &str, cx: &mut Context<Self>) {
        self.field.set(text);
        cx.notify();
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
    }

    /// Writes the preset, or says why not. The error stays in the card: a save that failed is
    /// still a card full of the settings the person wanted saved.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Result<std::path::PathBuf, String> {
        let name = self.field.text().trim().to_owned();
        if name.is_empty() {
            self.error = Some("give the preset a name first".to_owned());
            cx.notify();
            return Err("give the preset a name first".to_owned());
        }
        let kind = self.kind;
        let rename = self.mode == CardMode::Rename;
        match self.slice.update(cx, |slice, cx| {
            if rename {
                slice.rename_preset(kind, &name, cx)
            } else {
                slice.save_preset_as(kind, &name, cx)
            }
        }) {
            Ok(path) => {
                self.error = None;
                cx.emit(PresetCardEvent::Saved(path.clone()));
                Ok(path)
            }
            Err(reason) => {
                self.error = Some(reason.clone());
                cx.notify();
                Err(reason)
            }
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(PresetCardEvent::Closed);
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match text_field::typed(event) {
            text_field::Typed::Cancel => {
                self.cancel(cx);
                true
            }
            text_field::Typed::Accept => {
                let _ = self.save(cx);
                true
            }
            text_field::Typed::Backspace => {
                self.field.backspace();
                cx.notify();
                true
            }
            text_field::Typed::Character(character) => {
                // A preset name takes anything printable: a person may want "2.4 0.6 · ABS".
                self.field
                    .push(character, |character| !character.is_control());
                cx.notify();
                true
            }
            text_field::Typed::Other => false,
        }
    }

    fn button(
        &self,
        id: &'static str,
        label: &str,
        accent: bool,
        cx: &Context<Self>,
        on_click: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        // Qt's `Button.qml`: Save primary, Cancel a plain outline - not two filled chips.
        crate::controls::action_button(id, label.to_owned(), accent, true, palette)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                on_click(this, cx);
            }))
    }
}

impl Render for PresetCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let kind = self.kind;
        let slice = self.slice.read(cx);
        let based_on = slice.preset_name(kind).to_owned();
        let values = slice.scope_values(kind);
        let dir = slice.preset_save_dir().unwrap_or_default();
        // The rows come from the surface, so they are in the page's order and say the same
        // thing twice in no way at all: one label, one value, one key.
        let labels: Vec<(String, String)> = nextlayer_hfw::settings::rows()
            .iter()
            .filter(|row| values.contains_key(&row.name))
            .map(|row| {
                let raw = values.get(&row.name).cloned().unwrap_or_default();
                let value = crate::settings_page::display_text(row, &raw);
                // A quantity carries the same suffix the settings row prints (`mm or %` for a
                // float-or-percentage); a share already ends in `%`, and a word is a word.
                let suffix = crate::settings_page::unit_suffix(row);
                let value = if suffix.is_empty() || value.ends_with('%') {
                    value
                } else {
                    format!("{value} {suffix}")
                };
                (row.label(), value)
            })
            .collect();
        let error = self.error.clone();

        let mut list = div()
            .id("preset-card-rows")
            .flex()
            .flex_col()
            .max_h(px(LIST_MAX_HEIGHT))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(Metrics::PANEL_PADDING));
        for (label, value) in labels {
            list = list.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .py(px(3.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text))
                            .child(value),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .font_family(FONT_FAMILY)
            .w(px(360.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            // Qt's card: `surfaceContainerLow` with an `outlineVariant` outline.
            .bg(rgb(palette.surface_low))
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
                    .child(format!("Save {} preset", kind.label().to_lowercase())),
            )
            .child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(2.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_dim))
                    .child(format!(
                        "based on {based_on} · {} setting{}",
                        values.len(),
                        if values.len() == 1 { "" } else { "s" }
                    )),
            )
            .child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::SPACING * 2.0))
                    .child(
                        div()
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .px(px(Metrics::SPACING))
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
            .child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::SPACING * 2.0))
                    .pb(px(Metrics::SPACING))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child("will be written"),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .max_h(px(LIST_MAX_HEIGHT))
                    .child(list)
                    .child(crate::controls::scrollbar(
                        "preset-card-scroll",
                        &self.scroll,
                        palette,
                    )),
            )
            .when(!dir.is_empty(), |card| {
                card.child(
                    div()
                        .px(px(Metrics::PANEL_PADDING))
                        .pt(px(Metrics::SPACING))
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .child(format!("into {dir}")),
                )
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
                        self.button("preset-card-cancel", "Cancel", false, cx, |this, cx| {
                            this.cancel(cx);
                        }),
                    )
                    .child(
                        self.button("preset-card-save", "Save", true, cx, |this, cx| {
                            let _ = this.save(cx);
                        }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::ToolpathState;
    use gpui::{AppContext, TestAppContext};
    use nextlayer_core::Document;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    fn card(cx: &mut TestAppContext, root: PathBuf) -> Entity<PresetCard> {
        cx.update(|cx| {
            let document = cx.new(|_| Document::new());
            let preview = cx.new(|_| ToolpathState::new());
            let slice = cx.new(|cx| SlicePanel::open(Some(root), cx, document, preview));
            cx.new(|cx| PresetCard::new(cx, slice))
        })
    }

    #[test]
    fn the_card_starts_on_the_preset_it_was_opened_for() {
        let mut app = TestAppContext::single();
        let dir = crate::slice_panel::scratch_store("card-open");
        let card = card(&mut app, dir.clone());
        card.update(&mut app, |card, cx| card.open(PresetKind::Process, cx));
        assert_eq!(
            card.read_with(&app, |card, _| card.kind()),
            PresetKind::Process
        );
        assert_eq!(
            card.read_with(&app, |card, _| card.name().to_owned()),
            "Test 0.2 (mine)",
            "the name should start from the preset being edited"
        );
        card.update(&mut app, |card, cx| card.set_name("Test 0.25", cx));
        assert_eq!(
            card.read_with(&app, |card, _| card.name().to_owned()),
            "Test 0.25"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_from_the_card_writes_the_file_and_says_so() {
        let mut app = TestAppContext::single();
        let dir = crate::slice_panel::scratch_store("card-save");
        let card = card(&mut app, dir.clone());
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = events.clone();
        let _subscription = app.update(|cx| {
            cx.subscribe(&card, move |_, event: &PresetCardEvent, _| {
                seen.borrow_mut().push(event.clone())
            })
        });
        card.update(&mut app, |card, cx| {
            card.open(PresetKind::Process, cx);
            card.set_name("Test 0.25", cx);
            let path = card.save(cx).expect("the save should work");
            assert!(path.is_file(), "no file at {}", path.display());
        });
        assert!(
            matches!(events.borrow().first(), Some(PresetCardEvent::Saved(path)) if path.is_file()),
            "the card did not announce the file it wrote: {:?}",
            events.borrow()
        );
        // And the file reads back as a preset, which is the only thing that makes it a save.
        let saved =
            nextlayer_hfw::library::Store::discover(&dir).expect("the store reads its new preset");
        assert!(
            saved
                .find(nextlayer_hfw::library::Kind::Process, "Test 0.25")
                .is_some()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_is_empty_is_refused_in_the_card() {
        let mut app = TestAppContext::single();
        let dir = crate::slice_panel::scratch_store("card-empty");
        let card = card(&mut app, dir.clone());
        card.update(&mut app, |card, cx| {
            card.open(PresetKind::Process, cx);
            card.set_name("   ", cx);
            assert!(card.save(cx).is_err());
            assert!(
                card.error().is_some_and(|reason| reason.contains("name")),
                "the card did not say what was wrong: {:?}",
                card.error()
            );
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
