// SPDX-License-Identifier: AGPL-3.0-or-later
//! The settings page: what will slice the plate, 370 rows of it.
//!
//! The shape is the Qt application's, because it is the shape the reference slicers
//! settled on and a settings page is not where to be original:
//!
//! * the three presets in force at the top, so the page always answers "what will this
//!   slice with" before it shows a number;
//! * the locations as a strip (`Print 216 · Filament 63 · Printer 66 · Engine 31`), each
//!   with a dot when something in it has been changed;
//! * `N changed` and a reset, next to the search that filters every location at once;
//! * one scroll of rows — label left, typed editor right, a revert arrow on the rows that
//!   have been changed, and sections for HFW's own sub-categories.
//!
//! Two things are deliberate and worth stating:
//!
//! 1. **Rows HFW reports as unimplemented are shown, dimmed, and cannot be edited.** This
//!    engine's surface says `applied`, `partial`, `missing` or `n/a` for every setting;
//!    hiding the unimplemented ones would make the page look complete, and showing them
//!    editable would make it lie. `missing` rows say so.
//! 2. **The page does not own the values.** `SlicePanel` does, because that is what
//!    slices: this page reads and writes through it, so a number typed here is the number
//!    the next G-code is written with. There is no second copy to drift.

use gpui::{
    App, ClickEvent, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Subscription, Window,
    div, prelude::FluentBuilder, px, rgb,
};
use nextlayer_hfw::layout;
use nextlayer_hfw::settings::{self, Kind, SettingRow};

use crate::slice_panel::SlicePanel;
use crate::text_field::{self, TextField, Typed};
use crate::theme::{FONT_FAMILY, LengthUnit, Metrics, Theme, TypeScale};

/// Width of the row's control cell, measured in the reference frame: 227 × 38.
const EDITOR_WIDTH: f32 = 227.0;
/// One line of the row list: rows and section headings share it, which is what lets the
/// page build only the lines that fit on screen.
const LINE_HEIGHT: f32 = 40.0;
/// Height of the control inside a row, from the same measurement.
const FIELD_HEIGHT: f32 = 38.0;
/// Material Design's magnifier, from the Nerd Font glyph set the UI font carries.
/// Checked with `fc-list ":charset=f0349"`: the plain `U+26B2` a first draft used is not
/// in JetBrainsMono Nerd Font Mono and drew as an empty box.
pub(crate) const ICON_SEARCH: &str = "\u{f0349}";

/// What the keyboard is talking to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    /// Nothing: the page is a list to scroll.
    Rows,
    /// The search field.
    Search,
    /// One row's editor.
    Row,
}

struct Editing {
    name: String,
    field: TextField,
}

pub struct SettingsPage {
    slice: Entity<SlicePanel>,
    focus_handle: FocusHandle,
    location: String,
    /// Which page of the layout is on screen: `surface`, `structure`, … (D72).
    ///
    /// The paper the rows are printed on is Qt's `settings-layout.json`, not HFW's
    /// location + category grouping, so this is state of its own and the location only
    /// decides which tab of that file applies.
    page: &'static str,
    search: TextField,
    focus: Focus,
    editing: Option<Editing>,
    /// Why the last edit was refused, and the row it belongs to.
    error: Option<(String, String)>,
    /// Whether the search field is showing in the page row. Qt's magnifier swaps it in and out
    /// of that row rather than giving the panel a permanent extra line (D74).
    searching: bool,
    /// Scrolling state of the row list; a scroll of 370 rows is the page's main surface.
    scroll: ScrollHandle,
    /// How tall the row list was last frame, so this frame can build only the lines that fit.
    list_height: std::rc::Rc<std::cell::Cell<f32>>,
    /// True when this page is drawn inside the preset dialog rather than as the sidebar: the
    /// same editors, without the tab strip and the search row, because the dialog already
    /// says which scope it is showing.
    compact: bool,
    _profile_subscription: Subscription,
    /// Whether the page held the keyboard on the previous frame, so a frame can see
    /// focus leave and commit the open editor as Qt's `NumberField` does (D220).
    focused: bool,
}

/// One line of the settings scroll: a section heading, or a setting.
enum Line {
    Heading(String),
    Row(&'static SettingRow),
}

/// The page a scope opens on: the layout's first, which is `Surface` for the process.
fn first_page(location: &str) -> &'static str {
    let tab = layout::tab_for_location(location).unwrap_or("process");
    layout::pages(tab)
        .first()
        .map(|page| page.key)
        .unwrap_or("")
}

/// A scroll offset of zero, written once so the reset reads as a reset.
fn zero_offset() -> gpui::Point<gpui::Pixels> {
    gpui::point(px(0.0), px(0.0))
}

pub struct ShowChanges;
impl gpui::EventEmitter<ShowChanges> for SettingsPage {}

/// A press on the strip's `list` glyph: Qt opens its object drawer there.
pub struct ShowObjects;
impl gpui::EventEmitter<ShowObjects> for SettingsPage {}

impl SettingsPage {
    pub fn new(cx: &mut Context<Self>, slice: Entity<SlicePanel>) -> Self {
        // A profile change is a change to every row's value, so the page redraws.
        let subscription = cx.observe(&slice, |_, _, cx| cx.notify());
        let location = settings::locations()
            .first()
            .cloned()
            .unwrap_or_else(|| "Print".to_owned());
        Self {
            slice,
            focus_handle: cx.focus_handle(),
            page: first_page(&location),
            location,
            search: TextField::starting_from(""),
            focus: Focus::Rows,
            editing: None,
            error: None,
            searching: false,
            scroll: ScrollHandle::new(),
            list_height: Default::default(),
            compact: false,
            _profile_subscription: subscription,
            focused: false,
        }
    }

    /// Draws the page as the preset dialog's body: one scope, no tabs, no search.
    pub fn as_compact(&mut self, location: &str, cx: &mut Context<Self>) {
        self.compact = true;
        self.show_location(location, cx);
    }

    /// The location strip's active entry.
    pub fn location(&self) -> &str {
        &self.location
    }

    /// Selects a location, ending any edit: a row can disappear under an editor.
    ///
    /// The docked page only ever shows `Print`: it is the process page, as the Qt
    /// application's sidebar is. The other locations belong to the gear windows, where
    /// `as_compact` puts them.
    pub fn show_location(&mut self, location: &str, cx: &mut Context<Self>) {
        let location = if self.compact { location } else { "Print" };
        if settings::locations().iter().any(|entry| entry == location) {
            self.commit_focus_loss(cx);
            self.location = location.to_owned();
            self.page = first_page(location);
            self.scroll.set_offset(zero_offset());
            self.editing = None;
            self.focus = Focus::Rows;
            cx.notify();
        }
    }

    /// Puts text in the search box, as typing it would: the page filters to matching rows.
    pub fn search_for(&mut self, text: &str, cx: &mut Context<Self>) {
        self.commit_focus_loss(cx);
        self.search.set(text);
        // The control channel can type into this field from outside, so it is the same
        // visible state as pressing the magnifier and typing.
        self.searching = true;
        self.focus = Focus::Search;
        self.editing = None;
        self.error = None;
        cx.notify();
    }

    /// Puts the search field in focus, showing it in the page row if it was not.
    pub fn focus_search(&mut self, cx: &mut Context<Self>) {
        self.commit_focus_loss(cx);
        self.searching = true;
        self.focus = Focus::Search;
        self.editing = None;
        cx.notify();
    }

    /// Shows or hides the search field, as the magnifier in the page row does.
    pub fn toggle_search(&mut self, cx: &mut Context<Self>) {
        self.commit_focus_loss(cx);
        self.searching = !self.searching;
        if self.searching {
            self.focus = Focus::Search;
            self.editing = None;
        } else {
            self.search.set("");
            self.focus = Focus::Rows;
        }
        cx.notify();
    }

    /// Starts editing one setting, from the value in force.
    pub fn begin_edit(&mut self, name: &str, cx: &mut Context<Self>) {
        let same_row = self
            .editing
            .as_ref()
            .is_some_and(|editing| editing.name == name);
        // Clicking another row takes focus from the field that was being typed into:
        // Qt's `NumberField` commits on `activeFocusChanged` (D220).
        if !same_row {
            self.commit_focus_loss(cx);
        }
        let Some(row) = settings::row(name) else {
            return;
        };
        // A boolean row's whole editor is its checkbox: there is nothing to type into.
        if !row.is_editable() || row.kind == Kind::Boolean {
            return;
        }
        // Clicking inside the field being edited keeps the typing, as Qt keeps focus.
        if same_row {
            self.focus = Focus::Row;
            cx.notify();
            return;
        }
        let current = {
            let slice = self.slice.read(cx);
            slice.effective_value(name, &row.default).to_owned()
        };
        let unit = crate::theme::units();
        self.editing = Some(Editing {
            name: name.to_owned(),
            field: TextField::starting_from(display_text_in(row, &current, unit)),
        });
        self.focus = Focus::Row;
        self.error = None;
        cx.notify();
    }

    /// Takes the keyboard, so a field this page draws can be typed into.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// What the open editor holds, for a test that simulates the keyboard.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn editing_text(&self) -> Option<&str> {
        self.editing.as_ref().map(|editing| editing.field.text())
    }

    /// Replaces what the open editor holds.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_editing_text(&mut self, text: &str) {
        if let Some(editing) = self.editing.as_mut() {
            editing.field.set(text);
        }
    }

    /// Commits what is in the editor.
    ///
    /// A refused value keeps the editor open with the reason beside it: the person is
    /// looking at the field, so that is where the message belongs.
    pub fn commit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        let name = editing.name.clone();
        let text = editing.field.text().to_owned();
        if text.trim().is_empty() {
            self.editing = None;
            self.focus = Focus::Rows;
            self.error = None;
            cx.notify();
            return;
        }
        let stored = settings::row(&name)
            .map(|row| stored_text(row, &text, crate::theme::units()))
            .unwrap_or_else(|| text.clone());
        let result = self
            .slice
            .update(cx, |panel, cx| panel.set_override(&name, &stored, cx));
        match result {
            Ok(()) => {
                self.editing = None;
                self.focus = Focus::Rows;
                self.error = None;
            }
            Err(reason) => self.error = Some((name, reason)),
        }
        cx.notify();
    }

    /// Commits the open editor when its field loses focus, as Qt's `NumberField` does.
    ///
    /// A value that is empty or not a number for the row is put back rather than written:
    /// the field closes showing the value in force, which is `NumberField.commit()`'s own
    /// revert for text it cannot parse. A valid value goes through the same validated write
    /// as Return; if the engine refuses it, the reason stays beside the row.
    pub fn commit_focus_loss(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        let name = editing.name.clone();
        let text = editing.field.text().to_owned();
        let trimmed = text.trim();
        let valid = !trimmed.is_empty()
            && settings::row(&name).is_some_and(|row| row.kind.validate(trimmed).is_ok());
        if !valid {
            self.editing = None;
            self.focus = Focus::Rows;
            self.error = None;
            cx.notify();
            return;
        }
        let stored = settings::row(&name)
            .map(|row| stored_text(row, &text, crate::theme::units()))
            .unwrap_or(text);
        let result = self
            .slice
            .update(cx, |panel, cx| panel.set_override(&name, &stored, cx));
        self.editing = None;
        self.focus = Focus::Rows;
        match result {
            Ok(()) => self.error = None,
            Err(reason) => self.error = Some((name, reason)),
        }
        cx.notify();
    }

    /// Leaves the editor as it was.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            self.focus = Focus::Rows;
            self.error = None;
            cx.notify();
        }
    }

    /// Steps one setting by one press of its stepper.
    ///
    /// A stepper is a *committed* edit, not a dragged preview: it goes through the same
    /// validated write as typing, so a value the engine refuses comes back as the same kind
    /// of message instead of being silently kept on screen.
    pub fn bump(&mut self, name: &str, direction: i32, cx: &mut Context<Self>) {
        let Some(row) = settings::rows().iter().find(|row| row.name == name) else {
            return;
        };
        let current = self
            .slice
            .read(cx)
            .effective_value(name, &row.default)
            .to_owned();
        let unit = crate::theme::units();
        let Some(next) = stepped_in(row, &current, direction, unit) else {
            return;
        };
        match self
            .slice
            .update(cx, |panel, cx| panel.set_override(name, &next, cx))
        {
            Ok(()) => {
                self.error = None;
                // Qt's `bump` writes the stepped value back into a field that is being
                // typed into, so the buffer and the profile do not disagree (D220).
                if self
                    .editing
                    .as_ref()
                    .is_some_and(|editing| editing.name == name)
                    && let Some(editing) = self.editing.as_mut()
                {
                    editing.field.set(display_text_in(row, &next, unit));
                }
            }
            Err(reason) => self.error = Some((name.to_owned(), reason)),
        }
        cx.notify();
    }

    /// Flips a boolean setting, writing the `1`/`0` a preset file wants.
    ///
    /// The checkbox is the whole editor for a `bool` row: there is no field to type into, so
    /// a press is the edit.
    pub fn toggle(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(row) = settings::row(name) else {
            return;
        };
        if !row.is_editable() {
            return;
        }
        let current = self
            .slice
            .read(cx)
            .effective_value(name, &row.default)
            .to_owned();
        let next = if matches!(
            current.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on"
        ) {
            "0"
        } else {
            "1"
        };
        match self
            .slice
            .update(cx, |panel, cx| panel.set_override(name, next, cx))
        {
            Ok(()) => self.error = None,
            Err(reason) => self.error = Some((name.to_owned(), reason)),
        }
        cx.notify();
    }

    /// Puts one setting back to its preset value.
    pub fn revert(&mut self, name: &str, cx: &mut Context<Self>) {
        self.commit_focus_loss(cx);
        self.slice
            .update(cx, |panel, cx| panel.reset_override(name, cx));
        if self.editing.as_ref().is_some_and(|edit| edit.name == name) {
            self.editing = None;
            self.focus = Focus::Rows;
        }
        self.error = None;
        cx.notify();
    }

    /// The settings on this scope's pages that differ from their preset, in page order.
    pub(crate) fn changed_in_tab(&self, cx: &App) -> Vec<&'static str> {
        let slice = self.slice.read(cx);
        layout::pages(self.tab())
            .iter()
            .flat_map(|page| page.settings())
            .filter(|name| slice.overrides().is_set(name))
            .collect()
    }

    /// How many of them there are: Qt's `modifiedCount(tab)`, which is the number the page
    /// row prints.
    pub fn changed_count(&self, cx: &App) -> usize {
        self.changed_in_tab(cx).len()
    }

    /// Puts every change on this scope's pages back, as Qt's `resetTab` does.
    ///
    /// The count and this button describe the same set: the settings the layout draws here.
    /// Resetting by location would be a different set — ten engine-located settings are drawn
    /// on process pages — and resetting *everything* would silently undo a filament change
    /// made in the gear window.
    /// Qt's header `restart_alt`: revert every change on the page in view.
    pub fn reset_current_tab(&mut self, cx: &mut Context<Self>) {
        self.revert_tab(cx);
    }

    pub fn revert_tab(&mut self, cx: &mut Context<Self>) {
        self.commit_focus_loss(cx);
        let names = self.changed_in_tab(cx);
        if names.is_empty() {
            return;
        }
        self.slice.update(cx, |panel, cx| {
            for name in &names {
                panel.reset_override(name, cx);
            }
        });
        self.editing = None;
        self.focus = Focus::Rows;
        self.error = None;
        cx.notify();
    }

    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let key = text_field::typed(event);
        match self.focus {
            Focus::Search => match key {
                Typed::Cancel => {
                    // Escape puts the page strip back, which is how Qt's filter field
                    // leaves: the field is the strip's stand-in, not a third row.
                    self.search.set("");
                    self.searching = false;
                    self.focus = Focus::Rows;
                    cx.notify();
                    true
                }
                Typed::Accept => {
                    self.focus = Focus::Rows;
                    cx.notify();
                    true
                }
                Typed::Backspace => {
                    self.search.backspace();
                    cx.notify();
                    true
                }
                Typed::Character(character) => {
                    self.search
                        .push(character, |character| !character.is_control());
                    cx.notify();
                    true
                }
                Typed::Other => false,
            },
            Focus::Row => match key {
                Typed::Cancel => {
                    self.cancel(cx);
                    true
                }
                Typed::Accept => {
                    self.commit(cx);
                    true
                }
                Typed::Backspace => {
                    if let Some(editing) = self.editing.as_mut() {
                        editing.field.backspace();
                        cx.notify();
                    }
                    true
                }
                Typed::Character(character) => {
                    if let Some(editing) = self.editing.as_mut() {
                        editing
                            .field
                            .push(character, |character| !character.is_control());
                        cx.notify();
                    }
                    true
                }
                // Qt's `NumberField` steps on Up/Down while its field is focused:
                // `Keys.onUpPressed: root.bump(1)` and `onDownPressed: root.bump(-1)` (D220).
                Typed::Other => match event.keystroke.key.as_str() {
                    "up" => self.step_editing(1, cx),
                    "down" => self.step_editing(-1, cx),
                    _ => false,
                },
            },
            Focus::Rows => false,
        }
    }

    /// Steps the setting whose editor has the keyboard, as Up/Down do in Qt's field.
    fn step_editing(&mut self, direction: i32, cx: &mut Context<Self>) -> bool {
        let Some(name) = self.editing.as_ref().map(|editing| editing.name.clone()) else {
            return false;
        };
        self.bump(&name, direction, cx);
        true
    }

    /// The layout tab this page is drawing: `process` for the docked sidebar, the scope
    /// itself for a Printer or Filament settings window.
    fn tab(&self) -> &'static str {
        layout::tab_for_location(&self.location).unwrap_or("process")
    }

    /// The page on screen, or the tab's first page when the remembered one is not in this
    /// tab's layout.
    fn page(&self) -> Option<&'static layout::Page> {
        let pages = layout::pages(self.tab());
        pages
            .iter()
            .find(|page| page.key == self.page)
            .or_else(|| pages.first())
    }

    /// Selects a page by its layout key (`quality`, `support`, …), for the control channel.
    pub fn show_page(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(page) = layout::pages(self.tab())
            .iter()
            .find(|page| page.key == key)
        else {
            return false;
        };
        self.select_page(page.key, cx);
        true
    }

    /// Switches page, ending any edit and starting the new page at its top.
    fn select_page(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.commit_focus_loss(cx);
        self.page = key;
        self.editing = None;
        self.error = None;
        self.focus = Focus::Rows;
        self.scroll.set_offset(zero_offset());
        cx.notify();
    }

    /// The lines the scroll draws, in order: a heading per section, then its rows.
    ///
    /// Without a search this is the active page's sections, exactly as the layout file
    /// orders them — that ordering is the layout's whole point. With a search it is every
    /// setting the engine has, because a setting the panel cannot otherwise reach would be
    /// unreachable; the heading then names where it lives, as Qt's search results do.
    fn lines(&self) -> Vec<Line> {
        let mut lines: Vec<Line> = Vec::new();
        let query = self.search.text().trim().to_lowercase();
        if query.is_empty() {
            let Some(page) = self.page() else {
                return lines;
            };
            for section in page.sections {
                let rows: Vec<&'static SettingRow> = section
                    .settings
                    .iter()
                    .filter_map(|name| settings::row(name))
                    .collect();
                // A section whose settings this engine does not carry would be a heading
                // over nothing.
                if rows.is_empty() {
                    continue;
                }
                lines.push(Line::Heading(section.title.to_owned()));
                lines.extend(rows.into_iter().map(Line::Row));
            }
            return lines;
        }
        let mut heading = String::new();
        for row in settings::rows() {
            let label = layout::label_of(&row.name)
                .map(str::to_owned)
                .unwrap_or_else(|| row.label());
            if !(row.name.to_lowercase().contains(&query) || label.to_lowercase().contains(&query))
            {
                continue;
            }
            let path = match layout::place_of(&row.name) {
                Some((page, section)) => format!("{} › {}", page.title, section.title),
                None => format!("{} › {}", row.location, row.group()),
            };
            if path != heading {
                heading = path;
                lines.push(Line::Heading(heading.clone()));
            }
            lines.push(Line::Row(row));
        }
        lines
    }

    /// The rows the page and the search leave visible.
    fn visible(&self) -> Vec<&'static SettingRow> {
        self.lines()
            .into_iter()
            .filter_map(|line| match line {
                Line::Row(row) => Some(row),
                Line::Heading(_) => None,
            })
            .collect()
    }

    /// The pages of this scope, as the strip over the rows: Qt's page row.
    ///
    /// The entries are the layout's pages — `Quality`, `Strength`, `Speed`, … — and a
    /// press switches page, which is what Qt's `TabStrip` does. D67 drew HFW's categories
    /// here and made a press scroll instead, because there were no pages to switch to yet;
    /// the layout file is what changed that.
    ///
    /// A page holding a changed setting carries a dot, so the one place that lists them all
    /// also says which of them is not at its preset value.
    fn page_strip(&self, cx: &Context<Self>, palette: crate::theme::Palette) -> impl IntoElement {
        let slice = self.slice.read(cx);
        let current = self.page().map(|page| page.key);
        let entries: Vec<(&'static str, &'static str, bool)> = layout::pages(self.tab())
            .iter()
            .map(|page| {
                let changed = page.settings().any(|name| slice.overrides().is_set(name));
                (page.key, page.title, changed)
            })
            .collect();
        // Qt's `TabStrip`: flat captions 12 px apart, the active one bold with a 2 px accent
        // underline, a 4 px accent dot when something in it has changed. No chips, no wash: the
        // underline is the whole highlight, which is what the settings page was missing.
        let mut strip = div()
            .id("settings-pages")
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(12.0))
            .flex_1()
            .min_w(px(0.0));
        for (index, (key, title, changed)) in entries.into_iter().enumerate() {
            let is_current = current == Some(key);
            let tab = crate::controls::tab_button(
                format!("page-{index}"),
                title.to_owned(),
                is_current,
                changed,
                palette,
            );
            strip = strip.child(tab.on_click(cx.listener(
                move |this, _: &ClickEvent, _window, cx| {
                    this.select_page(key, cx);
                },
            )));
        }
        strip
    }

    /// The page row: Qt's `categoryRow`, one row above the settings (D74).
    ///
    /// The strip occupies the row; the magnifier swaps the search field into the same space
    /// instead of giving the panel a permanent extra line, and the tail carries the change
    /// count, the revert glyph and Qt's `list` button for the object drawer. In the preset
    /// dialog the row is Qt's: the strip and an always-visible search box, with the change
    /// count and revert moved to the header (D211).
    fn top_row(&self, cx: &Context<Self>, palette: crate::theme::Palette) -> impl IntoElement {
        if self.compact {
            return div()
                .id("settings-top-row")
                .flex_none()
                .w_full()
                .min_h(px(Metrics::ROW_HEIGHT))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .px(px(Metrics::PANEL_PADDING))
                .pt(px(Metrics::SPACING))
                .child(self.page_strip(cx, palette))
                .child(div().flex_none().w(px(220.0)).child(self.search_field(
                    "search every page",
                    cx,
                    palette,
                )));
        }
        let changed = self.changed_count(cx);
        div()
            .id("settings-top-row")
            .flex_none()
            .w_full()
            .min_h(px(Metrics::ROW_HEIGHT))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(Metrics::PANEL_PADDING))
            .pt(px(Metrics::SPACING))
            .child(if self.searching {
                self.search_field("search settings", cx, palette)
                    .into_any_element()
            } else {
                self.page_strip(cx, palette).into_any_element()
            })
            .when(changed > 0, |row| {
                row.child(
                    div()
                        .id("settings-changes")
                        .flex_none()
                        .text_size(px(TypeScale::CAPTION))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(palette.primary))
                        .cursor_pointer()
                        .hover(move |style| style.text_color(rgb(palette.text)))
                        .child(format!("{changed} changed"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ShowChanges))),
                )
            })
    }

    /// The search field, in the page row while searching — or always in the preset dialog's
    /// row, where Qt keeps it beside the category strip.
    fn search_field(
        &self,
        placeholder: &'static str,
        cx: &Context<Self>,
        palette: crate::theme::Palette,
    ) -> impl IntoElement {
        let active = self.focus == Focus::Search;
        let display = if self.search.text().is_empty() {
            placeholder.to_string()
        } else {
            self.search.text().to_owned()
        };
        div()
            .id("settings-search")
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
            .border_color(rgb(if active {
                palette.primary
            } else {
                palette.edge
            }))
            .text_size(px(TypeScale::SMALL))
            .cursor_pointer()
            .child(
                div()
                    .text_color(rgb(if active {
                        palette.text_dim
                    } else {
                        palette.text_muted
                    }))
                    .child(ICON_SEARCH),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_color(rgb(if self.search.text().is_empty() {
                        palette.text_muted
                    } else {
                        palette.text
                    }))
                    .child(if active {
                        format!("{display}▏")
                    } else {
                        display
                    }),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.focus_search(cx);
            }))
    }

    fn row(&self, row: &'static SettingRow, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let overrides_changed = self.slice.read(cx).overrides().is_set(&row.name);
        let editing = self.editing.as_ref().filter(|edit| edit.name == row.name);
        let error = self
            .error
            .as_ref()
            .filter(|(name, _)| name == &row.name)
            .map(|(_, reason)| reason.clone());
        let slash = 1.0;
        let _ = slash;

        let field = {
            // Qt's row control sits in a 227 × 38 cell at the right of the label
            // (`QT-PARITY-SPEC.md`, "Row anatomy"): one bordered box, the steppers or the
            // checkbox inside it, the unit beside the value in the muted tone.
            let mut cell = div()
                .id(format!("setting-field-{}", row.name))
                .w(px(EDITOR_WIDTH))
                .h(px(FIELD_HEIGHT))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                // Qt's NumberField draws its steppers against the cell's own edges.
                .px(px(0.0))
                .rounded(px(Metrics::RADIUS_SMALL))
                .text_size(px(TypeScale::SMALL))
                .bg(rgb(palette.surface_high))
                .border_1()
                .border_color(rgb(if editing.is_some() {
                    palette.edge_strong
                } else {
                    palette.edge
                }));
            if !row.is_editable() {
                cell = cell
                    .bg(rgb(palette.surface_container))
                    .pl(px(10.0))
                    .pr(px(10.0))
                    .child(
                        div()
                            .text_color(rgb(palette.text_muted))
                            .child(unavailable_text(&row.status)),
                    );
                return row_frame(
                    row,
                    overrides_changed,
                    cell.into_any_element(),
                    None,
                    error,
                    capability_badge(&row.status),
                    cx,
                );
            }
            let text = match editing {
                Some(edit) => format!("{}▏", edit.field.text()),
                None => {
                    let slice = self.slice.read(cx);
                    // Show the same value as the right side of Changed settings.
                    let raw = slice
                        .overrides()
                        .get(&row.name)
                        .or_else(|| slice.preset_value(&row.name))
                        .map(str::to_owned)
                        .unwrap_or_else(|| default_text(&row.default));
                    display_text_in(row, &raw, crate::theme::units())
                }
            };
            // Qt's tone for a value: the accent once it differs from the preset, otherwise
            // the text colour. Dimming a number because the preset does not spell it out was
            // this page's own signal, and it made the same row look disabled next to a row
            // that is merely spelled out (D73).
            let colour = if overrides_changed && editing.is_none() {
                palette.primary
            } else {
                palette.text
            };

            // A boolean is a square checkbox at the right edge, not a field holding `1`: a
            // person toggling "staggered inner seams" is not typing a number (D73).
            if row.kind == Kind::Boolean {
                let value = self
                    .slice
                    .read(cx)
                    .effective_value(&row.name, &row.default)
                    .to_owned();
                let checked = matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "on"
                );
                let name = row.name.clone();
                let checkbox =
                    crate::controls::checkbox(format!("toggle-{}", row.name), checked, palette)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            // The press belongs to the checkbox, not to the row's text editor.
                            cx.stop_propagation();
                            window.focus(&this.focus_handle, cx);
                            this.toggle(&name, cx);
                        }));
                return row_frame(
                    row,
                    overrides_changed,
                    div()
                        .w(px(EDITOR_WIDTH))
                        .h(px(FIELD_HEIGHT))
                        .flex()
                        .items_center()
                        .justify_end()
                        .child(checkbox)
                        .into_any_element(),
                    None,
                    error,
                    capability_badge(&row.status),
                    cx,
                );
            }

            // The Qt application's numeric editor is `− value unit +`: two steppers in the
            // cell, the value right-aligned between them and the unit beside it. A stepper is
            // drawn only for a kind that can be stepped, and only while the cell is not being
            // typed into — a click there belongs to the text, not to a nudge that would
            // overwrite what was just typed.
            let steppable = editing.is_none() && stepped(&text, row.kind, 1).is_some();
            if steppable {
                let name = row.name.clone();
                cell = cell.child(step_button(
                    format!("step-down-{}", row.name),
                    "−",
                    name.clone(),
                    -1,
                    cx,
                ));
            }
            let mut value = div()
                .flex_1()
                .min_w(px(0.0))
                .px(px(4.0))
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(rgb(colour));
            if steppable {
                value = value.text_align(gpui::TextAlign::Right);
            } else {
                value = value.pl(px(8.0)).pr(px(8.0));
            }
            if row.name == "filament_colour"
                && let Some(colour_value) = hex_colour(&text)
            {
                value = value.flex().flex_row().items_center().gap(px(8.0)).child(
                    div()
                        .flex_none()
                        .w(px(14.0))
                        .h(px(14.0))
                        .rounded(px(4.0))
                        .bg(rgb(colour_value))
                        .border_1()
                        .border_color(rgb(palette.edge_strong)),
                );
            }
            let value_is_percent = text.ends_with('%');
            let mut cell = cell.child(value.child(text));
            let unit = unit_suffix_in(row, crate::theme::units());
            let duplicate_percent = unit == "%" && value_is_percent;
            if !unit.is_empty() && !duplicate_percent {
                cell = cell.child(
                    div()
                        .flex_none()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_tertiary))
                        .child(unit),
                );
            }
            if steppable {
                cell = cell.child(step_button(
                    format!("step-up-{}", row.name),
                    "+",
                    row.name.clone(),
                    1,
                    cx,
                ));
            }
            // Qt's `NumberField` holds the wheel on the field itself, so a notch over the
            // number steps it instead of scrolling the page (D220).
            if matches!(
                row.kind,
                Kind::Integer | Kind::Number | Kind::NumberOrPercent
            ) {
                let name = row.name.clone();
                cell = cell.on_scroll_wheel(cx.listener(
                    move |this, event: &gpui::ScrollWheelEvent, _window, cx| {
                        let Some(direction) = wheel_step(event.delta) else {
                            return;
                        };
                        cx.stop_propagation();
                        this.bump(&name, direction, cx);
                    },
                ));
            }
            cell.into_any_element()
        };

        let revert = overrides_changed.then_some(row.name.clone());
        let row_click = row.name.clone();
        let body = row_frame(
            row,
            overrides_changed,
            field,
            revert,
            error,
            capability_badge(&row.status),
            cx,
        );
        // The click target is the whole row, so the label starts the edit too: a 40 px
        // row with a 30 px field is otherwise a small target for a small pointer.
        div()
            .id(format!("setting-{}", row.name))
            .flex_none()
            .cursor_pointer()
            .child(body)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                window.focus(&this.focus_handle, cx);
                this.begin_edit(&row_click, cx);
            }))
            .into_any_element()
    }
}

/// What to show as a row's value, in Qt's `NumberField` decimals.
///
/// `NumberField.qml` renders an integer with none and any other number with two places;
/// a share drops trailing zeros (`Number(v).toFixed(2)` then parsed back, so `15%`, not
/// `15.00%`). The preset store keeps `0.3` and `0`, which printed `0.3 mm` and `0 mm` beside
/// the reference's `0.30 mm` and `0.00 mm` (D211). Values that are not numbers are left as
/// the store spells them.
pub fn display_text(row: &SettingRow, raw: &str) -> String {
    display_text_in(row, raw, LengthUnit::Millimetres)
}

/// A millimetre-valued setting, which the Preferences units switch converts; speeds,
/// percentages, angles and temperatures pass through untouched.
pub fn is_length(row: &SettingRow) -> bool {
    row.unit == "mm"
}

/// What to show as a row's value in the chosen display unit (Qt's `Units.system`).
pub fn display_text_in(row: &SettingRow, raw: &str, unit: LengthUnit) -> String {
    let text = raw.trim();
    if !matches!(
        row.kind,
        Kind::Integer | Kind::Number | Kind::NumberOrPercent
    ) {
        // Preset files quote string values; Orca's fields show the value itself.
        return text
            .strip_prefix('"')
            .and_then(|inner| inner.strip_suffix('"'))
            .unwrap_or(text)
            .to_owned();
    }
    let (number, percent_sign) = match text.strip_suffix('%') {
        Some(number) => (number.trim(), true),
        None => (text, false),
    };
    let Ok(mut value) = number.parse::<f64>() else {
        // Debug-shaped defaults such as `optional<int>()` are not a value.
        return default_text(text);
    };
    if !value.is_finite() {
        return text.to_owned();
    }
    if row.kind == Kind::Integer && !percent_sign && !is_length(row) {
        return format!("{value:.0}");
    }
    if percent_sign || row.unit == "%" {
        let body = format!("{value:.2}");
        let body = body.trim_end_matches('0').trim_end_matches('.');
        return format!("{body}%");
    }
    if is_length(row) && unit != LengthUnit::Millimetres {
        value = unit.to_display(value);
        return format!("{value:.decimals$}", decimals = unit.decimals());
    }
    format!("{value:.2}")
}

/// A typed display value written back to the engine: inches become millimetres; a share
/// keeps its `%`; everything else is the text already.
pub fn stored_text(row: &SettingRow, text: &str, unit: LengthUnit) -> String {
    let trimmed = text.trim();
    if !is_length(row) || unit == LengthUnit::Millimetres || trimmed.ends_with('%') {
        return trimmed.to_owned();
    }
    let Ok(value) = trimmed.parse::<f64>() else {
        return trimmed.to_owned();
    };
    let millimetres = unit.to_millimetres(value);
    let formatted = format!("{millimetres:.6}");
    formatted
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

/// One stepper press in the chosen unit: inches step by the precision they show
/// (10^-4 in) and quantise there before the engine sees millimetres.
fn stepped_in(row: &SettingRow, current: &str, direction: i32, unit: LengthUnit) -> Option<String> {
    if !is_length(row) || unit == LengthUnit::Millimetres || current.trim().ends_with('%') {
        return stepped(current, row.kind, direction);
    }
    let value: f64 = current.trim().replace(',', ".").parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    let shown = unit.to_display(value);
    let decimals = unit.decimals();
    let increment = 10f64.powi(-(decimals as i32));
    let next = shown + f64::from(direction) * increment;
    let scale = 10f64.powi(decimals as i32);
    let next = (next * scale).round() / scale;
    let millimetres = unit.to_millimetres(next);
    let formatted = format!("{millimetres:.6}");
    Some(
        formatted
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned(),
    )
}

/// What to show as a row's value when nothing has set it.
///
/// HFW's surface publishes the engine's default as a debug spelling: `45` for a number,
/// `Disabled` for an enum, but also `ArcFittingType::Disabled` and — for the types with no
/// single default — the type's own name (`FloatOrPercentage`). Printing a type name in a
/// value field is noise a person will try to edit, so it is left out and the field shows
/// nothing until somebody types a value.
pub(crate) fn default_text(default: &str) -> String {
    let text = default.trim();
    if text.is_empty() {
        return String::new();
    }
    // `Type::Variant` names a value: keep the variant.
    if let Some((_, variant)) = text.rsplit_once("::") {
        return variant.to_owned();
    }
    // A debug print of a typed value: `FloatOrPercentage(Percentage{100.})` means 100 %.
    if let Some(inner) = text
        .split_once("Percentage{")
        .and_then(|(_, rest)| rest.split_once('}'))
    {
        let number = inner.0.trim().trim_end_matches('.');
        if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return format!("{number}%");
        }
    }
    // Any other debug form (`Foo::Bar(..)`, `Baz{..}`) is not a value a person types.
    if text.contains('{') || text.contains('(') {
        return String::new();
    }
    let is_type_name = matches!(
        text,
        "FloatOrPercentage"
            | "Percentage"
            | "EnumWrapper"
            | "Optional"
            | "Vec"
            | "String"
            | "bool"
            | "double"
            | "int"
            | "str"
    );
    if is_type_name {
        return String::new();
    }
    // `5.` is how Rust prints a whole `f64`; a person writes `5`.
    text.strip_suffix('.').unwrap_or(text).to_owned()
}

/// The word a row carries when the engine only partly honours it, or `None`.
///
/// HFW's settings surface publishes a status per setting: `applied` (the engine reads it),
/// `partial` (it reads it, not everywhere), `missing` (the surface knows the name, the engine
/// does not implement it) and `n/a` (no such setting here). The brief asks for that to be
/// *clear* rather than implicit (stage 7 item 4), so `partial` rows are editable and marked,
/// and rows the engine does not read say what they are instead of looking like a field that
/// silently does nothing.
pub fn capability_badge(status: &str) -> Option<&'static str> {
    match status {
        "partial" => Some("partial"),
        _ => None,
    }
}

/// What a row that cannot be edited says in place of its value.
pub fn unavailable_text(status: &str) -> &'static str {
    match status {
        "partial" | "applied" => "",
        "missing" => "not in this engine",
        "n/a" => "not applicable here",
        _ => "not implemented",
    }
}

/// A `#RRGGBB` value as a packed colour, for the filament swatch.
fn hex_colour(text: &str) -> Option<u32> {
    let hex = text.trim().trim_start_matches('#');
    (hex.len() == 6)
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

/// One press-target of a numeric row: the `−` or `+` at the edge of its field.
///
/// Width and colour follow `NumberField.qml`: `Metrics.xxl` (20 px) wide, the secondary text
/// colour, accent on hover, and a pointer cursor.
fn step_button(
    id: String,
    glyph: &'static str,
    name: String,
    direction: i32,
    cx: &Context<SettingsPage>,
) -> gpui::AnyElement {
    let palette = Theme::current(cx).palette;
    div()
        .id(id)
        .flex_none()
        .w(px(20.0))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(Metrics::RADIUS_SMALL))
        .text_size(px(TypeScale::BODY))
        .font_weight(gpui::FontWeight::BOLD)
        // Qt's `NumberField`: `textSecondary`, accent under the pointer.
        .text_color(rgb(palette.text_dim))
        .cursor_pointer()
        .hover(move |style| {
            style
                .text_color(rgb(palette.primary))
                .bg(crate::controls::hover_fill(palette))
        })
        .child(glyph)
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            // The field's own click starts a text edit; a stepper press must not do both.
            cx.stop_propagation();
            window.focus(&this.focus_handle, cx);
            this.bump(&name, direction, cx);
        }))
        .into_any_element()
}

/// The measurements `QT-PARITY-SPEC.md` gives for a settings row: the control cell is
/// 227 × 38 inside a 40 px row.
///
/// Compiled rather than asserted at run time: `clippy` is right that a test on two constants
/// is a constant, so the check that matters is that these are the numbers the file uses.
const _: () = assert!(EDITOR_WIDTH == 227.0);
const _: () = assert!(FIELD_HEIGHT == 38.0);
const _: () = assert!(FIELD_HEIGHT < LINE_HEIGHT);

/// The word beside a row's number.
///
/// A setting the engine holds either as a quantity or as a share says both — `mm or %`, the
/// way `NumberField.qml` prints its `unitPair` — because typing `120%` is how the reference
/// slicers switch units. Everything else names its one unit, and a row with none says nothing.
pub fn unit_suffix(row: &SettingRow) -> String {
    unit_suffix_in(row, LengthUnit::Millimetres)
}

/// The unit column's word in the chosen display unit: a length becomes `in`, and a
/// length-or-percentage row `in or %`; other units keep the engine's own spelling.
pub fn unit_suffix_in(row: &SettingRow, unit: LengthUnit) -> String {
    let length_unit = |raw: &str| -> String {
        if raw == "mm" {
            unit.suffix().to_owned()
        } else {
            raw.to_owned()
        }
    };
    match row.kind {
        Kind::NumberOrPercent => {
            if row.unit.is_empty() {
                format!("{} or %", unit.suffix())
            } else {
                format!("{} or %", length_unit(&row.unit))
            }
        }
        _ => length_unit(&row.unit),
    }
}

/// One wheel event's step direction, as `NumberField.qml`'s `WheelHandler` reads it:
/// `angleDelta.y > 0 ? 1 : -1`. GPUI's positive y is a notch up on both its line and
/// pixel units, so the sign carries straight through.
pub fn wheel_step(delta: gpui::ScrollDelta) -> Option<i32> {
    let y = match delta {
        gpui::ScrollDelta::Lines(delta) => delta.y,
        gpui::ScrollDelta::Pixels(delta) => f32::from(delta.y),
    };
    if y > 0.0 {
        Some(1)
    } else if y < 0.0 {
        Some(-1)
    } else {
        None
    }
}

/// What one press of a stepper does to a value, as the text to write.
///
/// The Qt application's `NumberField` steps by the smallest increment its decimals allow
/// (`10^-decimals`), keeps the typed unit (`0.24`, `50%`, `12 mm/s`), and quantises the
/// result to those decimals rather than printing binary noise. That is reproduced here:
/// whole-number settings step by 1, and a value shown to two places steps by 0.01.
///
/// `None` means "not a number this row can step", which leaves the field to be typed into.
pub fn stepped(text: &str, kind: Kind, direction: i32) -> Option<String> {
    if !matches!(kind, Kind::Integer | Kind::Number | Kind::NumberOrPercent) {
        return None;
    }
    let text = text.trim();
    // A percentage keeps its sign as a suffix: `50%` is fifty per cent, not fifty.
    let (number, percent) = match text.strip_suffix('%') {
        Some(number) => (number.trim(), true),
        None => (text, false),
    };
    // A leading unit is not part of a number, but a trailing one (`12 mm/s`) is dropped by
    // the parse below and re-attached by the caller's own unit column.
    let number: String = number
        .chars()
        .take_while(|character| {
            character.is_ascii_digit() || matches!(character, '.' | '-' | '+' | ',' | 'e' | 'E')
        })
        .collect();
    let value: f64 = number.replace(',', ".").parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    let decimals = match kind {
        Kind::Integer => 0,
        // A length the engine keeps as a float steps by 0.01 even when it is shown as
        // `0.1`: a slicer's layer height, wall width and infill density are adjusted in
        // hundredths. More decimals in the text step finer, because that is the precision
        // somebody typed and expects to nudge.
        _ => number
            .split_once('.')
            .map(|(_, fraction)| fraction.len().clamp(2, 4))
            .unwrap_or(2),
    };
    let increment = 10f64.powi(-(decimals as i32));
    let next = value + f64::from(direction) * increment;
    let next = (next * 10f64.powi(decimals as i32)).round() / 10f64.powi(decimals as i32);
    if decimals == 0 {
        Some(if percent {
            format!("{}%", next as i64)
        } else {
            format!("{}", next as i64)
        })
    } else {
        let body = format!("{next:.decimals$}");
        Some(if percent { format!("{body}%") } else { body })
    }
}

/// One row's frame: dot, label, editor and the revert arrow, laid out the way the Qt
/// application lays it out.
fn row_frame(
    row: &'static SettingRow,
    overridden: bool,
    field: gpui::AnyElement,
    revert: Option<String>,
    error: Option<String>,
    badge: Option<&'static str>,
    cx: &Context<SettingsPage>,
) -> gpui::AnyElement {
    let palette = Theme::current(cx).palette;
    let hover_fill = crate::controls::hover_fill(palette);
    let mut line = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .h(px(LINE_HEIGHT))
        .px(px(6.0))
        .rounded(px(Metrics::RADIUS_SMALL))
        // Qt's settings row hover is `Colors.hoverFill`, the text at 8 %, not an opaque step.
        .hover(move |style| style.bg(hover_fill))
        .child(
            div()
                .w(px(4.0))
                .h(px(4.0))
                .rounded_full()
                .bg(rgb(palette.primary))
                .opacity(if overridden { 1.0 } else { 0.0 }),
        )
        .child(
            // Qt's label: caption, bold, and `line_clamp(2)` — some names are a sentence
            // (`mmu_segmented_region_interlocking_depth`) and cutting them at the ellipsis
            // makes two settings look alike.
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(TypeScale::CAPTION))
                .font_weight(gpui::FontWeight::BOLD)
                .whitespace_normal()
                .line_clamp(2)
                .text_color(rgb(if overridden {
                    palette.primary
                } else if row.is_editable() {
                    palette.text
                } else {
                    palette.text_dim
                }))
                .child(
                    layout::label_of(&row.name)
                        .map(str::to_owned)
                        .unwrap_or_else(|| row.label()),
                ),
        );
    // A quiet word after the label rather than a colour of its own: the theme has no warning
    // tone, and inventing one would make this mean something the rest of the interface does
    // not.
    if let Some(badge) = badge {
        line = line.child(
            div()
                .flex_none()
                .px(px(4.0))
                .rounded(px(2.0))
                .bg(rgb(palette.surface_high))
                .text_size(px(TypeScale::CAPTION - 2.0))
                .text_color(rgb(palette.text_dim))
                .child(badge),
        );
    }
    if let Some(name) = revert {
        // Qt draws the revert arrow ahead of the editor in `textTertiary`, turning accent
        // under the pointer: a quiet signpost, not a coloured badge.
        line = line.child(
            div()
                .id(format!("revert-{name}"))
                .w(px(16.0))
                .h(px(FIELD_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_tertiary))
                .cursor_pointer()
                .hover(move |style| style.text_color(rgb(palette.primary)))
                .child("⟲")
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.revert(&name, cx);
                })),
        );
    }
    line = line.child(div().w(px(EDITOR_WIDTH)).flex().child(field));
    if let Some(reason) = error {
        line = line.child(
            div()
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.error))
                .child(reason),
        );
    }
    line.into_any_element()
}

/// The slice of the page's lines a viewport of `height` shows once scrolled `offset`
/// pixels down. Two extra lines are built so a half-visible line at either edge is drawn.
fn visible_window(total: usize, offset: f32, height: f32) -> (usize, usize) {
    let first = ((offset / LINE_HEIGHT).floor() as usize).min(total);
    let count = (height / LINE_HEIGHT).ceil() as usize + 2;
    (first, (first + count).min(total))
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Qt's `NumberField` commits when the focused field loses `activeFocus` (D220):
        // the page held the keyboard last frame and does not have it now, so the open
        // editor is committed before anything else draws.
        let focused = self.focus_handle.is_focused(window);
        if self.focused && !focused {
            self.commit_focus_loss(cx);
        }
        self.focused = focused;
        let theme = Theme::current(cx);
        let palette = theme.palette;
        let visible = self.visible();
        // Every entry in the list is one line of the same height — headings included — so the
        // page can build the lines the viewport shows and nothing else.
        //
        // This is not a micro-optimisation. The window repaints its whole element tree, so
        // 200 rows of text (each with a hover and a two-line clamp) were measured into,
        // shaped and painted on every frame of a camera orbit; the Qt application builds only
        // its visible delegates, which is why it stays smooth. Windowing here is the same
        // idea, done by hand because GPUI's lazy list wants a fixed height per row and the
        // rows interleave with section headings.
        let lines = self.lines();

        let height = self.list_height.get().max(600.0);
        let line_height = LINE_HEIGHT;
        // GPUI's scroll offset is negative as the list moves down; the windowed list needs
        // how many pixels are hidden *above* the viewport, which is the positive value.
        let offset = (-f32::from(self.scroll.offset().y)).max(0.0);
        let (first, last) = visible_window(lines.len(), offset, height);
        let mut list = div()
            .id("settings-rows")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(Metrics::PANEL_PADDING))
            .pb(px(Metrics::PANEL_PADDING));
        // The spacer above stands in for the lines that are scrolled away, so the scrollbar
        // describes the whole 370-row page rather than the twenty rows that exist.
        if first > 0 {
            list = list.child(div().flex_none().h(px(first as f32 * line_height)));
        }
        for line in &lines[first..last] {
            list = list.child(match line {
                Line::Heading(heading) => div()
                    .flex_none()
                    .h(px(line_height))
                    .flex()
                    .items_end()
                    .pb(px(4.0))
                    .border_b_1()
                    .border_color(crate::controls::separator(palette))
                    .text_size(px(TypeScale::CAPTION))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(palette.text_dim))
                    .child(heading.clone())
                    .into_any_element(),
                Line::Row(row) => self.row(row, cx).into_any_element(),
            });
        }
        if last < lines.len() {
            list = list.child(
                div()
                    .flex_none()
                    .h(px((lines.len() - last) as f32 * line_height)),
            );
        }
        // The list reports its own height; the next frame uses it to decide how many lines to
        // build. One frame of lag is invisible, and it avoids asking the layout twice.
        let measured = self.list_height.clone();
        list = list.child(
            gpui::canvas(
                move |bounds, _window, _cx| measured.set(f32::from(bounds.size.height)),
                |_bounds, _prepared, _window, _cx| {},
            )
            .absolute()
            .size_full(),
        );
        if visible.is_empty() {
            list = list.child(
                div()
                    .pt(px(16.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(format!("no setting matches \"{}\"", self.search.text())),
            );
        }

        div()
            .relative()
            .tab_index(0)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.handle_key(event, cx);
            }))
            .flex()
            .flex_col()
            .w_full()
            .h_full()
            .font_family(FONT_FAMILY)
            .bg(rgb(if self.compact {
                palette.surface_container
            } else {
                palette.surface_low
            }))
            // No location strip. The Qt application docks **process** settings only: a
            // filament and a machine are their own presets, edited in their own window,
            // and three sets of tabs in a 490 px column made each of them a cramped
            // half-page (`SettingsPanel.qml` says so at the top). The gears beside the
            // Filament and Printer rows open those windows.
            // The page row (Qt's `categoryRow`): the strip, or the search field while
            // searching, with the change count and the revert glyph at its right end. There is
            // no permanent search line above it and no strip at the bottom of the panel: Qt
            // has neither, and the count it prints is the one the glyph resets (D74).
            // The category row is drawn in the preset window too, which is where Qt
            // puts it: its dialog has presetPages (the scope's categories) and a search
            // box above a SettingsTree (PresetEditorDialog.qml:697-761). Leaving it out
            // of the dialog made 219 process settings one undifferentiated scroll.
            .child(self.top_row(cx, palette))
            .child(div().h(px(Metrics::SPACING)).flex_none())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .child(list)
                    .child(crate::controls::scrollbar(
                        "settings-scroll",
                        &self.scroll,
                        palette,
                    )),
            )
    }
}

#[cfg(test)]
mod default_tests {
    use super::default_text;

    #[test]
    fn a_default_is_shown_as_a_value_or_not_at_all() {
        // Numbers and words are values.
        assert_eq!(default_text("45"), "45");
        assert_eq!(default_text("0.2"), "0.2");
        // A whole number is not printed with a trailing dot.
        assert_eq!(default_text("5."), "5");
        assert_eq!(default_text("0."), "0");
        assert_eq!(default_text("false"), "false");
        // A variant name is a value; its type is not.
        assert_eq!(default_text("ArcFittingType::Disabled"), "Disabled");
        assert_eq!(default_text("FloatOrPercentage"), "");
        assert_eq!(default_text("EnumWrapper"), "");
        // Debug prints of typed values become what they mean, or nothing.
        assert_eq!(default_text("FloatOrPercentage(Percentage{100.})"), "100%");
        assert_eq!(default_text("Points{vec![]}"), "");
        assert_eq!(default_text(""), "");
    }
}

/// A settings page is a view over the slice panel, so most tests are about that link:
/// what the page shows, what a change does to the profile, and what a refusal says.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::ToolpathState;
    use gpui::{AppContext, TestAppContext};
    use nextlayer_core::Document;

    fn page(cx: &mut TestAppContext) -> (Entity<SettingsPage>, Entity<SlicePanel>) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        cx.update(|cx| {
            let document = cx.new(|_| Document::new());
            let preview = cx.new(|_| ToolpathState::new());
            let slice = cx.new(|cx| SlicePanel::open(Some(root), cx, document, preview));
            let page = cx.new(|cx| SettingsPage::new(cx, slice.clone()));
            (page, slice)
        })
    }

    #[test]
    fn the_magnifier_swaps_the_search_field_into_the_page_row() {
        // Qt keeps one row: the page strip, or the search field, and the tail beside them.
        // The field used to be a permanent line above the strip, which cost the panel a row.
        let mut app = TestAppContext::single();
        let (page, _slice) = page(&mut app);
        app.update(|cx| assert!(!page.read(cx).searching, "the strip is up first"));

        page.update(&mut app, |page, cx| {
            page.focus_search(cx);
            assert!(page.searching, "the magnifier did not show the field");
            page.search.set("layer");
            page.toggle_search(cx);
            assert!(!page.searching, "the magnifier did not put the strip back");
            assert_eq!(page.search.text(), "", "closing the field kept its query");
            assert_eq!(page.focus, Focus::Rows);
        });
    }

    #[test]
    fn the_change_count_and_the_revert_glyph_describe_the_same_set() {
        // Qt prints N changed for the tab and the revert glyph resets that tab. The set is the
        // settings the layout draws on this scope's pages, and this test is about the two
        // agreeing: that the count counts, and the glyph resets, exactly those.
        let mut app = TestAppContext::single();
        let (page, slice) = page(&mut app);
        let on_a_page = "brim_width";
        assert!(
            layout::places(on_a_page),
            "the fixture moved: brim_width is not drawn by the layout"
        );
        // A delta rather than an absolute: the engine's own defaults move between HFW
        // revisions, and how many rows a fresh page shows is not what this test is about.
        let before = app.update(|cx| page.read(cx).changed_count(cx));
        app.update(|cx| {
            slice.update(cx, |panel, cx| {
                panel
                    .set_override(on_a_page, "7", cx)
                    .expect("brim_width is a number");
            });
        });
        let count = app.update(|cx| page.read(cx).changed_count(cx));
        assert_eq!(count, before + 1, "the count is the tab's own change");

        page.update(&mut app, |page, cx| page.revert_tab(cx));
        let gone = app.update(|cx| slice.read(cx).overrides().is_set(on_a_page));
        assert!(
            !gone,
            "the revert glyph left a change on the page it counts"
        );
        assert_eq!(app.update(|cx| page.read(cx).changed_count(cx)), before);
    }

    #[test]
    fn nothing_the_engine_publishes_is_missing_from_the_layout_by_accident() {
        // Every editable row — engine or Orca-only — is drawn by a page.
        let unplaced: Vec<&str> = nextlayer_hfw::settings::rows()
            .iter()
            .filter(|row| row.is_editable() && !layout::places(&row.name))
            .map(|row| row.name.as_str())
            .collect();
        assert!(
            unplaced.is_empty(),
            "{} applied settings are drawn nowhere: {unplaced:?}",
            unplaced.len()
        );
    }

    #[test]
    fn the_strip_is_the_layout_s_pages_and_the_page_opens_on_the_first() {
        // The strip is OrcaSlicer's process tabs: Quality first, then Strength through Others.
        let mut app = TestAppContext::single();
        let (page, _slice) = page(&mut app);
        app.update(|cx| {
            let page = page.read(cx);
            assert_eq!(page.location(), "Print", "the sidebar is the process page");
            assert_eq!(page.tab(), "process");
            let current = page.page().expect("a page");
            assert_eq!((current.key, current.title), ("quality", "Quality"));

            let titles: Vec<&str> = layout::pages("process")
                .iter()
                .map(|page| page.title)
                .collect();
            assert_eq!(
                titles,
                vec![
                    "Quality",
                    "Strength",
                    "Speed",
                    "Support",
                    "Multimaterial",
                    "Others"
                ]
            );
        });
    }

    #[test]
    fn every_status_says_what_it_means() {
        // The four statuses HFW publishes, and what a person sees for each. `partial` is the
        // only one that stays editable with a mark; the other two say why there is no field.
        assert_eq!(capability_badge("applied"), None);
        assert_eq!(capability_badge("partial"), Some("partial"));
        assert_eq!(capability_badge("missing"), None);
        assert_eq!(capability_badge("n/a"), None);

        assert_eq!(unavailable_text("missing"), "not in this engine");
        assert_eq!(unavailable_text("n/a"), "not applicable here");
        // An applied row is never drawn from this text; the empty string keeps a stray call
        // from putting a word in an editable field.
        assert_eq!(unavailable_text("applied"), "");
        assert_eq!(unavailable_text("partial"), "");
    }

    #[test]
    fn what_the_page_counts_are_the_only_documented_statuses() {
        // Guards against a status spelling drifting in from the engine surface and being
        // silently drawn as "not implemented" for ever.
        for row in settings::rows() {
            assert!(
                matches!(
                    row.status.as_str(),
                    "applied" | "partial" | "missing" | "orca" | "n/a"
                ),
                "{} has status '{}', which this page has no words for",
                row.name,
                row.status
            );
        }
    }

    #[test]
    #[ignore]
    fn how_many_rows_each_status_has() {
        // Run by hand: `cargo test -p nextlayer-desktop how_many_rows -- --ignored --nocapture`.
        // The answer decides how loud the `partial` mark may be.
        let mut counts = std::collections::BTreeMap::new();
        for row in settings::rows() {
            *counts.entry(row.status.clone()).or_insert(0) += 1;
        }
        println!("{counts:?} of {} rows", settings::rows().len());
        for row in settings::rows()
            .iter()
            .filter(|row| row.status == "partial")
        {
            println!("  partial: {} ({})", row.name, row.label());
        }
        for row in settings::rows()
            .iter()
            .filter(|row| row.status == "missing")
            .take(3)
        {
            println!("  missing: {} ({})", row.name, row.label());
        }
    }

    #[test]
    fn a_unit_or_percentage_row_names_both_units() {
        // Qt's field suffix: `0.42 mm or %`, because the number can be either.
        let suffix = |name: &str| unit_suffix(settings::row(name).expect("a setting"));
        assert_eq!(suffix("first_layer_extrusion_width"), "mm or %");
        assert_eq!(suffix("brim_width"), "mm");
        assert_eq!(suffix("fill_density"), "%");
        assert_eq!(suffix("skirts"), "");
    }

    #[test]
    fn a_number_shows_the_decimals_the_reference_shows() {
        let row = |name: &str| settings::row(name).expect("a setting");
        // Two places for a quantity, none for a whole number, and a share with its zeros
        // trimmed, as `NumberField.qml`'s `format` does (D211).
        assert_eq!(display_text(row("layer_height"), "0.3"), "0.30");
        assert_eq!(
            display_text(row("first_layer_extrusion_width"), "0.4"),
            "0.40"
        );
        assert_eq!(display_text(row("skirts"), "0"), "0");
        assert_eq!(display_text(row("fill_density"), "15"), "15%");
        assert_eq!(display_text(row("fill_density"), "15.5"), "15.5%");
        assert_eq!(display_text(row("brim_width"), "5"), "5.00");
    }

    #[test]
    fn inches_convert_lengths_and_leave_other_units_alone() {
        let row = |name: &str| settings::row(name).expect("a setting");
        assert!(is_length(row("layer_height")));
        assert!(!is_length(row("perimeter_speed")));
        assert_eq!(
            display_text_in(row("layer_height"), "0.24", LengthUnit::Inches),
            "0.0094",
            "0.24 mm is 0.0094 in at four places"
        );
        let stored = stored_text(row("layer_height"), "0.0094", LengthUnit::Inches);
        let stored: f64 = stored.parse().expect("a number");
        assert!(
            (stored - 0.23876).abs() < 1e-5,
            "0.0094 in is written back in millimetres, got {stored}"
        );
        assert_eq!(
            stored_text(row("fill_density"), "15%", LengthUnit::Inches),
            "15%",
            "a share is not a length"
        );
        assert_eq!(unit_suffix_in(row("brim_width"), LengthUnit::Inches), "in");
        assert_eq!(
            unit_suffix_in(row("first_layer_extrusion_width"), LengthUnit::Inches),
            "in or %"
        );
        assert_eq!(
            unit_suffix_in(row("perimeter_speed"), LengthUnit::Inches),
            "mm/s",
            "speeds keep their own unit"
        );
    }

    #[test]
    fn a_boolean_row_is_a_checkbox_that_flips_the_value() {
        let mut app = TestAppContext::single();
        let (page, slice) = page(&mut app);
        let name = "staggered_inner_seams";
        assert_eq!(
            settings::row(name).map(|row| row.kind),
            Some(Kind::Boolean),
            "the fixture row is not a boolean any more"
        );
        page.update(&mut app, |page, cx| {
            // A checkbox has nothing to type into: the row press must not open an editor.
            page.begin_edit(name, cx);
            assert!(page.editing.is_none());

            page.toggle(name, cx);
            assert_eq!(
                slice.read(cx).overrides().get(name),
                Some("1"),
                "a press did not set the boolean"
            );
            page.toggle(name, cx);
            assert_eq!(
                slice.read(cx).overrides().get(name),
                Some("0"),
                "a second press did not clear it"
            );
        });
    }

    #[test]
    fn internal_bridge_flow_keeps_fractional_process_overrides() {
        let mut app = TestAppContext::single();
        let (page, slice) = page(&mut app);
        let name = "orca_internal_bridge_flow";
        let row = settings::row(name).unwrap();
        page.update(&mut app, |page, cx| {
            page.begin_edit(name, cx);
            page.set_editing_text("0.85");
            page.commit(cx);
            assert_eq!(slice.read(cx).overrides().get(name), Some("0.85"));
            assert_eq!(display_text(row, "0.85"), "0.85");
            page.bump(name, 1, cx);
            let values = slice
                .read(cx)
                .scope_values(crate::slice_panel::PresetKind::Process);
            assert_eq!(values.get(name).map(String::as_str), Some("0.86"));
            page.begin_edit(name, cx);
            page.set_editing_text("invalid");
            page.commit(cx);
            assert!(page.error.is_some());
            assert_eq!(slice.read(cx).overrides().get(name), Some("0.86"));
        });
    }

    #[test]
    fn a_stepper_steps_by_the_increment_the_decimals_allow() {
        // NumberField.qml steps by `10^-decimals`: 0.1 → 0.11, not 1.1. A stepper that
        // jumped a whole unit would make a 0.24 mm layer height unadjustable.
        assert_eq!(stepped("0.1", Kind::Number, 1).as_deref(), Some("0.11"));
        assert_eq!(stepped("0.1", Kind::Number, -1).as_deref(), Some("0.09"));
        assert_eq!(stepped("0.24", Kind::Number, 1).as_deref(), Some("0.25"));
        assert_eq!(stepped("5", Kind::Integer, 1).as_deref(), Some("6"));
    }

    #[test]
    fn a_whole_number_setting_steps_by_one() {
        assert_eq!(stepped("4", Kind::Integer, 1).as_deref(), Some("5"));
        assert_eq!(stepped("0", Kind::Integer, -1).as_deref(), Some("-1"));
    }

    #[test]
    fn a_percentage_keeps_its_sign_and_a_bare_number_gains_the_row_s_decimals() {
        assert_eq!(
            stepped("15%", Kind::NumberOrPercent, 1).as_deref(),
            Some("15.01%")
        );
        assert_eq!(stepped("100%", Kind::Number, -1).as_deref(), Some("99.99%"));
        assert_eq!(stepped("2", Kind::Number, 1).as_deref(), Some("2.01"));
    }

    #[test]
    fn text_that_is_not_a_number_has_no_step() {
        // A toggle, a choice or a G-code block has no increment; the row keeps its field
        // and stays typable rather than growing two buttons that cannot do anything.
        assert!(stepped("no_brim", Kind::Choice, 1).is_none());
        assert!(stepped("false", Kind::Boolean, 1).is_none());
        assert!(
            stepped(
                "G28
G1 X0",
                Kind::Text,
                1
            )
            .is_none()
        );
        assert!(stepped("", Kind::Number, 1).is_none());
    }

    #[test]
    fn the_wheel_steps_up_on_a_positive_notch_and_down_on_a_negative_one() {
        let lines = |y: f32| gpui::ScrollDelta::Lines(gpui::point(0.0, y));
        let pixels = |y: f32| gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(y)));
        assert_eq!(wheel_step(lines(3.0)), Some(1));
        assert_eq!(wheel_step(lines(-3.0)), Some(-1));
        assert_eq!(wheel_step(pixels(40.0)), Some(1));
        assert_eq!(wheel_step(pixels(-40.0)), Some(-1));
        assert_eq!(wheel_step(lines(0.0)), None);
    }

    #[test]
    fn leaving_a_row_commits_a_valid_value_and_reverts_an_invalid_one() {
        let mut app = TestAppContext::single();
        let (page, slice) = page(&mut app);
        page.update(&mut app, |page, cx| {
            page.begin_edit("layer_height", cx);
            page.set_editing_text("0.31");
            // Clicking another row is a focus loss: the typed value is written before the
            // new row opens (D220).
            page.begin_edit("first_layer_height", cx);
            assert_eq!(
                slice.read(cx).overrides().get("layer_height"),
                Some("0.31"),
                "leaving the layer-height editor did not commit it"
            );
            assert_eq!(
                page.editing.as_ref().map(|editing| editing.name.as_str()),
                Some("first_layer_height")
            );

            // A value that is not a number is put back rather than written, as
            // NumberField.commit() reverts text it cannot parse.
            page.set_editing_text("thick");
            page.focus_search(cx);
            assert_eq!(
                slice.read(cx).overrides().get("first_layer_height"),
                None,
                "invalid text was written as an override"
            );
            assert!(page.editing.is_none());
            assert!(page.error.is_none(), "focus loss left an error behind");
        });
    }

    #[test]
    fn a_press_writes_the_new_value_as_an_override() {
        let mut app = TestAppContext::single();
        let (page, slice) = page(&mut app);
        let name = "brim_separation";
        let default = settings::rows()
            .iter()
            .find(|row| row.name == name)
            .expect("the row")
            .default
            .clone();
        app.update(|cx| {
            let before = slice
                .read(cx)
                .effective_value(name, &default)
                .parse::<f64>()
                .expect("a number");
            page.update(cx, |page, cx| page.bump(name, 1, cx));
            let after = slice
                .read(cx)
                .effective_value(name, &default)
                .parse::<f64>()
                .expect("a number");
            assert!(after > before, "{after} should exceed {before}");
            assert!(
                slice.read(cx).overrides().is_set(name),
                "a stepper must land as one undoable override"
            );
        });
    }

    #[test]
    fn a_page_draws_its_sections_in_the_layout_s_order() {
        let mut app = TestAppContext::single();
        let (page, _slice) = page(&mut app);
        app.update(|cx| {
            let page = page.read(cx);
            let lines = page.lines();
            let headings: Vec<String> = lines
                .iter()
                .filter_map(|line| match line {
                    Line::Heading(heading) => Some(heading.clone()),
                    Line::Row(_) => None,
                })
                .collect();
            assert_eq!(
                headings.first().map(String::as_str),
                Some("Layer height"),
                "the Quality page opens on the layer-height section"
            );
            let rows = page.visible();
            assert_eq!(
                rows.len(),
                layout::pages("process")[0].len(),
                "the page drew {} rows, the layout places {}",
                rows.len(),
                layout::pages("process")[0].len()
            );
            // The layout orders the section's settings itself; the page follows it.
            assert_eq!(rows[0].name, "layer_height");
        });
    }

    #[test]
    fn scrolling_down_builds_the_lines_that_have_scrolled_into_view() {
        // GPUI reports the scroll offset as a negative y once the list has moved down
        // (`switch_page`'s own -400 below). Reading it as-is kept `first` at 0 on every
        // frame, so the page only ever built its first screenful and the rest of the
        // scroll was blank: the 121-row Quality page looked like 17 rows.
        let total = layout::pages("process")[0].len();
        assert_eq!(total, 121, "the Quality page is the 121-row page");
        assert_eq!(visible_window(total, 0.0, 600.0), (0, 17));
        assert_eq!(visible_window(total, 400.0, 600.0), (10, 27));
        let (first, last) = visible_window(total, 4_300.0, 600.0);
        assert_eq!((first, last), (107, total), "the end of the list is built");
        let (first, last) = visible_window(total, 10_000.0, 600.0);
        assert_eq!((first, last), (total, total), "past the end builds nothing");
    }

    #[test]
    fn switching_page_changes_the_rows_and_starts_at_the_top() {
        let mut app = TestAppContext::single();
        let (page, _slice) = page(&mut app);
        page.update(&mut app, |page, cx| {
            page.scroll.set_offset(gpui::point(px(0.0), px(-400.0)));
            page.select_page("strength", cx);
            assert_eq!(page.page().map(|page| page.title), Some("Strength"));
            assert_eq!(
                page.visible()[0].name,
                "perimeters",
                "Strength opens on its Walls section"
            );
            assert_eq!(
                f32::from(page.scroll.offset().y),
                0.0,
                "a new page starts at its top"
            );
        });
    }

    #[test]
    fn the_search_filters_every_location_at_once() {
        let mut app = TestAppContext::single();
        let (page, _slice) = page(&mut app);
        page.update(&mut app, |page, cx| {
            page.focus_search(cx);
            page.search.set("layer_height");
            let visible = page.visible();
            assert!(!visible.is_empty(), "layer_height does not match itself");
            assert!(
                visible.iter().all(|row| row.name.contains("layer_height")),
                "the search matched a setting it should not have"
            );
            page.search.set("");
            assert!(
                page.visible().iter().all(|row| layout::places(&row.name)),
                "clearing the search did not go back to the page's rows"
            );
        });
    }

    #[test]
    fn a_changed_value_reaches_the_profile_and_can_be_undone() {
        let mut app = TestAppContext::single();
        let (page, slice) = page(&mut app);
        // The checked-in demo bundle has to resolve, or this test would pass without
        // testing anything.
        let resolved = app.update(|cx| !slice.read(cx).profile_label().starts_with("no profile"));
        assert!(
            resolved,
            "the demo bundle did not resolve, so nothing could be changed: {}",
            app.update(|cx| slice.read(cx).profile_label())
        );
        let before = app.update(|cx| slice.read(cx).profile_label());
        page.update(&mut app, |page, cx| {
            page.begin_edit("layer_height", cx);
            assert!(page.editing.is_some(), "the row did not open an editor");
            if let Some(editing) = page.editing.as_mut() {
                editing.field.set("0.31");
            }
            page.commit(cx);
            assert!(
                page.editing.is_none(),
                "the editor stayed open after a commit"
            );
        });
        let after = app.update(|cx| slice.read(cx).profile_label());
        assert_ne!(before, after, "the profile did not follow the change");
        assert!(
            after.contains("0.31"),
            "the profile label should say 0.31 mm: {after}"
        );

        page.update(&mut app, |page, cx| page.revert("layer_height", cx));
        let reverted = app.update(|cx| slice.read(cx).profile_label());
        assert_eq!(reverted, before, "reverting did not restore the profile");
    }

    #[test]
    fn a_refused_value_keeps_the_editor_and_says_why() {
        let mut app = TestAppContext::single();
        let (page, _slice) = page(&mut app);
        page.update(&mut app, |page, cx| {
            page.begin_edit("layer_height", cx);
            if let Some(editing) = page.editing.as_mut() {
                editing.field.set("thick");
            }
            page.commit(cx);
            assert!(page.editing.is_some(), "a refused value closed the editor");
            let (name, reason) = page.error.clone().expect("no reason was given");
            assert_eq!(name, "layer_height");
            assert!(reason.contains("not a number"), "{reason}");
        });
    }

    #[test]
    fn a_setting_that_is_not_applicable_here_cannot_be_edited() {
        let mut app = TestAppContext::single();
        let (page, _slice) = page(&mut app);
        let na = settings::rows()
            .iter()
            .find(|row| row.status == "n/a")
            .expect("the surface reports an n/a setting")
            .name
            .clone();
        page.update(&mut app, |page, cx| {
            page.begin_edit(&na, cx);
            assert!(page.editing.is_none(), "'{na}' is n/a but opened an editor");
        });
    }

    #[test]
    fn missing_and_orca_only_rows_open_an_editor() {
        let mut app = TestAppContext::single();
        let (page, _slice) = page(&mut app);
        let missing = settings::rows()
            .iter()
            .find(|row| row.status == "missing" && row.kind != Kind::Boolean)
            .expect("a missing non-boolean row")
            .name
            .clone();
        let orca = settings::rows()
            .iter()
            .find(|row| row.status == "orca" && row.kind != Kind::Boolean)
            .expect("an Orca-only non-boolean row")
            .name
            .clone();
        page.update(&mut app, |page, cx| {
            page.begin_edit(&missing, cx);
            assert!(page.editing.is_some(), "'{missing}' did not open an editor");
            page.begin_edit(&orca, cx);
            assert!(page.editing.is_some(), "'{orca}' did not open an editor");
        });
    }
}
