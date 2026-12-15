// SPDX-License-Identifier: AGPL-3.0-or-later
//! Qt's `components/Button.qml`, `ToolButton.qml`, `SplitButton.qml`, `Toggle.qml` and
//! `TabStrip.qml`, as GPUI elements.
//!
//! One place, because the difference the owner sees between the two applications' buttons is a
//! *set* of small things that only read together: a plain button is an outline on the surface,
//! not a filled chip; the label is bold with 0.8 px of letter spacing; the pointer steps the fill
//! and then the border; the accent variant is the accent's own wash with an accent border at
//! 40 % (80 % under the pointer) and the accent for its ink (D195).
//!
//! Qt alpha-blends its washes over whatever is underneath (`Qt.rgba(text, 0.08)`), so these do
//! too rather than mixing an opaque colour against the window background: a wash over the
//! sidebar's `surfaceContainerLow` and over the viewport's `surfaceContainer` must land the same
//! distance from its own base.

use gpui::prelude::*;
use gpui::{ClickEvent, Rgba, px, rgb, rgba};

use crate::theme::{Metrics, Palette, TypeScale};

/// A palette colour with an alpha channel: `Qt.rgba(role, alpha)` over whatever is underneath.
pub fn alpha(colour: u32, alpha: f32) -> Rgba {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    rgba((colour << 8) | a)
}

/// The theme-independent transparent, written once so the intent is readable.
fn transparent() -> Rgba {
    rgba(0x0000_0000)
}

/// Qt's `Colors.hoverFill`: the surface text at 8 %.
pub fn hover_fill(palette: Palette) -> Rgba {
    alpha(palette.text, 0.08)
}

/// Qt's `Colors.pressedFill`: the surface text at 22 %.
pub fn pressed_fill(palette: Palette) -> Rgba {
    alpha(palette.text, 0.22)
}

/// Qt's `Colors.selectedFill`: the surface text at 8 %.
pub fn selected_fill(palette: Palette) -> Rgba {
    alpha(palette.text, 0.08)
}

/// Qt's `Colors.separator`: the surface text at 12 %.
pub fn separator(palette: Palette) -> Rgba {
    alpha(palette.text, 0.12)
}

/// Qt's `components/ThemedScrollBar.qml`: a 6 px rounded handle over the list, no track,
/// the separator's brightness at rest, and at least 8 % of the viewport tall.
///
/// GPUI scrolls without drawing anything, so a long list reads as one that simply ends. The
/// caller places this inside a `relative()` box covering the scrolling element and passes the
/// `ScrollHandle` that element already tracks, so the handle and the bar cannot disagree about
/// how far down the list is. An empty element when there is nothing to scroll.
pub fn scrollbar(handle: &gpui::ScrollHandle, palette: Palette) -> gpui::AnyElement {
    // Painted from the handle's own recorded bounds at paint time: a `div` built from the
    // handle's values on the render pass before the list has been laid out reads zero and never
    // appears until the first scroll re-renders its parent (D211).
    let handle = handle.clone();
    gpui::canvas(
        move |_bounds, _window, _cx| (),
        move |_bounds, _prepared, window, _cx| {
            let max = f32::from(handle.max_offset().y);
            let view = f32::from(handle.bounds().size.height);
            if max <= 0.5 || view <= 0.5 {
                return;
            }
            let content = view + max;
            let thumb = (view * view / content).max(view * 0.08).min(view);
            let travel = (view - thumb).max(0.0);
            let progress = (-f32::from(handle.offset().y) / max).clamp(0.0, 1.0);
            let origin = handle.bounds().origin;
            let x = f32::from(origin.x) + f32::from(handle.bounds().size.width) - 6.0;
            let y = f32::from(origin.y) + progress * travel;
            window.paint_quad(
                gpui::PaintQuad::new(gpui::bounds(
                    gpui::point(px(x), px(y)),
                    gpui::size(px(6.0), px(thumb)),
                ))
                .corner_radii(px(3.0))
                .background(separator(palette)),
            );
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

/// Qt's `components/MenuPanel.qml` surface: `surfaceContainerLow` fill, `outlineVariant`
/// outline, radius medium, 6 px top and bottom padding.
pub fn menu_panel(palette: Palette, width: f32) -> gpui::Div {
    gpui::div()
        .flex()
        .flex_col()
        .w(px(width))
        .rounded(px(Metrics::RADIUS_MEDIUM))
        .bg(rgb(palette.surface_low))
        .border_1()
        .border_color(rgb(palette.edge))
        .py(px(6.0))
}

/// One row of a menu: 32 px tall, label in `sizeSmall`, hint right in `textMuted`, and the
/// accent wash under the pointer - the same in every menu on the window.
pub fn menu_row(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    hint: impl Into<gpui::SharedString>,
    enabled: bool,
    active: bool,
    palette: Palette,
) -> gpui::Stateful<gpui::Div> {
    let row = gpui::div()
        .id(id)
        .mx(px(2.0))
        .h(px(32.0))
        .px(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .rounded(px(Metrics::RADIUS_SMALL))
        .text_size(px(TypeScale::SMALL))
        .text_color(rgb(if !enabled {
            palette.text_muted
        } else if active {
            palette.primary
        } else {
            palette.text
        }))
        .child(gpui::div().flex_none().child(label.into()))
        .child(
            gpui::div()
                .flex_1()
                .min_w(px(0.0))
                .whitespace_nowrap()
                .text_ellipsis()
                .text_align(gpui::TextAlign::Right)
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child(hint.into()),
        );
    if enabled {
        let hover = alpha(palette.primary, 0.16);
        row.cursor_pointer().hover(move |style| style.bg(hover))
    } else {
        row.opacity(0.45)
    }
}

/// The rule between two groups of a menu: 8 px of air with a hairline in the middle.
pub fn menu_separator(palette: Palette) -> gpui::Div {
    gpui::div()
        .flex_none()
        .h(px(8.0))
        .flex()
        .items_center()
        .child(gpui::div().w_full().h(px(1.0)).bg(separator(palette)))
}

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
    action_button_shaped(
        id,
        label,
        lead,
        primary,
        enabled,
        palette,
        Metrics::CONTROL_HEIGHT,
    )
}

/// The same button at an explicit height: the mode switch packs four of them into a 38 px
/// container with a 2 px inset, so its buttons are 34 px tall.
#[allow(clippy::too_many_arguments)]
pub fn action_button_shaped(
    id: &'static str,
    label: impl Into<gpui::SharedString>,
    lead: Option<gpui::AnyElement>,
    primary: bool,
    enabled: bool,
    palette: Palette,
    height: f32,
) -> gpui::Stateful<gpui::Div> {
    let rest_fill = if primary && enabled {
        selected_fill(palette)
    } else {
        transparent()
    };
    let hover_background = hover_fill(palette);
    let pressed_background = pressed_fill(palette);
    let rest_border = if !enabled {
        alpha(palette.edge, 0.5)
    } else if primary {
        alpha(palette.primary, 0.4)
    } else {
        rgb(palette.edge)
    };
    let hover_border = if primary {
        alpha(palette.primary, 0.8)
    } else {
        rgb(palette.edge_strong)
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
        .h(px(height))
        .px(px(Metrics::CONTROL_PADDING_X))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(Metrics::RADIUS_SMALL))
        .border_1()
        .border_color(rest_border)
        .bg(rest_fill)
        .text_size(px(TypeScale::CAPTION))
        // Qt: `font.bold: true`, `letterSpacing: 0.8`. The tracking is half of what makes the
        // two windows look different at a glance: 14 px monospace set solid reads as a label,
        // not as a button.
        .font_weight(gpui::FontWeight::BOLD)
        .letter_spacing(px(0.8))
        .text_color(rgb(ink))
        .gap(px(6.0))
        .children(lead)
        .child(label.into());
    if enabled {
        button = button.hover(move |style| style.bg(hover_background).border_color(hover_border));
        button = button.active(move |style| style.bg(pressed_background));
    } else {
        button = button.opacity(0.45);
    }
    button
}

/// Qt's `components/ToolButton.qml`: a 40 px hit area holding an icon, with the three states
/// that make the strip read - selected (`selectedFill` wash, accent glyph), hovered (`hoverFill`
/// wash, bright glyph), danger (the glyph turns `error` under the pointer).
#[allow(clippy::too_many_arguments)]
pub fn tool_button(
    id: impl Into<gpui::ElementId>,
    icon_name: &'static str,
    size: f32,
    icon_size: f32,
    active: bool,
    danger: bool,
    enabled: bool,
    palette: Palette,
) -> gpui::Stateful<gpui::Div> {
    let rest = if !enabled {
        palette.text_muted
    } else if active {
        palette.primary
    } else {
        palette.text_dim
    };
    let hover_colour = if danger { palette.error } else { palette.text };
    let rest_background = if active && enabled {
        selected_fill(palette)
    } else {
        transparent()
    };
    let hover_background = if active {
        selected_fill(palette)
    } else {
        hover_fill(palette)
    };
    let mut button = gpui::div()
        .id(id)
        .group("tool-button")
        .flex_none()
        .w(px(size))
        .h(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(Metrics::RADIUS_SMALL))
        .bg(rest_background)
        .child(crate::icons::icon(icon_name, icon_size, rest).group_hover(
            "tool-button",
            move |style| {
                if enabled && !active {
                    style.text_color(rgb(hover_colour))
                } else {
                    style
                }
            },
        ));
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| style.bg(hover_background));
    } else {
        button = button.opacity(0.45);
    }
    button
}

/// Qt's `components/SplitButton.qml`: one pill with two actions - the label runs the common
/// case, the chevron opens the menu that holds the rest.
///
/// `primary` is Slice plate: the accent wash, an accent border at 40 % (80 % hovered) and accent
/// ink - never a solid accent fill, which is what made this button the loudest thing in the
/// window and unlike anything in the reference.
#[allow(clippy::too_many_arguments)]
pub fn split_button(
    id: &'static str,
    label: impl Into<gpui::SharedString>,
    primary: bool,
    enabled: bool,
    palette: Palette,
    anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    on_main: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    on_menu: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let rest_fill = if primary && enabled {
        selected_fill(palette)
    } else {
        transparent()
    };
    let hover_background = hover_fill(palette);
    let pressed_background = pressed_fill(palette);
    let rest_border = if !enabled {
        alpha(palette.edge, 0.5)
    } else if primary {
        alpha(palette.primary, 0.4)
    } else {
        rgb(palette.edge)
    };
    let hover_border = if primary {
        alpha(palette.primary, 0.8)
    } else {
        rgb(palette.edge_strong)
    };
    let ink = if !enabled {
        palette.text_muted
    } else if primary {
        palette.primary
    } else {
        palette.text
    };
    let chevron_ink = if !enabled {
        palette.text_muted
    } else if primary {
        palette.primary
    } else {
        palette.text_dim
    };

    let main = gpui::div()
        .id(gpui::SharedString::from(format!("{id}-main")))
        .h_full()
        .flex()
        .items_center()
        .pl(px(Metrics::CONTROL_PADDING_X))
        .pr(px(8.0))
        .text_size(px(TypeScale::CAPTION))
        .font_weight(gpui::FontWeight::BOLD)
        .letter_spacing(px(0.8))
        .text_color(rgb(ink))
        .when(enabled, |element| {
            element.cursor_pointer().on_click(on_main)
        })
        .child(label.into());

    // The chevron reports its own bounds so its menu lands under it rather than in a corner
    // of the window (the same canvas the old hand-rolled split button carried).
    let chevron = gpui::div()
        .id(gpui::SharedString::from(format!("{id}-menu")))
        .relative()
        .h_full()
        .w(px(14.0))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(TypeScale::CAPTION))
        .text_color(rgb(chevron_ink))
        .when(enabled, |element| {
            element.cursor_pointer().on_click(on_menu)
        })
        .child("▾")
        .child(
            gpui::canvas(
                move |bounds, _window, _cx| anchor.set(Some(bounds)),
                |_bounds, _prepared, _window, _cx| {},
            )
            .absolute()
            .size_full(),
        );

    let mut button = gpui::div()
        .id(id)
        .group("split-button")
        .flex_none()
        .h(px(Metrics::CONTROL_HEIGHT))
        .flex()
        .flex_row()
        .items_center()
        .rounded(px(Metrics::RADIUS_SMALL))
        .border_1()
        .border_color(rest_border)
        .bg(rest_fill)
        .child(main)
        .child(
            gpui::div()
                .w(px(1.0))
                .h(px(Metrics::CONTROL_HEIGHT * 0.4))
                .bg(rgb(palette.edge)),
        )
        .child(chevron);
    if enabled {
        button = button.hover(move |style| style.bg(hover_background).border_color(hover_border));
        button = button.active(move |style| style.bg(pressed_background));
    } else {
        button = button.opacity(0.45);
    }
    button
}

/// Qt's `components/Toggle.qml`: an 18 px square checkbox, the box filled with the accent and a
/// near-black tick when checked, `surfaceContainer` with an `edge` outline when not.
pub fn checkbox(
    id: impl Into<gpui::ElementId>,
    checked: bool,
    palette: Palette,
) -> gpui::Stateful<gpui::Div> {
    let mut box_ = gpui::div()
        .id(id)
        .group("toggle")
        .flex_none()
        .w(px(18.0))
        .h(px(18.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.0))
        .border_1()
        .border_color(if checked {
            rgb(palette.primary)
        } else {
            rgb(palette.edge)
        })
        .bg(if checked {
            rgb(palette.primary)
        } else {
            rgb(palette.surface_container)
        })
        .cursor_pointer();
    if checked {
        box_ = box_.child(crate::icons::icon("check", 14.0, palette.background));
    } else {
        box_ = box_.hover(move |style| {
            style
                .bg(hover_fill(palette))
                .border_color(rgb(palette.edge_strong))
        });
    }
    box_
}

/// One category of Qt's `components/TabStrip.qml`: a flat caption, bold and `textPrimary` when
/// active with a 2 px accent underline under it, a 4 px accent dot beside it when something in it
/// has changed, `textTertiary` when not and `textSecondary` under the pointer. No chips, no fill:
/// the underline is the whole highlight.
pub fn tab_button(
    id: impl Into<gpui::ElementId>,
    title: impl Into<gpui::SharedString>,
    active: bool,
    changed: bool,
    palette: Palette,
) -> gpui::Stateful<gpui::Div> {
    let label = gpui::div()
        .text_size(px(TypeScale::CAPTION))
        .text_color(rgb(if active {
            palette.text
        } else {
            palette.text_tertiary
        }))
        .when(active, |text| text.font_weight(gpui::FontWeight::BOLD))
        .when(!active, |text| {
            text.group_hover("tab", move |style| style.text_color(rgb(palette.text_dim)))
        })
        .child(title.into());
    let mut tab = gpui::div()
        .id(id)
        .group("tab")
        .relative()
        .flex_none()
        .h(px(28.0))
        .px(px(2.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .cursor_pointer()
        .child(label);
    if changed {
        tab = tab.child(
            gpui::div()
                .w(px(4.0))
                .h(px(4.0))
                .rounded_full()
                .bg(rgb(palette.primary)),
        );
    }
    if active {
        tab = tab.child(
            gpui::div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(-2.0))
                .h(px(2.0))
                .rounded(px(2.0))
                .bg(rgb(palette.primary)),
        );
    }
    tab
}
