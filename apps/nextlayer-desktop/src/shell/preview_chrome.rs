// SPDX-License-Identifier: AGPL-3.0-or-later
//! What floats over the preview: the legend, the G-code window, the view buttons.

use super::*;

/// The views the corner card offers, in Qt's order: its `cameraBar` has these five and leaves
/// bottom, back and rear to the number keys (D94).
const CARD_VIEWS: [ViewPreset; 5] = [
    ViewPreset::Isometric,
    ViewPreset::Top,
    ViewPreset::Front,
    ViewPreset::Left,
    ViewPreset::Right,
];

/// Qt's `Metrics.rowHeight - Metrics.sm`: a 40 px row with a 6 px card inset.
const CAMERA_BUTTON: f32 = Metrics::ROW_HEIGHT - 6.0;

/// The card's row, in pixels: the five view buttons, the divider, then reset, fit and the
/// projection toggle.
const CARD_ROW: f32 = CAMERA_BUTTON * 8.0 + 1.0;

/// What the card adds around its row: `px(6)` either side, plus its one-pixel border.
const CARD_TRIM: f32 = 6.0 + 1.0;

/// A colour as the `0xRRGGBB` the interface paints with.
///
/// The legend's swatches come out of the renderer on the GPU's own 0..=1 scale, so one place
/// converts them: the role rows and the band rows must not round a colour differently.
fn swatch(colour: [f32; 3]) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    channel(colour[0]) << 16 | channel(colour[1]) << 8 | channel(colour[2])
}

/// The height the camera card occupies: its one row plus the trim above and below it.
const CARD_HEIGHT: f32 = CAMERA_BUTTON + 2.0 * CARD_TRIM;

/// How much of the viewport's bottom edge the moves slider owns while the preview is up.
///
/// Qt gives the two sliders bands of their own and pushes everything else out of them: the right
/// column's bottom margin is `md + bottomInset + cameraBarHeight + md` and the camera card rides
/// `bottomInset` above the moves slider (`main.qml:1682-1827`). Here the same two numbers keep
/// the G-code card off the slider and the camera cluster out of the band the track runs along —
/// before this, the track's right end and its `Move 1-217 / 217` label were drawn through the
/// camera cluster's icons.
const MOVES_BAND: f32 = Shell::MOVES_SLIDER_HEIGHT;

impl Shell {
    /// A duration as a legend prints it: `3h25m`, `44m12s`, `7s` — no spaces, because the
    /// time column is narrow (`PreviewLegend.qml`'s own `clock`).
    pub(super) fn clock(seconds: f64) -> String {
        let total = seconds.max(0.0).round() as u64;
        let (hours, minutes, secs) = (total / 3600, (total % 3600) / 60, total % 60);
        if hours > 0 {
            format!("{hours}h{minutes}m")
        } else if minutes > 0 {
            format!("{minutes}m{secs}s")
        } else {
            format!("{secs}s")
        }
    }
}

impl Shell {
    /// How tall the legend's row list may grow before it scrolls.
    ///
    /// Ten line types and the writer's five kinds at one row each is 375 px, and the card also
    /// carries the totals: the list is bounded so the card always fits inside the 3D view, and
    /// scrolls for the rest — which is what the reference's legend does. It was 300 while the
    /// options sat in their own group; the five rows moved into this list, so the bound moved with
    /// them, or the rows a person just asked for would start below the fold.
    pub(super) const LEGEND_LIST_HEIGHT: f32 = 560.0;
    /// How many line types the folded list shows, and how tall that list is: five rows and the
    /// row that opens the rest, at the reference's own row height (D147).
    pub(super) const LEGEND_FOLDED_ROWS: usize = 5;
    pub(super) const LEGEND_FOLDED_HEIGHT: f32 = 168.0;
    /// Qt's own time column, 66 px (`PreviewLegend.qml:320`): the same width here, so the
    /// heading and every row under it agree about where the numbers end.
    pub(super) const TIME_WIDTH: f32 = 66.0;

    /// A length as a legend prints it: `273mm` under a metre, `1.24m` over it.
    pub(super) fn legend_length(mm: f64) -> String {
        if mm < 1000.0 {
            format!("{mm:.0}mm")
        } else {
            format!("{:.2}m", mm / 1000.0)
        }
    }
}

impl Shell {
    /// A mass as the legend's usage column prints it: `818mg` under a gram, `1.24g` over.
    pub(super) fn legend_mass(grams: f64) -> String {
        if grams < 1.0 {
            format!("{:.0}mg", grams * 1000.0)
        } else {
            format!("{grams:.2}g")
        }
    }
}

impl Shell {
    /// The preview legend: Qt's right-hand column card over the toolpath (D75).
    ///
    /// Rows are the line types this slice actually printed, with what each one contributes;
    /// a press hides that role and the viewport rebuilds its beads without it. The totals
    /// are the same numbers the footer's cost line is made from, so the card and the footer
    /// cannot disagree.
    pub(super) fn preview_legend(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let preview = self.preview.read(cx);
        let slice = self.slice.read(cx);
        let collapsed = self.legend_collapsed;
        let picker_open = self.legend_view_open;
        // What the beads are coloured by (D141): the header's picker, and the shape of the rows
        // under it — one row per line type, or one per colour band.
        let view = preview.legend_view();
        let range = view.is_range();
        let stats = preview.role_stats();
        let density = slice.filament_density();
        // The share is of the filament each line type lays down: the legend's own volumes,
        // which are what is on screen, rather than the G-code's estimate of the same thing.
        let total_mass: f64 = stats
            .iter()
            .map(|entry| entry.volume_mm3 / 1000.0 * density.unwrap_or(0.0))
            .sum();
        let total_length: f64 = stats.iter().map(|entry| entry.length_mm).sum();
        // Folded, the list is the five line types that laid down the most plastic, in the table's
        // own order; open, it is every row including the writer's own moves. A card carrying 21
        // rows over the print is a panel, not a legend, and Qt's own is that size (D147).
        let folded = !self.legend_rows_expanded;
        let option_rows = preview.option_rows();
        let row_count = stats.len() + option_rows.len();
        let shown_stats: Vec<_> = if folded {
            let mut used: Vec<_> = stats.iter().collect();
            used.sort_by_key(|entry| std::cmp::Reverse(entry.moves));
            used.truncate(Self::LEGEND_FOLDED_ROWS);
            used.sort_by_key(|entry| entry.role.index());
            used
        } else {
            stats.iter().collect()
        };
        // The same arithmetic the footer's cost line uses, from the same result: one number,
        // one place it is computed.
        let total_grams = slice
            .result()
            .and_then(|result| slice.filament_grams(result));
        let (filament_mm, seconds, elapsed_ms) = slice
            .result()
            .map(|result| (result.filament_mm, result.est_seconds, result.elapsed_ms))
            .unwrap_or((0.0, 0.0, 0.0));

        let caption = |text: String, colour: u32, bold: bool| {
            let cell = div()
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(colour))
                .child(text);
            if bold {
                cell.font_weight(gpui::FontWeight::BOLD)
            } else {
                cell
            }
        };

        let mut card = div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .px(px(12.0))
            .py(px(10.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .text_size(px(TypeScale::CAPTION));

        // Header: `</>` and the view picker, then the chevron that folds the card away. Qt
        // splits the same two hit areas (`PreviewLegend.qml:80-142`): the `ComboBox` opens the
        // list of view types, the chevron folds the card. One press for both would lose the card
        // every time a view is chosen.
        // The card holds the wheel while the pointer is on it: the list under it scrolls, and
        // the camera behind it does not zoom (D147).
        let hover = self.legend_hover.clone();
        card.interactivity()
            .on_hover(move |hovered: &bool, _window, _cx| hover.set(*hovered));

        card = card.child(
            div()
                .id("legend-header")
                .h(px(Metrics::ROW_HEIGHT))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(caption("</>".to_string(), palette.text_muted, false))
                .child(
                    div()
                        .id("legend-view")
                        .flex_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(palette.surface_high)))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.legend_view_open = !this.legend_view_open;
                            cx.notify();
                        }))
                        .child(caption(view.label().to_string(), palette.text, false))
                        .child(caption(
                            if picker_open { "▴" } else { "▾" }.to_string(),
                            palette.text_muted,
                            false,
                        )),
                )
                .child(
                    div()
                        .id("legend-collapse")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.legend_collapsed = !this.legend_collapsed;
                            cx.notify();
                        }))
                        .child(caption(
                            if collapsed { "▸" } else { "▾" }.to_string(),
                            palette.text_dim,
                            false,
                        )),
                ),
        );

        if !collapsed && picker_open {
            // Qt's `ComboBox` list. Only the entries this engine can answer are offered; the
            // eleven that need printing values the plan does not carry are HR-5, not rows here.
            let mut chooser = div().flex().flex_col().gap(px(2.0));
            for entry in LegendValue::ALL {
                let current = entry == view;
                chooser = chooser.child(
                    div()
                        .id(format!("legend-view-{}", entry.id()))
                        .h(px(Metrics::ROW_HEIGHT))
                        .px(px(4.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(palette.surface_high)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.preview.update(cx, |preview, cx| {
                                preview.set_legend_view(entry);
                                cx.notify();
                            });
                            this.legend_view_open = false;
                            cx.notify();
                        }))
                        .child(caption(
                            if current { "✓" } else { " " }.to_string(),
                            if current {
                                palette.primary
                            } else {
                                palette.text_muted
                            },
                            false,
                        ))
                        .child(caption(
                            entry.label().to_string(),
                            if current {
                                palette.primary
                            } else {
                                palette.text
                            },
                            false,
                        )),
                );
            }
            card = card.child(chooser);
        }

        if !collapsed && range {
            // Qt's range legend (`PreviewLegend.qml`, the `rangeMode` column): one row per colour
            // band with the value it stands for, and no time, share, usage or eye — a band is not
            // a line type and cannot be switched off.
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .pb(px(2.0))
                    .border_b_1()
                    .border_color(rgb(palette.edge))
                    .child(div().flex_1().child(caption(
                        "Color".to_string(),
                        palette.text_muted,
                        true,
                    ))),
            );
            let mut bands = div()
                .id("legend-bands")
                .flex()
                .flex_col()
                .gap(px(4.0))
                .max_h(px(Self::LEGEND_LIST_HEIGHT))
                .overflow_y_scroll();
            for (label, colour) in preview.legend_rows() {
                bands = bands.child(
                    div()
                        .h(px(Metrics::ROW_HEIGHT))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_none()
                                .w(px(8.0))
                                .h(px(8.0))
                                .rounded(px(2.0))
                                .bg(rgb(swatch(colour))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(rgb(palette.text))
                                .child(label),
                        ),
                );
            }
            card = card.child(bands);
        } else if !collapsed {
            // Column headings, as Qt prints them: line type, share, usage.
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .pb(px(2.0))
                    .border_b_1()
                    .border_color(rgb(palette.edge))
                    .child(div().flex_1().child(caption(
                        "Line type".to_string(),
                        palette.text_muted,
                        true,
                    )))
                    // Qt's columns are Time, then %, then Usage (PreviewLegend.qml:320-390),
                    // and the time column is 66 px there. Same three here, same order, same
                    // widths: a legend a person compares against the reference column by column
                    // is the whole point of the card (D182).
                    .child(
                        div()
                            .w(px(Self::TIME_WIDTH))
                            .whitespace_nowrap()
                            .text_align(gpui::TextAlign::Right)
                            .child(caption("Time".to_string(), palette.text_muted, true)),
                    )
                    .child(
                        div()
                            .w(px(44.0))
                            .text_align(gpui::TextAlign::Right)
                            .child(caption("%".to_string(), palette.text_muted, true)),
                    )
                    .child(
                        div()
                            .w(px(Self::USAGE_WIDTH))
                            .whitespace_nowrap()
                            .text_align(gpui::TextAlign::Right)
                            .child(caption("Usage".to_string(), palette.text_muted, true)),
                    ),
            );

            // The rows live in their own list, which scrolls when sixteen line types do not fit
            // the viewport. The card is inside the 3D view, so it must never grow past it: the
            // reference's legend is a bounded list you scroll, not a panel that covers the model.
            let mut list = div()
                .id("legend-list")
                .flex()
                .flex_col()
                .gap(px(4.0))
                .max_h(px(if folded {
                    Self::LEGEND_FOLDED_HEIGHT
                } else {
                    Self::LEGEND_LIST_HEIGHT
                }))
                .overflow_y_scroll()
                .track_scroll(&self.legend_scroll);
            for entry in &shown_stats {
                let colour = nextlayer_render::scene::role_color(entry.role);
                let rgb_colour = ((colour[0] * 255.0) as u32) << 16
                    | ((colour[1] * 255.0) as u32) << 8
                    | ((colour[2] * 255.0) as u32);
                let grams = entry.volume_mm3 / 1000.0 * density.unwrap_or(0.0);
                let share = if total_mass > 0.0 {
                    grams / total_mass * 100.0
                } else if total_length > 0.0 {
                    entry.length_mm / total_length * 100.0
                } else {
                    0.0
                };
                let usage = if density.is_some() {
                    format!(
                        "{} {}",
                        Self::legend_length(entry.length_mm),
                        Self::legend_mass(grams)
                    )
                } else {
                    Self::legend_length(entry.length_mm)
                };
                let role = entry.role;
                let label = role.label();
                // A role this print did not use keeps its row but reads as absent, the way the
                // reference's legend greys an unused line type. It is still pressable: hiding it
                // costs nothing, and a row that cannot be pressed is one more thing that differs.
                let used = entry.moves > 0;
                list =
                    list.child(
                        div()
                            .id(format!("legend-role-{}", role.index()))
                            .h(px(Metrics::ROW_HEIGHT))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .opacity(if !used {
                                0.5
                            } else if entry.visible {
                                1.0
                            } else {
                                0.42
                            })
                            .hover(|style| style.bg(rgb(palette.surface_high)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let hidden = !this.preview.read(cx).role_visible(role);
                                this.preview.update(cx, |preview, cx| {
                                    preview.set_role_visible(role, hidden);
                                    cx.notify();
                                });
                                cx.notify();
                            }))
                            .child(div().flex_none().w(px(8.0)).h(px(8.0)).rounded(px(2.0)).bg(
                                rgb(if entry.visible {
                                    rgb_colour
                                } else {
                                    palette.text_muted
                                }),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(if !used {
                                        palette.text_dim
                                    } else if entry.visible {
                                        palette.text
                                    } else {
                                        palette.text_muted
                                    }))
                                    .child(label),
                            )
                            // The time this line type takes, from the plan's own speeds: the
                            // number Qt prints between the name and the share.
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(Self::TIME_WIDTH))
                                    .whitespace_nowrap()
                                    .text_align(gpui::TextAlign::Right)
                                    .text_color(rgb(palette.text_dim))
                                    .child(Self::clock(entry.seconds)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(44.0))
                                    .whitespace_nowrap()
                                    .text_align(gpui::TextAlign::Right)
                                    .text_color(rgb(palette.text_muted))
                                    .child(format!("{share:.1}%")),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(Self::USAGE_WIDTH))
                                    .whitespace_nowrap()
                                    .text_align(gpui::TextAlign::Right)
                                    .text_color(rgb(palette.text_muted))
                                    .child(usage),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(TypeScale::CAPTION))
                                    .text_align(gpui::TextAlign::Center)
                                    .text_color(rgb(if entry.visible {
                                        palette.primary
                                    } else {
                                        palette.text_muted
                                    }))
                                    .child(if entry.visible { "◉" } else { "○" }),
                            ),
                    );
            }
            // The writer's own moves are Qt's `Options` fold: a header row with a chevron,
            // and the travel / wipe / retraction / seam rows under it when it is opened
            // (`PreviewLegend.qml`, the `optionsOpen` column). D147 put them inline; the owner
            // asked for the reference's shape, so the fold is back (D182).
            if !option_rows.is_empty() {
                let open = self.legend_options_open;
                list = list.child(
                    div()
                        .id("legend-options-toggle")
                        .h(px(Metrics::ROW_HEIGHT))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(palette.surface_high)))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.legend_options_open = !this.legend_options_open;
                            cx.notify();
                        }))
                        .child(div().flex_1().child(caption(
                            "Options".to_string(),
                            palette.text_dim,
                            true,
                        )))
                        .child(caption(
                            if open { "▾" } else { "▸" }.to_string(),
                            palette.text_dim,
                            false,
                        )),
                );
            }
            for (kind, count, _) in option_rows
                .iter()
                .copied()
                .filter(|_| self.legend_options_open)
            {
                let visible = preview.kind_visible(kind);
                let colour = nextlayer_render::scene::kind_color(kind);
                let rgb_colour = ((colour[0] * 255.0) as u32) << 16
                    | ((colour[1] * 255.0) as u32) << 8
                    | ((colour[2] * 255.0) as u32);
                list =
                    list.child(
                        div()
                            .id(format!("legend-option-{}", kind.id()))
                            .h(px(Metrics::ROW_HEIGHT))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.surface_high)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.preview.update(cx, |preview, cx| {
                                    preview.set_kind_visible(kind, !visible);
                                    cx.notify();
                                });
                                cx.notify();
                            }))
                            .child(div().flex_none().w(px(8.0)).h(px(8.0)).rounded(px(2.0)).bg(
                                rgb(if visible {
                                    rgb_colour
                                } else {
                                    palette.text_muted
                                }),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(if visible {
                                        palette.text
                                    } else {
                                        palette.text_muted
                                    }))
                                    .child(kind.label().to_string()),
                            )
                            // A kind has no time and no share in this table — Qt prints the same
                            // two dashes for the same reason (its options carry a time only when
                            // the engine measured one) — but the cells are drawn so the columns
                            // stay under their headings.
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(Self::TIME_WIDTH))
                                    .whitespace_nowrap()
                                    .text_align(gpui::TextAlign::Right)
                                    .text_color(rgb(palette.text_muted))
                                    .child("—".to_string()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(44.0))
                                    .whitespace_nowrap()
                                    .text_align(gpui::TextAlign::Right)
                                    .text_color(rgb(palette.text_muted))
                                    .child("—".to_string()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(Self::USAGE_WIDTH))
                                    .whitespace_nowrap()
                                    .text_align(gpui::TextAlign::Right)
                                    .text_color(rgb(palette.text_muted))
                                    .child(format!("{count}")),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(TypeScale::CAPTION))
                                    .text_align(gpui::TextAlign::Center)
                                    .text_color(rgb(if visible {
                                        palette.primary
                                    } else {
                                        palette.text_muted
                                    }))
                                    .child(if visible { "◉" } else { "○" }),
                            ),
                    );
            }
            // The row that opens the rest: a count, so a person knows what is hidden rather than
            // pressing to find out.
            if row_count > Self::LEGEND_FOLDED_ROWS {
                let label = if folded {
                    format!("Show all {row_count} \u{25be}")
                } else {
                    "Show fewer \u{25b4}".to_string()
                };
                list = list.child(
                    div()
                        .id("legend-rows-toggle")
                        .h(px(Metrics::ROW_HEIGHT))
                        .flex()
                        .flex_row()
                        .items_center()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(palette.surface_high)))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.legend_rows_expanded = !this.legend_rows_expanded;
                            cx.notify();
                        }))
                        .child(caption(label, palette.primary, false)),
                );
            }
            card = card.child(list);
        }

        // The totals belong to neither mode: Qt draws them under the row list, whichever list
        // it is (the totals column after both repeaters in the reference's legend).
        if !collapsed {
            // The totals, in Qt's rows. Cost is a dash because this application has no price
            // for a material; prepare time is the slice's own elapsed time, not a constant.
            card = card.child(
                div()
                    .pt(px(4.0))
                    .border_t_1()
                    .border_color(rgb(palette.edge))
                    .child(caption(
                        "Total estimation".to_string(),
                        palette.text_dim,
                        true,
                    )),
            );
            let rows = [
                (
                    "Total filament",
                    match total_grams {
                        Some(grams) => format!("{:.2} m   {grams:.2} g", filament_mm / 1000.0),
                        None => format!("{:.2} m", filament_mm / 1000.0),
                    },
                ),
                ("Cost", "—".to_string()),
                ("Prepare time", format!("{elapsed_ms:.0} ms")),
                ("Model printing time", Self::clock(seconds)),
                ("Total time", Self::clock(seconds + elapsed_ms / 1000.0)),
            ];
            for (label, value) in rows {
                card = card.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().child(caption(
                            label.to_string(),
                            palette.text_dim,
                            false,
                        )))
                        .child(caption(value, palette.text, true)),
                );
            }
        }

        card
    }
}

impl Shell {
    /// The preview's G-code window: Qt's 330 px card with numbered monospace lines and the
    /// line that starts the layer the model is cut at, boxed (D78).
    ///
    /// The text is the file the verifier accepted — the same bytes a save writes — and the
    /// box marks the `;LAYER_CHANGE` that begins the cut layer. HFW's result carries no
    /// move→line table, so "the line for this move" is not available; the layer's own marker
    /// is, and pretending otherwise would be a highlight with no source.
    pub(super) fn preview_gcode_window(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let slice = self.slice.read(cx);
        let layer = self.preview.read(cx).last_layer();
        let marker = slice.layer_line(layer);
        let collapsed = self.gcode_collapsed;
        // Six lines: the marker and what follows it. A taller window pushed the card into the
        // camera cluster below, which a capture showed clipping it.
        let lines = 6;
        let from = marker.map(|line| line.saturating_sub(1)).unwrap_or(0);
        let numbered = slice.gcode_lines(from, lines);
        let total = slice.gcode_line_count();
        let mut card = div()
            .id("gcode-window")
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(8.0));
        card = card.child(
            div()
                .id("gcode-header")
                .h(px(28.0))
                .px(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.gcode_collapsed = !this.gcode_collapsed;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .child("</>"),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(TypeScale::CAPTION))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(palette.text))
                        .child("G-code"),
                )
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_dim))
                        .child(if collapsed { "▸" } else { "▾" }),
                ),
        );
        if !collapsed {
            card = card.child(div().px(px(12.0)).pt(px(4.0)).flex().flex_col().children(
                numbered.into_iter().map(|(number, line)| {
                    let is_marker = marker == Some(number - 1);
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .when(is_marker, |row| {
                            row.px(px(4.0))
                                .rounded(px(2.0))
                                .border_1()
                                .border_color(rgb(palette.edge_strong))
                        })
                        .child(
                            div()
                                .w(px(52.0))
                                .text_align(gpui::TextAlign::Right)
                                .text_size(px(TypeScale::CAPTION - 2.0))
                                .text_color(rgb(palette.text_muted))
                                .child(format!("{number}")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(TypeScale::CAPTION - 2.0))
                                .text_color(rgb(if is_marker {
                                    palette.primary
                                } else {
                                    palette.text_dim
                                }))
                                .child(line.to_owned()),
                        )
                }),
            ));
            card = card.child(
                div()
                    .px(px(12.0))
                    .pt(px(4.0))
                    .text_size(px(TypeScale::CAPTION - 3.0))
                    .text_color(rgb(palette.text_muted))
                    .child(match marker {
                        Some(line) => format!("layer {} · line {} of {total}", layer + 1, line + 1),
                        None => "no layer marker".to_string(),
                    }),
            );
        }
        card
    }
}

impl Shell {
    /// Qt's `rightStack`: the legend and the G-code window stacked in one column at the
    /// viewport's right edge, clear of the layer slider and of the camera cluster (D75–D78).
    ///
    /// One column rather than two absolutes: the second card used to be placed against the
    /// window's bottom and disappeared behind the first, which is what a capture showed.
    pub(super) fn preview_right_column(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            // Qt: `Metrics.md + viewport.rightInset`, and the inset is the layer slider's own
            // width plus a margin — the column stops left of the slider it is beside.
            .right(px(Self::SLIDER_WIDTH + Metrics::SPACING + 12.0))
            .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
            // Qt: `md + bottomInset + cameraBarHeight + md`. The moves slider's band, then the
            // camera cluster above it, then a margin: the column and the G-code card end above
            // both instead of being drawn through them.
            .bottom(px(MOVES_BAND + CARD_HEIGHT + Metrics::SPACING * 3.0))
            .w(relative(0.46))
            .max_w(px(430.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.preview_legend(cx))
            .child(self.preview_gcode_window(cx))
    }
}

impl Shell {
    /// Qt's wording for the card's five views (`views/Viewport.qml`, the hints on its `ToolButton`s).
    ///
    /// The shortcut in brackets is not part of these strings: it comes from `keymap::hint`, so the
    /// digits match the table this application actually answers.
    fn card_label(preset: ViewPreset) -> &'static str {
        match preset {
            ViewPreset::Isometric => "Isometric",
            ViewPreset::Top => "Top view",
            ViewPreset::Front => "Front view",
            ViewPreset::Left => "Left view",
            ViewPreset::Right => "Right view",
            // The card has no button for these two; their hint is never asked for.
            ViewPreset::Bottom => "Bottom view",
            ViewPreset::Back => "Back view",
        }
    }

    pub(super) fn view_buttons(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        // Qt's camera cluster (`views/Viewport.qml`, `cameraBar`): a card in the corner holding
        // an icon per view, a divider, then reset, fit and the projection toggle. It is a card
        // and not a row of labels because the labels were never there — `ToolButton` carries an
        // icon and puts the name, the shortcut and the reason in a tooltip (D94). That tooltip
        // is D95: the same name, shortcut and reason, after Qt's 450 ms.
        let palette = Theme::current(cx).palette;
        let viewport = self.viewport.read(cx);
        let current = viewport.preset();
        let orthographic = viewport.projection_mode() == Projection::Orthographic;
        // `Metrics.hoverFill` / `selectedFill`: the surface text at 8%.
        let tinted = |alpha: f32| {
            let base = crate::theme::Palette::hover_tint(&palette, alpha);
            rgb(base)
        };

        // Every button on the card hangs its hint the same way: the same size, centred above it,
        // and clamped against the window's right edge — the card is `Metrics::SPACING` from that
        // edge, so how much room a button has to its right is known exactly (`at` is its offset
        // across the row). Without this the `camera` button's hint hung 45 px past the edge.
        let hinted = |button: gpui::Stateful<gpui::Div>, id: &str, text: &str, at: f32| {
            let room_right = Metrics::SPACING + CARD_TRIM + (CARD_ROW - (at + CAMERA_BUTTON));
            crate::tooltip::attach(
                button,
                &crate::tooltip::Hint {
                    id,
                    text,
                    size: (CAMERA_BUTTON, CAMERA_BUTTON),
                    place: crate::tooltip::Place::above().room_right(room_right),
                },
                &palette,
                &self.tooltip,
                window,
                cx,
            )
        };

        let mut row: Vec<gpui::AnyElement> = Vec::new();
        for (slot, preset) in CARD_VIEWS.into_iter().enumerate() {
            let active = current == Some(preset);
            let Some(name) = preset.icon() else {
                continue;
            };
            let digit = preset.digit().to_digit(10).unwrap_or(0) as u8;
            let hint = keymap::hint(Self::card_label(preset), Action::View(digit));
            row.push(
                hinted(
                    div()
                        .id(format!("view-{}", preset.name()))
                        .flex_none()
                        .w(px(CAMERA_BUTTON))
                        .h(px(CAMERA_BUTTON))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(Metrics::RADIUS_SMALL))
                        .when(active, |button| button.bg(tinted(0.08)))
                        .hover(move |button| {
                            if active {
                                button
                            } else {
                                button.bg(tinted(0.08))
                            }
                        })
                        .cursor_pointer()
                        .child(crate::icons::icon(
                            name,
                            18.0,
                            if active {
                                palette.primary
                            } else {
                                palette.text
                            },
                        ))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.viewport
                                .update(cx, |viewport, cx| viewport.use_preset(preset, cx));
                        })),
                    &format!("view-{}", preset.name()),
                    &hint,
                    slot as f32 * CAMERA_BUTTON,
                )
                .into_any_element(),
            );
        }

        // `Divider { vertical: true }` between the views and the three that act on the view.
        row.push(
            div()
                .flex_none()
                .w(px(1.0))
                .h(px(CAMERA_BUTTON - 12.0))
                .bg(rgb(palette.edge))
                .into_any_element(),
        );
        // Reset returns to the isometric view *and* reframes the plate, as `resetView` does.
        // Qt's hint is `Reset view (R)`; this application has no key for it yet, so the hint
        // carries no bracket rather than naming a key that does nothing.
        row.push(
            hinted(
                div()
                    .id("view-reset")
                    .flex_none()
                    .w(px(CAMERA_BUTTON))
                    .h(px(CAMERA_BUTTON))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .hover(|button| button.bg(tinted(0.08)))
                    .cursor_pointer()
                    .child(crate::icons::icon("restart_alt", 18.0, palette.text))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.viewport.update(cx, |viewport, cx| {
                            viewport.use_preset(ViewPreset::Isometric, cx);
                            viewport.frame_all(cx);
                        });
                    })),
                "view-reset",
                "Reset view",
                CARD_ROW - CAMERA_BUTTON * 3.0,
            )
            .into_any_element(),
        );
        row.push(
            hinted(
                div()
                    .id("view-fit")
                    .flex_none()
                    .w(px(CAMERA_BUTTON))
                    .h(px(CAMERA_BUTTON))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .hover(|button| button.bg(tinted(0.08)))
                    .cursor_pointer()
                    .child(crate::icons::icon("zoom_out_map", 18.0, palette.text))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.viewport
                            .update(cx, |viewport, cx| viewport.frame_all(cx));
                    })),
                "view-fit",
                &keymap::hint("Fit plate", Action::Frame),
                CARD_ROW - CAMERA_BUTTON * 2.0,
            )
            .into_any_element(),
        );
        row.push(
            hinted(
                div()
                    .id("view-projection")
                    .flex_none()
                    .w(px(CAMERA_BUTTON))
                    .h(px(CAMERA_BUTTON))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .when(orthographic, |button| button.bg(tinted(0.08)))
                    .hover(move |button| {
                        if orthographic {
                            button
                        } else {
                            button.bg(tinted(0.08))
                        }
                    })
                    .cursor_pointer()
                    .child(crate::icons::icon(
                        "camera",
                        18.0,
                        if orthographic {
                            palette.primary
                        } else {
                            palette.text
                        },
                    ))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.viewport
                            .update(cx, |viewport, cx| viewport.flip_projection(cx));
                    })),
                "view-projection",
                &keymap::hint(
                    if orthographic {
                        "Perspective"
                    } else {
                        "Orthographic"
                    },
                    Action::Projection,
                ),
                CARD_ROW - CAMERA_BUTTON,
            )
            .into_any_element(),
        );

        // Qt binds the viewport's `bottomInset` to the moves slider's height and the card rides
        // above it (`main.qml:1823-1827`); without that the track and its label ran through
        // these icons.
        let bottom = if self.preview.read(cx).show() {
            MOVES_BAND + Metrics::SPACING * 2.0
        } else {
            Metrics::SPACING
        };
        div()
            .absolute()
            .right(px(Metrics::SPACING))
            .bottom(px(bottom))
            .flex()
            .flex_row()
            .items_center()
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .px(px(6.0))
                    .children(row),
            )
    }
}
