// SPDX-License-Identifier: AGPL-3.0-or-later
//! Qt's `ObjectSettingsDialog` (D99): what **one object** prints differently from the plate.
//!
//! The reference is `views/ObjectSettingsDialog.qml`, 865 lines, `min(720, w − 32) ×
//! min(680, h − 32)`, a non-modal popup: the header (the object's name, how many overrides,
//! collapse, close), a two-tab row (`Settings`, `Layer height`) with "Drop every override" at its
//! right end, and then either the list of settings this engine allows an object to override —
//! each row switching between "from the preset" and "this object" — or the layer-height band.
//!
//! What it edits is exactly what the slice reads: the document's [`ObjectSettings`] reaches the
//! engine through `nextlayer_hfw::slice::plate_from_objects`, so there is no second copy of a
//! value and no "saved but not applied" state (D99).
//!
//! Not built, on purpose and recorded in D99: the dialog's painting block (this document has no
//! paint channels at all — Qt's three paint layers are a separate feature), per-volume overrides
//! (no volume concept), the collapse-to-chip, and the drag-to-move header.

use super::*;
use crate::floating::PopupId;
use crate::text_field::{TextField, Typed};
use gpui::AnyElement;
use nextlayer_core::ObjectSettings;
use nextlayer_hfw::settings::{self, Overrides};

/// Which of the dialog's two pages is showing. Qt's `settingsTab` boolean, spelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ObjectSettingsTab {
    Settings,
    LayerHeight,
}

/// Which number of the layer-height band is being typed into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BandSlot {
    From,
    To,
    Height,
}

/// The field being typed into, if any.
#[derive(Clone, Debug)]
pub(super) enum ObjectSettingEditor {
    /// One setting's value on this object.
    Value { key: String, field: TextField },
    /// One of the band's three numbers.
    Band { slot: BandSlot, field: TextField },
}

/// The dialog's state. Held by the shell rather than by an entity of its own, the way the
/// rename field and the shortcut list are: it is a few fields over a document the shell already
/// owns, and an entity whose only job is to proxy would be a second place to keep in step.
#[derive(Clone, Debug, Default)]
pub(super) struct ObjectSettingsState {
    pub open: bool,
    /// The object being edited. Qt keeps `objectId` and reopens for another id; so does this.
    pub object: Option<ObjectId>,
    pub tab: Option<ObjectSettingsTab>,
    pub editing: Option<ObjectSettingEditor>,
    /// Why the last edit was refused, and the key it belongs to.
    pub error: Option<(String, String)>,
    /// The band's three numbers as they were last typed, kept between openings so a second band
    /// does not start from blank.
    pub band_from: TextField,
    pub band_to: TextField,
    pub band_height: TextField,
    /// What the last "Apply to the band" did.
    pub status: String,
}

impl ObjectSettingsState {
    fn tab(&self) -> ObjectSettingsTab {
        self.tab.unwrap_or(ObjectSettingsTab::Settings)
    }
}

impl Shell {
    /// Opens the dialog for the selection, as `Ctrl+Shift+P` and the drawer's `tune` button do.
    ///
    /// Qt refuses with a status line when nothing is selected rather than opening on nothing:
    /// the dialog's header is the object's name, so there is no dialog to open without one.
    pub fn open_object_settings(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.document.read(cx).selection() else {
            self.say("select an object first".to_string(), cx);
            cx.notify();
            return;
        };
        let previous = self.object_settings.object;
        if !self.object_settings.open {
            self.object_settings_needs_focus = true;
        }
        self.object_settings.open = true;
        self.object_settings.object = Some(id);
        self.object_settings.editing = None;
        self.object_settings.error = None;
        if previous != Some(id) {
            self.object_settings.tab = Some(ObjectSettingsTab::Settings);
            self.object_settings.status.clear();
        }
        cx.notify();
    }

    /// Opens it on the layer-height page, which is what Qt's `layers` rail tool does.
    pub fn open_object_layer_heights(&mut self, cx: &mut Context<Self>) {
        self.open_object_settings(cx);
        if self.object_settings.open {
            self.object_settings.tab = Some(ObjectSettingsTab::LayerHeight);
            cx.notify();
        }
    }

    pub fn close_object_settings(&mut self, cx: &mut Context<Self>) {
        if !self.object_settings.open {
            return;
        }
        self.object_settings.open = false;
        self.object_settings.editing = None;
        self.object_settings.error = None;
        self.object_settings_release_focus = true;
        cx.notify();
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn object_settings_is_open(&self) -> bool {
        self.object_settings.open
    }

    /// The layer height the profile in force slices at, which is what a band restates outside
    /// itself. `None` when no profile resolved, in which case the band cannot be built.
    fn object_settings_base(&self, cx: &App) -> Option<f64> {
        self.slice.read(cx).layer_height_mm()
    }

    /// Answers a keystroke while the dialog is open, and says whether it did.
    ///
    /// Called before the shortcut table: with a field open, `?` is a character before it is the
    /// shortcut list, and `Escape` closes the field before it clears the selection (D88's rule,
    /// applied to a dialog that can be typing).
    pub(super) fn handle_object_settings_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.object_settings.open {
            return false;
        }
        if self.object_settings.editing.is_none() {
            if event.keystroke.key == "escape" {
                self.close_object_settings(cx);
                return true;
            }
            return false;
        }
        match typed_key(event) {
            Typed::Cancel => {
                self.object_settings.editing = None;
                self.object_settings.error = None;
            }
            Typed::Accept => {
                // The text is taken out of the field *as it is now*, and the field is closed
                // before the write, so a refusal reopens nothing and the message has room.
                // The borrow of `field` ends here, so the text is taken and the field dropped before the
                // write: a refusal must not leave a dead editor behind.
                let editing = self.object_settings.editing.take();
                match editing {
                    Some(ObjectSettingEditor::Value { key, field }) => {
                        self.commit_object_value(&key, field.text(), cx);
                    }
                    Some(ObjectSettingEditor::Band { slot, field }) => {
                        let text = field.text().to_owned();
                        let stored = match slot {
                            BandSlot::From => &mut self.object_settings.band_from,
                            BandSlot::To => &mut self.object_settings.band_to,
                            BandSlot::Height => &mut self.object_settings.band_height,
                        };
                        stored.set(&text);
                    }
                    None => {}
                }
            }
            Typed::Backspace => match self.object_settings.editing.as_mut() {
                Some(ObjectSettingEditor::Value { field, .. })
                | Some(ObjectSettingEditor::Band { field, .. }) => {
                    field.backspace();
                }
                None => {}
            },
            Typed::Character(character) => {
                match self.object_settings.editing.as_mut() {
                    // A value is text: `45%`, `0.45mm`, `topmost_only`. The engine decides what
                    // it means, and it decides on commit, where the message has room.
                    Some(ObjectSettingEditor::Value { field, .. }) => {
                        field.push(character, |_| true);
                    }
                    // A band is a number, so the field takes what a number is made of.
                    Some(ObjectSettingEditor::Band { field, .. }) => {
                        field.push(character, |c| c.is_ascii_digit() || c == '.' || c == '-');
                    }
                    None => {}
                }
            }
            Typed::Other => {}
        }
        cx.notify();
        true
    }

    /// Writes one object's override, after the engine's own check.
    ///
    /// The check is `settings::Overrides`, the same type the settings page validates through, so
    /// a value the preset page would refuse is refused here with the same words — and what lands
    /// in the document is the *normalised* text (`45` becomes `45%` for a percentage), which is
    /// what the engine will read back.
    fn commit_object_value(&mut self, key: &str, text: &str, cx: &mut Context<Self>) {
        let Some(id) = self.object_settings.object else {
            return;
        };
        let mut checked = Overrides::new();
        if let Err(reason) = checked.set(key, text) {
            self.object_settings.error = Some((key.to_owned(), reason));
            return;
        }
        let value = checked.get(key).unwrap_or(text).to_owned();
        self.object_settings.error = None;
        let changed = self.document.update(cx, |document, cx| {
            let changed = document.set_object_setting(id, key, &value);
            if changed {
                cx.notify();
            }
            changed
        });
        if !changed {
            self.say("the plate is locked".to_string(), cx);
        }
        cx.notify();
    }

    /// The dialog's toggle: off gives the setting back to the plate, on starts the override at
    /// the value the plate already has, which is Qt's rule (`setOverride(name, current ?? true)`)
    /// and HFW's ("the object takes the plate's settings the first time an override reaches it").
    fn toggle_object_setting(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(id) = self.object_settings.object else {
            return;
        };
        let overridden = self
            .document
            .read(cx)
            .object_settings(id)
            .is_some_and(|settings| settings.value(key).is_some());
        if overridden {
            self.document.update(cx, |document, cx| {
                if document.clear_object_setting(id, key) {
                    cx.notify();
                }
            });
            self.object_settings.error = None;
            cx.notify();
            return;
        }
        let current = settings::row(key)
            .map(|row| {
                self.slice
                    .read(cx)
                    .effective_value(key, &row.default)
                    .to_owned()
            })
            .unwrap_or_default();
        let mut checked = Overrides::new();
        match checked.set(key, &current) {
            Ok(()) => {
                let value = checked.get(key).unwrap_or(&current).to_owned();
                self.document.update(cx, |document, cx| {
                    if document.set_object_setting(id, key, &value) {
                        cx.notify();
                    }
                });
                self.object_settings.error = None;
            }
            // A preset value the engine will not take for an object is worth saying out loud:
            // it means the row cannot be overridden until the preset is fixed.
            Err(reason) => self.object_settings.error = Some((key.to_owned(), reason)),
        }
        cx.notify();
    }

    /// Qt's "Drop every override": every setting back to the plate's. The layer heights and what
    /// a foreign file left behind are not overrides, and stay.
    fn drop_object_overrides(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.object_settings.object else {
            return;
        };
        self.document.update(cx, |document, cx| {
            if document.clear_object_overrides(id) {
                cx.notify();
            }
        });
        self.object_settings.editing = None;
        self.object_settings.error = None;
        cx.notify();
    }

    /// Applies the band the three fields hold, as Qt's "Apply to the band" does.
    fn apply_object_band(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.object_settings.object else {
            return;
        };
        let Some(base) = self.object_settings_base(cx) else {
            self.object_settings.status =
                "no profile: there is no layer height to build a band from".to_string();
            cx.notify();
            return;
        };
        let parse = |field: &TextField| field.text().trim().parse::<f64>().ok();
        let (Some(from), Some(to), Some(height)) = (
            parse(&self.object_settings.band_from),
            parse(&self.object_settings.band_to),
            parse(&self.object_settings.band_height),
        ) else {
            self.object_settings.status =
                "the band wants three numbers: from, to and a layer height".to_string();
            cx.notify();
            return;
        };
        let applied = self.document.update(cx, |document, cx| {
            let applied = document.set_layer_height_band(id, from, to, height, base);
            if applied {
                cx.notify();
            }
            applied
        });
        self.object_settings.status = if applied {
            format!("band {from}–{to} mm at {height} mm")
        } else {
            "the band is empty: it has to lie inside the object and be more than 0.0001 mm tall"
                .to_string()
        };
        cx.notify();
    }

    fn clear_object_layer_heights(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.object_settings.object else {
            return;
        };
        self.document.update(cx, |document, cx| {
            if document.set_layer_heights(id, Vec::new()) {
                cx.notify();
            }
        });
        self.object_settings.status = "back to the printer's layer height".to_string();
        cx.notify();
    }

    /// The dialog, or nothing while it is shut.
    pub(super) fn object_settings_dialog(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let state = &self.object_settings;
        if !state.open {
            return div().into_any_element();
        }
        let palette = Theme::current(cx).palette;
        let document = self.document.read(cx);
        let Some(id) = state.object else {
            return div().into_any_element();
        };
        let Some(object) = document.object(id) else {
            return div().into_any_element();
        };
        let name = object.name.clone();
        let recipe = object.settings.clone();
        let overrides = recipe.override_count();

        // Qt's size and place: `min(720, parent − 32 × 2) × min(680, parent − 32 × 2)`, centred,
        // and no dim behind it (`dim: false`). The window's own minimum is wider than the dialog,
        // so the `min` in Qt's formula never bites here and the size is fixed.
        const DIALOG_WIDTH: f32 = 720.0;
        const DIALOG_HEIGHT: f32 = 680.0;
        let viewport = window.viewport_size();
        let left = ((f32::from(viewport.width) - DIALOG_WIDTH) / 2.0).max(Metrics::SPACING * 2.0);
        let top = ((f32::from(viewport.height) - DIALOG_HEIGHT) / 2.0).max(Metrics::SPACING * 2.0);
        // Qt centres it; the owner' + chr(39) + 's rule is that a popup can be moved and resized once it is
        // open, so the centre is where it starts and the grip in its corner is where it grows
        // (D196).
        let offset = self.floating.offset(PopupId::ObjectSettings);
        let (dialog_width, dialog_height) = self
            .floating
            .size(PopupId::ObjectSettings)
            .unwrap_or((DIALOG_WIDTH, DIALOG_HEIGHT));
        let mut panel = div()
            .id("object-settings-dialog")
            .absolute()
            .left(px(left + offset.0))
            .top(px(top + offset.1))
            .w(px(dialog_width))
            .h(px(dialog_height))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _window, cx| {
                    this.floating
                        .grab_move(PopupId::ObjectSettings, event.position);
                    cx.notify();
                }),
            )
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_low))
            .border_1()
            .border_color(rgb(palette.edge))
            .shadow_lg()
            .font_family(FONT_FAMILY);

        // The header: the object's name, how many overrides, close. Qt's collapse-to-chip is not
        // built (D99), so there is one button where it has two.
        panel = panel.child(
            div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .px(px(Metrics::SPACING))
                .py(px(Metrics::SPACING * 0.75))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(TypeScale::HEADING))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(palette.text))
                        .child(name.clone()),
                )
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .child(match overrides {
                            1 => "1 override".to_string(),
                            count => format!("{count} overrides"),
                        }),
                )
                .child(
                    div()
                        .id("object-settings-close")
                        .w(px(Metrics::CONTROL_HEIGHT))
                        .h(px(Metrics::CONTROL_HEIGHT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(Metrics::RADIUS_SMALL))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(palette.surface_high)))
                        .child(crate::icons::icon("close", 18.0, palette.text_dim))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.close_object_settings(cx);
                        })),
                ),
        );

        // The tab row, with "Drop every override" at its right end.
        let tab = state.tab();
        let mut tabs = div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(Metrics::SPACING))
            .pb(px(Metrics::SPACING * 0.75));
        for (which, label) in [
            (ObjectSettingsTab::Settings, "Settings"),
            (ObjectSettingsTab::LayerHeight, "Layer height"),
        ] {
            let selected = tab == which;
            tabs = tabs.child(
                div()
                    .id(match which {
                        ObjectSettingsTab::Settings => "object-settings-tab",
                        ObjectSettingsTab::LayerHeight => "object-layers-tab",
                    })
                    .h(px(Metrics::CONTROL_HEIGHT))
                    .px(px(Metrics::SPACING * 1.5))
                    .flex()
                    .items_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .cursor_pointer()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(if selected {
                        palette.on_primary
                    } else {
                        palette.text
                    }))
                    .bg(rgb(if selected {
                        palette.primary
                    } else {
                        palette.surface_high
                    }))
                    .hover(|style| {
                        style.bg(rgb(if selected {
                            palette.primary
                        } else {
                            palette.surface_high
                        }))
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.object_settings.tab = Some(which);
                        this.object_settings.editing = None;
                        cx.notify();
                    })),
            );
        }
        let can_drop = overrides > 0;
        tabs = tabs.child(div().flex_1()).child(
            div()
                .id("object-settings-drop")
                .h(px(Metrics::CONTROL_HEIGHT))
                .px(px(Metrics::SPACING * 1.5))
                .flex()
                .items_center()
                .rounded(px(Metrics::RADIUS_SMALL))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(if can_drop {
                    palette.text
                } else {
                    palette.text_muted
                }))
                .when(can_drop, |button| {
                    button
                        .cursor_pointer()
                        .bg(rgb(palette.surface_high))
                        .hover(|style| style.bg(rgb(palette.surface_high)))
                })
                .child("Drop every override")
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    if this
                        .object_settings
                        .object
                        .and_then(|id| this.document.read(cx).object_settings(id))
                        .is_some_and(|settings| !settings.overrides.is_empty())
                    {
                        this.drop_object_overrides(cx);
                    }
                })),
        );
        // The dialog holds the keyboard while it is up: a field's characters and `Escape` are its
        // business, not the viewport's (`shortcuts_needs_focus` does the same for the `?` window).
        panel = panel
            .track_focus(&self.object_settings_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.handle_object_settings_key(event, cx);
            }))
            .child(tabs)
            .child(div().flex_none().h(px(1.0)).bg(rgb(palette.edge)));

        panel = match tab {
            ObjectSettingsTab::Settings => {
                panel.child(self.object_settings_list(&recipe, window, cx))
            }
            ObjectSettingsTab::LayerHeight => panel.child(self.object_layer_heights(&recipe, cx)),
        };

        // A grip in the corner, so the dialog can be made wide enough for its longest row.
        panel = panel.child(
            crate::floating::resize_grip(palette)
                .id(0x9200)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, event: &gpui::MouseDownEvent, _window, cx| {
                        let size = this
                            .floating
                            .size(PopupId::ObjectSettings)
                            .unwrap_or((DIALOG_WIDTH, DIALOG_HEIGHT));
                        this.floating
                            .grab_resize(PopupId::ObjectSettings, event.position, size);
                        cx.notify();
                    }),
                ),
        );

        // Keys while a field is open arrive at the shell; the dialog only has to show the caret.
        panel.into_any_element()
    }

    /// The list of settable rows and, under them, what a foreign file left behind.
    fn object_settings_list(
        &self,
        recipe: &ObjectSettings,
        _window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let palette = Theme::current(cx).palette;
        let state = &self.object_settings;
        let mut list = div()
            .id("object-settings-list")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .p(px(Metrics::SPACING))
            .flex()
            .flex_col()
            .gap(px(4.0));

        for row in settings::rows()
            .iter()
            .filter(|row| row.per_object && row.is_applied())
        {
            let key = row.name.clone();
            let value = recipe.value(&key).map(str::to_owned);
            let overridden = value.is_some();
            let shown = match &value {
                Some(value) => value.clone(),
                None => self
                    .slice
                    .read(cx)
                    .effective_value(&key, &row.default)
                    .to_owned(),
            };
            let editing = match &state.editing {
                Some(ObjectSettingEditor::Value {
                    key: editing,
                    field,
                }) if *editing == key => Some(field.text().to_owned()),
                _ => None,
            };
            let error = state
                .error
                .as_ref()
                .filter(|(name, _)| *name == key)
                .map(|(_, reason)| reason.clone());

            let mut line = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text))
                        .child(row.label()),
                )
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(if overridden {
                            palette.primary
                        } else {
                            palette.text_muted
                        }))
                        .child(if overridden {
                            "this object"
                        } else {
                            "from the preset"
                        }),
                );
            // Qt's `Toggle`: on means this object alone.
            let toggle_key = key.clone();
            line = line.child(
                div()
                    .id(format!("object-toggle-{}", key))
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded(px(2.0))
                    .border_1()
                    .border_color(rgb(if overridden {
                        palette.primary
                    } else {
                        palette.edge_strong
                    }))
                    .bg(rgb(if overridden {
                        palette.primary
                    } else {
                        palette.surface_high
                    }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(overridden, |box_| {
                        box_.child(crate::icons::icon("check", 14.0, palette.on_primary))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                        this.toggle_object_setting(&toggle_key, cx);
                    })),
            );

            let mut block = div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .px(px(6.0))
                .py(px(4.0))
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(rgb(if overridden {
                    palette.surface_container
                } else {
                    palette.surface_low
                }))
                .child(line);

            // Qt draws the editor only once the row is this object's (its row grows from 44 to
            // 76 px). The value is what a click edits.
            if overridden {
                let editing_now = editing.is_some();
                let text = editing.unwrap_or(shown);
                let edit_key = key.clone();
                let field = div()
                    .id(format!("object-value-{}", key))
                    .h(px(Metrics::CONTROL_HEIGHT - 8.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(palette.surface_high))
                    .border_1()
                    .border_color(rgb(if editing_now {
                        palette.primary
                    } else {
                        palette.edge
                    }))
                    .text_size(px(TypeScale::SMALL))
                    .text_color(rgb(palette.text))
                    .cursor_pointer()
                    .child(if editing_now {
                        format!("{text}▏")
                    } else {
                        text
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let start = this
                            .object_settings
                            .object
                            .and_then(|id| this.document.read(cx).object_settings(id))
                            .and_then(|settings| settings.value(&edit_key).map(str::to_owned))
                            .unwrap_or_default();
                        this.object_settings.editing = Some(ObjectSettingEditor::Value {
                            key: edit_key.clone(),
                            field: TextField::starting_from(start),
                        });
                        this.object_settings.error = None;
                        cx.notify();
                    }));
                block = block.child(field);
            }
            if let Some(reason) = error {
                block = block.child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.error))
                        .child(reason),
                );
            }
            list = list.child(block);
        }

        // What the file carried and this engine cannot use: read-only, and said plainly. It is
        // neither applied nor lost — a save writes it back out (D99).
        if !recipe.foreign.is_empty() {
            let mut kept = div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .mt(px(Metrics::SPACING))
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .child(format!(
                            "{} setting(s) from this object's file are not used here. They are \
                             kept and written back when the project is saved.",
                            recipe.foreign.len()
                        )),
                );
            for foreign in &recipe.foreign {
                kept = kept.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.text_dim))
                                .child(foreign.key.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.text_muted))
                                .child(foreign.value.clone()),
                        ),
                );
            }
            list = list.child(kept);
        }
        list.into_any_element()
    }

    /// The layer-height page: the profile's count, the band, and back to uniform.
    fn object_layer_heights(&self, recipe: &ObjectSettings, cx: &Context<Self>) -> AnyElement {
        let palette = Theme::current(cx).palette;
        let state = &self.object_settings;
        let bands = recipe.layer_heights.len();
        let field_for = |slot: BandSlot, text: &str| -> AnyElement {
            let editing = match &state.editing {
                Some(ObjectSettingEditor::Band {
                    slot: editing,
                    field,
                    ..
                }) if *editing == slot => Some(field.text().to_owned()),
                _ => None,
            };
            let showing = editing.clone().unwrap_or_else(|| text.to_owned());
            div()
                .id(match slot {
                    BandSlot::From => "band-from",
                    BandSlot::To => "band-to",
                    BandSlot::Height => "band-height",
                })
                .w(px(120.0))
                .h(px(Metrics::CONTROL_HEIGHT))
                .px(px(8.0))
                .flex()
                .items_center()
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(rgb(palette.surface_high))
                .border_1()
                .border_color(rgb(if editing.is_some() {
                    palette.primary
                } else {
                    palette.edge
                }))
                .text_size(px(TypeScale::SMALL))
                .text_color(rgb(palette.text))
                .cursor_pointer()
                .child(if editing.is_some() {
                    format!("{showing}▏")
                } else {
                    showing
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let start = match slot {
                        BandSlot::From => this.object_settings.band_from.text().to_owned(),
                        BandSlot::To => this.object_settings.band_to.text().to_owned(),
                        BandSlot::Height => this.object_settings.band_height.text().to_owned(),
                    };
                    this.object_settings.editing = Some(ObjectSettingEditor::Band {
                        slot,
                        field: TextField::starting_from(start),
                    });
                    cx.notify();
                }))
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h(px(0.0))
            .p(px(Metrics::SPACING))
            .flex()
            .flex_col()
            .gap(px(Metrics::SPACING))
            .child(
                div()
                    .text_size(px(TypeScale::SMALL))
                    .text_color(rgb(palette.text))
                    .child(if bands > 0 {
                        format!("This object has its own layer height profile ({bands} bands)")
                    } else {
                        "This object uses the printer's layer height".to_string()
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .w(px(90.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child("Band from"),
                    )
                    .child(field_for(BandSlot::From, "0"))
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child("to"),
                    )
                    .child(field_for(BandSlot::To, "0"))
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child("mm"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .w(px(90.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child("Layer height"),
                    )
                    .child(field_for(BandSlot::Height, "0.2"))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child("mm inside the band"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("object-band-apply")
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .px(px(Metrics::SPACING * 1.5))
                            .flex()
                            .items_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .cursor_pointer()
                            .bg(rgb(palette.primary))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.on_primary))
                            .child("Apply to the band")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.apply_object_band(cx);
                            })),
                    )
                    .child({
                        let enabled = bands > 0;
                        div()
                            .id("object-band-uniform")
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .px(px(Metrics::SPACING * 1.5))
                            .flex()
                            .items_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(if enabled {
                                palette.text
                            } else {
                                palette.text_muted
                            }))
                            .when(enabled, |button| {
                                button
                                    .cursor_pointer()
                                    .bg(rgb(palette.surface_high))
                                    .hover(|style| style.bg(rgb(palette.surface_high)))
                            })
                            .child("Back to uniform")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                if this
                                    .object_settings
                                    .object
                                    .and_then(|id| this.document.read(cx).object_settings(id))
                                    .is_some_and(|settings| !settings.layer_heights.is_empty())
                                {
                                    this.clear_object_layer_heights(cx);
                                }
                            }))
                    }),
            )
            .child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(state.status.clone()),
            )
            .into_any_element()
    }
}

/// `text_field::typed`, spelled so the match arms above read as key meanings.
fn typed_key(event: &KeyDownEvent) -> Typed {
    crate::text_field::typed(event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestApp;

    /// A shell on the fixture bundle, drawn once, with a 20 mm cube on the plate.
    fn shell_with_a_cube(app: &mut TestApp) -> gpui::TestAppWindow<Shell> {
        let library =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        window.update(|shell, _window, cx| {
            let mesh = nextlayer_core::ModelMesh {
                positions: vec![[0.0, 0.0, 0.0]; 3],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                min_mm: [0.0; 3],
                max_mm: [20.0; 3],
            };
            shell.document.update(cx, |document, cx| {
                document.add_placed("cube.stl", mesh, nextlayer_core::Placement::IDENTITY);
                cx.notify();
            });
            shell.execute(Command::Select(1), cx);
        });
        window
    }

    #[test]
    fn the_dialog_opens_on_the_selection_and_refuses_to_open_on_nothing() {
        // Qt refuses with a status line when nothing is selected rather than opening on
        // nothing: its header is the object's name, so there is no dialog without one.
        let mut app = TestApp::new();
        let mut window = shell_with_a_cube(&mut app);
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::ObjectSettings("open".to_owned()), cx),
                "ok object-settings open"
            );
            assert!(shell.object_settings_is_open());
            assert_eq!(
                shell.execute(Command::ObjectSettings("close".to_owned()), cx),
                "ok object-settings shut"
            );
            assert!(!shell.object_settings_is_open());

            // Nothing selected: the dialog does not open, and the reason is on the status bar.
            shell.execute(Command::SelectAll, cx);
            shell.document.update(cx, |document, cx| {
                document.select(None);
                cx.notify();
            });
            assert_eq!(
                shell.execute(Command::ObjectSettings("open".to_owned()), cx),
                "error no object is selected"
            );
            assert!(!shell.object_settings_is_open());
        });
    }

    #[test]
    fn a_value_typed_at_the_channel_becomes_an_override_and_resets_back() {
        // D99: a row's toggle and its field are one setting each. The value is checked and
        // normalised by the same `Overrides` type the settings page uses, so a value typed here
        // and a value typed there are stored in one spelling. (The *engine's* spelling is
        // `key_value`'s, and the file round trip in `nextlayer-hfw` proves that one.)
        let mut app = TestApp::new();
        let mut window = shell_with_a_cube(&mut app);
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(
                    Command::ObjectSetting {
                        key: "walls".to_owned(),
                        value: "5".to_owned(),
                    },
                    cx
                ),
                "ok walls = 5"
            );
            assert_eq!(
                shell.execute(
                    Command::ObjectSetting {
                        key: "infill_density".to_owned(),
                        value: "45".to_owned(),
                    },
                    cx
                ),
                "ok infill_density = 45",
                "the value is checked and stored as the settings page stores it"
            );
            let settings = shell
                .document
                .read(cx)
                .selected()
                .map(|object| object.settings.clone())
                .expect("the object");
            assert_eq!(settings.value("walls"), Some("5"));
            assert_eq!(settings.value("infill_density"), Some("45"));
            assert_eq!(
                shell.execute(Command::ObjectReset("walls".to_owned()), cx),
                "ok walls back to the plate's"
            );
            assert!(
                shell
                    .document
                    .read(cx)
                    .selected()
                    .is_some_and(|object| object.settings.value("walls").is_none())
            );
        });
    }

    #[test]
    fn escape_closes_the_dialog_and_a_typed_value_lands_on_the_object() {
        // The dialog takes the keyboard while it is up, so `Escape` closes it instead of reaching
        // the viewport, where it would clear the selection — and a character typed at the
        // value field belongs to the field (D99).
        let mut app = TestApp::new();
        let mut window = shell_with_a_cube(&mut app);
        window.update(|shell, _window, cx| {
            shell.execute(Command::ObjectSettings("open".to_owned()), cx);
            cx.notify();
        });
        window.draw();
        window.update(|shell, _window, cx| {
            assert!(shell.object_settings_is_open());
            // An override exists, so the row has a field a person could type into.
            let id = shell.document.read(cx).selection().expect("a selection");
            shell.document.update(cx, |document, cx| {
                document.set_object_setting(id, "walls", "4");
                cx.notify();
            });
            shell.object_settings.editing = Some(ObjectSettingEditor::Value {
                key: "walls".to_owned(),
                field: crate::text_field::TextField::starting_from("4"),
            });
            cx.notify();
        });
        window.simulate_input("3");
        window.update(|shell, _window, _cx| {
            let text = match &shell.object_settings.editing {
                Some(ObjectSettingEditor::Value { field, .. }) => field.text().to_owned(),
                other => panic!("the field should be open: {other:?}"),
            };
            assert_eq!(text, "43", "the character went into the field");
        });
        window.simulate_keystroke("enter");
        window.update(|shell, _window, cx| {
            assert!(
                shell.object_settings.editing.is_none(),
                "Enter commits and closes the field"
            );
            assert_eq!(
                shell
                    .document
                    .read(cx)
                    .selected()
                    .and_then(|object| object.settings.value("walls").map(str::to_owned)),
                Some("43".to_owned()),
                "and the value is on the object"
            );
        });
        window.simulate_keystroke("escape");
        window.update(|shell, _window, cx| {
            assert!(
                !shell.object_settings_is_open(),
                "Escape closes the dialog rather than clearing the selection"
            );
            assert!(
                shell.document.read(cx).selection().is_some(),
                "the selection is still the dialog's object"
            );
        });
    }

    #[test]
    fn a_refused_value_says_why_and_writes_nothing() {
        let mut app = TestApp::new();
        let mut window = shell_with_a_cube(&mut app);
        window.update(|shell, _window, cx| {
            let answer = shell.execute(
                Command::ObjectSetting {
                    key: "walls".to_owned(),
                    value: "lots".to_owned(),
                },
                cx,
            );
            assert!(answer.starts_with("error "), "{answer}");
            assert_eq!(
                shell
                    .document
                    .read(cx)
                    .selected()
                    .map(|object| object.settings.override_count()),
                Some(0),
                "a refused value is not stored"
            );
            let answer = shell.execute(
                Command::ObjectSetting {
                    key: "not_a_setting".to_owned(),
                    value: "1".to_owned(),
                },
                cx,
            );
            assert!(answer.contains("not a setting"), "{answer}");
        });
    }

    #[test]
    fn the_band_writes_a_profile_that_covers_the_object() {
        let mut app = TestApp::new();
        let mut window = shell_with_a_cube(&mut app);
        window.update(|shell, _window, cx| {
            let base = shell.slice.read(cx).layer_height_mm();
            assert!(base.is_some(), "the fixture bundle resolves a profile");
            let answer = shell.execute(
                Command::ObjectBand {
                    from: 5.0,
                    to: 15.0,
                    height: 0.3,
                },
                cx,
            );
            assert!(answer.starts_with("ok band"), "{answer}");
            let profile = shell
                .document
                .read(cx)
                .selected()
                .map(|object| object.settings.layer_heights.clone())
                .expect("the object");
            assert_eq!(profile.first().map(|(_, h)| *h), base, "the base outside");
            assert!(
                profile.iter().any(|(_, h)| (*h - 0.3).abs() < 1e-9),
                "the band's height inside"
            );
            assert_eq!(
                shell.execute(Command::ObjectUniform, cx),
                "ok back to the printer's layer height"
            );
            assert!(
                shell
                    .document
                    .read(cx)
                    .selected()
                    .is_some_and(|object| object.settings.layer_heights.is_empty())
            );
        });
    }
}
