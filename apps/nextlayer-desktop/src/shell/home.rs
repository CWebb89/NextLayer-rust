// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Home screen: what the window shows before a plate is worth looking at (D144).
//!
//! Qt's `HomeView` (`HomeView.qml`) is an overlay over the plate — the viewport and the sidebar
//! are still underneath, so leaving Home is a mode change and nothing has to be rebuilt. Its
//! sections are a pitch, **Start** (New project, Open project, Open model), **Recently opened**
//! with a "Clear all" and an empty state, and a summary of the machine.
//!
//! What is here and what is not is deliberate: the recents list is real (it is written when a file
//! opens, `crate::recents`), and the machine summary is not drawn because the sidebar above the
//! plate already carries it.

use super::*;

impl Shell {
    /// Shows the Home screen; the plate stays behind it, as Qt's overlay does.
    pub fn open_home(&mut self, cx: &mut Context<Self>) {
        self.home_open = true;
        cx.notify();
    }

    /// Leaves Home for the plate. The mode it lands in is the one it left.
    pub fn close_home(&mut self, cx: &mut Context<Self>) {
        if !self.home_open {
            return;
        }
        self.home_open = false;
        cx.notify();
    }

    /// Whether the Home screen is up, for the control channel and the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn home_is_open(&self) -> bool {
        self.home_open
    }

    /// The screen: Qt's `HomeView`, over everything under the header.
    pub(super) fn home_screen(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        if !self.home_open {
            return div().into_any_element();
        }

        let heading = |text: &'static str| {
            div()
                .text_size(px(TypeScale::CAPTION))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(palette.text_dim))
                .child(text)
        };
        let card = |id: &'static str,
                    icon: &'static str,
                    title: &'static str,
                    subtitle: &'static str,
                    primary: bool| {
            div()
                .id(id)
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .px(px(14.0))
                .py(px(12.0))
                .rounded(px(Metrics::RADIUS_MEDIUM))
                .bg(rgb(if primary {
                    palette.surface_high
                } else {
                    palette.surface_container
                }))
                .border_1()
                .border_color(rgb(if primary {
                    palette.edge_strong
                } else {
                    palette.edge
                }))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(palette.surface_high)))
                .child(icons::icon(icon, 22.0, palette.primary))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(TypeScale::SMALL))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(rgb(palette.text))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.text_dim))
                                .child(subtitle),
                        ),
                )
        };

        let mut recents = div()
            .id("home-recents")
            .flex()
            .flex_col()
            .gap(px(2.0))
            .max_h(px(280.0))
            .overflow_y_scroll();
        if self.recents.is_empty() {
            recents = recents.child(
                div()
                    .flex_none()
                    .py(px(18.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .rounded(px(Metrics::RADIUS_MEDIUM))
                    .border_1()
                    .border_color(rgb(palette.edge))
                    .child(
                        div()
                            .text_size(px(TypeScale::SMALL))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(palette.text_dim))
                            .child("Nothing opened yet"),
                    )
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child("A model opens on the plate; a project restores the plate it was saved with."),
                    ),
            );
        }
        for path in self.recents.paths() {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let shown = path.display().to_string();
            let open = path.clone();
            recents = recents.child(
                div()
                    .id(format!("home-recent-{shown}"))
                    .flex_none()
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(10.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.surface_high)))
                    .child(icons::icon("deployed_code", 18.0, palette.text_dim))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text))
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child(shown),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        // Opening from Home lands on the plate, which is where the file appears.
                        this.home_open = false;
                        let _ = this.open_path(open.clone(), cx);
                        cx.notify();
                    })),
            );
        }

        div()
            .absolute()
            .top(px(Metrics::HEADER_HEIGHT))
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .flex()
            .flex_col()
            .items_center()
            .bg(rgb(palette.background))
            .child(
                div()
                    .id("home-page")
                    .w(px(720.0))
                    .max_w(relative(0.92))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(px(Metrics::SPACING * 2.0))
                    .pt(px(Metrics::SPACING * 3.0))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(TypeScale::HEADING))
                                    .text_color(rgb(palette.text))
                                    .child("NextLayer"),
                            )
                            .child(
                                div()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text_dim))
                                    .child("A slicer for the plate in front of you — nothing here is uploaded."),
                            ),
                    )
                    .child(heading("Start"))
                    .child(
                        div()
                            .id("home-new")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.execute(Command::PlateClear, cx);
                                this.home_open = false;
                                cx.notify();
                            }))
                            .child(card(
                                "home-new",
                                "add_box",
                                "New project",
                                "Start with an empty plate",
                                true,
                            )),
                    )
                    .child(
                        div()
                            .id("home-open")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.open_file_dialog(window, cx);
                            }))
                            .child(card(
                                "home-open",
                                "folder_open",
                                "Open a model or project",
                                "An STL, 3MF, OBJ, STEP or a saved .nextproj",
                                false,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(Metrics::SPACING))
                            .child(div().flex_1().child(heading("Recently opened")))
                            .child(
                                div()
                                    .id("home-clear")
                                    .px(px(8.0))
                                    .h(px(Metrics::ROW_HEIGHT))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(if self.recents.is_empty() {
                                        palette.text_muted
                                    } else {
                                        palette.text_dim
                                    }))
                                    .when(!self.recents.is_empty(), |button| {
                                        button
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(palette.surface_high)))
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, _window, cx| {
                                                    this.recents.clear();
                                                    let _ = this.recents.save();
                                                    cx.notify();
                                                },
                                            ))
                                    })
                                    .child("Clear all"),
                            ),
                    )
                    .child(recents)
                    .child(
                        div()
                            .flex_none()
                            .pb(px(Metrics::PANEL_PADDING))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child(format!(
                                "version {} · AGPL-3.0",
                                env!("CARGO_PKG_VERSION")
                            )),
                    ),
            )
            .into_any_element()
    }
}
