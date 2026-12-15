// SPDX-License-Identifier: AGPL-3.0-or-later
//! The machine catalogue: every machine the store knows, in one list (D143).
//!
//! Qt's printer row carries a second button beside the gear — `grid_view`, hint "All machines
//! (the catalogue and your own)" — and it opens the printer step of its setup flow, which is the
//! catalogue: a browsable list of machines rather than a combo box of the handful that fit
//! (`SettingsPanel.qml:356-372`, `SetupFlow`).
//!
//! This is that list. The rows are the store's own machines, the one in force is ticked, a press
//! applies it, and the footer says which directory they came from — a catalogue that does not say
//! where its entries live is a list a person cannot extend.

use super::*;

impl Shell {
    /// Opens the catalogue, from the printer row's second icon or the control channel.
    pub fn open_catalogue(&mut self, cx: &mut Context<Self>) {
        self.catalogue_open = true;
        cx.notify();
    }

    /// Closes it. The machine that was in force when it closes is the one that was chosen.
    pub fn close_catalogue(&mut self, cx: &mut Context<Self>) {
        if !self.catalogue_open {
            return;
        }
        self.catalogue_open = false;
        cx.notify();
    }

    /// Whether the catalogue is up, for the control channel and the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn catalogue_is_open(&self) -> bool {
        self.catalogue_open
    }

    /// The card: Qt's catalogue, over the window and centred.
    pub(super) fn machine_catalogue(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        if !self.catalogue_open {
            return div().into_any_element();
        }
        let slice = self.slice.read(cx);
        let machines = slice.preset_names_for(PresetKind::Machine);
        let current = slice.preset_name(PresetKind::Machine).to_owned();
        let source = slice.library_source();
        let count = machines.len();

        let mut list = div()
            .id("catalogue-list")
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(2.0))
            .max_h(px(420.0))
            .overflow_y_scroll()
            .track_scroll(&self.catalogue_scroll);
        for name in machines {
            let picked = name == current;
            let hover = crate::controls::hover_fill(palette);
            list = list.child(
                div()
                    .id(format!("catalogue-{name}"))
                    .relative()
                    .h(px(Metrics::ROW_HEIGHT))
                    .flex_none()
                    .px(px(Metrics::SPACING))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .cursor_pointer()
                    .when(picked, |row| {
                        row.bg(crate::controls::selected_fill(palette))
                    })
                    .when(!picked, |row| row.hover(move |style| style.bg(hover)))
                    .when(picked, |row| {
                        row.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(4.0))
                                .bottom(px(4.0))
                                .w(px(3.0))
                                .rounded(px(1.5))
                                .bg(rgb(palette.primary)),
                        )
                    })
                    .child(
                        div()
                            .flex_none()
                            .w(px(16.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.primary))
                            .child(if picked { "✓" } else { "" }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(if picked {
                                palette.primary
                            } else {
                                palette.text
                            }))
                            .child(name.clone()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.slice.update(cx, |slice, cx| {
                            slice.choose_preset(PresetKind::Machine, &name, cx);
                        });
                        this.catalogue_open = false;
                        cx.notify();
                    })),
            );
        }

        div()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000080))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if event.keystroke.key.as_str() == "escape" {
                    this.close_catalogue(cx);
                }
            }))
            .child(
                div()
                    .w(px(520.0))
                    .max_w(relative(0.9))
                    .flex()
                    .flex_col()
                    .gap(px(Metrics::SPACING))
                    .p(px(Metrics::PANEL_PADDING))
                    .rounded(px(Metrics::RADIUS_MEDIUM))
                    .bg(rgb(palette.surface_low))
                    .border_1()
                    .border_color(rgb(palette.edge))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(Metrics::SPACING))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(TypeScale::HEADING))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(palette.text))
                                    .child("Machines"),
                            )
                            .child(
                                crate::controls::tool_button(
                                    "catalogue-close",
                                    "close",
                                    Metrics::CONTROL_HEIGHT,
                                    18.0,
                                    false,
                                    false,
                                    true,
                                    palette,
                                )
                                .on_click(cx.listener(
                                    |this, _: &ClickEvent, _window, cx| {
                                        this.close_catalogue(cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(if count == 1 {
                                "1 machine".to_string()
                            } else {
                                format!("{count} machines")
                            }),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_none()
                            .max_h(px(420.0))
                            .child(list)
                            .child(crate::controls::scrollbar(
                                "catalogue-scroll",
                                &self.catalogue_scroll,
                                palette,
                            )),
                    )
                    .child(
                        div()
                            .pt(px(Metrics::SPACING))
                            .border_t_1()
                            .border_color(crate::controls::separator(palette))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child(match source {
                                Some(root) => format!("from {root}"),
                                None => "no preset library could be read".to_string(),
                            }),
                    ),
            )
            .into_any_element()
    }
}
