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

thread_local! {
    /// Qt's `ThemedScrollBar` turns the accent only on the handle being pressed, and there is
    /// one pointer: the id of that handle, cleared on any release.
    static SCROLL_PRESSED: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn scrollbar_pressed(id: &'static str) -> bool {
    SCROLL_PRESSED.with(|pressed| pressed.get() == Some(id))
}

/// The 6 px thumb of a scroll area, in window coordinates: `(x, y, width, height)`.
fn scrollbar_thumb(handle: &gpui::ScrollHandle) -> Option<(f32, f32, f32, f32)> {
    let max = f32::from(handle.max_offset().y);
    let bounds = handle.bounds();
    let view = f32::from(bounds.size.height);
    if max <= 0.5 || view <= 0.5 {
        return None;
    }
    let content = view + max;
    let thumb = (view * view / content).max(view * 0.08).min(view);
    let travel = (view - thumb).max(0.0);
    let progress = (-f32::from(handle.offset().y) / max).clamp(0.0, 1.0);
    let x = f32::from(bounds.origin.x) + f32::from(bounds.size.width) - 6.0;
    let y = f32::from(bounds.origin.y) + progress * travel;
    Some((x, y, 6.0, thumb))
}

/// Qt's `ThemedScrollBar.qml` colours: `accent` while pressed, `textTertiary` while hovered,
/// `separator` at rest.
fn scrollbar_colour(pressed: bool, hovered: bool, palette: Palette) -> Rgba {
    if pressed {
        rgb(palette.primary)
    } else if hovered {
        rgb(palette.text_tertiary)
    } else {
        separator(palette)
    }
}

/// Qt's `components/ThemedScrollBar.qml`: a 6 px rounded handle over the list, no track,
/// `separator` at rest, `textTertiary` under the pointer and `accent` while pressed, and at
/// least 8 % of the viewport tall.
///
/// GPUI scrolls without drawing anything, so a long list reads as one that simply ends. The
/// caller places this inside a `relative()` box covering the scrolling element and passes the
/// `ScrollHandle` that element already tracks, so the handle and the bar cannot disagree about
/// how far down the list is. `id` names the narrow hit strip at the right edge for hover and
/// press. Nothing is drawn when there is nothing to scroll.
pub fn scrollbar(
    id: &'static str,
    handle: &gpui::ScrollHandle,
    palette: Palette,
) -> gpui::AnyElement {
    // Painted from the handle's own recorded bounds at paint time: a `div` built from the
    // handle's values on the render pass before the list has been laid out reads zero and never
    // appears until the first scroll re-renders its parent (D211).
    let handle = handle.clone();
    let down_handle = handle.clone();
    let mut strip = gpui::div()
        .id(id)
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(px(6.0))
        .on_hover(|_hovered: &bool, window, _cx| window.refresh())
        .on_mouse_down(
            gpui::MouseButton::Left,
            move |event: &gpui::MouseDownEvent, window, _cx| {
                if let Some((x, y, width, height)) = scrollbar_thumb(&down_handle) {
                    let (px_x, px_y) = (f32::from(event.position.x), f32::from(event.position.y));
                    if px_x >= x && px_x <= x + width && px_y >= y && px_y <= y + height {
                        SCROLL_PRESSED.with(|pressed| pressed.set(Some(id)));
                        window.refresh();
                    }
                }
            },
        );
    strip
        .interactivity()
        .on_mouse_up_all(move |event, _phase, _hitbox, window, _cx| {
            if event.button != gpui::MouseButton::Left {
                return;
            }
            SCROLL_PRESSED.with(|pressed| {
                if pressed.get() == Some(id) {
                    pressed.set(None);
                    window.refresh();
                }
            });
        });
    strip
        .child(
            gpui::canvas(
                move |_bounds, _window, _cx| (),
                move |_bounds, _prepared, window, _cx| {
                    let Some((x, y, width, height)) = scrollbar_thumb(&handle) else {
                        return;
                    };
                    let bounds = handle.bounds();
                    let pointer = window.mouse_position();
                    let (px_x, px_y) = (f32::from(pointer.x), f32::from(pointer.y));
                    let hovered = px_x >= x
                        && px_x <= x + width
                        && px_y >= f32::from(bounds.origin.y)
                        && px_y <= f32::from(bounds.origin.y) + f32::from(bounds.size.height);
                    let pressed = SCROLL_PRESSED.with(|pressed| pressed.get() == Some(id));
                    window.paint_quad(
                        gpui::PaintQuad::new(gpui::bounds(
                            gpui::point(px(x), px(y)),
                            gpui::size(px(width), px(height)),
                        ))
                        .corner_radii(px(3.0))
                        .background(scrollbar_colour(pressed, hovered, palette)),
                    );
                },
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
}

/// Qt's `components/MenuPanel.qml` surface: `surfaceContainerLow` fill, `outlineVariant`
/// outline, radius medium, 6 px top and bottom padding.
pub fn menu_panel(palette: Palette, width: f32) -> gpui::Div {
    gpui::div()
        .occlude()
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

/// Qt's `components/ComboBox.qml` choices: a list of plain values or `{value, label}` rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComboChoice {
    pub value: String,
    pub label: String,
}

impl ComboChoice {
    /// A choice whose value and label are the same word, which is every preset name.
    pub fn named(value: impl Into<String>) -> Self {
        let value = value.into();
        Self {
            label: value.clone(),
            value,
        }
    }

    /// A whole list of same-word choices, in the order the caller gave them.
    pub fn from_names(names: impl IntoIterator<Item = String>) -> Vec<Self> {
        names.into_iter().map(Self::named).collect()
    }
}

/// What a keypress did to an open combo box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComboKey {
    None,
    /// Escape closed it without choosing.
    Closed,
    /// Enter chose this value; the popup is closed.
    Picked(String),
}

/// Qt's `components/ComboBox.qml`: dropdown over a value list, caller-driven — it shows
/// `current` and reports the chosen value; it never assigns the current value itself, so a
/// binding to the model survives. The search, cursor and list scroll live here so every
/// combo box behaves the same way; the caller owns the popup placement and the selection.
pub struct ComboBox {
    pub open: bool,
    pub searchable: bool,
    pub search: crate::text_field::TextField,
    /// Row index in the filtered list, moved by Up/Down.
    pub cursor: usize,
    pub scroll: gpui::ScrollHandle,
    /// The trigger's own rectangle, reported at paint time so the popup can open under it.
    pub anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
}

impl Default for ComboBox {
    fn default() -> Self {
        Self {
            open: false,
            searchable: false,
            search: crate::text_field::TextField::default(),
            cursor: 0,
            scroll: gpui::ScrollHandle::new(),
            anchor: std::rc::Rc::new(std::cell::Cell::new(None)),
        }
    }
}

impl ComboBox {
    pub fn searchable() -> Self {
        Self {
            searchable: true,
            ..Self::default()
        }
    }

    /// Opens the popup on `current`: empty search, the cursor on the chosen row, scrolled into view.
    pub fn open_on(&mut self, choices: &[ComboChoice], current: &str) {
        self.open = true;
        self.search.set("");
        self.cursor = choices
            .iter()
            .position(|choice| choice.value == current)
            .unwrap_or(0);
        self.scroll.scroll_to_item(self.cursor);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.cursor = 0;
    }

    /// Drops the popup and everything it was filtering by.
    pub fn reset(&mut self) {
        self.close();
        self.search.set("");
    }

    /// The choices whose label contains the search text, case-insensitively.
    pub fn matches<'a>(&self, choices: &'a [ComboChoice]) -> Vec<&'a ComboChoice> {
        let needle = self.search.text().trim().to_lowercase();
        choices
            .iter()
            .filter(|choice| needle.is_empty() || choice.label.to_lowercase().contains(&needle))
            .collect()
    }

    /// Handles one key while open. Typing filters, Up/Down move through `matches`, Enter chooses.
    pub fn key(&mut self, event: &gpui::KeyDownEvent, matches: &[&ComboChoice]) -> ComboKey {
        if !self.open {
            return ComboKey::None;
        }
        let count = matches.len();
        match crate::text_field::typed(event) {
            crate::text_field::Typed::Cancel => {
                self.close();
                ComboKey::Closed
            }
            crate::text_field::Typed::Accept => {
                if count == 0 {
                    return ComboKey::None;
                }
                let value = matches[self.cursor.min(count - 1)].value.clone();
                self.close();
                ComboKey::Picked(value)
            }
            crate::text_field::Typed::Character(character) => {
                self.search.push(character, |_| true);
                self.cursor = 0;
                self.scroll.scroll_to_item(0);
                ComboKey::None
            }
            crate::text_field::Typed::Backspace => {
                self.search.backspace();
                self.cursor = 0;
                self.scroll.scroll_to_item(0);
                ComboKey::None
            }
            crate::text_field::Typed::Other => match event.keystroke.key.as_str() {
                "up" => {
                    self.cursor = self.cursor.saturating_sub(1);
                    self.scroll.scroll_to_item(self.cursor);
                    ComboKey::None
                }
                "down" => {
                    self.cursor = (self.cursor + 1).min(count.saturating_sub(1));
                    self.scroll.scroll_to_item(self.cursor);
                    ComboKey::None
                }
                _ => ComboKey::None,
            },
        }
    }

    /// The trigger: Qt's `surfaceContainerHigh` fill, `edge` outline (`edgeStrong` while focused
    /// or open), a 16 px label, the caption chevron, and the hover wash. The caller attaches the
    /// press, focus and keys; the trigger reports its bounds for the popup.
    pub fn trigger(
        &self,
        id: impl Into<gpui::ElementId>,
        label: impl Into<gpui::SharedString>,
        palette: Palette,
        focused: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let label = label.into();
        let empty = label.is_empty();
        let open = self.open;
        let anchor = self.anchor.clone();
        gpui::div()
            .id(id)
            .group("combo-box")
            .relative()
            .h(px(Metrics::CONTROL_HEIGHT))
            .flex()
            .flex_row()
            .items_center()
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(if open || focused {
                palette.edge_strong
            } else {
                palette.edge
            }))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_fill(palette)))
            .child(
                gpui::div()
                    .flex_1()
                    .min_w(px(0.0))
                    .pl(px(8.0))
                    .pr(px(6.0))
                    .text_size(px(TypeScale::SMALL))
                    .text_color(rgb(if empty {
                        palette.text_muted
                    } else {
                        palette.text
                    }))
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label),
            )
            .child(
                gpui::div()
                    .flex_none()
                    .pr(px(8.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_tertiary))
                    .group_hover("combo-box", move |style| {
                        style.text_color(rgb(palette.primary))
                    })
                    .child("\u{25be}"),
            )
            .child(
                gpui::canvas(
                    move |bounds, _window, _cx| anchor.set(Some(bounds)),
                    |_bounds, _prepared, _window, _cx| {},
                )
                .absolute()
                .size_full(),
            )
    }

    /// Qt's `ComboBox` popup: the search field when searchable, then up to eight 40 px ListRows
    /// with the selected row's accent bar, wash and ink, scrolling when there are more.
    /// `on_pick` receives the value of a clicked row; the caller decides what it means.
    pub fn popup(
        &self,
        id: &'static str,
        choices: &[ComboChoice],
        current: &str,
        width: f32,
        palette: Palette,
        on_pick: impl Fn(String, &ClickEvent, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let matches = self.matches(choices);
        let visible = matches.len().min(8);
        let mut content = gpui::div()
            .id(id)
            .occlude()
            .flex()
            .flex_col()
            .w(px(width))
            .gap(px(4.0))
            .p(px(4.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_high))
            .border_2()
            .border_color(rgb(palette.edge_strong))
            .text_size(px(TypeScale::SMALL));
        if self.searchable {
            let text = self.search.text();
            let (shown, colour) = if text.is_empty() {
                ("Search".to_owned(), palette.text_muted)
            } else {
                (format!("{text}\u{258f}"), palette.text)
            };
            content = content.child(
                gpui::div()
                    .h(px(Metrics::CONTROL_HEIGHT))
                    .w_full()
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(palette.surface_container))
                    .border_1()
                    .border_color(rgb(palette.primary))
                    .text_size(px(TypeScale::SMALL))
                    .text_color(rgb(colour))
                    .child(shown),
            );
        }
        let rows = matches.into_iter().enumerate().map(|(index, choice)| {
            let selected = choice.value == current;
            let value = choice.value.clone();
            let pick = on_pick.clone();
            let mut row = gpui::div()
                .id(gpui::SharedString::from(format!("{id}-row-{index}")))
                .relative()
                .flex_none()
                .h(px(Metrics::ROW_HEIGHT))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .pl(px(if selected { 10.0 } else { 8.0 }))
                .pr(px(8.0))
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(if selected {
                    selected_fill(palette)
                } else {
                    transparent()
                })
                .text_size(px(TypeScale::SMALL))
                .text_color(rgb(if selected {
                    palette.primary
                } else {
                    palette.text
                }))
                .cursor_pointer()
                .hover(move |style| style.bg(hover_fill(palette)))
                .child(
                    gpui::div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(choice.label.clone()),
                )
                .on_click(move |event, window, cx| pick(value.clone(), event, window, cx));
            if selected {
                row = row.child(
                    gpui::div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(2.0))
                        .rounded(px(1.0))
                        .bg(rgb(palette.primary)),
                );
            }
            row
        });
        content.child(
            gpui::div()
                .id(gpui::SharedString::from(format!("{id}-scroll")))
                .relative()
                .w_full()
                .h(px(visible as f32 * Metrics::ROW_HEIGHT))
                .child(
                    gpui::div()
                        .id(gpui::SharedString::from(format!("{id}-list")))
                        .size_full()
                        .track_scroll(&self.scroll)
                        .overflow_y_scroll()
                        .children(rows),
                )
                .child(scrollbar("combo-popup-scroll", &self.scroll, palette)),
        )
    }
}

#[cfg(test)]
mod scrollbar_tests {
    use super::*;

    #[test]
    fn the_scroll_handle_turns_tertiary_on_hover_and_accent_when_pressed() {
        let palette = crate::theme::Scheme::Catppuccin.palette();
        assert_eq!(scrollbar_colour(false, false, palette), separator(palette));
        assert_eq!(
            scrollbar_colour(false, true, palette),
            rgb(palette.text_tertiary)
        );
        assert_eq!(scrollbar_colour(true, false, palette), rgb(palette.primary));
        assert_eq!(scrollbar_colour(true, true, palette), rgb(palette.primary));
    }
}

#[cfg(test)]
mod combo_tests {
    use super::*;
    use gpui::{KeyDownEvent, Keystroke};

    fn key(name: &str, character: Option<&str>) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Default::default(),
                key: name.to_owned(),
                key_char: character.map(str::to_owned),
            },
            is_held: false,
            prefer_character_input: false,
        }
    }

    #[test]
    fn a_combo_filters_steps_and_picks_the_way_qt_s_does() {
        let choices = vec![
            ComboChoice::named("Alpha"),
            ComboChoice::named("Beta"),
            ComboChoice::named("Gamma"),
        ];
        let mut combo = ComboBox::searchable();
        combo.open_on(&choices, "Beta");
        assert!(combo.open);
        assert_eq!(combo.cursor, 1);
        let matches = combo.matches(&choices);
        // Down walks to the end and stops there; Up walks back.
        assert_eq!(combo.key(&key("down", None), &matches), ComboKey::None);
        assert_eq!(combo.cursor, 2);
        assert_eq!(combo.key(&key("down", None), &matches), ComboKey::None);
        assert_eq!(combo.cursor, 2);
        let matches = combo.matches(&choices);
        assert_eq!(
            combo.key(&key("enter", None), &matches),
            ComboKey::Picked("Gamma".to_owned())
        );
        assert!(!combo.open);
        // Typing filters by label, case-insensitively, and resets the cursor.
        combo.open_on(&choices, "Gamma");
        let matches = combo.matches(&choices);
        assert_eq!(combo.key(&key("b", Some("b")), &matches), ComboKey::None);
        let matches = combo.matches(&choices);
        assert_eq!(
            matches
                .iter()
                .map(|choice| choice.value.as_str())
                .collect::<Vec<_>>(),
            ["Beta"]
        );
        assert_eq!(combo.cursor, 0);
        assert_eq!(
            combo.key(&key("enter", None), &matches),
            ComboKey::Picked("Beta".to_owned())
        );
        // Escape closes without choosing; an empty match list cannot choose.
        combo.open_on(&choices, "Alpha");
        let matches = combo.matches(&choices);
        assert_eq!(combo.key(&key("escape", None), &matches), ComboKey::Closed);
        assert!(!combo.open);
        combo.open_on(&choices, "Alpha");
        let matches = combo.matches(&choices);
        for character in ["z", "z"] {
            assert_eq!(
                combo.key(&key(character, Some(character)), &matches),
                ComboKey::None
            );
        }
        let matches = combo.matches(&choices);
        assert!(matches.is_empty());
        assert_eq!(combo.key(&key("enter", None), &matches), ComboKey::None);
        assert!(combo.open);
    }
}
