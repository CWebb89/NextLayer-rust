// SPDX-License-Identifier: AGPL-3.0-or-later
//! Qt's `TextObjectDialog.qml`, as state: the line, its two numbers, and which font draws it.
//!
//! Deliberately not an entity. The card is drawn by the shell (`shell/text_dialog.rs`) from
//! this state, the way the settings page and the shortcut table are: an entity child of the
//! modal was measured and then not painted at all in this renderer, and a dialog nobody can
//! see is not a dialog (D200).
//!
//! Nothing here touches the document: `request` says what to add and the shell adds it, so a
//! cancelled dialog cannot leave half an object behind.

use nextlayer_hfw::text::{TextFont, fonts};

use crate::text_field::TextField;

/// Which field the caret is in. Tab walks them; Enter is an accept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Text,
    Height,
    Thickness,
    Filter,
}

impl Field {
    fn next(self) -> Self {
        match self {
            Self::Text => Self::Height,
            Self::Height => Self::Thickness,
            Self::Thickness => Self::Filter,
            Self::Filter => Self::Text,
        }
    }
}

pub struct TextDialog {
    pub fonts: &'static [TextFont],
    pub text: TextField,
    pub height: TextField,
    pub thickness: TextField,
    pub filter: TextField,
    /// The chosen font, by index into the *unfiltered* list, so filtering cannot change it.
    pub chosen: usize,
    pub focus_field: Field,
    pub error: Option<String>,
}

impl Default for TextDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl TextDialog {
    /// Qt's defaults, verbatim (`TextObjectDialog.qml:22-26`).
    pub fn new() -> Self {
        Self {
            fonts: fonts(),
            text: TextField::starting_from("NextLayer"),
            height: TextField::starting_from("10"),
            thickness: TextField::starting_from("1.2"),
            filter: TextField::default(),
            chosen: 0,
            focus_field: Field::Text,
            error: None,
        }
    }

    /// Qt re-selects the first font on open and keeps the numbers (D200).
    pub fn open(&mut self) {
        self.fonts = fonts();
        self.chosen = 0;
        self.error = None;
        self.focus_field = Field::Text;
    }

    /// The fonts the filter lets through, in list order.
    pub fn shown(&self) -> Vec<usize> {
        let needle = self.filter.text().to_lowercase();
        self.fonts
            .iter()
            .enumerate()
            .filter(|(_, font)| needle.is_empty() || font.family.to_lowercase().contains(&needle))
            .map(|(index, _)| index)
            .collect()
    }

    /// The chosen font, or the first the filter shows when the choice was filtered out.
    pub fn selected(&self) -> Option<usize> {
        let shown = self.shown();
        if shown.contains(&self.chosen) {
            return Some(self.chosen);
        }
        shown.first().copied()
    }

    pub fn active_mut(&mut self) -> &mut TextField {
        match self.focus_field {
            Field::Text => &mut self.text,
            Field::Height => &mut self.height,
            Field::Thickness => &mut self.thickness,
            Field::Filter => &mut self.filter,
        }
    }

    pub fn value(&self, field: Field) -> &str {
        match field {
            Field::Text => self.text.text(),
            Field::Height => self.height.text(),
            Field::Thickness => self.thickness.text(),
            Field::Filter => self.filter.text(),
        }
    }

    pub fn set_field(&mut self, field: Field) {
        self.focus_field = field;
        self.error = None;
    }

    pub fn next_field(&mut self) {
        self.focus_field = self.focus_field.next();
        self.error = None;
    }

    fn number(&self, field: Field) -> Option<f32> {
        self.value(field)
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|value| *value > 0.0)
    }

    /// What the fields add up to, or the reason they do not: the one place the three numbers
    /// and the font are read, so the test and the button cannot disagree.
    pub fn request(&self) -> Result<(String, f32, f32, String), String> {
        let text = self.text.text().trim().to_owned();
        if text.is_empty() {
            return Err("there is no text to emboss".to_string());
        }
        let (Some(height_mm), Some(thickness_mm)) =
            (self.number(Field::Height), self.number(Field::Thickness))
        else {
            return Err("height and thickness are positive numbers".to_string());
        };
        let Some(index) = self.selected() else {
            return Err("no fonts on this machine".to_string());
        };
        Ok((
            text,
            height_mm,
            thickness_mm,
            self.fonts[index].family.clone(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_starts_with_qts_three_numbers() {
        let dialog = TextDialog::new();
        assert_eq!(dialog.text.text(), "NextLayer");
        assert_eq!(dialog.height.text(), "10");
        assert_eq!(dialog.thickness.text(), "1.2");
        assert_eq!(dialog.chosen, 0);
        assert_eq!(dialog.shown().len(), dialog.fonts.len());
    }

    #[test]
    fn the_filter_narrows_the_list_and_keeps_what_was_chosen() {
        let Some(target) = TextDialog::new()
            .fonts
            .iter()
            .position(|font| font.family.len() > 3)
        else {
            return;
        };
        let mut dialog = TextDialog::new();
        dialog.chosen = target;
        let family = dialog.fonts[target].family.clone();
        dialog.filter.set(&family[1..4]);
        assert!(dialog.shown().contains(&target));
        dialog.filter.set("zzzzzz-not-a-font");
        assert!(dialog.shown().is_empty());
        assert_eq!(dialog.selected(), None);
        dialog.filter.set(&family);
        assert_eq!(dialog.selected(), Some(target));
    }

    #[test]
    fn an_empty_line_or_a_zero_height_is_refused_by_name() {
        let mut dialog = TextDialog::new();
        dialog.text.set("   ");
        assert_eq!(dialog.request().unwrap_err(), "there is no text to emboss");
        dialog.text.set("NextLayer");
        dialog.height.set("0");
        assert_eq!(
            dialog.request().unwrap_err(),
            "height and thickness are positive numbers"
        );
    }

    #[test]
    fn a_ready_line_says_exactly_what_the_window_should_build() {
        let mut dialog = TextDialog::new();
        dialog.text.set("NL");
        dialog.height.set("8");
        dialog.thickness.set("0.8");
        dialog.chosen = 0;
        let (text, height, thickness, family) = dialog.request().expect("a ready line");
        assert_eq!((text.as_str(), height, thickness), ("NL", 8.0, 0.8));
        assert!(!family.is_empty());
    }
}
