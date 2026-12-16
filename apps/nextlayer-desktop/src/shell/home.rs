// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Home screen: what the window shows when nobody is slicing (D144, D145).
//!
//! Qt's HomeView is an overlay over the plate — the viewport and the sidebar are still underneath,
//! so leaving Home is a mode change and nothing is rebuilt. Its column is the pitch
//! (HomeIntro.qml), **Start** with its action cards, **Recently opened** with Clear all and a row
//! per file (a folder/part icon, the name, its project-or-model line, when it was opened, and a
//! close button under the pointer), **This machine**, and the version line. Qt's recent rows have
//! no thumbnail; D222 verified that and matched the row tokens.
//!
//! Qt draws its wide two-column form when it has hero artwork beside the pitch (wide: width >=
//! 1240 && root.heroSource !== ""). This application has that artwork, so it draws the wide form:
//! the action column at 70 px in, a 35 px gutter, then the aside card (D145).

use gpui::StyledImage;

use super::*;

/// The widest the page grows: Qt's min(width - pageMargin * 2, 720).
/// Two columns need room for a readable pitch beside a plate of actions. Qt computes its left
/// column from the window width; this draws the wide form at a fixed 570 px, which is what the
/// reference frame measured at 1902 px wide.
const LEFT_WIDTH: f32 = 570.0;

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
        // Home and Device are both screens over the plate; one replaces the other.
        self.close_device(cx);
        self.close_popups(cx);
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
            .child(
                div()
                    .flex_1()
                    .h(px(1.0))
                    .bg(crate::controls::separator(palette)),
            )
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
                    .h(px(72.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(12.0))
                    .rounded(px(Metrics::RADIUS_MEDIUM))
                    .bg(rgb(palette.surface_container))
                    .border_1()
                    .border_color(if accent {
                        crate::controls::alpha(palette.primary, 0.35)
                    } else {
                        rgb(palette.edge)
                    })
                    .group("action-card")
                    .cursor_pointer()
                    .hover(move |style| {
                        style
                            .bg(rgb(palette.surface_high))
                            .border_color(crate::controls::alpha(palette.primary, 0.75))
                    })
                    // Qt's ActionCard: the glyph tile takes the accent wash and accent glyph
                    // when the card is the accent one *or* under the pointer.
                    .child(
                        div()
                            .flex_none()
                            .w(px(46.0))
                            .h(px(46.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .bg(if accent {
                                crate::controls::alpha(palette.primary, 0.16)
                            } else {
                                rgb(palette.surface_high)
                            })
                            .when(!accent, |well| {
                                well.group_hover("action-card", move |style| {
                                    style.bg(crate::controls::alpha(palette.primary, 0.16))
                                })
                            })
                            .child(
                                icons::icon(
                                    icon,
                                    22.0,
                                    if accent {
                                        palette.primary
                                    } else {
                                        palette.text_tertiary
                                    },
                                )
                                .when(!accent, |glyph| {
                                    glyph.group_hover("action-card", move |style| {
                                        style.text_color(rgb(palette.primary))
                                    })
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(TypeScale::BODY))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(palette.text))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text_muted))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        icons::icon("chevron_right", 18.0, palette.text_muted)
                            .group_hover("action-card", move |style| {
                                style.text_color(rgb(palette.primary))
                            }),
                    )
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

        // Recently opened: Qt's row is 46 px tall with a folder/part glyph, the name and its
        // second line, the stamp, and a close button that appears under the pointer
        // (HomeView.qml:233-324). Qt draws no thumbnail in this row.
        let mut rows = div().flex().flex_col().gap(px(2.0)).max_h(px(300.0));
        for entry in self.recents.entries() {
            let name = entry.name();
            let subtitle = entry.subtitle();
            let icon_name = entry.icon();
            let shown = entry.path.display().to_string();
            let stamp = crate::recents::stamp(entry.at, now);
            let open = entry.path.clone();
            let forget = entry.path.clone();
            rows = rows.child(
                div()
                    .id(format!("home-recent-{shown}"))
                    .group("home-recent-row")
                    .flex_none()
                    .h(px(Metrics::ROW_HEIGHT + 6.0))
                    .pl(px(6.0))
                    .pr(px(4.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(palette.surface_high)))
                    .child(
                        icons::icon(icon_name, 18.0, palette.text_tertiary)
                            .group_hover("home-recent-row", move |style| {
                                style.text_color(rgb(palette.primary))
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(TypeScale::BODY))
                                    .line_height(px(22.0))
                                    .text_color(rgb(palette.text_dim))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .group_hover("home-recent-row", move |style| {
                                        style.text_color(rgb(palette.text))
                                    })
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(px(TypeScale::SMALL))
                                    .line_height(px(19.0))
                                    .text_color(rgb(palette.text_muted))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(TypeScale::SMALL))
                            .line_height(px(19.0))
                            .text_color(rgb(palette.text_muted))
                            .child(stamp),
                    )
                    .child(
                        div()
                            .flex_none()
                            .opacity(0.0)
                            .group_hover("home-recent-row", |style| style.opacity(1.0))
                            .child(
                                crate::controls::tool_button(
                                    gpui::SharedString::from(format!("home-recent-forget-{shown}")),
                                    "close",
                                    Metrics::CONTROL_HEIGHT,
                                    18.0,
                                    false,
                                    false,
                                    true,
                                    palette,
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _window, cx| {
                                        cx.stop_propagation();
                                        this.recents.forget(&forget);
                                        let _ = this.recents.save();
                                        cx.notify();
                                    },
                                )),
                            ),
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
            .child(
                div()
                    .h(px(1.0))
                    .w_full()
                    .bg(crate::controls::separator(palette)),
            )
            .child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(available),
            );

        let left_list = div()
            .id("home-left")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(Metrics::SPACING * 2.0))
            .overflow_y_scroll()
            .track_scroll(&self.home_scroll)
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
                    .id("home-open-project")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_file_dialog(window, cx);
                    }))
                    .child(action_card(
                        "content_copy",
                        "Open project",
                        "Resume a saved .nextproj",
                        false,
                    )),
            )
            .child(
                div()
                    .id("home-open")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_file_dialog(window, cx);
                    }))
                    .child(action_card(
                        "deployed_code",
                        "Open model",
                        "Add an STL, 3MF, OBJ or STEP to the plate",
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
                        // Qt's `Button`: the same 38 px outline as every other action, disabled
                        // with nothing in the list.
                        crate::controls::action_button(
                            "home-clear",
                            "Clear all",
                            false,
                            !self.recents.is_empty(),
                            palette,
                        )
                        .when(!self.recents.is_empty(), |button| {
                            button.cursor_pointer().on_click(cx.listener(
                                |this, _: &ClickEvent, _window, cx| {
                                    this.recents.clear();
                                    let _ = this.recents.save();
                                    cx.notify();
                                },
                            ))
                        }),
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
        let left = div()
            .relative()
            .flex_none()
            .w(px(LEFT_WIDTH))
            .h_full()
            .child(left_list)
            .child(crate::controls::scrollbar(
                "home-scroll",
                &self.home_scroll,
                palette,
            ));

        // A product card in "The rest of the stack": icon and name, a paragraph, and the tags.
        let stack_card = |icon: &'static str,
                          name: &'static str,
                          blurb: &'static str,
                          tags: [&'static str; 3]| {
            div()
                .flex_1()
                .min_w(px(0.0))
                .p(px(Metrics::PANEL_PADDING))
                .flex()
                .flex_col()
                .gap(px(Metrics::SPACING))
                .rounded(px(Metrics::RADIUS_MEDIUM))
                .bg(rgb(palette.surface_container))
                .border_1()
                .border_color(rgb(palette.edge))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(Metrics::SPACING))
                        .child(icons::icon(icon, 18.0, palette.text_dim))
                        .child(
                            div()
                                .text_size(px(TypeScale::SMALL))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(rgb(palette.text))
                                .child(name),
                        ),
                )
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_dim))
                        .child(blurb),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(Metrics::SPACING))
                        .children(tags.into_iter().map(|tag| chip(tag, palette))),
                )
        };

        // The aside: the artwork, the pitch and the stack, framed as one card. Qt draws it only in
        // its wide form, which is the form this always draws — the artwork exists, so the narrow
        // fallback its QML keeps is not needed here.
        let aside_list = div()
            .id("home-aside")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(Metrics::SPACING * 2.0))
            .p(px(Metrics::PANEL_PADDING))
            .overflow_y_scroll()
            .track_scroll(&self.home_aside_scroll)
            .child(
                div()
                    .flex_none()
                    .h(px(320.0))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        gpui::img(hero_artwork())
                            .object_fit(gpui::ObjectFit::Contain)
                            .w_full()
                            .h_full(),
                    ),
            )
            .child(intro)
            .child(div().h(px(1.0)).w_full().bg(crate::controls::separator(palette)))
            .child(Self::section_title("The rest of the stack", palette))
            .child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_dim))
                    .child("HFW plans the paths. layer runs the machine and watches it, and the two share one data file format: the G-code."),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(Metrics::SPACING * 2.0))
                    .child(
                        div()
                            .id("stack-hfw")
                            .flex_1()
                            .min_w(px(0.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|_this, _: &ClickEvent, _window, cx| {
                                cx.open_url("https://github.com/CWebb89/HFW");
                            }))
                            .child(stack_card(
                                "memory",
                                "HFW",
                                "The slicing engine: it plans every path, decides every bead, and writes the G-code.",
                                ["Rust", "engine", "G-code"],
                            )),
                    )
                    .child(
                        div()
                            .id("stack-layer")
                            .flex_1()
                            .min_w(px(0.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|_this, _: &ClickEvent, _window, cx| {
                                cx.open_url("https://github.com/CWebb89/layer");
                            }))
                            .child(stack_card(
                                "monitor_heart",
                                "layer",
                                "A Moonraker control surface: the printer's dashboard, files and console in one window.",
                                ["Moonraker", "Klipper", "live"],
                            )),
                    ),
            );
        let aside = div()
            .relative()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .overflow_hidden()
            .child(aside_list)
            .child(crate::controls::scrollbar(
                "home-aside-scroll",
                &self.home_aside_scroll,
                palette,
            ));

        // Two columns, as Qt's wide form: the plate of actions on the left, the pitch framed on
        // the right.
        div()
            .absolute()
            .top(px(Metrics::HEADER_HEIGHT))
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .flex()
            .flex_row()
            .gap(px(35.0))
            .p(px(70.0))
            .bg(rgb(palette.background))
            .child(left)
            .child(aside)
            .into_any_element()
    }
}

/// The printer artwork, from the reference's brand directory: a transparent PNG, so the card's own
/// colour shows through and the drawing reads as part of the card rather than as a picture in a
/// frame (Qt's HomeView:19-21, heroSource).
fn hero_artwork() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/brand/next-layer-printer.png")
}
