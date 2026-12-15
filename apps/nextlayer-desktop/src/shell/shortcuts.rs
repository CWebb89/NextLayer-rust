// SPDX-License-Identifier: AGPL-3.0-or-later
//! The shortcuts window: what the keyboard does, drawn from the table that does it.
//!
//! Qt's `ShortcutMapDialog` is a modal list built from the same `shortcutList` its key handling
//! reads, so the help cannot describe a key the application does not have. This is that, with
//! one table (`crate::keymap::SHORTCUTS`) behind both.

use super::*;

impl Shell {
    /// The window `?` (or `F1`) opens, or an empty element while it is shut.
    pub(super) fn shortcuts_window(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        if !self.shortcuts_open {
            return div().into_any_element();
        }
        let mut panel = div()
            .w(px(520.0))
            .max_w(relative(0.9))
            // A definite height, so the list is what scrolls inside it: with a content-sized
            // panel the last row was clipped by the panel's own `overflow_hidden` and no
            // scroll could reach it (D211).
            .h(px(900.0))
            .max_h(relative(0.96))
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge_strong));
        panel = panel.child(
            div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(Metrics::SPACING))
                .px(px(Metrics::PANEL_PADDING))
                .h(px(Metrics::HEADER_HEIGHT))
                .border_b_1()
                .border_color(rgb(palette.edge))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(TypeScale::SMALL))
                        .text_color(rgb(palette.text))
                        .child(keymap::TITLE),
                )
                .child(
                    div()
                        .id("shortcuts-close")
                        .w(px(Metrics::CONTROL_HEIGHT))
                        .h(px(Metrics::CONTROL_HEIGHT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(Metrics::RADIUS_SMALL))
                        .cursor_pointer()
                        .hover(move |style| style.bg(crate::controls::hover_fill(palette)))
                        .child(icons::icon("close", 18.0, palette.text_dim))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.close_shortcuts(cx);
                        })),
                ),
        );

        // A compact table, because the whole point is to see every key at once: 24 px rows
        // against the sidebar's 38, so 31 shortcuts and six headings fit one window.
        let mut list = div()
            .id("shortcuts-list")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            // A window shorter than the table scrolls rather than hiding its last rows.
            .overflow_y_scroll()
            .track_scroll(&self.shortcuts_scroll)
            .px(px(Metrics::PANEL_PADDING))
            .pb(px(Metrics::PANEL_PADDING));
        let row = |keys: String, label: &'static str| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(Metrics::SPACING))
                .h(px(22.0))
                .child(
                    div()
                        .w(px(124.0))
                        .flex_none()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.primary))
                        .child(keys),
                )
                .child(
                    div()
                        .flex_1()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text))
                        .child(label),
                )
        };
        let heading = |title: &'static str| {
            div()
                .pt(px(6.0))
                .pb(px(2.0))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child(title)
        };
        for (title, entries) in keymap::groups() {
            list = list.child(heading(title));
            for shortcut in entries {
                list = list.child(row(keymap::display(shortcut.keys), shortcut.label));
            }
        }
        // The camera's gestures, under the heading the reference gives them (D108).
        list = list.child(heading("Camera"));
        for (gesture, label) in keymap::GESTURES {
            list = list.child(row((*gesture).to_owned(), label));
        }
        panel = panel.child(
            div()
                .relative()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .child(list)
                .child(crate::controls::scrollbar(
                    "shortcuts-scroll",
                    &self.shortcuts_scroll,
                    palette,
                )),
        );
        div()
            .absolute()
            .left(px(0.0))
            .top(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .flex()
            .items_center()
            .justify_center()
            // The window takes the keyboard while it is open: Escape closes it here rather
            // than bubbling to the viewport, where it would clear the selection instead.
            .track_focus(&self.shortcuts_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                let key = event.keystroke.key.as_str();
                let closes = key == "escape"
                    || key == "f1"
                    || key == "?"
                    || (key == "/" && event.keystroke.modifiers.shift);
                if closes {
                    this.close_shortcuts(cx);
                }
            }))
            .child(panel)
            .into_any_element()
    }

    /// Opens or shuts the shortcuts window, and gives it the keyboard when it opens.
    pub fn toggle_shortcuts(&mut self, cx: &mut Context<Self>) {
        if self.shortcuts_open {
            self.close_shortcuts(cx);
            return;
        }
        self.shortcuts_open = true;
        self.shortcuts_needs_focus = true;
        cx.notify();
    }

    /// Shuts it.
    pub fn close_shortcuts(&mut self, cx: &mut Context<Self>) {
        if !self.shortcuts_open {
            return;
        }
        self.shortcuts_open = false;
        // The window had the keyboard; it goes back to the viewport, or the next `?` would
        // arrive nowhere. `render` does it, because it is where a `Window` is in hand.
        self.shortcuts_needs_focus = false;
        self.shortcuts_release_focus = true;
        cx.notify();
    }

    /// Whether it is open, for the tests and the control channel.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn shortcuts_is_open(&self) -> bool {
        self.shortcuts_open
    }
}
