// SPDX-License-Identifier: AGPL-3.0-or-later
//! The one text field this application types into.
//!
//! GPUI has no editable text widget that works without an IME, so every field here is
//! hand-rolled: a string, a caret at its end, and key handling. Two panels need that
//! (numeric transform values, settings values and the settings search), and a second
//! copy of the key rules is exactly how a field ends up behaving differently in two
//! places on the same screen.
//!
//! What this does *not* do is filter: what may be typed is the field's business (a
//! transform value takes digits, a G-code setting takes anything). This owns the rules
//! that must be identical everywhere — what counts as a typed character, when the
//! field accepts, when it gives up.

use gpui::KeyDownEvent;

/// One key, reduced to what a field cares about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// A printable character, in the platform's own spelling.
    Character(char),
    Backspace,
    /// Enter: the field's value is meant.
    Accept,
    /// Escape: leave the field as it was.
    Cancel,
    /// A key a field has nothing to say about (arrows, modifiers, ...).
    Other,
}

/// Reduces a key event to one [`Typed`].
///
/// Platforms put the character in `key_char`. GPUI's test harness leaves it empty, so a
/// single printable `key` name is used instead — that is what makes a test able to type
/// `0.25` without an input method.
pub fn typed(event: &KeyDownEvent) -> Typed {
    let keystroke = &event.keystroke;
    match keystroke.key.as_str() {
        "escape" => return Typed::Cancel,
        "enter" => return Typed::Accept,
        "backspace" | "delete" => return Typed::Backspace,
        _ => {}
    }
    if let Some(text) = keystroke.key_char.as_deref() {
        let mut characters = text.chars();
        if let (Some(character), None) = (characters.next(), characters.next())
            && !character.is_control()
        {
            return Typed::Character(character);
        }
    }
    let mut characters = keystroke.key.chars();
    match (characters.next(), characters.next()) {
        (Some(character), None) if !character.is_control() => Typed::Character(character),
        _ => Typed::Other,
    }
}

/// A field's contents while it is being typed into.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextField {
    buffer: String,
}

impl TextField {
    /// A field that starts from `text`.
    pub fn starting_from(text: impl Into<String>) -> Self {
        Self {
            buffer: text.into(),
        }
    }

    /// What has been typed so far.
    pub fn text(&self) -> &str {
        &self.buffer
    }

    /// True when nothing has been typed; an `Accept` on an empty field is a cancel,
    /// not a value of "".
    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// Appends one character, if the field takes it.
    pub fn push(&mut self, character: char, takes: impl Fn(char) -> bool) -> bool {
        if !takes(character) {
            return false;
        }
        self.buffer.push(character);
        true
    }

    /// Removes the last character; false when there was nothing to remove.
    pub fn backspace(&mut self) -> bool {
        self.buffer.pop().is_some()
    }

    /// Replaces the buffer wholesale.
    pub fn set(&mut self, text: impl Into<String>) {
        self.buffer = text.into();
    }
}

/// Whether a character may be typed into a number field: digits, one dot, one minus.
pub fn numeric(character: char) -> bool {
    character.is_ascii_digit() || character == '.' || character == '-'
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{KeyDownEvent, Keystroke};

    fn key(key: &str, character: Option<&str>) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Default::default(),
                key: key.to_owned(),
                key_char: character.map(str::to_owned),
            },
            is_held: false,
            prefer_character_input: false,
        }
    }

    #[test]
    fn named_keys_are_recognised_before_characters() {
        assert_eq!(typed(&key("enter", Some("\n"))), Typed::Accept);
        assert_eq!(typed(&key("escape", Some("\u{1b}"))), Typed::Cancel);
        assert_eq!(typed(&key("backspace", None)), Typed::Backspace);
        assert_eq!(typed(&key("shift", None)), Typed::Other);
    }

    #[test]
    fn a_character_arrives_from_key_char_or_from_the_key_name() {
        // The platform spells a printable key both ways; either works.
        assert_eq!(typed(&key("0", Some("0"))), Typed::Character('0'));
        assert_eq!(typed(&key("4", None)), Typed::Character('4'));
        assert_eq!(typed(&key(".", None)), Typed::Character('.'));
        // A named key with no character is not text.
        assert_eq!(typed(&key("left", None)), Typed::Other);
    }

    #[test]
    fn a_field_takes_what_its_filter_allows() {
        let mut field = TextField::starting_from("");
        assert!(field.push('1', numeric));
        assert!(field.push('.', numeric));
        assert!(field.push('5', numeric));
        assert!(!field.push('x', numeric));
        assert_eq!(field.text(), "1.5");
        assert!(field.backspace());
        assert_eq!(field.text(), "1.");

        let mut word = TextField::starting_from("");
        assert!(word.push('M', |_| true));
        assert!(word.push('1', |_| true));
        assert_eq!(word.text(), "M1");
        assert!(!word.is_empty());

        // The last backspace empties it, and the next one has nothing to do.
        assert!(word.backspace());
        assert!(word.backspace());
        assert!(!word.backspace());
        assert!(word.is_empty());
    }
}
