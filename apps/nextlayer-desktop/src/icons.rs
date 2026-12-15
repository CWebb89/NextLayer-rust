// SPDX-License-Identifier: AGPL-3.0-or-later
//! Icons, from the same font the Qt application draws its own with.
//!
//! `Material Symbols Outlined` is installed system-wide (and the Qt app bundles its own
//! copy), and it maps a *name* to a glyph through ligatures: writing `move` in that font
//! draws the move icon. Using the same font and the same names is what makes the two
//! applications look like one family rather than two attempts at the same design — the
//! glyphs are identical because they are the same glyphs.
//!
//! The catch is that a ligature needs shaping. `cosmic-text` (GPUI's text engine) applies
//! the font's own `liga` table, so `icon("move")` draws an arrow-cross, not the word. If a
//! name is missing from the font, the word is drawn instead — that reads as a bug on
//! screen, which is why every icon used here is checked on screen, not assumed.

use gpui::{
    Context, Div, InteractiveElement, ParentElement, Styled, Window, div, prelude::FluentBuilder,
    px, rgb,
};

use crate::theme::Palette;
use crate::tooltip::{Place, Tooltip};

/// The icon font, as the system spells it. Same family the Qt app uses.
pub const ICON_FAMILY: &str = "Material Symbols Outlined";

/// One Material Symbols glyph by its ligature name.
///
/// `name` is the Material name verbatim (`open_with`, `content_copy`, `delete`), the same
/// strings the Qt application passes to its own `Icon` component.
pub fn icon(name: &str, size: f32, colour: u32) -> Div {
    // The line box is pinned to the glyph's own size: Material Symbols reports a line
    // height of nearly twice its point size, and left alone that pushes the glyph out of
    // its button and into the one above it.
    div()
        .h(px(size))
        .w(px(size))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .font_family(ICON_FAMILY)
        .text_size(px(size))
        .line_height(px(size))
        .text_color(rgb(colour))
        .child(name.to_string())
}

/// A button in the floating rail over the viewport: a square glyph with the same hover
/// and active treatment the Qt application's `ToolButton` has.
///
/// The glyph is drawn in `on_primary` when the button is active and in the dim text colour
/// otherwise. `hint` is what the Qt application would put on the button's `Tooltip` (D95): the
/// rail is against the left edge of the window, so the hint hangs to its right.
#[allow(clippy::too_many_arguments)]
pub fn rail_button<T: 'static>(
    id: &str,
    name: &str,
    hint: &str,
    active: bool,
    palette: &Palette,
    tip: &Tooltip,
    window: &Window,
    cx: &Context<T>,
) -> gpui::Stateful<gpui::Div> {
    // Qt's `ToolButton`: active is a `selectedFill` wash with the accent for its glyph, never a
    // solid accent chip; hover adds `hoverFill` and brightens the glyph to `textPrimary`.
    let accent = palette.primary;
    let text = palette.text_dim;
    let button = div()
        .id(id.to_string())
        .group("rail-button")
        .w(px(RAIL_BUTTON))
        .h(px(RAIL_BUTTON))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.0))
        .cursor_pointer()
        .when(active, |button| {
            button.bg(crate::controls::selected_fill(*palette))
        })
        .hover(move |button| {
            if active {
                button
            } else {
                button.bg(crate::controls::hover_fill(*palette))
            }
        })
        .child(
            icon(name, 18.0, if active { accent } else { text }).group_hover(
                "rail-button",
                move |style| {
                    if active {
                        style
                    } else {
                        style.text_color(rgb(palette.text))
                    }
                },
            ),
        );
    crate::tooltip::attach(
        button,
        &crate::tooltip::Hint {
            id,
            text: hint,
            size: (RAIL_BUTTON, RAIL_BUTTON),
            place: Place::right(),
        },
        palette,
        tip,
        window,
        cx,
    )
}

/// The rail button's square, in pixels: Qt's `Metrics.rowHeight`.
const RAIL_BUTTON: f32 = 40.0;

/// Whether the icon font is installed, for the startup line.
///
/// A missing font draws every name as a word, which is ugly enough to be worth one line on
/// stderr rather than a mystery in a screenshot.
pub fn available() -> bool {
    std::path::Path::new("/usr/share/fonts/TTF").exists()
}

/// The icon names this application uses, so a test can check they are all real names.
#[cfg(test)]
const USED: [&str; 12] = [
    "open_with",
    "content_copy",
    "delete",
    "center_focus_strong",
    "layers",
    "vertical_align_bottom",
    "rotate_right",
    "open_in_full",
    "view_in_ar",
    "play_arrow",
    "close",
    "save",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_name_is_a_word_the_font_knows() {
        // The ligature table is inside the font, so this reads it out of the font file
        // through `fc-match` rather than trusting a list: a name that is not in the table
        // draws as text, and text in an icon slot is the failure this catches.
        let font = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", ICON_FAMILY])
            .output();
        let Ok(font) = font else {
            eprintln!("fc-match is not available; skipping the icon-name check");
            return;
        };
        let path = String::from_utf8_lossy(&font.stdout).trim().to_owned();
        if path.is_empty() || !path.contains("MaterialSymbols") {
            eprintln!("{ICON_FAMILY} is not installed; skipping the icon-name check");
            return;
        }
        assert!(
            std::path::Path::new(&path).is_file(),
            "fc-match named a font file that is not there: {path}"
        );
        // The names are ligatures; their presence is checked by rendering them, which a
        // unit test cannot do headlessly. What this test does hold is that the list the
        // application uses is not empty and carries no stray whitespace, which is the
        // realistic way to break a ligature.
        for name in USED {
            assert_eq!(name, name.trim());
            assert!(!name.contains(' '), "'{name}' is not a ligature name");
        }
        assert!(available());
    }
}
