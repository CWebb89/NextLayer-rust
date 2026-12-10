// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Preferences and About cards, both opened from the File menu.

use super::*;

impl Shell {
    /// Qt's `PreferencesDialog`, with the settings this application actually has.
    ///
    /// The reference's card is four groups: Viewport, Behaviour, Units, and Presets from another
    /// slicer. Two of those have something real behind them here - the theme, which this
    /// application has seven of, and the status message's seconds, which is the toast's own
    /// interval (`main.qml:1035`). The rest are not drawn: a switch that toggles nothing is the
    /// thing the rail's cleanup was about (D181). What is missing is listed in `docs/STATE.md`.
    pub(super) fn preferences_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        if !self.preferences_open {
            return div().into_any_element();
        }
        let scheme = Theme::current(cx).scheme;
        let seconds = crate::theme::status_seconds();
        let on_left = self.panel_on_left;
        let mut sheet = div()
            .w(px(520.0))
            .max_w(relative(0.92))
            .flex()
            .flex_col()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge_strong))
            .child(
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
                            .child("Preferences"),
                    )
                    .child(
                        div()
                            .id("preferences-close")
                            .w(px(Metrics::CONTROL_HEIGHT))
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.surface_high)))
                            .child(icons::icon("close", 18.0, palette.text_dim))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.preferences_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(Metrics::SPACING * 2.0))
                    .p(px(Metrics::PANEL_PADDING))
                    .child(Self::group_label("Appearance", &palette))
                    .child({
                        let mut list = div().flex().flex_col().gap(px(2.0));
                        for entry in crate::theme::Scheme::ALL {
                            let current = entry == scheme;
                            list = list.child(
                                div()
                                    .id(format!("preference-theme-{}", entry.slug()))
                                    .h(px(Metrics::ROW_HEIGHT))
                                    .px(px(Metrics::SPACING))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(Metrics::SPACING))
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(palette.surface_high)))
                                    .child(
                                        div()
                                            .w(px(16.0))
                                            .text_size(px(TypeScale::CAPTION))
                                            .text_color(rgb(if current {
                                                palette.primary
                                            } else {
                                                palette.text_muted
                                            }))
                                            .child(if current { "\u{2713}" } else { " " }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(px(TypeScale::CAPTION))
                                            .text_color(rgb(if current {
                                                palette.text
                                            } else {
                                                palette.text_dim
                                            }))
                                            .child(entry.label()),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, cx| {
                                            this.use_scheme(entry, cx);
                                        },
                                    )),
                            );
                        }
                        list
                    })
                    .child(Self::group_label("Layout", &palette))
                    // Qt's own row for this (`PreferencesDialog.qml`: "Settings panel
                    // on the left", "Off docks it on the right"): one switch, and the panel can
                    // also be dragged by its inner edge (D185).
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(Metrics::SPACING))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text))
                                    .child("Settings panel on the left"),
                            )
                            .child(
                                div()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text_muted))
                                    .child(if on_left {
                                        "off docks it on the right"
                                    } else {
                                        "on docks it on the left"
                                    }),
                            )
                            .child(
                                div()
                                    .id("preference-panel-side")
                                    .h(px(Metrics::CONTROL_HEIGHT))
                                    .px(px(Metrics::CONTROL_PADDING_X))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .border_1()
                                    .border_color(rgb(if on_left {
                                        palette.primary
                                    } else {
                                        palette.edge_strong
                                    }))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(if on_left {
                                        palette.primary
                                    } else {
                                        palette.text
                                    }))
                                    .cursor_pointer()
                                    .child(if on_left { "On" } else { "Off" })
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, cx| {
                                            this.set_panel_on_left(!on_left, cx);
                                        },
                                    )),
                            ),
                    )
                    .child(Self::group_label("Behaviour", &palette))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(Metrics::SPACING))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(Metrics::SPACING))
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(px(TypeScale::CAPTION))
                                            .text_color(rgb(palette.text))
                                            .child("Status message"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(TypeScale::CAPTION))
                                            .text_color(rgb(palette.text_dim))
                                            .child(format!("{seconds:.0} s")),
                                    ),
                            )
                            .child({
                                let mut row = div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(Metrics::SPACING));
                                for value in [2.0, 4.0, 6.0, 8.0, 12.0] {
                                    let current = (seconds - value).abs() < 0.5;
                                    row = row.child(
                                        div()
                                            .id(format!("preference-status-{}", value as i64))
                                            .h(px(Metrics::CONTROL_HEIGHT))
                                            .px(px(Metrics::CONTROL_PADDING_X))
                                            .flex()
                                            .items_center()
                                            .rounded(px(Metrics::RADIUS_SMALL))
                                            .border_1()
                                            .border_color(rgb(if current {
                                                palette.primary
                                            } else {
                                                palette.edge_strong
                                            }))
                                            .bg(rgb(palette.surface_container))
                                            .text_size(px(TypeScale::CAPTION))
                                            .text_color(rgb(if current {
                                                palette.primary
                                            } else {
                                                palette.text
                                            }))
                                            .cursor_pointer()
                                            .child(format!("{value:.0} s"))
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, _window, cx| {
                                                    crate::theme::set_status_seconds(value);
                                                    this.say(
                                                        format!(
                                                            "the status message stays {value:.0} s"
                                                        ),
                                                        cx,
                                                    );
                                                },
                                            )),
                                    );
                                }
                                row
                            })
                            .child(
                                div()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text_muted))
                                    .child(
                                        "How long the sentence in the viewport's corner stays,                                          after the action that said it.",
                                    ),
                            ),
                    ),
            );
        sheet = sheet.child(
            div()
                .flex_none()
                .px(px(Metrics::PANEL_PADDING))
                .py(px(Metrics::SPACING * 1.5))
                .border_t_1()
                .border_color(rgb(palette.edge))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child(format!("Saved in {}", crate::theme::config_display())),
        );
        sheet.into_any_element()
    }

    /// About NextLayer: what this is, which engine plans its paths, and which page engine is in
    /// the build. Every line here is a fact the window already knows.
    pub(super) fn about_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        if !self.about_open {
            return div().into_any_element();
        }
        let rows: [(&str, String); 6] = [
            ("Version", env!("CARGO_PKG_VERSION").to_owned()),
            ("Engine", crate::about::engine()),
            ("Printer's page", crate::about::page_engine().to_owned()),
            ("Theme", Theme::current(cx).scheme.label().to_owned()),
            ("Licence", "AGPL-3.0-or-later".to_owned()),
            ("Built", crate::about::build_profile().to_owned()),
        ];
        let mut rows_element = div().flex().flex_col().gap(px(4.0));
        for (label, value) in rows {
            rows_element = rows_element.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .w(px(140.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(label.to_owned()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text))
                            .child(value),
                    ),
            );
        }
        div()
            .w(px(520.0))
            .max_w(relative(0.92))
            .flex()
            .flex_col()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge_strong))
            .child(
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
                        gpui::img(crate::brand::mark(&palette))
                            .object_fit(gpui::ObjectFit::Contain)
                            .w(px(24.0))
                            .h(px(24.0)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text))
                            .child("NextLayer"),
                    )
                    .child(
                        div()
                            .id("about-close")
                            .w(px(Metrics::CONTROL_HEIGHT))
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.surface_high)))
                            .child(icons::icon("close", 18.0, palette.text_dim))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.about_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(Metrics::SPACING * 2.0))
                    .p(px(Metrics::PANEL_PADDING))
                    .child(rows_element)
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child(
                                "A slicer for this machine's own engine: HFW plans the paths,                                  and this window is the plate, the legends and the printer.",
                            ),
                    ),
            )
            .into_any_element()
    }

    fn group_label(text: &str, palette: &crate::theme::Palette) -> impl IntoElement {
        div()
            .text_size(px(TypeScale::CAPTION))
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(rgb(palette.text_dim))
            .child(text.to_owned())
    }
}
