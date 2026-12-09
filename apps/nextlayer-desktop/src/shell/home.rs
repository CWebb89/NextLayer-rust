// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Home screen: what the window shows when nobody is slicing (D144, D145).
//!
//! Qt's HomeView is an overlay over the plate — the viewport and the sidebar are still underneath,
//! so leaving Home is a mode change and nothing is rebuilt. Its column is the pitch
//! (HomeIntro.qml), **Start** with its action cards, **Recently opened** with Clear all and a row
//! per file (name, project-or-model and path, and when it was opened), **This machine**, and the
//! version line.
//!
//! Qt draws its wide two-column form only when it has hero artwork to put beside the pitch
//! (wide: width >= 1240 && root.heroSource !== ""). This application has no such artwork, so it
//! draws Qt's *narrow* column — the same sections in the same order, 720 px wide, centred — which
//! is the layout the reference itself falls back to.

use super::*;

/// The widest the page grows: Qt's min(width - pageMargin * 2, 720).
const PAGE_WIDTH: f32 = 720.0;

/// What the pitch says. Qt's own three promises, and a paragraph of this application's own: the
/// claims have to be true of *this* program, not of the one beside it.
const EYEBROW: &str = "LOCAL SLICING, END TO END";
const HEADLINE: &str = "Slice on your own machine.";
const PROMISES: [&str; 3] = ["No account", "No telemetry", "G-code on your disk"];
const BODY: &str = "This interface, the slicing engine behind it, and every toolpath calculated here. Your models, your settings and your G-code stay on this disk, in a format another slicer can read.";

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

    /// A section heading: the word, then a hairline to the end of the column, as Qt's SectionTitle
    /// draws it.
    fn section_title(text: &'static str, palette: crate::theme::Palette) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(Metrics::SPACING))
            .child(
                div()
                    .flex_none()
                    .text_size(px(TypeScale::CAPTION))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(palette.text_dim))
                    .child(text),
            )
            .child(div().flex_1().h(px(1.0)).bg(rgb(palette.edge)))
    }
}

/// The pitch's keyword and the row's own colours, so the screen reads in one tone.
fn chip(text: &str, palette: crate::theme::Palette) -> impl IntoElement {
    div()
        .flex_none()
        .h(px(26.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .rounded(px(13.0))
        .border_1()
        .border_color(rgb(palette.edge_strong))
        .text_size(px(TypeScale::CAPTION))
        .text_color(rgb(palette.text_dim))
        .child(text.to_string())
}

impl Shell {
    /// The screen: Qt's HomeView, over everything under the header.
    pub(super) fn home_screen(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        if !self.home_open {
            return div().into_any_element();
        }
        let slice = self.slice.read(cx);
        let machine = slice.machine_name().to_owned();
        let process = slice.process_name().to_owned();
        let filament = slice.filament_name().to_owned();
        let printers = slice.preset_names_for(PresetKind::Machine).len();
        let processes = slice.preset_names_for(PresetKind::Process).len();
        let filaments = slice.preset_names_for(PresetKind::Filament).len();
        let now = crate::recents::now();

        // An action card: icon in its own well, title and subtitle, chevron. Qt's ActionCard.
        let action_card =
            |icon: &'static str, title: &'static str, subtitle: &'static str, accent: bool| {
                div()
                    .flex_none()
                    .h(px(70.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(12.0))
                    .rounded(px(Metrics::RADIUS_MEDIUM))
                    .bg(rgb(palette.surface_container))
                    .border_1()
                    .border_color(rgb(if accent {
                        palette.edge_strong
                    } else {
                        palette.edge
                    }))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.surface_high)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(44.0))
                            .h(px(44.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .bg(rgb(palette.surface_high))
                            .child(icons::icon(icon, 22.0, palette.text_dim)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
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
                    .child(icons::icon("chevron_right", 18.0, palette.text_muted))
            };

        // The pitch. Qt's HomeIntro: eyebrow in the accent, headline in the display size, body at
        // the small size, then the promises as chips.
        let intro = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(Metrics::SPACING * 2.0))
            .child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.primary))
                    .child(EYEBROW.to_string()),
            )
            .child(
                div()
                    .text_size(px(38.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(palette.text))
                    .child(HEADLINE.to_string()),
            )
            .child(
                div()
                    .w_full()
                    .text_size(px(TypeScale::SMALL))
                    .text_color(rgb(palette.text_dim))
                    .child(BODY.to_string()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(Metrics::SPACING))
                    .children(PROMISES.iter().map(|promise| chip(promise, palette))),
            );

        // Recently opened: Qt's rows are two lines — the name with its stamp at the right, then
        // "model · /path" — inside one pressable row.
        let mut rows = div().flex().flex_col().gap(px(2.0)).max_h(px(300.0));
        for entry in self.recents.entries() {
            let name = entry.name();
            let kind = entry.kind();
            let shown = entry.path.display().to_string();
            let stamp = crate::recents::stamp(entry.at, now);
            let open = entry.path.clone();
            rows = rows.child(
                div()
                    .id(format!("home-recent-{shown}"))
                    .flex_none()
                    .px(px(10.0))
                    .py(px(6.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.surface_high)))
                    .child(icons::icon("deployed_code", 18.0, palette.text_dim))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(TypeScale::SMALL))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(palette.text))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text_muted))
                                    .child(format!("{kind} · {shown}")),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child(stamp),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        // Opening from Home lands on the plate, which is where the file appears.
                        this.home_open = false;
                        let _ = this.open_path(open.clone(), cx);
                        cx.notify();
                    })),
            );
        }
        if self.recents.is_empty() {
            rows = rows.child(
                div()
                    .flex_none()
                    .mt(px(Metrics::SPACING))
                    .py(px(20.0))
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
                            .child("A project is one file on your disk. Nothing here is uploaded."),
                    ),
            );
        }

        // This machine: three rows, a rule, then what the library holds.
        let mut machine_rows = div().flex().flex_col().gap(px(Metrics::SPACING));
        for (role, value) in [
            ("Printer", machine.as_str()),
            ("Process", process.as_str()),
            ("Filament", filament.as_str()),
        ] {
            let resolved = !value.is_empty();
            machine_rows = machine_rows.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING * 2.0))
                    .child(
                        div()
                            .flex_none()
                            .w(px(90.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child(role),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(if resolved {
                                palette.text
                            } else {
                                palette.text_muted
                            }))
                            .child(if resolved {
                                value.to_string()
                            } else {
                                "not resolved yet".to_string()
                            }),
                    ),
            );
        }
        let available = format!(
            "{printers} printers · {processes} processes · {filaments} filaments available, from the engine's bundle and your own presets"
        );
        machine_rows = machine_rows
            .child(div().h(px(1.0)).w_full().bg(rgb(palette.edge)))
            .child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(available),
            );

        let page = div()
            .id("home-page")
            .w(px(PAGE_WIDTH))
            .max_w(relative(0.92))
            .h_full()
            .flex()
            .flex_col()
            .gap(px(Metrics::SPACING * 2.0))
            .pt(px(28.0))
            .pb(px(Metrics::PANEL_PADDING))
            .overflow_y_scroll()
            .track_scroll(&self.home_scroll)
            .child(intro)
            .child(Self::section_title("Start", palette))
            .child(
                div()
                    .id("home-new")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.execute(Command::PlateClear, cx);
                        this.home_open = false;
                        cx.notify();
                    }))
                    .child(action_card(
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
                    .child(action_card(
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
                    .child(
                        div()
                            .flex_1()
                            .child(Self::section_title("Recently opened", palette)),
                    )
                    .child(
                        div()
                            .id("home-clear")
                            .px(px(10.0))
                            .h(px(28.0))
                            .flex()
                            .items_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .border_1()
                            .border_color(rgb(palette.edge_strong))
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
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.recents.clear();
                                        let _ = this.recents.save();
                                        cx.notify();
                                    }))
                            })
                            .child("Clear all"),
                    ),
            )
            .child(rows)
            .child(Self::section_title("This machine", palette))
            .child(
                div()
                    .flex_none()
                    .p(px(Metrics::SPACING * 2.0))
                    .rounded(px(Metrics::RADIUS_MEDIUM))
                    .bg(rgb(palette.surface_container))
                    .border_1()
                    .border_color(rgb(palette.edge))
                    .child(machine_rows),
            )
            .child(div().h(px(1.0)).w_full().bg(rgb(palette.edge)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(Metrics::SPACING))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(format!("version {}", env!("CARGO_PKG_VERSION")))
                    .child("·")
                    .child("AGPL-3.0 · slicing engine HFW"),
            );

        // The page is one centred column, as Qt's narrow form is.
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
            .child(page)
            .into_any_element()
    }
}
