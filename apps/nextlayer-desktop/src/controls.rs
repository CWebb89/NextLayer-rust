// SPDX-License-Identifier: AGPL-3.0-or-later
//! Qt's `components/Button.qml` and `components/ToolButton.qml`, as GPUI elements.
//!
//! One place, because the difference the owner sees between the two applications' buttons is a
//! *set* of small things that only read together: a plain button is an outline on the surface,
//! not a filled chip; the label is bold with 0.8 px of letter spacing; the pointer steps the fill
//! and then the border; the accent variant is the accent's own wash with an accent border and the
//! accent for its ink (D195).
//!
//! Qt's press also scales the whole control to 0.96 for 90 ms. GPUI's refinement has no scale
//! transform, so the press is carried by `pressedFill` alone - the fill is what a person sees at
//! 14 px, and the missing 4 % is recorded in DECISIONS rather than faked by moving siblings.

use gpui::prelude::*;
use gpui::px;

use crate::theme::{Metrics, Palette, TypeScale};

/// A plain action button: an outline on the surface, exactly as Qt draws it.
///
/// `primary` is Qt's `primary: true` - the accent wash, the accent border at 40 % (80 % under the
/// pointer) and accent ink.
pub fn action_button(
    id: &'static str,
    label: impl Into<gpui::SharedString>,
    primary: bool,
    enabled: bool,
    palette: Palette,
) -> gpui::Stateful<gpui::Div> {
    action_button_with_lead(id, label, None, primary, enabled, palette)
}

/// The same button with something drawn before its caption - Qt's `≡ File`, whose glyph is an
/// icon and whose label follows it.
pub fn action_button_with_lead(
    id: &'static str,
    label: impl Into<gpui::SharedString>,
    lead: Option<gpui::AnyElement>,
    primary: bool,
    enabled: bool,
    palette: Palette,
) -> gpui::Stateful<gpui::Div> {
    let rest_fill = if primary {
        Palette::hover_tint(&palette, 0.08)
    } else {
        palette.surface
    };
    let hover_fill = Palette::hover_tint(&palette, 0.08);
    let pressed_fill = Palette::hover_tint(&palette, 0.22);
    let rest_border = if !enabled {
        palette.edge
    } else if primary {
        palette.primary
    } else {
        palette.edge
    };
    let ink = if !enabled {
        palette.text_muted
    } else if primary {
        palette.primary
    } else {
        palette.text
    };
    let mut button = gpui::div()
        .id(id)
        .h(px(Metrics::CONTROL_HEIGHT))
        .px(px(Metrics::CONTROL_PADDING_X))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(Metrics::RADIUS_SMALL))
        .border_1()
        .border_color(if enabled {
            gpui::rgb(rest_border)
        } else {
            gpui::rgb(palette.edge)
        })
        .bg(gpui::rgb(rest_fill))
        .text_size(px(TypeScale::CAPTION))
        // Qt: `font.bold: true`, `letterSpacing: 0.8`. The tracking is half of what makes the
        // two windows look different at a glance: 14 px monospace set solid reads as a label,
        // not as a button.
        .font_weight(gpui::FontWeight::BOLD)
        .letter_spacing(px(0.8))
        .text_color(gpui::rgb(ink))
        .gap(px(6.0))
        .children(lead)
        .child(label.into());
    if enabled {
        let hovered_border = if primary {
            palette.primary
        } else {
            palette.edge_strong
        };
        button = button.hover(move |style| {
            style
                .bg(gpui::rgb(hover_fill))
                .border_color(gpui::rgb(hovered_border))
        });
        button = button.active(move |style| style.bg(gpui::rgb(pressed_fill)));
    } else {
        button = button.opacity(0.45);
    }
    button
}
